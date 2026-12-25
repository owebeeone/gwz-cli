//! What Ctrl-C does to the real `gwz`, typed at a terminal of the test's own.
//!
//! What `gwz` starts here (a hook, a signer, a `forall` command, a pager) is this
//! test program again, running the test `part`.

#[path = "../../src/tests/temp_dir.rs"]
mod temp_dir;
cfg_if::cfg_if! {
    if #[cfg(windows)] {
        mod windows;
        use windows::Session;
    } else {
        mod unix;
        use unix::Session;
    }
}

use std::fs::{self, File, TryLockError};
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;
use temp_dir::TempDir;

/// Far longer than anything here takes, so that only a hang reaches it.
const LONG: Duration = Duration::from_secs(40);

const PART: &str = "GWZ_TEST_PART";
/// Willing to wait for ten minutes.
const FETCH: [&str; 3] = ["--ssh-timeout", "600", "fetch"];
const MEMBERS: [&str; 2] = ["repos/a", "repos/b"];

/// How a program ended.
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    /// As one that Ctrl-C ended.
    Interrupted,
    Code(i32),
}

/// Not a test: what a program started by `gwz` does. It leaves files named
/// `part.*` in its directory, and holds a lock on `part` while it is alive.
///
/// - `hold` leaves Ctrl-C alone;
/// - `tidy` takes a moment over it, writes `part.tidied` and succeeds;
/// - `deaf` writes `part.told` and goes on.
#[test]
fn part() {
    let Ok(part) = std::env::var(PART) else {
        return;
    };
    let held = File::create("part").unwrap();
    held.lock().unwrap();
    if part != "hold" {
        let handler = move || {
            fs::write("part.told", "").unwrap();
            if part == "tidy" {
                sleep(Duration::from_millis(300));
                fs::write("part.tidied", "").unwrap();
                exit(0);
            }
        };
        ctrlc::set_handler(handler).unwrap();
    }
    fs::write("part.ready", "").unwrap();
    let end = Instant::now() + 2 * LONG;
    while Instant::now() < end && !Path::new("part.stop").exists() {
        sleep(Duration::from_millis(20));
    }
    exit(1);
}

#[test]
fn ctrl_c_in_a_hook_ends_it_and_names_what_is_already_committed() {
    for output in ["", "--json", "--jsonl"] {
        let workspace = Workspace::new("hook");
        workspace.stick_hook("repos/b");
        let before = workspace.heads();
        let mut gwz = workspace.gwz("hold");
        if !output.is_empty() {
            gwz.arg(output);
        }
        gwz.args(["commit", "-m", "work"]);
        let answer = workspace.temp.path().join("answer");
        let mut session = Session::start(&gwz, (!output.is_empty()).then_some(&answer));
        workspace.wait_for("repos/b/part.ready");
        session.press_ctrl_c();
        assert_eq!(session.end(), End::Interrupted, "{}", session.screen());
        workspace.assert_gone("repos/b");

        let after = workspace.heads();
        assert_ne!(after[0], before[0], "the first member was committed");
        assert_eq!(after[1..], before[1..], "nothing was after Ctrl-C");
        workspace.assert_no_lock_files();

        let text = if output.is_empty() {
            shown(&session, "`gwz capture`")
        } else {
            let answer = fs::read_to_string(&answer).unwrap();
            let answer: Value = serde_json::from_str(&answer).expect("one whole answer");
            assert_eq!(answer["errors"][0]["code"], "Cancelled", "{answer}");
            answer["errors"][0]["message"].as_str().unwrap().to_owned()
        };
        for part in ["Already committed: repos/a.", "`gwz capture`"] {
            assert!(text.contains(part), "{text}");
        }
        // The repair the message names works.
        assert!(!workspace.lock().contains(&after[0]));
        workspace.succeeds(&["capture"]);
        assert!(workspace.lock().contains(&after[0]));
    }
}

#[test]
fn ctrl_c_ends_a_signer_and_nothing_is_committed_or_tagged() {
    for command in [
        &["commit", "-m", "work"][..],
        &["tag", "v1", "-s", "-m", "v1"],
    ] {
        let workspace = Workspace::new("signer");
        workspace.stick_signer();
        let before = workspace.heads();
        let mut session = Session::start(workspace.gwz("hold").args(command), None);
        workspace.wait_for("repos/a/part.ready");
        session.press_ctrl_c();
        assert_eq!(session.end(), End::Interrupted, "{}", session.screen());
        workspace.assert_gone("repos/a");
        assert!(!workspace.path("repos/b/part.ready").exists());
        assert_eq!(workspace.heads(), before);
        for member in MEMBERS {
            assert_eq!(workspace.git(member, &["tag"]), "");
        }
        workspace.assert_no_lock_files();
    }
}

