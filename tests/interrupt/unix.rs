//! A program on a pseudo-terminal, and what only a Unix shell shows.
#![allow(
    unsafe_code,
    reason = "a new session needs a step between fork and exec"
)]

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use rustix::io::{FdFlags, fcntl_setfd};
use rustix::process::{Pid, Signal, ioctl_tiocsctty, kill_process, setsid};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};

use super::*;

/// Leaves this program deaf to a terminal that goes and to a plain `kill`.
pub fn ignore_requests_to_end() {
    for signal in [libc::SIGHUP, libc::SIGTERM] {
        // SAFETY: a plain system call.
        unsafe { libc::signal(signal, libc::SIG_IGN) };
    }
}

/// A script's background job ignores these, and so would all it starts, these
/// tests included.
fn hear_ctrl_c() -> std::io::Result<()> {
    for signal in [libc::SIGINT, libc::SIGQUIT] {
        // SAFETY: a plain system call.
        unsafe { libc::signal(signal, libc::SIG_DFL) };
    }
    Ok(())
}

/// A program that leads a session of its own on a new terminal.
pub struct Session {
    keyboard: File,
    program: Child,
    screen: Arc<Mutex<Vec<u8>>>,
}

impl Session {
    /// Starts `command`, with its output in the file `answer` if one is given.
    pub fn start(command: &Command, answer: Option<&PathBuf>) -> Self {
        let mut keyboard = None;
        // With several made at once, macOS sometimes answers with error -6.
        eventually("a terminal", || {
            keyboard = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).ok();
            keyboard.is_some()
        });
        let keyboard = keyboard.unwrap();
        fcntl_setfd(&keyboard, FdFlags::CLOEXEC).unwrap();
        grantpt(&keyboard).unwrap();
        unlockpt(&keyboard).unwrap();
        let path = ptsname(&keyboard, Vec::new()).unwrap();
        let mut open = OpenOptions::new();
        open.read(true).write(true);
        let terminal = open.open(path.to_str().unwrap()).unwrap();
        let mut program = Command::new(command.get_program());
        program
            .args(command.get_args())
            .current_dir(command.get_current_dir().unwrap())
            .stdin(terminal.try_clone().unwrap())
            .stdout(answer.map_or_else(
                || terminal.try_clone().unwrap(),
                |answer| File::create(answer).unwrap(),
            ))
            .stderr(terminal);
        for (name, value) in command.get_envs() {
            match value {
                Some(value) => program.env(name, value),
                None => program.env_remove(name),
            };
        }
        // SAFETY: all are plain system calls.
        unsafe {
            program.pre_exec(|| {
                hear_ctrl_c()?;
                setsid()?;
                Ok(ioctl_tiocsctty(rustix::stdio::stdin())?)
            });
        }
        let session = Self {
            keyboard: File::from(keyboard),
            program: program.spawn().unwrap(),
            screen: Arc::default(),
        };
        let mut from = session.keyboard.try_clone().unwrap();
        let to = Arc::clone(&session.screen);
        // It ends with the last program that has the terminal open.
        thread::spawn(move || {
            let mut buffer = [0; 1024];
            while let Ok(count @ 1..) = from.read(&mut buffer) {
                to.lock().unwrap().extend_from_slice(&buffer[..count]);
            }
        });
        session
    }

    pub fn press_ctrl_c(&mut self) {
        self.type_in("\x03");
    }

    fn type_in(&mut self, keys: &str) {
        self.keyboard.write_all(keys.as_bytes()).unwrap();
    }

    pub fn id(&self) -> u32 {
        self.program.id()
    }

    pub fn screen(&self) -> String {
        String::from_utf8_lossy(&self.screen.lock().unwrap()).into_owned()
    }

    /// Waits for the end of the program.
    pub fn end(&mut self) -> End {
        let mut status = None;
        eventually("the program ends", || {
            status = self.program.try_wait().unwrap();
            status.is_some()
        });
        let status = status.unwrap();
        if status.signal() == Some(libc::SIGINT) {
            return End::Interrupted;
        }
        End::Code(status.code().unwrap_or(-1))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

/// Whatever ends `gwz` while it makes a commit itself: afterwards Git can work there.
#[test]
fn no_signal_during_a_commit_leaves_a_lock() {
    let workspace = Workspace::new("signals-in-a-commit");
    let member = MEMBERS[0];
    let lock = workspace.path(member).join(".git/index.lock");
    // So many files that it takes a while to write their tree.
    let blob = workspace.git(member, &["hash-object", "-w", "--stdin"]);
    let mut entries = String::new();
    for number in 0..20_000 {
        entries += &format!("100644 {}\tfolder-{}/{number}\n", blob.trim(), number % 200);
    }
    let mut during = 0;
    for (number, signal) in [Signal::INT, Signal::TERM, Signal::HUP]
        .iter()
        .cycle()
        .take(12)
        .enumerate()
    {
        let list = workspace.path("list");
        entries += &format!("100644 {}\tround-{number}\n", blob.trim());
        fs::write(&list, &entries).unwrap();
        let mut git = workspace.command("git");
        git.args(["-C", member, "update-index", "--index-info"]);
        output(git.stdin(File::open(&list).unwrap()));
        let mut gwz = workspace.gwz("none");
        gwz.args(["--target", member, "commit", "-m", "many"]);
        let mut session = Session::start(&gwz, None);
        let id = Pid::from_child(&session.program);
        while !lock.exists() && session.program.try_wait().unwrap().is_none() {
            thread::yield_now();
        }
        if kill_process(id, *signal).is_ok() && lock.exists() {
            during += 1;
        }
        let _ = session.program.wait().unwrap();
        for left in ["index.lock", "HEAD.lock", "refs/heads/main.lock"] {
            let left = workspace.path(member).join(".git").join(left);
            assert!(!left.exists(), "{signal:?}: {}", left.display());
        }
        workspace.git(member, &["reset", "-q"]);
    }
    println!("{during} signals came during the work");
    assert!(during > 0);
}

/// As the terminal gives Ctrl-C to the shell and to all that it runs.
#[test]
fn one_ctrl_c_ends_a_shell_script_that_runs_gwz_in_a_loop() {
    let workspace = Workspace::new("loop");
    workspace.stick_hook("repos/b");
    let fetch = "--ssh-timeout 600 fetch";
    let forall = format!("forall -- {}", part_line());
    for shell in ["sh", "bash", "zsh"] {
        if Command::new(shell).args(["-c", ":"]).status().is_err() {
            continue;
        }
        for (command, part) in [
            ("commit -m work", "hold"),
            (fetch, ""),
            (forall.as_str(), "tidy"),
        ] {
            let server = workspace.silent_server(&["a", "b"]);
            let rounds = workspace.temp.path().join("rounds");
            let script = format!(
                "for round in 1 2 3; do echo $round >>'{0}'; '{1}' {command}; done; echo on >>'{0}'",
                rounds.display(),
                env!("CARGO_BIN_EXE_gwz"),
            );
            let mut shell_command = workspace.command(shell);
            shell_command.args(["-c", &script]).env(PART, part);
            let mut session = Session::start(&shell_command, None);
            let ready = match part {
                "hold" => Some("repos/b/part.ready"),
                "tidy" => Some("repos/a/part.ready"),
                _ => None,
            };
            let connection = ready.is_none().then(|| wait_for_request(&server));
            if let Some(ready) = ready {
                workspace.wait_for(ready);
            }
            session.press_ctrl_c();
            let screen = session.screen();
            assert_eq!(
                session.end(),
                End::Interrupted,
                "{shell} {command}: {screen}"
            );
            assert_eq!(
                fs::read_to_string(&rounds).unwrap(),
                "1\n",
                "{shell} {command}"
            );
            drop(connection);
            fs::remove_file(&rounds).unwrap();
            if let Some(ready) = ready {
                fs::remove_file(workspace.path(ready)).unwrap();
            }
        }
    }
}

#[test]
fn a_gwz_that_was_started_with_ctrl_c_ignored_goes_on_ignoring_it() {
    let workspace = Workspace::new("ignore");
    let script = format!(
        "trap '' INT; '{}' forall -- {}",
        env!("CARGO_BIN_EXE_gwz"),
        part_line()
    );
    let mut shell = workspace.command("sh");
    let mut session = Session::start(shell.args(["-c", &script]).env(PART, "tidy"), None);
    for member in MEMBERS {
        workspace.wait_for(&format!("{member}/part.ready"));
        session.press_ctrl_c();
        workspace.wait_for(&format!("{member}/part.tidied"));
    }
    assert_eq!(session.end(), End::Code(0), "{}", session.screen());
}

/// A script without job control leaves its background jobs in its own process
/// group, so the terminal does not tell them from the script.
#[test]
fn a_gwz_in_the_background_of_a_script_leaves_ctrl_c_and_the_keyboard_to_the_script() {
    let workspace = Workspace::new("background");
    workspace.stick_hook("repos/b");
    let [on, stop, ready] =
        ["on", "repos/b/part.stop", "repos/b/part.ready"].map(|file| workspace.path(file));
    for shell in ["sh", "bash", "zsh"] {
        if Command::new(shell).args(["-c", ":"]).status().is_err() {
            continue;
        }
        for reads in [false, true] {
            let next = if reads {
                "read answer; echo \"got:$answer\"; "
            } else {
                ""
            };
            let script = format!(
                "'{}' commit -m work & {next}wait; echo on >'{}'",
                env!("CARGO_BIN_EXE_gwz"),
                on.display(),
            );
            let mut command = workspace.command(shell);
            command.args(["-c", &script]).env(PART, "hold");
            let mut session = Session::start(&command, None);
            workspace.wait_for("repos/b/part.ready");
            if reads {
                session.type_in("typed\n");
                shown(&session, "got:typed");
            }
            session.press_ctrl_c();
            session.end();
            assert!(!on.exists(), "{shell} went on: {}", session.screen());
            // The commit ignores Ctrl-C, as it was started.
            fs::write(&stop, "").unwrap();
            workspace.assert_gone("repos/b");
            fs::remove_file(&stop).unwrap();
            fs::remove_file(&ready).unwrap();
        }
    }
}

/// Only the first is in the background, where the terminal is the script's.
#[test]
fn with_ctrl_c_ignored_a_hook_may_ask_unless_gwz_is_in_the_background() {
    let workspace = Workspace::new("ask");
    let hook = workspace.path("repos/a/.git/hooks/pre-commit");
    write_script(&hook);
    fs::write(
        &hook,
        "#!/bin/sh\necho 'sure?' >/dev/tty; read answer </dev/tty\n",
    )
    .unwrap();
    let gwz = env!("CARGO_BIN_EXE_gwz");
    let run = |script: String| Session::start(workspace.command("sh").args(["-c", &script]), None);

    let session = run(format!("'{gwz}' commit -m work & wait"));
    shown(&session, "it needs a terminal to ask the user something");

    let mut session = run(format!("trap '' INT; '{gwz}' commit -m work"));
    shown(&session, "sure?");
    session.type_in("yes\n");
    assert_eq!(session.end(), End::Code(0), "{}", session.screen());
}

/// One that is asked to end, and does not listen, does not keep `gwz` waiting.
#[test]
fn a_credential_helper_that_ignores_requests_to_end_dies_with_gwz() {
    for kill in [false, true] {
        let workspace = Workspace::new("helper-deaf");
        workspace.stick_helper(|name| workspace.source(name));
        let mut running = Running::start(&workspace, &["fetch"]);
        workspace.wait_for("../home/part.ready");
        assert!(workspace.held("../home"));
        if kill {
            running.session.program.kill().unwrap();
        } else {
            running.session.press_ctrl_c();
        }
        let ended = Instant::now();
        running.session.end();
        assert!(ended.elapsed() < Duration::from_secs(5));
        workspace.assert_gone("../home");
    }
}

#[test]
fn a_credential_helper_that_asks_on_the_terminal_is_named_as_the_problem() {
    let workspace = Workspace::new("helper-asks");
    workspace.stick_helper(|name| workspace.source(name));
    let helper = "!read t </dev/tty; echo username=u; echo password=$t #";
    workspace.git(".", &["config", "--global", "credential.helper", helper]);
    let mut session = Session::start(workspace.gwz("").arg("fetch"), None);
    shown(&session, "a Git credential helper asked on the terminal");
    assert_eq!(session.end(), End::Code(1), "{}", session.screen());
}

/// The signal can cut a wait short, and the handler may run after that. The load of
/// several at once makes it late more often.
#[test]
fn ctrl_c_at_any_moment_is_never_a_failure_of_the_network() {
    let one = || {
        let workspace = Workspace::new("moments");
        let server = workspace.silent_server(&["a"]);
        let args =
            "--json --jobs 1 --ssh-timeout 600 --target repos/a tag --delete v1 --remote origin";
        for round in 0..60 {
            let mut gwz = workspace.gwz("");
            gwz.args(args.split(' ')).stdout(Stdio::piped());
            gwz.process_group(0);
            // SAFETY: it makes plain system calls.
            unsafe { gwz.pre_exec(hear_ctrl_c) };
            let gwz = gwz.stderr(Stdio::null()).spawn().unwrap();
            let connection = wait_for_request(&server);
            sleep(Duration::from_micros(round * 170));
            let pid = Pid::from_child(&gwz);
            kill_process(pid, Signal::INT).unwrap();
            let output = gwz.wait_with_output().unwrap();
            let answer = String::from_utf8_lossy(&output.stdout);
            assert_eq!(output.status.signal(), Some(libc::SIGINT), "{answer}");
            assert!(!answer.contains("ConnectionLost"), "{answer}");
            drop(connection);
        }
    };
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(one);
        }
    });
}

/// `less` follows a named pipe past its end, and so never finds the last line.
#[test]
fn less_shows_the_end_of_a_long_diff_and_quits() {
    let less = "/usr/bin/less";
    if !Path::new(less).exists() {
        return;
    }
    let workspace = Workspace::new("less");
    let lines: String = (0..500).map(|line| format!("line-{line}\n")).collect();
    fs::write(workspace.path("repos/a/file"), lines).unwrap();
    let mut gwz = workspace.gwz("");
    gwz.arg("diff").env("TERM", "xterm").env("GIT_PAGER", less);
    let mut session = Session::start(gwz.env_remove("LESS"), None);
    shown(&session, "line-5");
    session.type_in("G");
    shown(&session, "line-499");
    session.type_in("q");
    assert_eq!(session.end(), End::Code(0), "{}", session.screen());
}
