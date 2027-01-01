//! What Ctrl-C does to the real `gwz`, typed at a terminal of the test's own.
//!
//! What `gwz` starts here (a hook, a signer, a `forall` command, a pager) is this
//! test program again, running the test `part`.

mod child;
mod pull;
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
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;
use temp_dir::TempDir;

/// Far longer than anything here takes, so that only a hang reaches it.
const LONG: Duration = Duration::from_secs(40);

const PART: &str = "GWZ_TEST_PART";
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
/// - `deaf` writes `part.told` and goes on;
/// - `stuck` does too, and a Unix can end it only by killing it.
#[test]
fn part() {
    let Ok(part) = std::env::var(PART) else {
        return;
    };
    let held = File::create("part").unwrap();
    held.lock().unwrap();
    if part != "hold" {
        let tidy = part == "tidy";
        let handler = move || {
            fs::write("part.told", "").unwrap();
            if tidy {
                sleep(Duration::from_millis(300));
                fs::write("part.tidied", "").unwrap();
                exit(0);
            }
        };
        ctrlc::set_handler(handler).unwrap();
    }
    cfg_if::cfg_if! {
        if #[cfg(unix)] {
            if part == "stuck" {
                unix::ignore_requests_to_end();
            }
        }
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

/// The finished member stays, and one command does the rest.
#[test]
fn ctrl_c_in_a_materialize_or_a_clone_keeps_the_finished_member() {
    for (clone, helper) in [(false, false), (false, true), (true, false), (true, true)] {
        let workspace = Workspace::new("materialize");
        workspace.git(".", &["commit", "-qam", "second", "--allow-empty"]);
        let place = if clone { "../copy" } else { "." };
        let source = workspace.source("ws");
        let mut command = vec!["--jobs", "1"];
        if clone {
            command.extend(["clone", &source, place]);
        } else {
            for member in MEMBERS {
                fs::remove_dir_all(workspace.path(member)).unwrap();
            }
            command.push("materialize");
        }
        let lock = workspace.lock();
        let answer = if helper {
            workspace.stick_helper(|name| workspace.source(name));
            let running = Running::start(&workspace, &command);
            workspace.wait_for("../home/part.ready");
            running.stopped("materialize_helper")
        } else {
            let server = workspace.silent_server(&["b"]);
            let running = Running::start(&workspace, &command);
            let _connection = wait_for_request(&server);
            running.stopped("materialize_silent")
        };
        if helper {
            workspace.assert_gone("../home");
        }
        assert_eq!(answer["members"][0]["status"], "Ok", "{answer}");
        let error = &answer["members"][1]["error"];
        assert_eq!(error["code"], "Cancelled", "{answer}");
        let place = workspace.path(place);
        let read = |file: &str| fs::read_to_string(place.join(file)).unwrap();
        assert_eq!(read("repos/a/file"), "1\n");
        assert_eq!(read("gwz.conf/gwz.lock.yml"), lock);

        workspace.server_answers();
        output(workspace.gwz("").current_dir(&place).arg("materialize"));
        assert_eq!(read("repos/b/file"), "1\n");
    }
}

#[test]
fn ctrl_c_while_a_fetch_a_push_or_a_tag_waits_for_a_server_ends_gwz_at_once() {
    for command in [
        &["fetch"][..],
        &["push"],
        &["tag", "--fetch", "--remote", "origin"],
    ] {
        let workspace = Workspace::new(command[0]);
        for member in MEMBERS {
            workspace.git(member, &["commit", "-qm", "second"]);
        }
        let (before, lock) = (workspace.heads(), workspace.lock());
        // Both, for a Ctrl-C while libgit2 works with a folder ends `gwz` without an answer.
        let server = workspace.silent_server(&["a", "b"]);
        let members = ["--target", "repos/a", "--target", "repos/b"];
        let running = Running::start(&workspace, &[&members, command].concat());
        let _connection = wait_for_request(&server);
        let answer = running.stopped(command[0]);
        assert_eq!(answer["errors"][0]["code"], "Cancelled", "{answer}");
        assert_eq!((workspace.heads(), workspace.lock()), (before, lock));
        workspace.server_answers();
        // It takes the lock of the workspace, so that is free.
        workspace.succeeds(&["capture"]);
    }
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

/// Reads a request that has no body.
fn read_head(stream: &TcpStream) {
    stream.set_read_timeout(Some(LONG)).unwrap();
    for line in BufReader::new(stream).lines() {
        if line.is_ok_and(|line| line.is_empty()) {
            break;
        }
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

/// A workspace whose members and root each have something to commit.
struct Workspace {
    temp: TempDir,
    /// Of the members, each with a source of this name.
    names: &'static [&'static str],
}

impl Workspace {
    /// One with the two [`MEMBERS`].
    fn new(name: &str) -> Self {
        Self::with(name, &["a", "b"])
    }

    fn with(name: &str, names: &'static [&'static str]) -> Self {
        let workspace = Self {
            temp: TempDir::new(name),
            names,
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
        for name in self.names {
            let source = temp.join(name);
            fs::create_dir(&source).unwrap();
            let folder = format!("../{name}");
            self.git(&folder, &["init", "-q"]);
            fs::write(source.join("file"), "1\n").unwrap();
            self.git(&folder, &["add", "file"]);
            self.git(&folder, &["commit", "-qm", "first"]);
        }
        self.server_answers();
        let mut init = self.gwz("");
        init.args(["init", "--path", "repos"]);
        output(init.args(self.names.iter().map(|name| self.source(name))));
        // For the manifest to name the sources by an address that can be moved.
        let manifest = self.path("gwz.conf/gwz.yml");
        let mut text = fs::read_to_string(&manifest).unwrap();
        for name in self.names {
            let url = format!("http://source.invalid/{name}");
            self.git(
                &format!("repos/{name}"),
                &["remote", "set-url", "origin", &url],
            );
            // As the manifest writes it: on Windows with backslashes.
            let source = self.temp.path().join(name);
            let source = source.to_str().unwrap();
            assert!(text.contains(source), "{text}");
            text = text.replace(source, &url);
        }
        fs::write(manifest, text).unwrap();
        self.succeeds(&["init", "--update", "--force"]);
        self.git(".", &["add", "-A"]);
        self.git(".", &["commit", "-qm", "first"]);
        for name in self.names {
            let member = format!("repos/{name}");
            fs::write(self.path(&member).join("file"), "2\n").unwrap();
            self.git(&member, &["add", "file"]);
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
        // `GWZ_TEST_CORE=child` runs all of this with the core in a process of its own.
        if let Ok(place) = std::env::var("GWZ_TEST_CORE") {
            gwz.args(["--core-process", &place]);
        }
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

    /// Those of the members, then that of the root.
    fn heads(&self) -> Vec<String> {
        let members = self.names.iter().map(|name| format!("repos/{name}"));
        members
            .chain([".".to_owned()])
            .map(|repository| self.git(&repository, &["rev-parse", "HEAD"]))
            .collect()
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

    /// The server of `b` asks for a password, and the only helper does `part`,
    /// in the home folder, and never answers. The others are at `place`.
    fn stick_helper(&self, place: impl Fn(&str) -> String) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        self.sources_are_at(|name| match name {
            "b" => format!("http://{address}/{name}"),
            name => place(name),
        });
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                read_head(&stream);
                let _ = stream.write_all(
                    b"HTTP/1.1 401 Fixture\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\n\
                      Content-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        let folder = self.path("../home");
        let folder = folder.to_str().unwrap().replace('\\', "/");
        let [me, part, exact, shown] = part_command();
        let helper = format!("!cd '{folder}' && '{me}' {part} {exact} {shown}");
        self.git(".", &["config", "--global", "credential.helper", &helper]);
    }

    /// Where the sources of the members are served from now on.
    fn sources_are_at(&self, place: impl Fn(&str) -> String) {
        let file = self.temp.path().join("home/.gitconfig");
        let text = fs::read_to_string(&file).unwrap();
        let mut text = text.split("[url").next().unwrap().to_owned();
        for name in self.names {
            let place = place(name);
            text += &format!("[url \"{place}\"]\ninsteadOf = http://source.invalid/{name}\n");
        }
        fs::write(file, text).unwrap();
    }

    /// A server that never answers, for the sources with these names.
    fn silent_server(&self, silent: &[&str]) -> TcpListener {
        self.silent_server_over("http", silent)
    }

    fn silent_server_over(&self, scheme: &str, silent: &[&str]) -> TcpListener {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        self.sources_are_at(|name| {
            if silent.contains(&name) {
                format!("{scheme}://{address}/{name}")
            } else {
                self.source(name)
            }
        });
        server
    }

    fn server_answers(&self) {
        self.sources_are_at(|name| self.source(name));
    }

    fn source(&self, name: &str) -> String {
        let source = self.temp.path().join(name);
        source.to_str().unwrap().replace('\\', "/")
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
        for folder in [MEMBERS[0], MEMBERS[1], "", "../home"] {
            let _ = fs::write(self.path(folder).join("part.stop"), "");
        }
    }
}

/// A `gwz` that works with remotes, and where its answer goes.
struct Running {
    session: Session,
    answer: PathBuf,
}

impl Running {
    fn start(workspace: &Workspace, command: &[&str]) -> Self {
        let answer = workspace.temp.path().join("answer");
        let mut gwz = workspace.gwz("stuck");
        gwz.args(["--json", "--ssh-timeout", "600"]).args(command);
        let session = Session::start(&gwz, Some(&answer));
        Self { session, answer }
    }

    /// Presses Ctrl-C and gives back the answer once `gwz` has ended of it.
    fn stopped(mut self, what: &str) -> Value {
        self.session.press_ctrl_c();
        let pressed = Instant::now();
        let end = self.session.end();
        assert_eq!(end, End::Interrupted, "{}", self.session.screen());
        println!("{what}: ended after {:?}", pressed.elapsed());
        let answer = fs::read_to_string(&self.answer).unwrap();
        serde_json::from_str(&answer).expect("one whole answer")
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