/// libgit2 cannot be interrupted.
#[test]
fn ctrl_c_while_gwz_talks_to_a_silent_server_ends_it_at_once() {
    let workspace = Workspace::new("silent");
    let server = workspace.silent_server();
    let mut session = Session::start(workspace.gwz("").args(FETCH), None);
    let connection = wait_for_request(&server);
    session.press_ctrl_c();
    assert_eq!(session.end(), End::Interrupted, "{}", session.screen());
    drop(connection);
}

#[test]
fn ctrl_c_in_a_forall_command_is_the_commands_and_no_other_is_started() {
    let workspace = Workspace::new("forall");
    let mut session = Session::start(&workspace.forall("tidy"), None);
    workspace.wait_for("repos/a/part.ready");
    session.press_ctrl_c();
    assert_eq!(session.end(), End::Interrupted, "{}", session.screen());
    assert!(workspace.path("repos/a/part.tidied").exists());
    assert!(!workspace.path("repos/b/part.ready").exists());
    let screen = shown(&session, "interrupted after 1 of 2 ");
    assert!(!screen.contains("=== repos/b"), "{screen}");
}

/// `gwz` sees the end of the command and gets the signal at the same moment.
#[test]
fn ctrl_c_that_ends_a_forall_command_is_never_missed() {
    let workspace = Workspace::new("forall-hold");
    for round in 0..10 {
        let mut session = Session::start(&workspace.forall("hold"), None);
        workspace.wait_for("repos/a/part.ready");
        session.press_ctrl_c();
        assert_eq!(
            session.end(),
            End::Interrupted,
            "{round} {}",
            session.screen()
        );
        assert!(!workspace.path("repos/b/part.ready").exists(), "{round}");
        fs::remove_file(workspace.path("repos/a/part.ready")).unwrap();
    }
}

#[test]
fn ctrl_c_in_a_pager_is_the_pagers() {
    let workspace = Workspace::new("pager");
    let mut gwz = workspace.gwz("tidy");
    let mut session = Session::start(gwz.arg("diff").env("GIT_PAGER", part_line()), None);
    workspace.wait_for("part.ready");
    session.press_ctrl_c();
    assert_eq!(session.end(), End::Interrupted, "{}", session.screen());
    assert!(workspace.path("part.tidied").exists());
}

#[test]
fn a_second_ctrl_c_ends_gwz_at_once() {
    let workspace = Workspace::new("second");
    let mut session = Session::start(&workspace.forall("deaf"), None);
    workspace.wait_for("repos/a/part.ready");
    session.press_ctrl_c();
    workspace.wait_for("repos/a/part.told");
    // The command would go on for longer than this test waits.
    session.press_ctrl_c();
    assert_eq!(session.end(), End::Interrupted, "{}", session.screen());
}

/// This test program as a command that runs `part`.
fn part_command() -> [String; 4] {
    let me = std::env::current_exe().unwrap();
    // Git Bash reads a backslash as an escape.
    let me = me.to_str().unwrap().replace('\\', "/");
    [me, "part".into(), "--exact".into(), "--nocapture".into()]
}

fn part_line() -> String {
    let line = part_command().join(" ");
    // `cmd` takes a slash for an option.
    if cfg!(windows) {
        return line.replace('/', "\\");
    }
    line
}

/// The screen once it shows `text`: a console can lag behind its program.
fn shown(session: &Session, text: &str) -> String {
    // The terminal breaks long lines.
    let screen = || session.screen().replace(['\r', '\n'], " ");
    eventually(text, || screen().contains(text));
    screen()
}

fn eventually(what: &str, mut holds: impl FnMut() -> bool) {
    let end = Instant::now() + LONG;
    while !holds() {
        assert!(Instant::now() < end, "never: {what}");
        sleep(Duration::from_millis(10));
    }
}

/// The connection on which `gwz` has asked for something.
fn wait_for_request(server: &TcpListener) -> impl Sized + use<> {
    server.set_nonblocking(true).unwrap();
    let mut connection = None;
    eventually("a connection", || {
        connection = server.accept().ok();
        connection.is_some()
    });
    let (mut connection, _) = connection.unwrap();
    connection.set_nonblocking(false).unwrap();
    connection.set_read_timeout(Some(LONG)).unwrap();
    assert_ne!(connection.read(&mut [0]).unwrap(), 0);
    connection
}

/// A workspace whose two members and root each have something to commit.
struct Workspace {
    temp: TempDir,
}

impl Workspace {
    fn new(name: &str) -> Self {
        let workspace = Self {
            temp: TempDir::new(name),
        };
        workspace.build();
        workspace
    }

