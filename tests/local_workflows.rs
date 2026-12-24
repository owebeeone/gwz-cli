use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

#[test]
fn help_flags_print_usage() {
    let temp = TempDir::new("help");
    for flag in ["--help", "-h"] {
        let output = gwz(temp.path()).arg(flag).output().unwrap();

        assert_success(&output);
        let stdout = normalized_stdout(&output);
        assert!(stdout.contains("Usage: gwz"));
        assert!(stdout.contains("-h, --help"));
        assert!(stdout.contains("init"));
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn help_command_prints_detailed_subcommand_usage() {
    let temp = TempDir::new("help-command");
    let output = gwz(temp.path()).args(["help", "status"]).output().unwrap();

    assert_success(&output);
    let stdout = normalized_stdout(&output);
    assert!(stdout.contains("Usage: gwz status"));
    assert!(stdout.contains("--no-combined"));
    assert!(stdout.contains("--porcelain"));
    assert!(output.stderr.is_empty());
}

#[test]
fn subcommand_help_prints_detailed_subcommand_usage() {
    let temp = TempDir::new("subcommand-help");
    let output = gwz(temp.path())
        .args(["status", "--help"])
        .output()
        .unwrap();

    assert_success(&output);
    let stdout = normalized_stdout(&output);
    assert!(stdout.contains("Usage: gwz status"));
    assert!(stdout.contains("--no-files"));
    assert!(stdout.contains("--no-branches"));
    assert!(output.stderr.is_empty());
}

#[test]
fn init_help_explains_gwz_workspace_basics() {
    let temp = TempDir::new("init-help");
    let output = gwz(temp.path()).args(["help", "init"]).output().unwrap();

    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("A GWZ workspace is a local directory"));
    assert!(stdout.contains("gwz.conf/gwz.yml"));
    assert!(stdout.contains("gwz.conf/gwz.lock.yml"));
    assert!(stdout.contains("Examples:"));
    assert!(stdout.contains("gwz init git@github.com:org/app.git"));
}

#[test]
fn init_update_manages_root_agent_bootstrap_safely() {
    let temp = TempDir::new("init-update-bootstrap");
    let init = gwz(temp.path())
        .args(["--root", temp.path_str(), "init"])
        .output()
        .unwrap();
    assert_success(&init);
    let bootstrap_path = temp.path().join("AGENTS_GWZ.md");
    let generated = fs::read_to_string(&bootstrap_path).unwrap();
    assert!(generated.starts_with("<!-- gwz-managed-file: sha256="));
    assert!(generated.contains("# GWZ Workspace"));
    assert!(generated.contains("Do not substitute per-repository Git loops"));
    assert_eq!(
        fs::read_to_string(temp.path().join("AGENTS.md")).unwrap(),
        "Read and follow `AGENTS_GWZ.md` before doing any work in this workspace.\n"
    );

    let noop = gwz(temp.path())
        .args(["--root", temp.path_str(), "init", "--update"])
        .output()
        .unwrap();
    assert_success(&noop);
    assert!(String::from_utf8_lossy(&noop.stdout).contains("Noop"));

    fs::write(&bootstrap_path, "# Local agent notes\n").unwrap();
    let rejected = gwz(temp.path())
        .args(["--root", temp.path_str(), "init", "--update"])
        .output()
        .unwrap();
    assert!(
        !rejected.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&rejected.stdout),
        String::from_utf8_lossy(&rejected.stderr)
    );
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("local edits"));
    assert_eq!(
        fs::read_to_string(&bootstrap_path).unwrap(),
        "# Local agent notes\n"
    );

    let forced = gwz(temp.path())
        .args(["--root", temp.path_str(), "--force", "init", "--update"])
        .output()
        .unwrap();
    assert_success(&forced);
    assert_eq!(fs::read_to_string(&bootstrap_path).unwrap(), generated);
}

#[test]
fn every_command_help_has_semantics_and_examples() {
    let temp = TempDir::new("all-help");
    for command in [
        &["init"][..],
        &["add"][..],
        &["repo"][..],
        &["repo", "add"][..],
        &["repo", "clone"][..],
        &["repo", "create"][..],
        &["repo", "detach"][..],
        &["repo", "attach"][..],
        &["status"][..],
        &["snapshot"][..],
        &["tag"][..],
        &["materialize"][..],
        &["pull"][..],
        &["push"][..],
    ] {
        let mut args = vec!["help"];
        args.extend_from_slice(command);
        let output = gwz(temp.path()).args(args).output().unwrap();

        assert_success(&output);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("Examples:"),
            "missing examples for {:?}:\n{}",
            command,
            stdout
        );
        assert!(
            stdout.contains("workspace"),
            "missing workspace semantics for {:?}:\n{}",
            command,
            stdout
        );
    }
}

#[test]
fn init_status_snapshot_tag_and_materialize_targets_work() {
    let temp = TempDir::new("init-status");
    let remote = RemoteFixture::new("init-status-source");
    let first = remote.commit_and_push("README.md", "one", "initial");

    let init = gwz(temp.path())
        .args([
            "--root",
            temp.path_str(),
            "--jsonl",
            "init",
            "--path",
            "repos",
            remote.url(),
        ])
        .output()
        .unwrap();
    assert_success(&init);
    // Events stream live first; the response record is the terminal line.
    let init_lines = json_lines(&init);
    let init_response = init_lines
        .iter()
        .find(|line| line["kind"] == "response")
        .expect("jsonl carries a response record");
    assert_eq!(init_response["meta"]["aggregate_status"], "Ok");

    let status_root = gwz(temp.path())
        .args([
            "--root",
            temp.path_str(),
            "--json",
            "status",
            "--no-combined",
        ])
        .output()
        .unwrap();
    assert_success(&status_root);
    assert_eq!(json(&status_root)["members"][0]["status"], "Ok");

    let status_member = gwz(&temp.path().join("repos/remote"))
        .args(["--json", "status", "--no-combined"])
        .output()
        .unwrap();
    assert_success(&status_member);
    assert_eq!(json(&status_member)["meta"]["aggregate_status"], "Ok");

    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "snapshot", "snap_first"])
            .output()
            .unwrap(),
    );
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "tag", "tag_first"])
            .output()
            .unwrap(),
    );

    fs::remove_dir_all(temp.path().join("repos/remote")).unwrap();
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "materialize", "--lock"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        repo_head(&temp.path().join("repos/remote")),
        Some(first.clone())
    );

    let second = remote.commit_and_push("README.md", "two", "second");
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "pull", "--head"])
            .output()
            .unwrap(),
    );
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "snapshot", "snap_second"])
            .output()
            .unwrap(),
    );
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "--force",
                "materialize",
                "--snapshot",
                "snap_first",
            ])
            .output()
            .unwrap(),
    );
    assert_eq!(repo_head(&temp.path().join("repos/remote")), Some(first));
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "--force",
                "pull",
                "--snapshot",
                "snap_second",
            ])
            .output()
            .unwrap(),
    );
    assert_eq!(repo_head(&temp.path().join("repos/remote")), Some(second));
}

