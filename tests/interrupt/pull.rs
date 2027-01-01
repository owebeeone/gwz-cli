//! Ctrl-C, and the death of `gwz`, while a pull waits for a server or for a
//! credential helper.

use std::process::Stdio;

use super::*;

/// The server accepts and then says nothing.
#[test]
fn ctrl_c_ends_a_pull_from_a_silent_server_over_ssh_and_http() {
    for scheme in ["ssh", "http"] {
        let workspace = Workspace::ready_to_pull("pull-silent", &["a", "b"]);
        let (heads, lock) = (workspace.heads(), workspace.lock());
        let server = workspace.silent_server_over(scheme, &["a", "b"]);
        let running = Running::start(&workspace, &["pull"]);
        let _connection = wait_for_request(&server);
        let answer = running.stopped(scheme);
        assert_eq!(answer["errors"][0]["code"], "Cancelled", "{answer}");
        workspace.assert_no_lock_files();
        assert_eq!((workspace.heads(), workspace.lock()), (heads, lock));
        workspace.server_answers();
        workspace.succeeds(&["pull"]);
    }
}

#[test]
fn ctrl_c_ends_a_credential_helper_that_hangs() {
    let workspace = Workspace::ready_to_pull("pull-helper", &["a", "b"]);
    let (heads, lock) = (workspace.heads(), workspace.lock());
    workspace.stick_helper(|name| workspace.source(name));
    let running = Running::start(&workspace, &["pull"]);
    workspace.wait_for("../home/part.ready");
    let answer = running.stopped("helper");
    workspace.assert_gone("../home");
    assert_eq!(answer["errors"][0]["code"], "Cancelled", "{answer}");
    workspace.assert_no_lock_files();
    assert_eq!((workspace.heads(), workspace.lock()), (heads, lock));
    workspace.server_answers();
    workspace.succeeds(&["pull"]);
}

#[test]
fn ctrl_c_ends_a_credential_helper_and_a_gwz_that_also_waits_for_a_server() {
    let workspace = Workspace::ready_to_pull("pull-both", &["a", "b"]);
    let (heads, lock) = (workspace.heads(), workspace.lock());
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    workspace.stick_helper(|name| format!("http://{address}/{name}"));
    let running = Running::start(&workspace, &["pull"]);
    let _connection = wait_for_request(&server);
    workspace.wait_for("../home/part.ready");
    let answer = running.stopped("both");
    assert_eq!(answer["errors"][0]["code"], "Cancelled", "{answer}");
    workspace.assert_gone("../home");
    assert_eq!((workspace.heads(), workspace.lock()), (heads, lock));
    workspace.server_answers();
    workspace.succeeds(&["pull"]);
}

#[test]
fn a_credential_helper_dies_with_a_gwz_that_is_killed() {
    let workspace = Workspace::ready_to_pull("pull-killed", &["a", "b"]);
    workspace.stick_helper(|name| workspace.source(name));
    // Without a terminal of its own, whose end would end the helper.
    let mut gwz = workspace.gwz("stuck");
    gwz.args(["--json", "--ssh-timeout", "600", "pull"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut gwz = gwz.spawn().unwrap();
    workspace.wait_for("../home/part.ready");
    assert!(workspace.held("../home"));
    gwz.kill().unwrap();
    gwz.wait().unwrap();
    let killed = Instant::now();
    workspace.assert_gone("../home");
    println!("killed: gone after {:?}", killed.elapsed());
    workspace.server_answers();
    // It takes the lock of the workspace, so that is free.
    workspace.succeeds(&["pull"]);
}

/// The slow one lists its refs, so that the pull goes on to fetch.
#[test]
fn ctrl_c_in_a_pull_with_one_slow_server_updates_nothing() {
    let workspace = Workspace::ready_to_pull("pull-four", &["a", "b", "c", "d"]);
    let (heads, lock) = (workspace.heads(), workspace.lock());
    let server = workspace.silent_server(&["b"]);
    let running = Running::start(&workspace, &["pull"]);
    list_refs(&server, &workspace.source("b"));
    let _connection = wait_for_request(&server);
    for name in ["a", "c", "d"] {
        let upstream = workspace.git(&format!("../{name}"), &["rev-parse", "HEAD"]);
        let member = format!("repos/{name}");
        eventually("the others are fetched", || {
            workspace.git(&member, &["rev-parse", "origin/main"]) == upstream
        });
    }
    let answer = running.stopped("four");
    let error = &answer["errors"][0];
    assert_eq!(error["code"], "Cancelled", "{answer}");
    let text = error["message"].as_str().unwrap();
    assert!(text.contains("No repository was updated."), "{answer}");
    workspace.assert_no_lock_files();
    assert_eq!((workspace.heads(), workspace.lock()), (heads, lock));
    workspace.server_answers();
    workspace.succeeds(&["pull"]);
}

impl Workspace {
    /// One whose members `names` have each a commit to pull and no change.
    pub(super) fn ready_to_pull(name: &str, names: &'static [&'static str]) -> Self {
        let workspace = Self::with(name, names);
        for name in names {
            workspace.git(&format!("repos/{name}"), &["reset", "-q", "--hard"]);
            let source = format!("../{name}");
            workspace.git(&source, &["commit", "-qm", "next", "--allow-empty"]);
        }
        workspace
    }
}

/// Answers the next request with the refs of the repository `source`.
fn list_refs(server: &TcpListener, source: &str) {
    server.set_nonblocking(false).unwrap();
    let (mut stream, _) = server.accept().unwrap();
    read_head(&stream);
    let refs = Command::new("git")
        .args(["upload-pack", "--stateless-rpc", "--advertise-refs", source])
        .output()
        .unwrap()
        .stdout;
    let service = b"001e# service=git-upload-pack\n0000";
    let length = service.len() + refs.len();
    let head = format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {length}\r\n\
         Content-Type: application/x-git-upload-pack-advertisement\r\n\r\n"
    );
    for part in [head.as_bytes(), service, &refs] {
        stream.write_all(part).unwrap();
    }
}
