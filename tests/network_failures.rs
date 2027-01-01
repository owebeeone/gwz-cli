//! Each way a remote can fail, through the real commands: the code they report
//! says why, and is the same whichever command met it.
//!
//! Every server listens on 127.0.0.1 at a port the system picked. Nothing here
//! makes a `Cancelled` failure, and only a server's answer makes a `RemoteBusy`
//! one; gwz-core's `remote_failure` tests cover the mapping of both.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::Value;

#[path = "network_failures/sign_in.rs"]
mod sign_in;
cfg_if::cfg_if! {
    if #[cfg(unix)] {
        #[path = "network_failures/over_ssh.rs"]
        mod over_ssh;
    }
}
// The crate's temp-dir helper, shared with the unit tests.
#[path = "../src/tests/temp_dir.rs"]
mod temp_dir;

use temp_dir::TempDir;

/// Long enough for a server that answers, on a loaded machine.
const PATIENT: &str = "30";
/// For a server that never answers.
const SHORT: &str = "1";

#[test]
fn a_closed_port_is_unreachable() {
    let workspace = Workspace::new();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    for scheme in ["http", "ssh"] {
        let url = format!("{scheme}://127.0.0.1:{port}/r.git");
        workspace.every_command_reports(&url, PATIENT, "RemoteUnreachable");
    }
}

#[test]
fn a_server_that_never_answers_times_out() {
    let workspace = Workspace::new();
    // Nobody accepts: the system completes the connection and that is all.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = silent.local_addr().unwrap();
    for scheme in ["http", "ssh"] {
        let url = format!("{scheme}://{address}/r.git");
        workspace.every_command_reports(&url, SHORT, "RemoteTimedOut");
    }
}

#[test]
fn a_server_that_hangs_up_loses_the_connection_or_is_busy() {
    let workspace = Workspace::new();
    let http = Server::new(|mut stream| drop(read_request(&mut stream)));
    workspace.every_command_reports(&http.url("http"), PATIENT, "ConnectionLost");
    // In the middle of an answer.
    let cut = Server::new(|mut stream| {
        let request = read_request(&mut stream);
        let service = service(&request);
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-git-{service}-advertisement\r\n\
             Content-Length: 4096\r\n\r\n001e# service=git-"
        );
    });
    workspace.every_command_reports(&cut.url("http"), PATIENT, "ConnectionLost");
    // So does an `sshd` that has too many connections, and it gives no reason either.
    let ssh = Server::new(|mut stream| {
        let _ = stream.write_all(b"SSH-2.0-fixture\r\n");
        let _ = stream.read(&mut [0; 512]);
    });
    workspace.every_command_reports(&ssh.url("ssh"), PATIENT, "RemoteBusy");
    let tls = Server::new(|mut stream| {
        let _ = stream.read(&mut [0; 4096]);
    });
    workspace.every_command_reports(&tls.url("https"), PATIENT, "ConnectionLost");
}

/// Nobody can tell who answers at one, so nothing is sent.
#[test]
fn a_git_address_is_refused_and_says_what_to_use() {
    let workspace = Workspace::new();
    let asked = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&asked);
    let server = Server::new(move |_| seen.store(true, Ordering::SeqCst));
    let url = server.url("git");
    for answer in workspace.every_command_with(&url, PATIENT, &[], &[], "InvalidRequest") {
        assert!(
            answer.contains("use the https:// or SSH address"),
            "{answer}"
        );
    }
    assert!(!asked.load(Ordering::SeqCst));
}

#[test]
fn an_http_answer_says_why() {
    let workspace = Workspace::new();
    for (status, code) in [
        (401, "SignInRefused"),
        (403, "RemoteRejected"),
        (404, "RemoteRejected"),
        (503, "RemoteBusy"),
        // Not a no: a private member would be left out of a clone.
        (500, "RemoteProtocolError"),
        (502, "RemoteProtocolError"),
    ] {
        let server = Server::new(move |mut stream| {
            read_request(&mut stream);
            let challenge = if status == 401 {
                "WWW-Authenticate: Basic realm=\"fixture\"\r\n"
            } else {
                ""
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Fixture\r\n{challenge}Content-Length: 0\r\nConnection: close\r\n\r\n"
            );
        });
        workspace.every_command_reports(&server.url("http"), PATIENT, code);
    }
    let nonsense = Server::new(|mut stream| {
        read_request(&mut stream);
        let _ = stream.write_all(b"this is not a web server\r\n\r\n");
    });
    workspace.every_command_reports(&nonsense.url("http"), PATIENT, "RemoteProtocolError");
}

/// A private member is left out of a clone when the server says no, and only then.
#[test]
fn a_private_member_is_left_out_of_a_clone_only_if_the_server_says_no() {
    let workspace = Workspace::new();
    workspace.settle("core.cloneHosts", "any");
    let secret = workspace.path("secret.git");
    let seed = PathBuf::from(workspace.path("seed"));
    workspace.git(&seed, &["init", "-q", "--bare", &secret]);
    workspace.git(&seed, &["push", "-q", &secret, "HEAD:main"]);
    workspace.succeeds(&["repo", "clone", &secret, "repos/secret"]);
    let member = workspace.root.join("repos/secret");
    for (status, code) in [
        (401, None),
        (403, None),
        (404, None),
        (400, Some("RemoteProtocolError")),
        (408, Some("RemoteBusy")),
        (500, Some("RemoteProtocolError")),
        (503, Some("RemoteBusy")),
    ] {
        let server = Server::new(move |mut stream| {
            read_request(&mut stream);
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Fixture\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\n\
                 Content-Length: 0\r\nConnection: close\r\n\r\n"
            );
        });
        let url = server.url("http");
        workspace.git(&member, &["remote", "set-url", "origin", &url]);
        workspace.succeeds(&["repo", "sync", "repos/secret", "--private"]);
        workspace.git(&workspace.root, &["add", "-A"]);
        workspace.commit(&workspace.root);
        workspace.git(&workspace.root, &["push", "-q", "origin", "main"]);
        let source = workspace.path("root.git");
        let clone = PathBuf::from(workspace.path(&format!("clone-{status}")));
        let command = ["--json", "clone", &source, clone.to_str().unwrap()];
        let output = workspace.gwz().args(command).output().unwrap();
        let expected = code.map(str::to_owned).into_iter().collect();
        let answer = String::from_utf8_lossy(&output.stdout);
        assert_eq!(codes(&output), expected, "{status} {answer}");
        assert_eq!(clone.join("repos/app/.git").exists(), code.is_none());
        assert!(!clone.join("repos/secret").exists(), "{status}");
    }
}