#[test]
fn status_reports_unmaterialized_members_with_completion_hint() {
    let temp = TempDir::new("status-unmaterialized");
    let remote = RemoteFixture::new("status-unmaterialized-source");
    remote.commit_and_push("README.md", "one", "initial");

    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "init",
                "--path",
                "repos",
                remote.url(),
            ])
            .output()
            .unwrap(),
    );

    // Simulate a naive `git clone` of the workspace root: gwz.conf is present
    // but the member working tree was never materialized.
    fs::remove_dir_all(temp.path().join("repos/remote")).unwrap();

    let status = gwz(temp.path())
        .args(["--root", temp.path_str(), "status"])
        .output()
        .unwrap();
    assert_success(&status);
    let stdout = String::from_utf8_lossy(&status.stdout);
    assert!(
        stdout.contains("not materialized"),
        "expected a not-materialized notice, got:\n{stdout}"
    );
    assert!(
        stdout.contains("gwz materialize --lock"),
        "expected a completion hint, got:\n{stdout}"
    );

    let status_json = gwz(temp.path())
        .args(["--root", temp.path_str(), "--json", "status"])
        .output()
        .unwrap();
    assert_success(&status_json);
    let member = &json(&status_json)["members"][0];
    assert_eq!(member["status"], "Noop");
    assert_eq!(member["lock_match"], "Unknown");
    assert_eq!(member["state"]["materialized"], false);
}

#[test]
fn pull_head_and_push_work_with_local_remote() {
    let temp = TempDir::new("pull-push");
    let remote = RemoteFixture::new("pull-push-source");
    let first = remote.commit_and_push("README.md", "one", "initial");
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "init",
                "--path",
                "repos",
                remote.url(),
            ])
            .output()
            .unwrap(),
    );

    let second = remote.commit_and_push("README.md", "two", "second");
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "pull", "--head"])
            .output()
            .unwrap(),
    );
    assert_eq!(repo_head(&temp.path().join("repos/remote")), Some(second));

    let local = commit_file(
        &temp.path().join("repos/remote"),
        "LOCAL.md",
        "local",
        "local",
    );
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "--no-target",
                "@root",
                "push",
                "--remote",
                "origin",
            ])
            .output()
            .unwrap(),
    );
    assert_ne!(local, first);
    assert_eq!(
        repo_ref(Path::new(remote.url()), "refs/heads/main"),
        Some(local)
    );
}

#[test]
fn merge_dry_run_alias_and_first_class_start_work_end_to_end() {
    let temp = TempDir::new("merge-start");
    let remote = RemoteFixture::new("merge-start-source");
    let base = remote.commit_and_push("README.md", "one", "initial");
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "init",
                "--path",
                "repos",
                remote.url(),
            ])
            .output()
            .unwrap(),
    );
    // This fixture creates the source branch only in the member repository.
    // Root-inclusive default merges are covered by local_family_workflows.
    let root_repo = git2::Repository::open(temp.path()).unwrap();
    let mut config = root_repo.config().unwrap();
    config.set_str("user.name", "GWZ Test").unwrap();
    config.set_str("user.email", "gwz@example.invalid").unwrap();
    let member = temp.path().join("repos/remote");
    checkout_branch(&member, "feature/source");
    let source = commit_file(&member, "source.txt", "source\n", "source");
    switch_branch(&member, "main");

    let planned = gwz(temp.path())
        .args([
            "--root",
            temp.path_str(),
            "--target",
            "repos/remote",
            "--dry-run",
            "--json",
            "branch",
            "--merge",
            "feature/source",
        ])
        .output()
        .unwrap();
    assert_success(&planned);
    assert_eq!(json(&planned)["meta"]["action"], "Merge");
    assert_eq!(json(&planned)["merge"]["repos"][0]["state"], "Planned");
    assert_eq!(repo_head(&member), Some(base));

    let merged = gwz(temp.path())
        .args([
            "--root",
            temp.path_str(),
            "--target",
            "repos/remote",
            "--json",
            "merge",
            "feature/source",
        ])
        .output()
        .unwrap();
    assert_success(&merged);
    assert_eq!(json(&merged)["merge"]["repos"][0]["state"], "FastForwarded");
    assert_eq!(json(&merged)["merge"]["state"], "Completed");
    assert_eq!(json(&merged)["merge"]["open"], false);
    assert_eq!(repo_head(&member), Some(source.clone()));

    let outside = TempDir::new("merge-start-outside");
    let status = gwz(outside.path())
        .args(["--root", temp.path_str(), "--json", "merge", "--status"])
        .output()
        .unwrap();
    assert_success(&status);
    assert_eq!(json(&status)["merge"]["state"], "Idle");

    for extra in [Some("--dry-run"), None] {
        let mut command = gwz(outside.path());
        command.args(["--root", temp.path_str(), "--target", "repos/remote"]);
        if let Some(flag) = extra {
            command.arg(flag);
        }
        let repeated = command
            .args(["--jsonl", "merge", "feature/source"])
            .output()
            .unwrap();
        assert_success(&repeated);
        assert!(repeated.stderr.is_empty());
        let lines = json_lines(&repeated);
        let event_kinds = lines
            .iter()
            .filter(|line| line["kind"] == "event")
            .map(|line| line["event_kind"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(event_kinds.first(), Some(&"OperationStarted"));
        assert_eq!(event_kinds.last(), Some(&"OperationFinished"));
        assert_eq!(
            event_kinds
                .iter()
                .filter(|kind| **kind == "OperationStarted")
                .count(),
            1
        );
        assert_eq!(
            event_kinds
                .iter()
                .filter(|kind| **kind == "OperationFinished")
                .count(),
            1
        );
        assert!(
            lines.last().unwrap()["errors"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            lines.last().unwrap()["merge"]["repos"][0]["state"],
            if extra.is_some() {
                "Planned"
            } else {
                "UpToDate"
            }
        );
        assert_eq!(repo_head(&member), Some(source.clone()));
    }
}

#[test]
fn merge_preflight_machine_error_retains_second_member_context() {
    let temp = TempDir::new("merge-preflight-context");
    let app = RemoteFixture::new_named("merge-preflight-app", "app");
    let lib = RemoteFixture::new_named("merge-preflight-lib", "lib");
    app.commit_and_push("README.md", "app\n", "initial");
    lib.commit_and_push("README.md", "lib\n", "initial");
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "init",
                "--path",
                "repos",
                app.url(),
                lib.url(),
            ])
            .output()
            .unwrap(),
    );
    let app_member = temp.path().join("repos/app");
    checkout_branch(&app_member, "feature/source");
    commit_file(&app_member, "source.txt", "source\n", "source");
    switch_branch(&app_member, "main");

    for flag in ["--json", "--jsonl"] {
        let output = gwz(temp.path())
            .args(["--root", temp.path_str(), flag, "merge", "feature/source"])
            .output()
            .unwrap();

        assert!(!output.status.success());
        assert!(output.stderr.is_empty());
        let machine = if flag == "--jsonl" {
            let lines = json_lines(&output);
            assert_eq!(
                lines
                    .iter()
                    .filter(|line| line["kind"] == "event")
                    .map(|line| line["event_kind"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                ["OperationStarted", "OperationFinished"]
            );
            lines.last().unwrap().clone()
        } else {
            json(&output)
        };
        let error = &machine["errors"][0];
        assert_eq!(error["code"], "GitCommandFailed");
        assert_eq!(error["member_id"], "mem_lib");
        assert_eq!(error["member_path"], "repos/lib");
        assert_eq!(error["target_kind"], "Member");
    }
}

#[test]
fn pull_head_skips_member_without_fetch_remote_and_streams_events() {
    let temp = TempDir::new("pull-no-fetch-jsonl");
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "init"])
            .output()
            .unwrap(),
    );

    create_repo_with_commit(&temp.path().join("local-repo"));
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "repo", "add", "./local-repo"])
            .output()
            .unwrap(),
    );

    let remote = RemoteFixture::new("pull-no-fetch-source");
    remote.commit_and_push("README.md", "one", "initial");
    git2::Repository::clone(remote.url(), temp.path().join("remote")).unwrap();
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "repo", "add", "./remote"])
            .output()
            .unwrap(),
    );

    let human = gwz(temp.path())
        .args(["--root", temp.path_str(), "pull", "--head"])
        .output()
        .unwrap();
    assert_success(&human);
    let stdout = String::from_utf8_lossy(&human.stdout);
    assert!(
        stdout.contains("local-repo"),
        "missing local member path:\n{stdout}"
    );
    assert!(
        stdout.contains("no fetch remote configured; skipping pull"),
        "missing no-remote skip message:\n{stdout}"
    );

    let jsonl = gwz(temp.path())
        .args(["--root", temp.path_str(), "--jsonl", "pull", "--head"])
        .output()
        .unwrap();
    assert_success(&jsonl);
    assert_jsonl_lifecycle(&jsonl);
    let lines = json_lines(&jsonl);
    let response = lines
        .iter()
        .find(|line| line["kind"] == "response")
        .expect("jsonl carries a response record");
    let members = response["members"].as_array().unwrap();
    let local = members
        .iter()
        .find(|member| member["member_path"] == "local-repo")
        .expect("local repo member is reported");
    assert_eq!(local["status"], "Noop");
    assert_eq!(
        local["planned"]["message"],
        "no fetch remote configured; skipping pull"
    );
    assert!(
        members
            .iter()
            .any(|member| member["member_path"] == "remote"),
        "remote member is still reported: {members:?}"
    );
}

