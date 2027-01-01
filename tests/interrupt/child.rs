//! The core in a process of its own: what is left when one of the two goes.
//! With `GWZ_TEST_CORE=child` all the other tests here run that way too.

use std::process::{Child, Stdio};

use super::*;

/// A pull that waits for a silent server, its core, and the connection that waits.
fn waiting(workspace: &Workspace) -> (Child, u32, impl Sized + use<>) {
    let server = workspace.silent_server(&["a", "b"]);
    let mut gwz = workspace.command(env!("CARGO_BIN_EXE_gwz"));
    gwz.args(["--ssh-timeout", "600", "--core-process", "child", "pull"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let gwz = gwz.spawn().unwrap();
    let connection = wait_for_request(&server);
    let core = core_of(gwz.id()).expect("gwz has a child, the core");
    (gwz, core, connection)
}

#[test]
fn a_core_ends_with_a_gwz_that_is_killed_and_the_workspace_can_be_used() {
    let workspace = Workspace::ready_to_pull("child-client", &["a", "b"]);
    let (heads, lock) = (workspace.heads(), workspace.lock());
    let (mut gwz, core, _connection) = waiting(&workspace);
    gwz.kill().unwrap();
    gwz.wait().unwrap();
    let killed = Instant::now();
    eventually("the core ends", || !is_alive(core));
    println!("the core was gone after {:?}", killed.elapsed());
    workspace.assert_no_lock_files();
    assert_eq!((workspace.heads(), workspace.lock()), (heads, lock));
    workspace.server_answers();
    workspace.succeeds(&["pull"]);
}

#[test]
fn a_gwz_whose_core_is_killed_says_so_and_the_workspace_can_be_used() {
    let workspace = Workspace::ready_to_pull("child-core", &["a", "b"]);
    let (heads, lock) = (workspace.heads(), workspace.lock());
    let (gwz, core, _connection) = waiting(&workspace);
    kill(core);
    let output = gwz.wait_with_output().unwrap();
    let told = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{told}");
    assert!(told.contains("ended before it gave an answer"), "{told}");
    assert_eq!((workspace.heads(), workspace.lock()), (heads, lock));
    workspace.server_answers();
    workspace.succeeds(&["pull"]);
}

/// libgit2 does not look at a cancel while it writes files.
#[test]
fn a_core_that_writes_files_ends_soon_after_its_gwz() {
    const MANY: usize = 60_000;
    /// The core gives itself one second, and the machine may be busy.
    const SOON: Duration = Duration::from_secs(8);
    for how in ["killed", "two Ctrl-C"] {
        let workspace = Workspace::ready_to_pull("child-files", &["a", "b"]);
        let member = workspace.path("repos/a");
        commit_files(&workspace, "../a", MANY);
        let head = workspace.git("repos/a", &["rev-parse", "HEAD"]);
        let mut gwz = workspace.command(env!("CARGO_BIN_EXE_gwz"));
        gwz.args(["--core-process", "child", "pull"]);
        let written = || fs::read_dir(member.join("many")).map_or(0, Iterator::count);
        let begun = || eventually("files are written", || written() > 0);
        let core = match how {
            "killed" => {
                gwz.stdout(Stdio::null()).stderr(Stdio::null());
                let mut gwz = gwz.spawn().unwrap();
                begun();
                let core = core_of(gwz.id()).expect("a core");
                gwz.kill().unwrap();
                gwz.wait().unwrap();
                core
            }
            _ => {
                let mut session = Session::start(&gwz, None);
                begun();
                let core = core_of(session.id()).expect("a core");
                session.press_ctrl_c();
                // The second is to be one of its own.
                sleep(Duration::from_millis(100));
                session.press_ctrl_c();
                assert_eq!(session.end(), End::Interrupted, "{}", session.screen());
                core
            }
        };
        let ended = Instant::now();
        eventually("the core ends", || !is_alive(core));
        println!(
            "{how}: gone after {:?}, {} files",
            ended.elapsed(),
            written()
        );
        assert!(ended.elapsed() < SOON, "{how}: {:?}", ended.elapsed());
        assert!(written() < MANY, "{how}: it has written them all");
        assert_eq!(workspace.git("repos/a", &["rev-parse", "HEAD"]), head);
        // What a single process leaves when it is killed.
        for lock in ["index.lock", "refs/heads/main.lock"] {
            let _ = fs::remove_file(member.join(".git").join(lock));
        }
        fs::remove_dir_all(member.join("many")).unwrap();
        workspace.git("repos/a", &["reset", "-q", "--hard"]);
        workspace.succeeds(&["capture"]);
    }
}

/// Commits so many files in the folder `many` of `repository`.
fn commit_files(workspace: &Workspace, repository: &str, many: usize) {
    let mut commit = "commit refs/heads/main\ncommitter F <f@example.invalid> 1800000000 +0000\n\
                      data 4\nmany\nfrom refs/heads/main^0\n"
        .to_owned();
    for number in 0..many {
        commit += &format!("M 100644 inline many/{number}\ndata 2\nx\n\n");
    }
    let mut git = workspace.command("git");
    git.current_dir(workspace.path(repository))
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped());
    let mut git = git.spawn().unwrap();
    let mut input = git.stdin.take().unwrap();
    input.write_all(commit.as_bytes()).unwrap();
    drop(input);
    assert!(git.wait().unwrap().success());
}

/// Each side names both versions, and neither does any work.
#[test]
fn a_core_of_another_version_is_refused() {
    let workspace = Workspace::new("child-version");
    let mut core = workspace.command(env!("CARGO_BIN_EXE_gwz"));
    core.args(["core", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut core = core.spawn().unwrap();
    // What it says of itself, and the same with the last letter of its version changed.
    let version = env!("CARGO_PKG_VERSION").as_bytes();
    let mut hello = Vec::new();
    while !hello.ends_with(version) {
        let mut next = [0];
        core.stdout.as_mut().unwrap().read_exact(&mut next).unwrap();
        hello.extend(next);
    }
    *hello.last_mut().unwrap() = b'~';
    core.stdin.as_mut().unwrap().write_all(&hello).unwrap();
    let output = core.wait_with_output().unwrap();
    let told = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{told}");
    let other = String::from_utf8_lossy(&hello[hello.len() - version.len()..]).into_owned();
    for version in [env!("CARGO_PKG_VERSION"), &other] {
        assert!(told.contains(version), "{version}: {told}");
    }
}

/// The child of `gwz` with the number `parent`.
fn core_of(parent: u32) -> Option<u32> {
    cfg_if::cfg_if! {
        if #[cfg(windows)] {
            let script = format!(
                "Get-CimInstance Win32_Process -Filter 'ParentProcessId={parent}' | \
                 Where-Object CommandLine -like '*core --stdio*' | \
                 ForEach-Object ProcessId"
            );
            let args = ["-NoProfile", "-NonInteractive", "-Command", &script];
            let found = output(Command::new("powershell.exe").args(args));
            found.lines().next()?.trim().parse().ok()
        } else {
            let listed = output(Command::new("ps").args(["-axo", "pid=,ppid=,args="]));
            listed.lines().find_map(|line| {
                let mut words = line.split_whitespace();
                let (id, of) = (words.next()?.parse().ok()?, words.next()?);
                (of == parent.to_string() && line.contains("core --stdio")).then_some(id)
            })
        }
    }
}

fn is_alive(process: u32) -> bool {
    let process = process.to_string();
    cfg_if::cfg_if! {
        if #[cfg(windows)] {
            let filter = format!("PID eq {process}");
            let listed = output(Command::new("tasklist.exe").args(["/NH", "/FI", &filter]));
            listed.contains("gwz")
        } else {
            let listed = Command::new("ps").args(["-o", "args=", "-p", &process]).output();
            String::from_utf8_lossy(&listed.unwrap().stdout).contains("core --stdio")
        }
    }
}

fn kill(process: u32) {
    let process = process.to_string();
    cfg_if::cfg_if! {
        if #[cfg(windows)] {
            output(Command::new("taskkill.exe").args(["/F", "/PID", &process]));
        } else {
            output(Command::new("kill").args(["-9", &process]));
        }
    }
}