/// The core in a process of its own asks for the host, and the client refuses it.
#[test]
fn a_clone_in_two_processes_contacts_no_host_that_nobody_named_before() {
    let workspace = Workspace::new();
    let asked = Arc::new(AtomicBool::new(false));
    let noted = Arc::clone(&asked);
    let server = Server::new(move |stream| {
        noted.store(true, Ordering::SeqCst);
        asking(stream);
    });
    let url = server.url("http");
    workspace.git(&workspace.member(), &["remote", "set-url", "origin", &url]);
    workspace.succeeds(&["repo", "sync", "repos/app"]);
    workspace.git(&workspace.root, &["add", "-A"]);
    workspace.commit(&workspace.root);
    workspace.git(&workspace.root, &["push", "-q", "origin", "main"]);
    workspace.settle("core.process", "child");
    let source = workspace.path("root.git");
    for (hosts, expected) in [("sameHost", false), ("any", true)] {
        workspace.settle("core.cloneHosts", hosts);
        let clone = workspace.path(hosts);
        let output = workspace.gwz().args(["clone", &source, &clone]).output();
        let told = String::from_utf8_lossy(&output.unwrap().stderr).into_owned();
        assert_eq!(
            told.contains("set core.cloneHosts to any"),
            !expected,
            "{told}"
        );
        assert_eq!(asked.load(Ordering::SeqCst), expected, "{told}");
        if !expected {
            // The user has looked at the addresses, as the message says.
            let mut again = workspace.gwz();
            let again = again.current_dir(&clone).arg("materialize").output();
            let told = String::from_utf8_lossy(&again.unwrap().stderr).into_owned();
            assert!(asked.swap(false, Ordering::SeqCst), "{told}");
        }
    }
}

/// Before the root is published, its members are looked up where the root says they are,
/// and that may be in no repository of this machine.
#[test]
fn a_root_is_published_when_a_member_is_not_here_or_comes_from_a_fork() {
    for process in ["inside", "child"] {
        for case in ["missing", "fork"] {
            let workspace = Workspace::new();
            workspace.settle("core.process", process);
            let member = workspace.member();
            workspace.git(&member, &["push", "-q", "origin", "main"]);
            let (bare, fork) = (workspace.path("app.git"), workspace.path("fork.git"));
            workspace.git(&member, &["clone", "-q", "--bare", &bare, &fork]);
            let server = Server::new(move |mut stream| {
                let (request, body) = read_whole_request(&mut stream);
                serve(&mut stream, &request, &body, &bare);
            });
            let url = server.url("http");
            workspace.git(&member, &["remote", "set-url", "origin", &url]);
            workspace.succeeds(&["repo", "sync", "repos/app"]);
            workspace.succeeds(&["capture"]);
            workspace.git(&workspace.root, &["add", "-A"]);
            workspace.commit(&workspace.root);
            workspace.git(&workspace.root, &["tag", "v1"]);
            match case {
                "missing" => fs::remove_dir_all(&member).unwrap(),
                _ => workspace.git(&member, &["remote", "set-url", "origin", &fork]),
            }
            println!("{process}, {case}");
            let root = ["--target", "@root"];
            workspace.succeeds(&[&root[..], &["push"]].concat());
            let tag = ["--remote", "origin", "tag", "v1", "--push"];
            workspace.succeeds(&[&root[..], &tag].concat());
        }
    }
}

/// A proxy can be for remotes of one name only, and the new repository gets that name.
#[test]
fn a_proxy_only_for_remotes_of_one_name_is_used_for_a_new_repository() {
    let workspace = Workspace::new();
    let asked = Arc::new(AtomicBool::new(false));
    let noted = Arc::clone(&asked);
    let server = Server::new(move |stream| {
        noted.store(true, Ordering::SeqCst);
        asking(stream);
    });
    let member = workspace.member();
    let url = server.url("http");
    workspace.git(&member, &["remote", "set-url", "origin", &url]);
    workspace.succeeds(&["repo", "sync", "repos/app"]);
    let manifest = workspace.root.join("gwz.conf/gwz.yml");
    let text = fs::read_to_string(&manifest).unwrap();
    assert!(text.contains("name: origin"), "{text}");
    fs::write(&manifest, text.replace("name: origin", "name: upstream")).unwrap();
    workspace.succeeds(&["init", "--update", "--force"]);
    fs::remove_dir_all(&member).unwrap();
    let proxy = ["remote.upstream.proxy", "http://127.0.0.1:1"];
    let set = [&["config", "--global"], &proxy[..]].concat();
    workspace.git(&workspace.root, &set);
    for process in ["inside", "child"] {
        workspace.settle("core.process", process);
        let output = workspace.gwz().arg("materialize").output().unwrap();
        let told = String::from_utf8_lossy(&output.stderr);
        assert!(
            told.contains("no connection to the proxy"),
            "{process}: {told}"
        );
        assert!(!asked.load(Ordering::SeqCst), "{process}");
    }
}