#[test]
fn push_streams_member_lifecycle_events_as_jsonl() {
    let temp = TempDir::new("push-jsonl");
    let remote = RemoteFixture::new("push-jsonl-source");
    remote.commit_and_push("README.md", "one", "initial");
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "init",
                "--path",
                "repos",
                remote.url(),
            ])
            .output()
            .unwrap(),
    );
    let local = commit_file(
        &temp.path().join("repos/remote"),
        "LOCAL.md",
        "local",
        "local",
    );

    let jsonl = gwz(temp.path())
        .args([
            "--root",
            temp.path_str(),
            "--jsonl",
            "--no-target",
            "@root",
            "push",
            "--remote",
            "origin",
        ])
        .output()
        .unwrap();

    assert_success(&jsonl);
    assert_jsonl_lifecycle(&jsonl);
    let lines = json_lines(&jsonl);
    let response = lines
        .iter()
        .find(|line| line["kind"] == "response")
        .expect("jsonl carries a response record");
    assert_eq!(response["meta"]["aggregate_status"], "Ok");
    assert_eq!(
        repo_ref(Path::new(remote.url()), "refs/heads/main"),
        Some(local)
    );
}

#[test]
fn add_create_and_dry_run_commands_work() {
    let temp = TempDir::new("add-create");
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "init"])
            .output()
            .unwrap(),
    );

    let existing = temp.path().join("repos/existing");
    create_repo_with_commit(&existing);
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "repo",
                "add",
                existing.to_str().unwrap(),
            ])
            .output()
            .unwrap(),
    );
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "repo", "create", "repos/empty"])
            .output()
            .unwrap(),
    );
    let dry_run = gwz(temp.path())
        .args([
            "--root",
            temp.path_str(),
            "--dry-run",
            "--json",
            "materialize",
            "--lock",
        ])
        .output()
        .unwrap();
    assert_success(&dry_run);
    assert_eq!(json(&dry_run)["meta"]["aggregate_status"], "Accepted");
}

#[test]
fn repo_clone_detach_and_attach_work_through_cli() {
    let temp = TempDir::new("repo-lifecycle");
    let remote = RemoteFixture::new("repo-lifecycle-source");
    remote.commit_and_push("README.md", "one", "initial");
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "init"])
            .output()
            .unwrap(),
    );

    let dry_run = gwz(temp.path())
        .args([
            "--root",
            temp.path_str(),
            "--dry-run",
            "--json",
            "repo",
            "clone",
            remote.url(),
            "libs/shared",
            "--member-id",
            "mem_shared",
            "--source-id",
            "src_shared",
        ])
        .output()
        .unwrap();
    assert_success(&dry_run);
    assert_eq!(json(&dry_run)["meta"]["aggregate_status"], "Accepted");
    assert!(!temp.path().join("libs/shared").exists());

    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "repo",
                "clone",
                remote.url(),
                "libs/shared",
                "--member-id",
                "mem_shared",
                "--source-id",
                "src_shared",
            ])
            .output()
            .unwrap(),
    );
    assert!(temp.path().join("libs/shared/.git").is_dir());

    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "repo", "detach", "libs/shared"])
            .output()
            .unwrap(),
    );
    assert!(temp.path().join("libs/shared/.git").is_dir());

    let attached = gwz(temp.path())
        .args(["--root", temp.path_str(), "repo", "attach", "mem_shared"])
        .output()
        .unwrap();
    assert_success(&attached);
    assert!(
        String::from_utf8_lossy(&attached.stdout)
            .contains("no snapshot or marker commit evidence was available")
    );

    let status = gwz(temp.path())
        .args([
            "--root",
            temp.path_str(),
            "--json",
            "status",
            "--no-combined",
        ])
        .output()
        .unwrap();
    assert_success(&status);
    assert_eq!(json(&status)["members"][0]["member_id"], "mem_shared");
}

#[test]
fn add_existing_repo_accepts_plain_relative_path_inside_workspace() {
    let temp = TempDir::new("add-relative");
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "init"])
            .output()
            .unwrap(),
    );
    create_repo_with_commit(&temp.path().join("local-repo"));

    let output = gwz(temp.path())
        .args(["repo", "add", "./local-repo"])
        .output()
        .unwrap();

    assert_success(&output);
    let status_json = gwz(temp.path())
        .args(["--root", temp.path_str(), "--json", "status"])
        .output()
        .unwrap();
    assert_success(&status_json);
    assert_eq!(
        json(&status_json)["members"][0]["member_path"],
        "local-repo"
    );
}

#[test]
fn combined_status_succeeds_by_default() {
    let temp = TempDir::new("combined-status");
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "init"])
            .output()
            .unwrap(),
    );

    let output = gwz(temp.path())
        .args(["--root", temp.path_str(), "status"])
        .output()
        .unwrap();

    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("On branch main"), "{stdout}");
    assert!(
        !stdout.contains("Workspace root on branch main"),
        "{stdout}"
    );
    assert!(!stdout.contains("All members on branch main"), "{stdout}");
}

#[test]
fn status_without_workspace_names_missing_config_file() {
    let temp = TempDir::new("missing-workspace");

    let output = gwz(temp.path()).arg("status").output().unwrap();

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("WorkspaceNotFound"), "{stderr}");
    assert!(stderr.contains("gwz.conf/gwz.yml missing"), "{stderr}");
}

#[test]
fn status_reports_branch_and_untracked_files() {
    let temp = TempDir::new("status-files");
    let remote = RemoteFixture::new("status-files-source");
    remote.commit_and_push("README.md", "one", "initial");
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "init", remote.url()])
            .output()
            .unwrap(),
    );
    fs::write(temp.path().join("remote/foo.txt"), "untracked").unwrap();

    let output = gwz(temp.path())
        .args(["--root", temp.path_str(), "status"])
        .output()
        .unwrap();

    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("On branch main"), "{stdout}");
    assert!(
        !stdout.contains("Workspace root on branch main"),
        "{stdout}"
    );
    assert!(!stdout.contains("All members on branch main"), "{stdout}");
    assert!(stdout.contains("No commits yet"), "{stdout}");
    assert!(!stdout.contains("On workspace branch"), "{stdout}");
    assert!(!stdout.contains("workspace ."), "{stdout}");
    assert!(!stdout.contains("mem_remote"), "{stdout}");
    assert!(stdout.contains("Changes to be committed:"), "{stdout}");
    assert!(stdout.contains("Untracked files:"), "{stdout}");
    assert!(stdout.contains("A  gwz.conf/gwz.yml"), "{stdout}");
    assert!(stdout.contains("?? remote/foo.txt"), "{stdout}");
}

