//! Remotes over SSH through the real program: what works, and what it says about it.

use super::unix::Ssh;
use super::*;

/// An `sshd` that serves the workspace's repositories to the key `user` in the home
/// folder, and nobody else.
fn serving() -> Option<(Ssh, String)> {
    let ssh = Ssh::new("AuthorizedKeysFile %h/none\n")?;
    let key = ssh.key("home/user");
    let accepted = fs::read_to_string(format!("{key}.pub")).unwrap();
    let list = ssh.workspace.path("accepted");
    fs::write(&list, accepted).unwrap();
    let config = ssh.workspace.path("sshd_config");
    let settings = fs::read_to_string(&config).unwrap();
    fs::write(&config, settings.replace("%h/none", &list)).unwrap();
    ssh.trust(&ssh.host_key("host"));
    for (name, repository, _) in ssh.workspace.repositories() {
        let url = ssh.url_of(&ssh.workspace.path(name));
        let set = ["remote", "set-url", "origin", &url];
        ssh.workspace.git(&repository, &set);
    }
    Some((ssh, key))
}

impl Workspace {
    fn answer(&self, args: &[&str]) -> String {
        let output = self.gwz().args(args).output().unwrap();
        let answer = String::from_utf8_lossy(&output.stdout).into_owned();
        assert_success(output, args);
        answer
    }
}

fn connections(answer: &str) -> Vec<Value> {
    let answer: Value = serde_json::from_str(answer).unwrap();
    let rows = answer["meta"]["transport"].as_array().unwrap();
    rows.iter().map(|row| row["connection"].clone()).collect()
}

#[test]
fn every_command_that_contacts_a_remote_works_over_ssh() {
    let Some((ssh, _)) = serving() else {
        return;
    };
    let workspace = &ssh.workspace;
    // `~/` is the home folder, also where no shell has replaced it.
    let identity = ["--identity", "~/user"];
    let run = |args: &[&str]| workspace.answer(&[&identity[..], args].concat());
    run(&["fetch"]);
    run(&["push"]);
    run(&["pull"]);
    workspace.git(&workspace.member(), &["tag", "v1"]);
    let tags = ["--target", "repos/app", "tag"];
    run(&[&tags[..], &["--push", "v1", "--remote", "origin"]].concat());
    let listed = run(&[&tags[..], &["--list", "--remote", "origin"]].concat());
    assert!(listed.contains("v1"), "{listed}");
    let url = ssh.url_of(&workspace.path("app.git"));
    run(&["repo", "clone", &url, "repos/copy"]);
}

/// With one connection at a time every call but the first finds one that is open.
#[test]
fn a_verbose_answer_says_how_each_call_was_carried() {
    let Some((ssh, key)) = serving() else {
        return;
    };
    let workspace = &ssh.workspace;
    let fetch = ["--identity", &key, "--max-per-host", "1", "fetch"];
    let answer = workspace.answer(&[&["--json", "--verbose"], &fetch[..]].concat());
    let calls = connections(&answer);
    let reused = calls.iter().filter(|call| call["reused"] == true).count();
    assert!(calls.len() >= 2, "{answer}");
    assert_eq!(reused, calls.len() - 1, "{answer}");
    for call in &calls {
        let fields: Vec<_> = call.as_object().unwrap().keys().collect();
        let expected = [
            "attempts",
            "connecting_ms",
            "reused",
            "signing_in_ms",
            "transferring_ms",
            "waiting_ms",
        ];
        assert_eq!(fields, expected);
    }
    let address = ssh.server.address.to_string();
    assert!(!answer.contains(&address), "{answer}");

    // Without `--verbose` as before.
    let answer = workspace.answer(&[&["--json"], &fetch[..]].concat());
    assert!(connections(&answer).iter().all(Value::is_null), "{answer}");
    let answer = workspace.answer(&fetch);
    assert!(!answer.contains("credential="), "{answer}");
    let answer = workspace.answer(&[&["--verbose"], &fetch[..]].concat());
    let lines = answer.lines().filter(|line| line.contains("credential="));
    assert_eq!(lines.count(), 2, "one for each remote: {answer}");
    assert!(answer.contains(" opened=1 "), "{answer}");
}

/// The advice is given once, and only for a server that nobody has accepted.
#[test]
fn a_host_that_is_not_known_is_to_be_visited_once() {
    let Some((ssh, key)) = serving() else {
        return;
    };
    let known = ssh.workspace.path("home/.ssh/known_hosts");
    fs::remove_file(&known).unwrap();
    // As the user would have it: GitHub, but at a server of this test.
    let address = ssh.server.address;
    let there = format!("url.ssh://{address}/.insteadOf");
    let set = ["config", "--global", &there, "git@github.com:"];
    ssh.workspace.git(ssh.workspace.temp.path(), &set);
    let clone = ssh.workspace.path("clone");
    let command = [
        "--identity",
        &key,
        "clone",
        "git@github.com:me/r.git",
        &clone,
    ];
    let complains = |args: &[&str], once: &[&str], never: &[&str]| {
        let output = ssh.workspace.gwz().args(args).output().unwrap();
        assert!(!output.status.success());
        let said = String::from_utf8_lossy(&output.stderr).into_owned();
        for text in once {
            assert_eq!(said.matches(text).count(), 1, "{text}: {said}");
        }
        for text in never {
            assert!(!said.contains(text), "{text}: {said}");
        }
    };
    let advice = format!("ssh -T -p {} git@{}", address.port(), address.ip());
    let https = "--url-scheme https";
    complains(&command, &[&advice, https], &[]);
    ssh.trust(&ssh.host_key("home/user"));
    complains(&command, &["has changed", https], &["ssh -T"]);
    // The server knows only the other key.
    ssh.trust(&ssh.host_key("host"));
    let other = ssh.key("other");
    let command = [&["--identity", &other], &command[2..]].concat();
    complains(&command, &["refused the chosen key", https], &["ssh -T"]);
}