/// Whether gwz runs in one process or in two, such a key is found before anything is sent.
#[test]
fn a_key_that_cannot_be_used_has_the_same_code_in_both_processes() {
    let workspace = Workspace::new();
    let asked = Arc::new(AtomicBool::new(false));
    let noted = Arc::clone(&asked);
    let server = Server::new(move |_| noted.store(true, Ordering::SeqCst));
    let member = workspace.member();
    workspace.git(
        &member,
        &["remote", "set-url", "origin", &server.url("ssh")],
    );
    let (locked, folder) = (workspace.path("locked"), workspace.path("seed"));
    fs::write(&locked, "a key").unwrap();
    let mut keys = vec![folder, workspace.path("nowhere")];
    cfg_if::cfg_if! {
        if #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&locked, PermissionsExt::from_mode(0o000)).unwrap();
            // Root may read it all the same.
            if fs::File::open(&locked).is_err() {
                keys.push(locked);
            }
        }
    }
    for key in &keys {
        for settled in [false, true] {
            if settled {
                let setting = ["config", "remote.origin.gwzSshIdentity", key];
                workspace.git(&member, &setting);
            }
            let codes = ["inside", "child"].map(|process| {
                let mut gwz = Command::new(env!("CARGO_BIN_EXE_gwz"));
                workspace.isolate(gwz.current_dir(&workspace.root));
                gwz.args(["--json", "--core-process", process, "--target", "repos/app"]);
                if !settled {
                    gwz.args(["--identity", key]);
                }
                let output = gwz.arg("fetch").output().unwrap();
                assert!(!output.status.success());
                codes(&output)
            });
            println!("{key}, {settled}: {codes:?}");
            assert_eq!(codes[0], codes[1], "{key}, {settled}");
            assert_eq!(codes[0].len(), 1, "{key}, {settled}");
        }
        workspace.git(
            &member,
            &["config", "--unset", "remote.origin.gwzSshIdentity"],
        );
    }
    assert!(!asked.load(Ordering::SeqCst));
}

/// Of a new repository, only the core knows the folder when remotes are reached.
#[test]
fn a_proxy_only_for_some_folders_is_used_for_a_clone_into_them() {
    for (place, text) in [
        ("a path", "[includeIf \"gitdir:FOLDER/\"]\npath = inside\n"),
        (
            "two paths",
            "[includeIf \"gitdir:FOLDER/\"]\npath = inside\npath = other\n",
        ),
        (
            "from home",
            "[includeIf \"gitdir:FOLDER/\"]\npath = ~/inside\n",
        ),
        ("in another file", "[include]\npath = more/config\n"),
    ] {
        let workspace = Workspace::new();
        let home = workspace.temp.path().join("home");
        fs::create_dir(home.join("more")).unwrap();
        let proxy = "[http]\nproxy = http://127.0.0.1:1\n";
        fs::write(home.join("inside"), proxy).unwrap();
        fs::write(home.join("other"), "[core]\nautocrlf = false\n").unwrap();
        let more = "[includeIf \"gitdir:FOLDER/\"]\npath = inside\n";
        fs::write(home.join("more/inside"), proxy).unwrap();
        // libgit2 compares only the resolved path, and Git also the one it was called with.
        let folder = fs::canonicalize(&workspace.root).unwrap();
        let folder = folder.to_str().unwrap().replace('\\', "/");
        let folder = folder.trim_start_matches("//?/");
        let more = more.replace("FOLDER", folder);
        fs::write(home.join("more/config"), more).unwrap();
        let config = home.join(".gitconfig");
        let before = fs::read_to_string(&config).unwrap();
        fs::write(&config, before + &text.replace("FOLDER", folder)).unwrap();
        let asked = Arc::new(AtomicBool::new(false));
        let noted = Arc::clone(&asked);
        let server = Server::new(move |stream| {
            noted.store(true, Ordering::SeqCst);
            asking(stream);
        });
        for process in ["inside", "child"] {
            workspace.settle("core.process", process);
            let clone = ["repo", "clone", &server.url("http"), "repos/new"];
            let output = workspace.gwz().args(clone).output().unwrap();
            let told = String::from_utf8_lossy(&output.stderr);
            assert!(
                told.contains("no connection to the proxy"),
                "{place}, {process}: {told}"
            );
            assert!(!asked.load(Ordering::SeqCst), "{place}, {process}");
        }
    }
}

/// Some servers take a token as the user name, and such an address needs no helper.
#[test]
fn a_private_member_with_a_token_in_its_address_is_not_left_out_of_a_clone() {
    let workspace = Workspace::new();
    workspace.settle("https.nameWithoutPassword", "try");
    let secret = workspace.path("secret.git");
    let seed = PathBuf::from(workspace.path("seed"));
    workspace.git(&seed, &["init", "-q", "--bare", &secret]);
    workspace.git(&seed, &["push", "-q", &secret, "HEAD:main"]);
    workspace.succeeds(&["repo", "clone", &secret, "repos/secret"]);
    let bare = secret.clone();
    let server = Server::new(move |mut stream| {
        // `TOKEN123` and an empty password.
        match header(&read_request(&mut stream), "authorization") {
            Some("Basic VE9LRU4xMjM6") => advertise(&mut stream, &bare),
            _ => asking(stream),
        }
    });
    let url = server.url("http").replace("http://", "http://TOKEN123@");
    let member = workspace.root.join("repos/secret");
    workspace.git(&member, &["remote", "set-url", "origin", &url]);
    // Only the list is served, and a private member whose sign-in is refused would be
    // left out without a word.
    workspace.succeeds(&["repo", "sync", "repos/secret", "--private"]);
    workspace.git(&workspace.root, &["add", "-A"]);
    workspace.commit(&workspace.root);
    workspace.git(&workspace.root, &["push", "-q", "origin", "main"]);
    let (source, clone) = (workspace.path("root.git"), workspace.path("clone"));
    let command = ["--json", "clone", &source, &clone];
    let output = workspace.gwz().args(command).output().unwrap();
    let answer = String::from_utf8_lossy(&output.stdout);
    assert!(!codes(&output).contains("SignInRefused"), "{answer}");
    assert!(!codes(&output).is_empty(), "left out: {answer}");
    assert!(!answer.contains("TOKEN123"), "{answer}");
}