#[test]
fn combined_status_separates_workspace_root_branch_from_member_branches() {
    let temp = TempDir::new("status-branch-groups");
    let good = RemoteFixture::new_named("status-branch-good", "good");
    let bad = RemoteFixture::new_named("status-branch-bad", "bad");
    good.commit_and_push("README.md", "one", "initial");
    bad.commit_and_push("README.md", "one", "initial");
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "init", good.url(), bad.url()])
            .output()
            .unwrap(),
    );
    set_unborn_branch(temp.path(), "foo");
    checkout_branch(&temp.path().join("bad"), "foo");

    let output = gwz(temp.path())
        .args(["--root", temp.path_str(), "status"])
        .output()
        .unwrap();

    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("., bad on branch foo"), "{stdout}");
    assert!(stdout.contains("good on branch main"), "{stdout}");
    assert!(!stdout.contains("Workspace root on branch foo"), "{stdout}");
    assert!(!stdout.contains("On workspace branch foo"), "{stdout}");
}

#[test]
fn no_combined_status_reports_per_repo_file_changes() {
    let temp = TempDir::new("status-no-combined-files");
    let remote = RemoteFixture::new("status-no-combined-source");
    remote.commit_and_push("README.md", "one", "initial");
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "init", remote.url()])
            .output()
            .unwrap(),
    );
    fs::write(temp.path().join("remote/foo.txt"), "untracked").unwrap();

    let output = gwz(temp.path())
        .args(["--root", temp.path_str(), "status", "--no-combined"])
        .output()
        .unwrap();

    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("On branch main"), "{stdout}");
    assert!(stdout.contains("Workspace root"), "{stdout}");
    assert!(
        !stdout.contains("Workspace root on branch main"),
        "{stdout}"
    );
    assert!(!stdout.contains("All members on branch main"), "{stdout}");
    assert!(!stdout.contains("workspace ."), "{stdout}");
    assert!(!stdout.contains("mem_remote"), "{stdout}");
    assert!(stdout.contains("Changes to be committed:"), "{stdout}");
    assert!(stdout.contains("A  gwz.conf/gwz.yml"), "{stdout}");
    assert!(stdout.contains("remote on branch main"), "{stdout}");
    assert!(stdout.contains("Untracked files:"), "{stdout}");
    assert!(stdout.contains("?? remote/foo.txt"), "{stdout}");
}

#[test]
fn pull_head_dirty_member_blocks_partial_mutation() {
    let temp = TempDir::new("pull-atomic");
    let good = RemoteFixture::new_named("pull-atomic-good", "good");
    let good_first = good.commit_and_push("README.md", "one", "initial");
    let bad = RemoteFixture::new_named("pull-atomic-bad", "bad");
    bad.commit_and_push("README.md", "one", "initial");
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "init",
                "--path",
                "repos",
                good.url(),
                bad.url(),
            ])
            .output()
            .unwrap(),
    );
    let good_second = good.commit_and_push("README.md", "two", "second");
    fs::write(temp.path().join("repos/bad/README.md"), "dirty").unwrap();

    let output = gwz(temp.path())
        .args(["--root", temp.path_str(), "pull", "--head"])
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert_eq!(repo_head(&temp.path().join("repos/good")), Some(good_first));
    assert_ne!(
        repo_head(&temp.path().join("repos/good")),
        Some(good_second)
    );
}

/// A member whose own update fails once the pull has started to move repositories: the
/// others are pulled and recorded, the failure is that member's row, and the exit code is 1.
#[test]
fn pull_head_reports_and_records_every_member_when_one_fails() {
    for mode in [None, Some("--json"), Some("--jsonl")] {
        let temp = TempDir::new("pull-partial");
        let good = RemoteFixture::new_named("pull-partial-good", "good");
        good.commit_and_push("README.md", "one", "initial");
        let bad = RemoteFixture::new_named("pull-partial-bad", "bad");
        let bad_first = bad.commit_and_push("README.md", "one", "initial");
        assert_success(
            &gwz(temp.path())
                .args(["--root", temp.path_str(), "init", "--path", "repos"])
                .args([bad.url(), good.url()])
                .output()
                .unwrap(),
        );
        let good_second = good.commit_and_push("README.md", "two", "second");
        bad.commit_and_push("README.md", "two", "second");
        // Another Git process holds the branch: no check before the update sees it.
        fs::write(temp.path().join("repos/bad/.git/refs/heads/main.lock"), "").unwrap();

        let output = gwz(temp.path())
            .args(["--root", temp.path_str()])
            .args(mode)
            .args(["pull", "--head"])
            .output()
            .unwrap();

        assert_exit_code(&output, 1);
        assert_eq!(
            repo_head(&temp.path().join("repos/bad")).as_ref(),
            Some(&bad_first)
        );
        assert_eq!(
            repo_head(&temp.path().join("repos/good")).as_ref(),
            Some(&good_second)
        );
        let lock = fs::read_to_string(temp.path().join("gwz.conf/gwz.lock.yml")).unwrap();
        assert!(lock.contains(&good_second), "{lock}");
        assert!(lock.contains(&bad_first), "{lock}");
        let document = match mode {
            None => {
                let stdout = normalized_stdout(&output);
                assert!(stdout.starts_with("status: Partial\n"), "{stdout}");
                assert!(
                    stdout.contains("repos/bad Failed GitCommandFailed: "),
                    "{stdout}"
                );
                assert!(stdout.contains("repos/good Ok"), "{stdout}");
                continue;
            }
            Some("--json") => json(&output),
            Some(_) => {
                assert_jsonl_lifecycle(&output);
                json_lines(&output).pop().unwrap()
            }
        };
        assert_eq!(document["meta"]["aggregate_status"], "Partial");
        let rows = document["members"].as_array().unwrap();
        let row = |path: &str| rows.iter().find(|row| row["member_path"] == path).unwrap();
        assert_eq!(row("repos/good")["status"], "Ok");
        assert_eq!(row("repos/bad")["status"], "Failed");
        assert_eq!(row("repos/bad")["error"]["code"], "GitCommandFailed");
    }
}

#[test]
fn clone_completes_workspace_from_root_url() {
    let temp = TempDir::new("clone-from-url");
    let remote = RemoteFixture::new("clone-from-url-source");
    let commit = remote.commit_and_push("README.md", "one", "initial");

    // Create and commit a source workspace so its root repo can be cloned.
    let origin = temp.path().join("origin");
    fs::create_dir_all(&origin).unwrap();
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                origin.to_str().unwrap(),
                "init",
                "--path",
                "repos",
                remote.url(),
            ])
            .output()
            .unwrap(),
    );
    commit_workspace_root(&origin);

    // Clone the whole workspace in one shot.
    let target = temp.path().join("target");
    let clone = gwz(temp.path())
        .args(["clone", origin.to_str().unwrap(), target.to_str().unwrap()])
        .output()
        .unwrap();
    assert_success(&clone);

    // gwz.conf came over with the clone and the member was materialized at the
    // locked commit.
    assert!(target.join("gwz.conf/gwz.yml").is_file());
    assert_eq!(repo_head(&target.join("repos/remote")), Some(commit));

    // A second clone into the same target must refuse rather than corrupt it.
    let again = gwz(temp.path())
        .args(["clone", origin.to_str().unwrap(), target.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!again.status.success());
}