    fn build(&self) {
        let temp = self.temp.path();
        fs::create_dir(temp.join("home")).unwrap();
        let config = "[user]\nname = Fixture\nemail = fixture@example.invalid\n\
                      [init]\ndefaultBranch = main\n[core]\nautocrlf = false\n";
        fs::write(temp.join("home/.gitconfig"), config).unwrap();
        fs::create_dir(temp.join("ws")).unwrap();
        let mut sources = Vec::new();
        for name in ["a", "b"] {
            let source = temp.join(name);
            fs::create_dir(&source).unwrap();
            let folder = format!("../{name}");
            self.git(&folder, &["init", "-q"]);
            fs::write(source.join("file"), "1\n").unwrap();
            self.git(&folder, &["add", "file"]);
            self.git(&folder, &["commit", "-qm", "first"]);
            sources.push(source.to_str().unwrap().to_owned());
        }
        self.succeeds(&["init", "--path", "repos", &sources[0], &sources[1]]);
        self.git(".", &["add", "-A"]);
        self.git(".", &["commit", "-qm", "first"]);
        for member in MEMBERS {
            fs::write(self.path(member).join("file"), "2\n").unwrap();
            self.git(member, &["add", "file"]);
        }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.temp.path().join("ws").join(file)
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        let home = self.temp.path().join("home");
        command
            .current_dir(self.path(""))
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("SSH_AUTH_SOCK");
        command
    }

    /// `gwz`, whose programs do `part` when they are this test program.
    fn gwz(&self, part: &str) -> Command {
        let mut gwz = self.command(env!("CARGO_BIN_EXE_gwz"));
        gwz.env(PART, part);
        gwz
    }

    fn forall(&self, part: &str) -> Command {
        let mut gwz = self.gwz(part);
        gwz.args(["forall", "--"]).args(part_command());
        gwz
    }

    fn succeeds(&self, args: &[&str]) {
        output(self.gwz("").args(args));
    }

    fn git(&self, repository: &str, args: &[&str]) -> String {
        let mut git = self.command("git");
        output(git.current_dir(self.path(repository)).args(args))
    }

    fn heads(&self) -> [String; 3] {
        [MEMBERS[0], MEMBERS[1], "."].map(|repository| self.git(repository, &["rev-parse", "HEAD"]))
    }

    fn lock(&self) -> String {
        fs::read_to_string(self.path("gwz.conf/gwz.lock.yml")).unwrap()
    }

    fn stick_hook(&self, repository: &str) {
        let hooks = self.path(repository).join(".git/hooks");
        fs::create_dir_all(&hooks).unwrap();
        write_script(&hooks.join("pre-commit"));
    }

    fn stick_signer(&self) {
        let signer = self.temp.path().join("signer");
        write_script(&signer);
        let signer = signer.to_str().unwrap().replace('\\', "/");
        for (name, value) in [("commit.gpgSign", "true"), ("gpg.program", &signer)] {
            self.git(".", &["config", "--global", name, value]);
        }
    }

    /// The remote of every repository from now on.
    fn silent_server(&self) -> TcpListener {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/r.git", server.local_addr().unwrap());
        for member in MEMBERS {
            self.git(member, &["remote", "set-url", "origin", &url]);
        }
        server
    }

    fn wait_for(&self, file: &str) {
        eventually(file, || self.path(file).exists());
    }

    /// Whether the `part` that ran in `folder` is alive.
    fn held(&self, folder: &str) -> bool {
        match File::open(self.path(folder).join("part"))
            .unwrap()
            .try_lock()
        {
            Ok(()) => false,
            Err(TryLockError::WouldBlock) => true,
            Err(TryLockError::Error(error)) => panic!("{error}"),
        }
    }

    fn assert_gone(&self, folder: &str) {
        eventually("the program is gone", || !self.held(folder));
    }

    /// On Windows a program that is stopped cannot tidy up.
    fn assert_no_lock_files(&self) {
        for repository in [MEMBERS[0], MEMBERS[1], "."] {
            let lock = self.path(repository).join(".git/index.lock");
            assert!(cfg!(windows) || !lock.exists(), "{}", lock.display());
        }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        for folder in [MEMBERS[0], MEMBERS[1], ""] {
            let _ = fs::write(self.path(folder).join("part.stop"), "");
        }
    }
}

fn output(command: &mut Command) -> String {
    let output = command.output().unwrap();
    let [stdout, stderr] =
        [output.stdout, output.stderr].map(|text| String::from_utf8_lossy(&text).trim().to_owned());
    assert!(output.status.success(), "{command:?}\n{stdout}\n{stderr}");
    stdout
}

/// A shell script that Git runs, and that runs `part`.
fn write_script(path: &Path) {
    let [me, part, exact, shown] = part_command();
    let script = format!("#!/bin/sh\n'{me}' {part} {exact} {shown}\n");
    fs::write(path, script).unwrap();
    cfg_if::cfg_if! {
        if #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, PermissionsExt::from_mode(0o755)).unwrap();
        }
    }
}