/// The user's settings are for what reaches a server over HTTPS or HTTP, and only that
/// reads or writes them.
#[test]
fn the_settings_are_written_when_a_server_is_first_reached() {
    let workspace = Workspace::new();
    let server = Server::new(asking);
    let url = server.url("http");
    workspace.git(&workspace.member(), &["remote", "set-url", "origin", &url]);
    let fetch = ["fetch", "--target", "repos/app"];
    let folder = workspace.temp.path().join("home/.gwz.conf");
    workspace.succeeds(&["status"]);
    workspace.succeeds(&[&["--dry-run"][..], &fetch].concat());
    assert!(!folder.exists());
    workspace.gwz().args(fetch).output().unwrap();
    let written = fs::read_to_string(folder.join("config")).unwrap();
    assert!(
        written.contains("refusedWindowsSession = stop"),
        "{written}"
    );
    // As the file itself says to change it.
    workspace.settle("https.refusedWindowsSession", "askHelper");
    let changed = fs::read_to_string(folder.join("config")).unwrap();
    assert_eq!(
        changed,
        written.replace("Session = stop", "Session = askHelper")
    );
    workspace.gwz().args(fetch).output().unwrap();
    assert_eq!(fs::read_to_string(folder.join("config")).unwrap(), changed);
}

#[test]
fn a_setting_that_is_no_word_of_it_fails_every_command_that_reaches_a_server() {
    let workspace = Workspace::new();
    workspace.settle("https.refusedWindowsSession", "maybe");
    let server = Server::new(asking);
    let url = server.url("http");
    for answer in workspace.every_command_with(&url, PATIENT, &[], &[], "InvalidRequest") {
        let text = "https.refusedWindowsSession in ~/.gwz.conf/config has to be stop or askHelper";
        assert!(answer.contains(text), "{answer}");
    }
}

/// One line for a server, however many repositories it has, and none for the sign-in.
#[test]
fn an_address_without_encryption_gets_a_warning() {
    let workspace = Workspace::new();
    let server = Server::new(|mut stream| {
        read_request(&mut stream);
        let _ = stream.write_all(b"HTTP/1.1 404 Fixture\r\nContent-Length: 0\r\n\r\n");
    });
    let url = server.url("http").replace("http://", "http://me:s3cret@");
    for repository in [workspace.root.clone(), workspace.root.join("repos/app")] {
        workspace.git(&repository, &["remote", "set-url", "origin", &url]);
    }
    let output = workspace.gwz().args(["--json", "fetch"]).output().unwrap();
    let shown = String::from_utf8_lossy(&output.stderr);
    let warnings: Vec<_> = shown
        .lines()
        .filter(|line| line.contains("warning"))
        .collect();
    let start = format!("warning: http://{} is not encrypted", server.address);
    assert!(
        warnings.len() == 1 && warnings[0].starts_with(&start),
        "{shown}"
    );
    assert!(!shown.contains("s3cret"), "{shown}");
}

/// A server can also say no in Git's own protocol, whatever the reason.
#[test]
fn a_no_in_gits_own_protocol_is_the_servers_no() {
    let workspace = Workspace::new();
    let server = Server::new(|mut stream| {
        let request = read_request(&mut stream);
        let service = service(&request);
        let no = "ERR access denied or repository not exported: /missing.git";
        let line = format!("# service=git-{service}\n");
        let answer = format!("{:04x}{line}0000{:04x}{no}", line.len() + 4, no.len() + 4);
        respond(
            &mut stream,
            &format!("{service}-advertisement"),
            answer.as_bytes(),
        );
    });
    workspace.every_command_reports(&server.url("http"), PATIENT, "RemoteRejected");
}

/// What the helpers below write that nobody may see.
const SECRET: &str = "NOT-A-SECRET";

/// A server that asks for a password, and refuses every one it gets.
fn asking(mut stream: TcpStream) {
    read_request(&mut stream);
    let _ = stream.write_all(
        b"HTTP/1.1 401 Fixture\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\n\
          Content-Length: 0\r\nConnection: close\r\n\r\n",
    );
}

#[test]
fn a_sign_in_without_an_answer_from_a_helper_says_why() {
    let workspace = Workspace::new();
    let server = Server::new(asking);
    let fails = format!("!echo {SECRET} >&2; echo password={SECRET}; exit 3 #");
    let answers = format!("!echo username=u; echo password={SECRET} #");
    for (helper, text) in [
        ("", "no Git credential helper is configured"),
        ("!true #", "the Git credential helpers gave no user name"),
        (fails.as_str(), "helper echo failed (exit code 3)"),
        ("no-such-helper", "helper no-such-helper failed"),
        (
            &answers,
            "the server refused the user name and password from the Git",
        ),
    ] {
        workspace.set_helper(helper);
        let url = server.url("http");
        for answer in workspace.every_command_with(&url, PATIENT, &[], &[], "SignInRefused") {
            assert!(answer.contains(text), "{text}: {answer}");
            assert!(!answer.contains(SECRET), "{answer}");
        }
    }
}

/// Windows then offers the sign-in of its own session, but only once, which takes two
/// requests, and a helper is asked only if the user's settings say so.
#[test]
fn a_server_that_also_offers_negotiate_gets_no_refused_sign_in_again() {
    for rule in [None, Some("stop"), Some("askHelper")] {
        refused_negotiate(rule);
    }
}