#[test]
fn clone_streams_member_lifecycle_events_as_jsonl() {
    let temp = TempDir::new("clone-jsonl");
    let remote = RemoteFixture::new("clone-jsonl-source");
    remote.commit_and_push("README.md", "one", "initial");
    let origin = temp.path().join("origin");
    fs::create_dir_all(&origin).unwrap();
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                origin.to_str().unwrap(),
                "init",
                "--path",
                "repos",
                remote.url(),
            ])
            .output()
            .unwrap(),
    );
    commit_workspace_root(&origin);

    let target = temp.path().join("target");
    let out = gwz(temp.path())
        .args([
            "--jsonl",
            "clone",
            origin.to_str().unwrap(),
            target.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_success(&out);

    // The stream carries the operation/member lifecycle as `event` records.
    // (Transfer-progress events only fire on network transports, not local
    // clones, so we assert the deterministic lifecycle here.)
    let event_kinds: Vec<String> = json_lines(&out)
        .iter()
        .filter(|line| line["kind"] == "event")
        .map(|line| line["event_kind"].as_str().unwrap().to_owned())
        .collect();
    for expected in [
        "OperationStarted",
        "MemberStarted",
        "MemberFinished",
        "OperationFinished",
    ] {
        assert!(
            event_kinds.iter().any(|kind| kind == expected),
            "missing {expected} in {event_kinds:?}"
        );
    }
}

fn commit_workspace_root(root: &Path) {
    let repo = git2::Repository::open(root).unwrap();
    let mut index = repo.index().unwrap();
    index
        .add_all(["."], git2::IndexAddOption::DEFAULT, None)
        .unwrap();
    index.write().unwrap();
    let tree_id = index.write_tree().unwrap();
    let tree = repo.find_tree(tree_id).unwrap();
    let signature = git2::Signature::now("GWZ Test", "gwz@example.invalid").unwrap();
    repo.commit(
        Some("HEAD"),
        &signature,
        &signature,
        "init workspace",
        &tree,
        &[],
    )
    .unwrap();
}

#[test]
fn add_stages_into_owning_member_and_root() {
    let temp = TempDir::new("cli-add");
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "init"])
            .output()
            .unwrap(),
    );
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "repo", "create", "lib"])
            .output()
            .unwrap(),
    );
    std::fs::write(temp.path().join("lib/x.rs"), "fn x() {}\n").unwrap();
    std::fs::write(temp.path().join("top.txt"), "t\n").unwrap();

    // gwz() sets cwd to the workspace, so pathspecs resolve like `git add`.
    assert_success(
        &gwz(temp.path())
            .args(["add", "lib/x.rs", "top.txt"])
            .output()
            .unwrap(),
    );

    assert!(
        index_has_new(&temp.path().join("lib"), "x.rs"),
        "x.rs staged in the member"
    );
    assert!(
        index_has_new(temp.path(), "top.txt"),
        "top.txt staged in the root"
    );
}

fn index_has_new(repo: &Path, path: &str) -> bool {
    let repo = git2::Repository::open(repo).unwrap();
    repo.index().unwrap().get_path(Path::new(path), 0).is_some()
}

fn gwz(cwd: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_gwz"));
    command.current_dir(cwd);
    command
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

fn json_lines(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn normalized_stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout)
        .replace("\r\n", "\n")
        .replace("Usage: gwz.exe", "Usage: gwz")
}

fn assert_jsonl_lifecycle(output: &Output) {
    let event_kinds: Vec<String> = json_lines(output)
        .iter()
        .filter(|line| line["kind"] == "event")
        .map(|line| line["event_kind"].as_str().unwrap().to_owned())
        .collect();
    for expected in [
        "OperationStarted",
        "MemberStarted",
        "MemberFinished",
        "OperationFinished",
    ] {
        assert!(
            event_kinds.iter().any(|kind| kind == expected),
            "missing {expected} in {event_kinds:?}"
        );
    }
}

fn create_repo_with_commit(path: &Path) -> String {
    fs::create_dir_all(path).unwrap();
    let repo = git2::Repository::init_opts(path, init_opts()).unwrap();
    commit_in_repo(&repo, "README.md", "one", "initial")
}

fn commit_file(repo_path: &Path, relative_path: &str, content: &str, message: &str) -> String {
    let repo = git2::Repository::open(repo_path).unwrap();
    commit_in_repo(&repo, relative_path, content, message)
}

fn commit_in_repo(
    repo: &git2::Repository,
    relative_path: &str,
    content: &str,
    message: &str,
) -> String {
    // Fixture commits also establish the identity used by later CLI commits.
    let mut config = repo.config().unwrap();
    config.set_str("user.name", "GWZ Test").unwrap();
    config.set_str("user.email", "gwz@example.invalid").unwrap();
    let workdir = repo.workdir().unwrap();
    fs::write(workdir.join(relative_path), content).unwrap();
    let mut index = repo.index().unwrap();
    index.add_path(Path::new(relative_path)).unwrap();
    index.write().unwrap();
    let tree_id = index.write_tree().unwrap();
    let tree = repo.find_tree(tree_id).unwrap();
    let signature = git2::Signature::now("GWZ Test", "gwz@example.invalid").unwrap();
    let parents = repo
        .head()
        .ok()
        .and_then(|head| head.target())
        .map(|oid| repo.find_commit(oid).unwrap())
        .into_iter()
        .collect::<Vec<_>>();
    let parent_refs = parents.iter().collect::<Vec<_>>();
    repo.commit(
        Some("HEAD"),
        &signature,
        &signature,
        message,
        &tree,
        &parent_refs,
    )
    .unwrap()
    .to_string()
}

fn repo_head(repo_path: &Path) -> Option<String> {
    repo_ref(repo_path, "HEAD")
}

fn repo_ref(repo_path: &Path, ref_name: &str) -> Option<String> {
    git2::Repository::open(repo_path)
        .unwrap()
        .revparse_single(ref_name)
        .ok()
        .map(|object| object.id().to_string())
}

fn set_unborn_branch(repo_path: &Path, branch: &str) {
    git2::Repository::open(repo_path)
        .unwrap()
        .set_head(&format!("refs/heads/{branch}"))
        .unwrap();
}

fn checkout_branch(repo_path: &Path, branch: &str) {
    let repo = git2::Repository::open(repo_path).unwrap();
    let commit = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch(branch, &commit, false).unwrap();
    repo.set_head(&format!("refs/heads/{branch}")).unwrap();
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout.safe();
    repo.checkout_head(Some(&mut checkout)).unwrap();
}

fn switch_branch(repo_path: &Path, branch: &str) {
    let repo = git2::Repository::open(repo_path).unwrap();
    repo.set_head(&format!("refs/heads/{branch}")).unwrap();
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout.force();
    repo.checkout_head(Some(&mut checkout)).unwrap();
}

fn init_opts() -> &'static mut git2::RepositoryInitOptions {
    Box::leak(Box::new({
        let mut opts = git2::RepositoryInitOptions::new();
        opts.initial_head("main");
        opts
    }))
}

struct RemoteFixture {
    _temp: TempDir,
    source: PathBuf,
    remote: PathBuf,
}

impl RemoteFixture {
    fn new(prefix: &str) -> Self {
        Self::new_named(prefix, "remote")
    }

    fn new_named(prefix: &str, repo_name: &str) -> Self {
        let temp = TempDir::new(prefix);
        let source = temp.path().join("source");
        let remote = temp.path().join(format!("{repo_name}.git"));
        fs::create_dir_all(&source).unwrap();
        git2::Repository::init_opts(&source, init_opts()).unwrap();
        init_bare_main(&remote);
        git2::Repository::open(&source)
            .unwrap()
            .remote("origin", remote.to_str().unwrap())
            .unwrap();
        Self {
            _temp: temp,
            source,
            remote,
        }
    }

    fn url(&self) -> &str {
        self.remote.to_str().unwrap()
    }

    fn commit_and_push(&self, relative_path: &str, content: &str, message: &str) -> String {
        let commit = commit_file(&self.source, relative_path, content, message);
        let repo = git2::Repository::open(&self.source).unwrap();
        let mut remote = repo.find_remote("origin").unwrap();
        remote
            .push(&["refs/heads/main:refs/heads/main"], None)
            .unwrap();
        commit
    }
}

fn init_bare_main(path: &Path) {
    let repo = git2::Repository::init_bare(path).unwrap();
    repo.set_head("refs/heads/main").unwrap();
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "gwz-cli-it-{prefix}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn path_str(&self) -> &str {
        self.path.to_str().unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

// --- dry-run absence-of-mutation coverage (DR-1..DR-5), through the binary, with the
// --- global flag in BOTH positions: before the subcommand and after it.

fn stash_ref_ids(repo: &Path) -> Vec<String> {
    let mut repo = git2::Repository::open(repo).unwrap();
    let mut ids = Vec::new();
    repo.stash_foreach(|_, _, oid| {
        ids.push(oid.to_string());
        true
    })
    .unwrap();
    ids
}

fn workspace_with_member(temp: &TempDir) -> PathBuf {
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "init"])
            .output()
            .unwrap(),
    );
    let root_repo = git2::Repository::open(temp.path()).unwrap();
    let mut config = root_repo.config().unwrap();
    config.set_str("user.name", "GWZ Test").unwrap();
    config.set_str("user.email", "gwz@example.invalid").unwrap();
    let member = temp.path().join("repos/app");
    create_repo_with_commit(&member);
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "repo",
                "add",
                member.to_str().unwrap(),
            ])
            .output()
            .unwrap(),
    );
    member
}

#[test]
fn dry_run_stash_restore_ops_mutate_nothing_in_both_flag_positions() {
    for (position, args) in [
        ("global-first", vec!["--dry-run", "stash"]),
        ("verb-last", vec!["stash"]),
    ] {
        let temp = TempDir::new(&format!("dry-run-stash-{position}"));
        let member = workspace_with_member(&temp);
        fs::write(member.join("README.md"), "changed\n").unwrap();
        let push = gwz(temp.path())
            .args([
                "--root",
                temp.path_str(),
                "--json",
                "stash",
                "push",
                "-m",
                "probe",
            ])
            .output()
            .unwrap();
        assert_success(&push);
        let stash_id = json(&push)["stash_bundles"][0]["stash_id"]
            .as_str()
            .expect("stash push reports a bundle id")
            .to_owned();

        let stashes_before = stash_ref_ids(&member);
        assert_eq!(stashes_before.len(), 1);
        let readme_before = fs::read_to_string(member.join("README.md")).unwrap();
        let list_before = gwz(temp.path())
            .args(["--root", temp.path_str(), "--json", "stash", "list"])
            .output()
            .unwrap();
        assert_success(&list_before);

        for op in ["apply", "pop", "drop"] {
            let mut command = gwz(temp.path());
            command.args(["--root", temp.path_str()]);
            command.args(&args);
            command.args([op, stash_id.as_str()]);
            if position == "verb-last" {
                command.arg("--dry-run");
            }
            let output = command.output().unwrap();
            assert_success(&output);

            assert_eq!(
                stash_ref_ids(&member),
                stashes_before,
                "{position} --dry-run stash {op} changed the native stash list"
            );
            assert_eq!(
                fs::read_to_string(member.join("README.md")).unwrap(),
                readme_before,
                "{position} --dry-run stash {op} changed the working tree"
            );
            let list_after = gwz(temp.path())
                .args(["--root", temp.path_str(), "--json", "stash", "list"])
                .output()
                .unwrap();
            assert_success(&list_after);
            assert_eq!(
                json(&list_after)["stash_bundles"],
                json(&list_before)["stash_bundles"],
                "{position} --dry-run stash {op} changed the coordinated bundle"
            );
        }

        // The real drop still works, so the plans left nothing poisoned.
        assert_success(
            &gwz(temp.path())
                .args([
                    "--root",
                    temp.path_str(),
                    "stash",
                    "drop",
                    stash_id.as_str(),
                ])
                .output()
                .unwrap(),
        );
        assert!(stash_ref_ids(&member).is_empty());
    }
}

#[test]
fn dry_run_forall_does_not_run_the_command_in_both_flag_positions() {
    for (position, marker) in [("global-first", "GLOBAL.txt"), ("verb-last", "VERB.txt")] {
        let temp = TempDir::new(&format!("dry-run-forall-{position}"));
        let member = workspace_with_member(&temp);

        let mut command = gwz(temp.path());
        command.args(["--root", temp.path_str()]);
        if position == "global-first" {
            command.arg("--dry-run");
            command.arg("forall");
        } else {
            command.arg("forall");
            command.arg("--dry-run");
        }
        command.args(["--", "sh", "-c", &format!("echo ran > {marker}")]);
        let output = command.output().unwrap();

        assert_success(&output);
        assert!(
            !member.join(marker).exists(),
            "{position} --dry-run forall spawned the command: {marker} was created"
        );
        assert!(
            !temp.path().join(marker).exists(),
            "{position} --dry-run forall spawned the command in the root"
        );
        assert!(
            normalized_stdout(&output).contains("dry run:"),
            "{position} --dry-run forall printed no plan: {}",
            normalized_stdout(&output)
        );
    }
}

#[test]
fn dry_run_init_creates_no_workspace_in_both_flag_positions() {
    for position in ["global-first", "verb-last"] {
        let temp = TempDir::new(&format!("dry-run-init-{position}"));
        let root = temp.path().join("fresh");
        fs::create_dir_all(&root).unwrap();

        let mut command = gwz(&root);
        command.args(["--root", root.to_str().unwrap()]);
        if position == "global-first" {
            command.arg("--dry-run");
            command.arg("init");
        } else {
            command.arg("init");
            command.arg("--dry-run");
        }
        let output = command.output().unwrap();

        assert_success(&output);
        let entries: Vec<String> = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            entries.is_empty(),
            "{position} --dry-run init created {entries:?}"
        );

        // The real init still works in the same directory.
        assert_success(
            &gwz(&root)
                .args(["--root", root.to_str().unwrap(), "init"])
                .output()
                .unwrap(),
        );
        assert!(root.join("gwz.conf").is_dir());
    }
}

#[test]
fn global_all_commit_does_not_stage_tracked_modifications_but_dash_a_does() {
    // DR-5: `gwz --all commit -m x` used to silently mean `git commit -a`.
    let temp = TempDir::new("global-all-commit");
    let member = workspace_with_member(&temp);
    fs::write(member.join("README.md"), "modified\n").unwrap();
    let head_before = repo_head(&member);

    for args in [
        vec!["--all", "commit", "-m", "selector-first"],
        vec!["commit", "--all", "-m", "selector-last"],
    ] {
        let mut command = gwz(temp.path());
        command.args(["--root", temp.path_str()]);
        command.args(&args);
        let output = command.output().unwrap();
        assert_success(&output);
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("use -a"),
            "`--all` under commit must say on stderr that `-a` is the git-style flag"
        );
        assert_eq!(
            repo_head(&member),
            head_before,
            "--all committed the unstaged tracked modification ({args:?})"
        );
        assert_eq!(
            fs::read_to_string(member.join("README.md")).unwrap(),
            "modified\n"
        );
    }

    // `-a` still means `git commit -a`.
    assert_success(
        &gwz(temp.path())
            .args(["--root", temp.path_str(), "commit", "-a", "-m", "dash-a"])
            .output()
            .unwrap(),
    );
    assert_ne!(repo_head(&member), head_before, "`-a` did not commit");
}