fn refused_negotiate(rule: Option<&str>) {
    let workspace = Workspace::new();
    workspace.set_helper("!exit 3 #");
    if let Some(rule) = rule {
        workspace.settle("https.refusedWindowsSession", rule);
    }
    let count = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&count);
    let server = Server::new(move |mut stream| {
        read_request(&mut stream);
        *counted.lock().unwrap() += 1;
        let _ = stream.write_all(
            b"HTTP/1.1 401 Fixture\r\nWWW-Authenticate: Negotiate\r\n\
              WWW-Authenticate: Basic realm=\"fixture\"\r\n\
              Content-Length: 0\r\nConnection: close\r\n\r\n",
        );
    });
    let member = workspace.member();
    let url = server.url("http");
    workspace.git(&member, &["remote", "set-url", "origin", &url]);
    let fetch = ["--json", "fetch", "--target", "repos/app"];
    let output = workspace.gwz().args(fetch).output().unwrap();
    let answer = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        codes(&output),
        BTreeSet::from(["SignInRefused".to_owned()]),
        "{answer}"
    );
    let asks = !cfg!(windows) || rule == Some("askHelper");
    let text = match asks {
        true => "helper",
        false => "set https.refusedWindowsSession to askHelper in ~/.gwz.conf/config",
    };
    assert!(answer.contains(text), "{answer}");
    let failed = "exit code 3";
    assert_eq!(answer.contains(failed), asks, "{rule:?} {answer}");
    let shown = String::from_utf8_lossy(&output.stderr);
    let warned = shown.contains("signed in to Windows with");
    assert_eq!(warned, !asks, "{rule:?} {shown}");
    let requests = *count.lock().unwrap();
    println!("negotiate: {requests} requests");
    assert!(requests <= if cfg!(windows) { 3 } else { 1 }, "{requests}");
}

/// The helper is asked once for a command, only when the server has asked,
/// and with the address in parts. What it adds after the password is no part of it.
#[test]
fn a_helper_signs_in_to_a_server_at_an_ip_address() {
    let workspace = Workspace::new();
    let asked = workspace.path("asked").replace('\\', "/");
    workspace.set_helper(&format!(
        "!cat >>'{asked}'; printf 'username=u\\r\\npassword=p w\\r\\n' #"
    ));
    let bare = workspace.path("app.git");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    let server = Server::new(move |mut stream| {
        let request = read_request(&mut stream);
        let signed_in = header(&request, "authorization") == Some("Basic dTpwIHc=");
        seen.lock().unwrap().push(signed_in);
        if signed_in {
            advertise(&mut stream, &bare);
        } else {
            let _ = stream.write_all(
                b"HTTP/1.1 401 Fixture\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\n\
                  Content-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    });
    let member = workspace.member();
    let url = server.url("http");
    workspace.git(&member, &["remote", "set-url", "origin", &url]);
    let target = ["--target", "repos/app"];
    workspace.succeeds(&[&target[..], &["tag", "--list", "--remote", "origin"]].concat());
    let requests = requests.lock().unwrap();
    // What was accepted is sent at once from then on.
    let (first, others) = requests.split_first().unwrap();
    assert!(!first && !others.is_empty(), "{requests:?}");
    assert!(others.iter().all(|signed_in| *signed_in), "{requests:?}");
    let asked = fs::read_to_string(asked).unwrap();
    let mut lines: Vec<&str> = asked.lines().filter(|line| !line.is_empty()).collect();
    lines.retain(|line| !line.starts_with("capability[]=") && !line.starts_with("wwwauth[]="));
    let host = format!("host={}", server.address);
    let once = ["protocol=http", &host];
    assert_eq!(lines, once, "{asked}");
}

/// Answers a request with the refs of the bare repository `bare`.
fn advertise(stream: &mut TcpStream, bare: &str) {
    advertise_for(stream, bare, "upload-pack");
}

fn advertise_for(stream: &mut TcpStream, bare: &str, service: &str) {
    let refs = Command::new("git")
        .args([service, "--stateless-rpc", "--advertise-refs", bare])
        .output()
        .unwrap()
        .stdout;
    let line = format!("# service=git-{service}\n");
    let mut answer = format!("{:04x}{line}0000", line.len() + 4).into_bytes();
    answer.extend(refs);
    respond(stream, &format!("{service}-advertisement"), &answer);
}

/// The part of Git that a request asks for: `upload-pack` or `receive-pack`.
fn service(request: &str) -> &str {
    let service = request.split("git-").nth(1).unwrap();
    service.split(' ').next().unwrap()
}

/// Does what a request asks of the bare repository `bare`.
fn serve(stream: &mut TcpStream, request: &str, body: &[u8], bare: &str) {
    let service = service(request);
    if request.starts_with("GET ") {
        return advertise_for(stream, bare, service);
    }
    let mut git = Command::new("git")
        .args([service, "--stateless-rpc", bare])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    git.stdin.take().unwrap().write_all(body).unwrap();
    let answer = git.wait_with_output().unwrap().stdout;
    respond(stream, &format!("{service}-result"), &answer);
}

fn respond(stream: &mut TcpStream, kind: &str, answer: &[u8]) {
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\
         Content-Type: application/x-git-{kind}\r\n\r\n",
        answer.len()
    );
    let _ = stream.write_all(answer);
}

/// A server that lists its refs and refuses all else: the push or the fetch
/// itself fails, after the reads before it succeeded.
#[test]
fn a_server_that_only_lists_its_refs_says_why_it_refused_the_rest() {
    let workspace = Workspace::new();
    let seed = PathBuf::from(workspace.path("seed"));
    // Its own message, so that it is not the commit another repository made in
    // the same second and there is something to fetch.
    let commit = ["commit", "-q", "--allow-empty", "-m", "tagged"];
    workspace.git(&seed, &commit);
    workspace.git(&seed, &["tag", "new"]);
    for name in ["app.git", "root.git"] {
        workspace.git(&seed, &["push", "-q", &workspace.path(name), "new"]);
    }
    for (status, code) in [(403, "RemoteRejected"), (401, "SignInRefused")] {
        for (name, repository, target) in workspace.repositories() {
            let bare = workspace.path(name);
            let server = Server::new(move |mut stream| {
                let request = read_request(&mut stream);
                if request.contains("git-receive-pack") || request.starts_with("POST") {
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} Fixture\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\n\
                         Content-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    return;
                }
                advertise(&mut stream, &bare);
            });
            workspace.push_reports(&repository, target, &server.url("http"), code);
            let fetch = [
                "--json", "--target", target, "tag", "--fetch", "--remote", "origin",
            ];
            let output = workspace.gwz().args(fetch).output().unwrap();
            assert_eq!(
                codes(&output),
                BTreeSet::from([code.to_owned()]),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
        }
    }
}

/// A workspace whose root and one member each have a commit to push.
struct Workspace {
    temp: TempDir,
    root: PathBuf,
}

impl Workspace {
    fn new() -> Self {
        let temp = TempDir::new("net");
        let home = temp.path().join("home");
        fs::create_dir_all(home.join(".ssh")).unwrap();
        fs::write(
            home.join(".gitconfig"),
            "[user]\nname = Fixture\nemail = fixture@example.invalid\n[init]\ndefaultBranch = main\n",
        )
        .unwrap();
        let root = temp.path().join("workspace");
        fs::create_dir(&root).unwrap();
        let workspace = Self { temp, root };
        for name in ["root.git", "app.git"] {
            let bare = workspace.path(name);
            workspace.git(workspace.temp.path(), &["init", "-q", "--bare", &bare]);
        }
        let seed = workspace.path("seed");
        workspace.git(workspace.temp.path(), &["init", "-q", &seed]);
        workspace.commit(Path::new(&seed));
        let app = workspace.path("app.git");
        workspace.git(Path::new(&seed), &["push", "-q", &app, "HEAD:main"]);

        workspace.succeeds(&["init", "--path", "repos", &app]);
        let member = workspace.member();
        workspace.git(&member, &["checkout", "-q", "-B", "main"]);
        workspace.git(&member, &["branch", "-q", "-u", "origin/main"]);
        let remote = workspace.path("root.git");
        workspace.git(&workspace.root, &["remote", "add", "origin", &remote]);
        workspace.git(&workspace.root, &["add", "-A"]);
        workspace.commit(&workspace.root);
        workspace.git(&workspace.root, &["push", "-q", "-u", "origin", "main"]);
        workspace.commit(&member);
        workspace.commit(&workspace.root);
        workspace
    }

    fn path(&self, name: &str) -> String {
        self.temp.path().join(name).to_str().unwrap().to_owned()
    }

    fn member(&self) -> PathBuf {
        self.root.join("repos/app")
    }

    /// The bare repository, the clone and the target of the member and the root.
    fn repositories(&self) -> [(&'static str, PathBuf, &'static str); 2] {
        [
            ("app.git", self.member(), "repos/app"),
            ("root.git", self.root.clone(), "@root"),
        ]
    }

    /// Pushes `target` to `url` and gives back the answer, which reports `code`
    /// and no other.
    fn push_reports(&self, repository: &Path, target: &str, url: &str, code: &str) -> String {
        self.git(repository, &["remote", "set-url", "origin", url]);
        let push = ["--json", "push", "--target", target];
        let output = self.gwz().args(push).output().unwrap();
        let answer = String::from_utf8_lossy(&output.stdout).into_owned();
        assert_eq!(
            codes(&output),
            BTreeSet::from([code.to_owned()]),
            "{answer}"
        );
        answer
    }

    /// Runs each command that contacts a remote with `url` as every remote, and
    /// checks that `code` is the only one it reports.
    fn every_command_reports(&self, url: &str, timeout: &str, code: &str) {
        self.every_command_with(url, timeout, &[], &[], code);
    }

    /// Gives back the answers.
    fn every_command_with(
        &self,
        url: &str,
        timeout: &str,
        options: &[&str],
        environment: &[(&str, &Path)],
        code: &str,
    ) -> Vec<String> {
        let mut answers = Vec::new();
        for repository in [self.root.clone(), self.member()] {
            self.git(&repository, &["remote", "set-url", "origin", url]);
        }
        let destination = self.path("clone");
        for command in [
            &["fetch"][..],
            &["push", "--target", "repos/app"],
            &["push", "--target", "@root"],
            &["pull"],
            &["tag", "--list", "--remote", "origin"],
            &["tag", "--fetch", "--remote", "origin"],
            &["clone", url, &destination],
            // Reads the manifest from the remote before it clones.
            &["--target", "repos/app", "clone", url, &destination],
        ] {
            let output = self
                .gwz()
                .args(["--json", "--ssh-timeout", timeout])
                .args(options)
                .args(command)
                .envs(environment.iter().copied())
                .output()
                .unwrap();
            assert!(!output.status.success(), "{url} {command:?}");
            assert_eq!(
                codes(&output),
                BTreeSet::from([code.to_owned()]),
                "{url} {command:?}\n{}",
                String::from_utf8_lossy(&output.stdout)
            );
            let [stdout, stderr] =
                [&output.stdout, &output.stderr].map(|text| String::from_utf8_lossy(text));
            answers.push(format!("{command:?}\n{stdout}\n{stderr}"));
        }
        answers
    }

    /// Settles `key` in the user's settings for GWZ.
    fn settle(&self, key: &str, value: &str) {
        let folder = self.temp.path().join("home/.gwz.conf");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("config").display().to_string();
        self.git(self.temp.path(), &["config", "--file", &file, key, value]);
    }

    /// Makes `helper` the only credential helper, or none if it is empty.
    fn set_helper(&self, helper: &str) {
        let set = ["config", "--global", "credential.helper", helper];
        self.git(self.temp.path(), &set);
    }

    fn commit(&self, repository: &Path) {
        self.git(
            repository,
            &["commit", "-q", "--allow-empty", "-m", "fixture"],
        );
    }

    fn succeeds(&self, args: &[&str]) {
        assert_success(self.gwz().args(args).output().unwrap(), args);
    }

    fn git(&self, directory: &Path, args: &[&str]) {
        let mut git = Command::new("git");
        self.isolate(git.arg("-C").arg(directory).args(args));
        assert_success(git.output().unwrap(), args);
    }

    fn gwz(&self) -> Command {
        let mut gwz = Command::new(env!("CARGO_BIN_EXE_gwz"));
        self.isolate(gwz.current_dir(&self.root));
        // `GWZ_TEST_CORE=child` runs all of this with the core in a process of its own.
        if let Ok(place) = std::env::var("GWZ_TEST_CORE") {
            gwz.args(["--core-process", &place]);
        }
        gwz
    }

    /// The child sees no key, agent, setting or credential of the user's.
    fn isolate(&self, command: &mut Command) {
        command
            .env("HOME", self.temp.path().join("home"))
            .env("USERPROFILE", self.temp.path().join("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("SSH_AUTH_SOCK");
    }
}

fn assert_success(output: Output, args: &[&str]) {
    assert!(
        output.status.success(),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The code of every error in a `--json` answer.
fn codes(output: &Output) -> BTreeSet<String> {
    fn collect(value: &Value, found: &mut BTreeSet<String>) {
        match value {
            Value::Object(fields) => {
                if let Some(Value::String(code)) = fields.get("code") {
                    found.insert(code.clone());
                }
                for value in fields.values() {
                    collect(value, found);
                }
            }
            Value::Array(values) => {
                for value in values {
                    collect(value, found);
                }
            }
            _ => {}
        }
    }
    let answer = if output.stdout.is_empty() {
        &output.stderr
    } else {
        &output.stdout
    };
    let answer: Value = serde_json::from_slice(answer)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(answer)));
    let mut found = BTreeSet::new();
    collect(&answer, &mut found);
    found
}

/// Hands each connection to `answer`, one after the other, until dropped.
struct Server {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    fn new(mut answer: impl FnMut(TcpStream) + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let worker = thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let stream = stream.unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(30)))
                    .unwrap();
                answer(stream);
            }
        });
        Self {
            address,
            stop,
            worker: Some(worker),
        }
    }

    fn url(&self, scheme: &str) -> String {
        format!("{scheme}://{}/r.git", self.address)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the worker's accept.
        drop(TcpStream::connect(self.address));
        drop(self.worker.take().map(JoinHandle::join));
    }
}