#[test]
fn url_scheme_option_is_documented_and_bad_values_are_refused_before_any_workspace() {
    let temp = TempDir::new("url-scheme-args");
    for command in ["clone", "materialize"] {
        let help = gwz(temp.path()).args([command, "--help"]).output().unwrap();
        assert_success(&help);
        let stdout = normalized_stdout(&help);
        assert!(
            stdout.contains("--url-scheme <scheme>"),
            "{command}: {stdout}"
        );
        assert!(stdout.contains("GWZ_URL_SCHEME"), "{command}: {stdout}");
    }
    let bad_flag = gwz(temp.path())
        .args(["clone", "--url-scheme", "auto", "nowhere", "target"])
        .output()
        .unwrap();
    assert!(!bad_flag.status.success());
    let stderr = String::from_utf8_lossy(&bad_flag.stderr);
    assert!(
        stderr.contains("possible values: manifest, ssh, https"),
        "{stderr}"
    );
    assert!(!temp.path().join("target").exists());

    let bad_env = gwz(temp.path())
        .env("GWZ_URL_SCHEME", "auto")
        .args(["materialize", "--lock"])
        .output()
        .unwrap();
    assert!(!bad_env.status.success());
    let stderr = String::from_utf8_lossy(&bad_env.stderr);
    assert!(
        stderr.contains("GWZ_URL_SCHEME must be manifest, ssh or https"),
        "{stderr}"
    );
}