/// The value of a header, whose name may be written in small or large letters.
fn header<'a>(request: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = request.lines().filter_map(|line| line.split_once(": "));
    lines.find_map(|(key, value)| key.eq_ignore_ascii_case(name).then_some(value))
}

/// Reads one HTTP request and gives back its headers. Closing with bytes unread
/// can reset the connection before the client sees the answer.
fn read_request(stream: &mut TcpStream) -> String {
    read_whole_request(stream).0
}

/// Gives back the body as well.
fn read_whole_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
    fn until(stream: &mut TcpStream, end: &[u8]) -> String {
        let mut text = Vec::new();
        let mut byte = [0];
        while !text.ends_with(end) && matches!(stream.read(&mut byte), Ok(1)) {
            text.push(byte[0]);
        }
        String::from_utf8_lossy(&text).into_owned()
    }
    let headers = until(stream, b"\r\n\r\n");
    let mut body = Vec::new();
    if header(&headers, "transfer-encoding") == Some("chunked") {
        while let Ok(length @ 1..) = usize::from_str_radix(until(stream, b"\r\n").trim(), 16) {
            let mut chunk = vec![0; length + 2];
            let _ = stream.read_exact(&mut chunk);
            body.extend_from_slice(&chunk[..length]);
        }
        until(stream, b"\r\n");
    } else {
        let length = header(&headers, "content-length");
        let length = length.map_or(0, |length| length.parse().unwrap());
        body.resize(length, 0);
        let _ = stream.read_exact(&mut body);
    }
    (headers, body)
}

#[cfg(unix)]
mod unix {
    //! Servers that are other programs: `sshd`, one process for each connection, its
    //! standard streams the socket, and the hook of a repository.

    use super::*;
    use std::os::fd::OwnedFd;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Child;

    const SSHD: &str = "/usr/sbin/sshd";

    #[test]
    fn a_refused_key_is_a_refused_sign_in() {
        // With one try allowed the server hangs up on the first refused key, as
        // it does by default when an agent offers several.
        for settings in ["", "MaxAuthTries 1\n"] {
            let Some(ssh) = Ssh::new(settings) else {
                return;
            };
            ssh.trust(&ssh.host_key("host"));
            let key = ssh.key("user");
            ssh.every_command_reports(&["--identity", &key], &[], PATIENT, "SignInRefused");
            let agent = Agent::new(&ssh.workspace, &key);
            ssh.every_command_reports(&[], &agent.environment(), PATIENT, "SignInRefused");
            ssh.every_command_reports(&[], &[], PATIENT, "SignInRefused");
        }
    }

    #[test]
    fn a_private_member_whose_server_hangs_up_on_the_key_is_left_out_of_a_clone() {
        let Some(ssh) = Ssh::new("MaxAuthTries 1\n") else {
            return;
        };
        ssh.trust(&ssh.host_key("host"));
        let workspace = &ssh.workspace;
        workspace.settle("core.cloneHosts", "any");
        let secret = workspace.path("secret.git");
        workspace.git(workspace.temp.path(), &["init", "-q", "--bare", &secret]);
        let seed = PathBuf::from(workspace.path("seed"));
        workspace.git(&seed, &["push", "-q", &secret, "HEAD:main"]);
        workspace.succeeds(&["repo", "clone", &secret, "repos/secret"]);
        let member = workspace.root.join("repos/secret");
        workspace.git(&member, &["remote", "set-url", "origin", &ssh.url()]);
        workspace.succeeds(&["repo", "sync", "repos/secret", "--private"]);
        workspace.git(&workspace.root, &["add", "-A"]);
        workspace.commit(&workspace.root);
        workspace.git(&workspace.root, &["push", "-q", "origin", "main"]);

        let source = workspace.path("root.git");
        let clone = PathBuf::from(workspace.path("clone"));
        let key = ssh.key("user");
        let path = clone.to_str().unwrap();
        workspace.succeeds(&["--identity", &key, "clone", &source, path]);
        assert!(clone.join("repos/app/.git").exists());
        assert!(!clone.join("repos/secret").exists());
    }

    #[test]
    fn a_changed_or_unknown_host_key_is_the_servers_identity() {
        let Some(ssh) = Ssh::new("") else {
            return;
        };
        let key = ssh.key("user");
        let identity = ["--identity", &key];
        ssh.every_command_reports(&identity, &[], PATIENT, "ServerIdentityRefused");
        ssh.key("another");
        ssh.trust(&ssh.host_key("another"));
        ssh.every_command_reports(&identity, &[], PATIENT, "ServerIdentityRefused");
    }

    /// A server that looks a key up slowly answers after gwz stopped waiting for it.
    #[test]
    fn a_sign_in_answered_too_late_is_a_timeout_and_not_a_missing_key() {
        // Longer than gwz waits for an answer to a sign-in, which is twice 1 s.
        let lookup = format!(
            "AuthorizedKeysCommand /bin/sleep 3\nAuthorizedKeysCommandUser {}\n",
            user()
        );
        let Some(ssh) = Ssh::new(&lookup) else {
            return;
        };
        ssh.trust(&ssh.host_key("host"));
        let agent = Agent::new(&ssh.workspace, &ssh.key("user"));
        ssh.every_command_reports(&[], &agent.environment(), SHORT, "RemoteTimedOut");
    }

    /// The hook runs on the server: libgit2 runs none when it writes into a local
    /// repository itself.
    #[test]
    fn a_hook_that_refuses_a_push_is_the_servers_no() {
        let workspace = Workspace::new();
        for (name, repository, target) in workspace.repositories() {
            let bare = workspace.path(name);
            let hook = Path::new(&bare).join("hooks/pre-receive");
            fs::create_dir_all(hook.parent().unwrap()).unwrap();
            fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
            let server = Server::new(move |mut stream| {
                let (request, body) = read_whole_request(&mut stream);
                serve(&mut stream, &request, &body, &bare);
            });
            let url = server.url("http");
            let answer = workspace.push_reports(&repository, target, &url, "RemoteRejected");
            assert!(answer.contains("pre-receive hook declined"), "{answer}");
        }
    }

    /// A workspace and a throwaway `sshd` that accepts no key, unless its settings say
    /// so: `sshd` takes the first of each.
    pub(super) struct Ssh {
        pub(super) workspace: Workspace,
        pub(super) server: Server,
    }

    impl Ssh {
        /// `None`, with a line saying so, where the machine has no `sshd`.
        pub(super) fn new(settings: &str) -> Option<Self> {
            if !Path::new(SSHD).exists() {
                eprintln!("not tested: {SSHD} is missing");
                return None;
            }
            let workspace = Workspace::new();
            let host = make_key(&workspace, "host");
            let config = workspace.path("sshd_config");
            fs::write(
                &config,
                format!(
                    "{settings}HostKey {host}\nAuthorizedKeysFile none\nUsePAM no\nStrictModes no\n\
                     PasswordAuthentication no\nKbdInteractiveAuthentication no\nPidFile none\n"
                ),
            )
            .unwrap();
            let mut sessions = Sessions::default();
            let server = Server::new(move |stream| {
                sessions.start(Command::new(SSHD).args(["-i", "-f", &config]), stream);
            });
            Some(Self { workspace, server })
        }

        pub(super) fn key(&self, name: &str) -> String {
            make_key(&self.workspace, name)
        }

        /// The public half of the key `name`, as `known_hosts` writes it.
        pub(super) fn host_key(&self, name: &str) -> String {
            let public = fs::read_to_string(self.workspace.path(&format!("{name}.pub"))).unwrap();
            public.split(' ').take(2).collect::<Vec<_>>().join(" ")
        }

        pub(super) fn trust(&self, host_key: &str) {
            let address = self.server.address;
            fs::write(
                self.workspace.path("home/.ssh/known_hosts"),
                format!("[{}]:{} {host_key}\n", address.ip(), address.port()),
            )
            .unwrap();
        }

        fn every_command_reports(
            &self,
            options: &[&str],
            environment: &[(&str, &Path)],
            timeout: &str,
            code: &str,
        ) {
            self.workspace
                .every_command_with(&self.url(), timeout, options, environment, code);
        }

        fn url(&self) -> String {
            self.url_of("/r.git")
        }

        pub(super) fn url_of(&self, path: &str) -> String {
            format!("ssh://{}@{}{path}", user(), self.server.address)
        }
    }

    /// The processes started for the connections, stopped when dropped.
    #[derive(Default)]
    struct Sessions(Vec<Child>);

    impl Sessions {
        fn start(&mut self, command: &mut Command, stream: TcpStream) {
            let input = OwnedFd::from(stream.try_clone().unwrap());
            let session = command
                .stdin(input)
                .stdout(OwnedFd::from(stream))
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            self.0.push(session);
        }
    }

    impl Drop for Sessions {
        fn drop(&mut self) {
            for session in &mut self.0 {
                let _ = session.kill();
                let _ = session.wait();
            }
        }
    }

    /// A private `ssh-agent` that holds one key, stopped when dropped.
    struct Agent {
        socket: PathBuf,
        process: Child,
    }

    impl Agent {
        fn new(workspace: &Workspace, key: &str) -> Self {
            let socket = workspace.temp.path().join("a");
            let process = Command::new("ssh-agent")
                .arg("-D")
                .arg("-a")
                .arg(&socket)
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            let agent = Self { socket, process };
            // It listens a moment after it starts.
            for attempt in 0.. {
                let output = Command::new("ssh-add")
                    .args(["-q", key])
                    .env("SSH_AUTH_SOCK", &agent.socket)
                    .output()
                    .unwrap();
                if output.status.success() {
                    break;
                }
                assert!(attempt < 1000, "ssh-add: {output:?}");
                thread::sleep(Duration::from_millis(10));
            }
            agent
        }

        fn environment(&self) -> [(&str, &Path); 1] {
            [("SSH_AUTH_SOCK", &self.socket)]
        }
    }

    impl Drop for Agent {
        fn drop(&mut self) {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }

    fn make_key(workspace: &Workspace, name: &str) -> String {
        let path = workspace.path(name);
        let args = [
            "-q", "-t", "ed25519", "-N", "", "-C", "fixture", "-f", &path,
        ];
        assert_success(
            Command::new("ssh-keygen").args(args).output().unwrap(),
            &args,
        );
        path
    }

    fn user() -> String {
        let output = Command::new("id").arg("-un").output().unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }
}