#[test]
fn clone_with_url_scheme_reports_the_resolution_and_the_workspace_remembers_it() {
    let temp = TempDir::new("url-scheme-clone");
    let remote = RemoteFixture::new("url-scheme-clone-source");
    remote.commit_and_push("README.md", "one", "initial");
    let origin = temp.path().join("origin");
    fs::create_dir_all(&origin).unwrap();
    assert_success(
        &gwz(temp.path())
            .args([
                "--root",
                origin.to_str().unwrap(),
                "init",
                "--path",
                "repos",
                remote.url(),
            ])
            .output()
            .unwrap(),
    );
    commit_workspace_root(&origin);

    // A local origin is an unknown host: passed through, reported, remembered.
    let target = temp.path().join("target");
    let clone = gwz(temp.path())
        .args([
            "--json",
            "clone",
            "--url-scheme",
            "https",
            origin.to_str().unwrap(),
            target.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_success(&clone);
    let document = json(&clone);
    let member = &document["members"][0];
    let resolution = &member["url_resolution"];
    assert_eq!(resolution["scheme"], "https", "{document}");
    assert_eq!(resolution["source"], "request", "{document}");
    assert_eq!(resolution["derived"], false, "{document}");
    assert_eq!(resolution["host_known"], false, "{document}");
    assert_eq!(resolution["manifest_url"], resolution["effective_url"]);
    assert!(target.join("repos/remote/README.md").is_file());
    let recorded = fs::read_to_string(target.join(".gwz/url-scheme.yml")).unwrap();
    assert!(recorded.contains("scheme: https"), "{recorded}");

    // A member already checked out is not cloned and carries no resolution.
    let again = gwz(&target)
        .args(["--json", "materialize", "--lock"])
        .output()
        .unwrap();
    assert_success(&again);
    assert!(json(&again)["members"][0]["url_resolution"].is_null());

    // With the member gone, the remembered preference applies and is reported.
    fs::remove_dir_all(target.join("repos/remote")).unwrap();
    let remembered = gwz(&target)
        .args(["--json", "materialize", "--lock"])
        .output()
        .unwrap();
    assert_success(&remembered);
    let resolution = &json(&remembered)["members"][0]["url_resolution"];
    assert_eq!(resolution["scheme"], "https");
    assert_eq!(resolution["source"], "workspace");

    // Human output names the scheme and where it came from.
    fs::remove_dir_all(target.join("repos/remote")).unwrap();
    let human = gwz(&target)
        .env("GWZ_URL_SCHEME", "ssh")
        .args(["materialize", "--lock"])
        .output()
        .unwrap();
    assert_success(&human);
    let stdout = normalized_stdout(&human);
    assert!(
        stdout.contains("url scheme: ssh (from GWZ_URL_SCHEME)"),
        "{stdout}"
    );

    // An explicit `manifest` clears the record even when nothing is cloned.
    let cleared = gwz(&target)
        .args(["materialize", "--lock", "--url-scheme", "manifest"])
        .output()
        .unwrap();
    assert_success(&cleared);
    assert!(!target.join(".gwz/url-scheme.yml").exists());
    assert!(!normalized_stdout(&cleared).contains("url scheme:"));
}

// --- Push plan steps 3.5 and 3.7 (`dev-docs/GwzUrlSchemePushPlan.md` §3.5 and
// --- §3.6): JSON goldens of rows, aggregate and reasons for pushes against local
// --- bare remotes, each with its human output and summary line.

const PUSH_UP_TO_DATE: &str = "up to date with origin/main as of the last fetch or push";
const PUSH_ON_ORIGIN: &str = "already on origin";

/// Step 3.5 (§3.5 rule 2, §3.6): with nothing changed since the last fetch or
/// push, a default push contacts no remote. Every row and the aggregate are
/// `Noop`, each row carries its reason, and the exit code is 0. The human output
/// counts the three repositories that were not checked.
#[test]
fn push_of_an_unchanged_workspace_reports_noop_rows_without_contacting_a_remote() {
    let workspace = PublishedWorkspace::new("push-unchanged");

    let machine = workspace.run(&["--json", "push"]);
    let human = workspace.run(&["push"]);

    assert_exit_code(&machine, 0);
    let document = json(&machine);
    assert_eq!(document["meta"]["aggregate_status"], "Noop", "{document}");
    assert!(document["meta"]["transport"].is_null(), "{document}");
    assert_eq!(document["errors"], serde_json::json!([]), "{document}");
    assert_eq!(
        document["members"],
        serde_json::json!([
            workspace.noop_row("mem_app", "repos/app", PUSH_UP_TO_DATE),
            workspace.noop_row("mem_lib", "repos/lib", PUSH_UP_TO_DATE),
            workspace.noop_row("@root", ".", PUSH_UP_TO_DATE),
        ])
    );
    assert_exit_code(&human, 0);
    assert_eq!(
        normalized_stdout(&human),
        "status: Noop\n\
         mem_app repos/app Noop\n\
         mem_lib repos/lib Noop\n\
         @root . Noop\n\
         3 repositories unchanged since the last fetch or push were not checked for changes; --check-remotes to verify\n"
    );
}

/// Step 3.7 (§3.5 rule 3): `--check-remotes` reads each of the three unchanged
/// repositories once, finds each already on origin and pushes nothing. Those
/// rows were checked, so the human output has no summary line.
#[test]
fn push_check_remotes_reads_each_unchanged_repository_once_and_pushes_nothing() {
    let workspace = PublishedWorkspace::new("push-check-remotes");

    let machine = workspace.run(&["--json", "push", "--check-remotes"]);
    let human = workspace.run(&["push", "--check-remotes"]);

    assert_exit_code(&machine, 0);
    let document = json(&machine);
    assert_eq!(document["meta"]["aggregate_status"], "Noop", "{document}");
    assert_eq!(document["errors"], serde_json::json!([]), "{document}");
    assert_eq!(
        document["members"],
        serde_json::json!([
            workspace.noop_row("mem_app", "repos/app", PUSH_ON_ORIGIN),
            workspace.noop_row("mem_lib", "repos/lib", PUSH_ON_ORIGIN),
            workspace.noop_row("@root", ".", PUSH_ON_ORIGIN),
        ])
    );
    let transport = transport_rows(&document);
    assert!(
        transport
            .iter()
            .all(|(operation, _)| operation == "read_advertisement"),
        "{document}"
    );
    let destinations: std::collections::BTreeSet<_> =
        transport.iter().map(|(_, repository)| repository).collect();
    assert_eq!((transport.len(), destinations.len()), (3, 3), "{document}");
    assert_eq!(workspace.remote_heads(), workspace.heads());
    assert_exit_code(&human, 0);
    assert_eq!(
        normalized_stdout(&human),
        "status: Noop\nmem_app repos/app Noop\nmem_lib repos/lib Noop\n@root . Noop\n"
    );
}

/// Step 3.5 (§3.5 rules 1 and 2, D10): after a commit in `app` that the root
/// records, a default push reads and pushes those two, and reads `lib` once, as
/// the root's dependency. `lib` stays `Noop` with its reason, and the human
/// output counts it as the one repository not checked. Each output gets its own
/// workspace, because the push publishes.
#[test]
fn push_after_one_member_and_the_root_changed_publishes_those_two_and_leaves_the_other_noop() {
    for machine in [true, false] {
        let workspace = PublishedWorkspace::new(if machine {
            "push-changed-json"
        } else {
            "push-changed-human"
        });
        workspace.commit_a_change_in_app();
        assert_ne!(workspace.remote_heads(), workspace.heads());
        let args: &[&str] = if machine {
            &["--json", "push"]
        } else {
            &["push"]
        };

        let output = workspace.run(args);

        assert_exit_code(&output, 0);
        assert_eq!(workspace.remote_heads(), workspace.heads());
        if machine {
            let document = json(&output);
            assert_eq!(document["meta"]["aggregate_status"], "Ok", "{document}");
            assert_eq!(document["errors"], serde_json::json!([]), "{document}");
            assert_eq!(
                document["members"],
                serde_json::json!([
                    pushed_row("mem_app", "repos/app"),
                    workspace.noop_row("mem_lib", "repos/lib", PUSH_UP_TO_DATE),
                    pushed_row("@root", "."),
                ])
            );
            let operations: Vec<String> = transport_rows(&document)
                .into_iter()
                .map(|(operation, _)| operation)
                .collect();
            assert_eq!(
                operations,
                [
                    "push",
                    "push",
                    "read_advertisement",
                    "read_advertisement",
                    "read_advertisement"
                ],
                "{document}"
            );
        } else {
            assert_eq!(
                normalized_stdout(&output),
                "status: Ok\n\
                 mem_app repos/app Ok\n\
                 mem_lib repos/lib Noop\n\
                 @root . Ok\n\
                 1 repository unchanged since the last fetch or push was not checked for changes; --check-remotes to verify\n"
            );
        }
    }
}

/// A workspace with members `app` and `lib` and a root, each with a local bare
/// remote, after one `gwz push` published the root. Every repository then has a
/// last-known ref (push plan §3.5): the members from `gwz init`'s clones, the
/// root from that push.
struct PublishedWorkspace {
    root: TempDir,
    app: RemoteFixture,
    lib: RemoteFixture,
    root_remote: TempDir,
}

impl PublishedWorkspace {
    fn new(prefix: &str) -> Self {
        let app = RemoteFixture::new_named(&format!("{prefix}-app"), "app");
        let lib = RemoteFixture::new_named(&format!("{prefix}-lib"), "lib");
        app.commit_and_push("README.md", "app\n", "initial");
        lib.commit_and_push("README.md", "lib\n", "initial");
        let workspace = Self {
            root: TempDir::new(prefix),
            app,
            lib,
            root_remote: TempDir::new(&format!("{prefix}-root-remote")),
        };
        init_bare_main(&workspace.root_remote_path());
        assert_success(&workspace.run(&[
            "init",
            "--path",
            "repos",
            workspace.app.url(),
            workspace.lib.url(),
        ]));
        for path in [".", "repos/app", "repos/lib"] {
            set_test_identity(&workspace.root.path().join(path));
        }
        git2::Repository::open(workspace.root.path())
            .unwrap()
            .remote("origin", workspace.root_remote_path().to_str().unwrap())
            .unwrap();
        commit_workspace_root(workspace.root.path());
        assert_success(&workspace.run(&["push"]));
        assert_eq!(workspace.remote_heads(), workspace.heads());
        workspace
    }

    /// `gwz --root <workspace>` with `args`, run from the workspace root.
    fn run(&self, args: &[&str]) -> Output {
        gwz(self.root.path())
            .args(["--root", self.root.path_str()])
            .args(args)
            .output()
            .unwrap()
    }

    fn root_remote_path(&self) -> PathBuf {
        self.root_remote.path().join("root.git")
    }

    fn head(&self, path: &str) -> String {
        repo_head(&self.root.path().join(path)).unwrap()
    }

    /// The head of `app`, `lib` and the root, in that order.
    fn heads(&self) -> [Option<String>; 3] {
        ["repos/app", "repos/lib", "."].map(|path| repo_head(&self.root.path().join(path)))
    }

    /// What the bare remotes of `app`, `lib` and the root hold on `main`.
    fn remote_heads(&self) -> [Option<String>; 3] {
        [
            PathBuf::from(self.app.url()),
            PathBuf::from(self.lib.url()),
            self.root_remote_path(),
        ]
        .map(|remote| repo_ref(&remote, "refs/heads/main"))
    }

    /// Commit a new file in `app` through gwz, which records the commit in the
    /// root lock and commits the root. The file is staged through workspace
    /// discovery: an operand resolves from the canonical caller directory, which
    /// a `--root` spelled through a symlink (macOS's temporary directory) does
    /// not contain.
    fn commit_a_change_in_app(&self) {
        fs::write(self.root.path().join("repos/app/CHANGE.md"), "change\n").unwrap();
        assert_success(
            &gwz(self.root.path())
                .args(["add", "repos/app/CHANGE.md"])
                .output()
                .unwrap(),
        );
        assert_success(&self.run(&["commit", "-m", "change app"]));
    }

    /// A push row that pushes nothing, with its reason, as `--json` renders it.
    fn noop_row(&self, member_id: &str, member_path: &str, reason: &str) -> Value {
        serde_json::json!({
            "error": null,
            "git_status": null,
            "lock_difference_reasons": null,
            "lock_match": null,
            "member_id": member_id,
            "member_path": member_path,
            "planned": {
                "action": "Noop",
                "from_ref": self.head(member_path),
                "message": reason,
                "to_ref": "refs/heads/main:refs/heads/main",
            },
            "source_kind": "Git",
            "state": null,
            "status": "Noop",
            "url_resolution": null,
        })
    }
}

/// A push row that published its repository, as `--json` renders it.
fn pushed_row(member_id: &str, member_path: &str) -> Value {
    serde_json::json!({
        "error": null,
        "git_status": null,
        "lock_difference_reasons": null,
        "lock_match": null,
        "member_id": member_id,
        "member_path": member_path,
        "planned": null,
        "source_kind": "Git",
        "state": null,
        "status": "Ok",
        "url_resolution": null,
    })
}

/// Each transport observation's operation and repository, sorted: reads run
/// concurrently and are reported in arrival order.
fn transport_rows(document: &Value) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = document["meta"]["transport"]
        .as_array()
        .map(|observations| {
            observations
                .iter()
                .map(|observation| {
                    (
                        observation["operation"].as_str().unwrap().to_owned(),
                        observation["repository_path"].as_str().unwrap().to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    rows.sort();
    rows
}

fn set_test_identity(repo_path: &Path) {
    let repo = git2::Repository::open(repo_path).unwrap();
    let mut config = repo.config().unwrap();
    config.set_str("user.name", "GWZ Test").unwrap();
    config.set_str("user.email", "gwz@example.invalid").unwrap();
}

fn assert_exit_code(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
