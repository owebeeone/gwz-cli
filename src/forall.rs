use std::error::Error;
use std::process::ExitStatus;

use clap::Args;

use gwz_core::model::{ErrorCode, ModelError};
use gwz_core::{ExecMode, ExecRequest, ExecResult, MemberEntry};
use gwz_process::{ProcessError, Program};

use crate::interrupt::Interrupt;

#[derive(Clone, Debug, Args)]
pub(crate) struct ForallArgs {
    #[arg(
        value_name = "projects",
        help = "Members to run in (id or path); empty = all. Put the command after `--`."
    )]
    pub(crate) projects: Vec<String>,

    #[arg(
        last = true,
        value_name = "cmd",
        help = "Command + args, run directly without a shell (portable). Use after `--`."
    )]
    pub(crate) command: Vec<String>,

    #[arg(
        short = 'c',
        long = "command-string",
        value_name = "string",
        help = "Run a shell command string (sh -c / cmd /C) instead of an argv"
    )]
    pub(crate) command_string: Option<String>,

    #[arg(
        long = "no-banner",
        help = "Suppress the per-member `=== <path> ===` banner"
    )]
    pub(crate) no_banner: bool,

    #[arg(
        long = "abort-on-error",
        help = "Stop at the first target whose command fails instead of running every target"
    )]
    pub(crate) abort_on_error: bool,
}

/// Resolve members + run the command, returning a `CliResponse` whose envelope carries the
/// aggregate status (for the exit code) and whose `summary` is the trailing `N/M failed: …` line
/// (empty when all succeed). Used by the `forall` execute arm.
#[allow(clippy::too_many_arguments)]
pub(crate) fn execute_forall(
    start: &std::path::Path,
    meta: &gwz_core::RequestMeta,
    projects: &[String],
    mode: ExecMode,
    command: &[String],
    continue_on_fail: bool,
    no_banner: bool,
    operation_id: String,
    interrupt: &Interrupt,
) -> Result<crate::CliResponse, gwz_core::model::ModelError> {
    let root = gwz_core::workspace_ops::resolve_request_workspace_root(start, meta)?;
    let mut target_meta = meta.clone();
    if !projects.is_empty() {
        let selection = target_meta.selection.get_or_insert_with(Default::default);
        selection.targets.extend(projects.iter().cloned());
    }

    // Positional projects join the common core selection service directly.
    let listed = gwz_core::workspace_ops::resolve_forall_targets(
        start,
        gwz_core::LsRequest {
            meta: target_meta,
            include_unmaterialized: None,
        },
        operation_id.clone(),
    )?;
    let members = listed.members.unwrap_or_default();

    // DR-3: `--dry-run` must not spawn. The plan is everything the run would have
    // done — the command, and the targets it would have run in, in order — and the
    // exit status is a clean success.
    if meta.dry_run.unwrap_or(false) {
        return planned_forall(meta, mode, command, &members, operation_id);
    }

    let selected = members.len();
    let request = ExecRequest {
        meta: meta.clone(),
        mode,
        command: command.to_vec(),
        members,
        continue_on_fail: continue_on_fail.then_some(true),
    };
    let root = root.to_string_lossy();
    let results = run_forall(&request, no_banner, root.as_ref(), interrupt);
    if interrupt.cancel().is_cancelled() {
        return Err(ModelError::new(
            ErrorCode::Cancelled,
            format!(
                "forall was interrupted after {} of {selected} target(s)",
                results.len()
            ),
        ));
    }

    let failures: Vec<String> = results
        .iter()
        .filter(|result| !is_success(result))
        .map(|result| result.id.clone())
        .collect();
    let aggregate = if failures.is_empty() {
        gwz_core::AggregateStatus::Ok
    } else {
        gwz_core::AggregateStatus::Failed
    };
    let summary = if failures.is_empty() {
        String::new()
    } else if results.len() < selected {
        format!(
            "{}/{} failed: {}; stopped by --abort-on-error, {} not run",
            failures.len(),
            results.len(),
            failures.join(", "),
            selected - results.len()
        )
    } else {
        format!(
            "{}/{} failed: {}",
            failures.len(),
            results.len(),
            failures.join(", ")
        )
    };
    let envelope = gwz_core::operation::response_envelope_for(
        meta,
        gwz_core::operation::ActionKind::Forall,
        operation_id,
        aggregate,
        Vec::new(),
    )?;
    Ok(crate::CliResponse {
        envelope,
        workspace_git_status: None,
        status_mode: None,
        listing: None,
        branch_repos: None,
        fetch_repos: None,
        merge_response: None,
        stash_bundles: None,
        local_family: None,
        summary: Some(summary),
    })
}

/// The `--dry-run` answer for `forall`: the command and the targets it would have run in,
/// rendered as the response summary, with nothing spawned.
fn planned_forall(
    meta: &gwz_core::RequestMeta,
    mode: ExecMode,
    command: &[String],
    members: &[MemberEntry],
    operation_id: String,
) -> Result<crate::CliResponse, gwz_core::model::ModelError> {
    let rendered = match mode {
        ExecMode::Shell => command.first().cloned().unwrap_or_default(),
        ExecMode::Argv => command.join(" "),
    };
    let mut summary = format!(
        "dry run: would run `{rendered}` in {} target(s); nothing was executed",
        members.len()
    );
    for member in members {
        summary.push_str(&format!("\n  {}", member.path));
    }
    let envelope = gwz_core::operation::response_envelope_for(
        meta,
        gwz_core::operation::ActionKind::Forall,
        operation_id,
        gwz_core::AggregateStatus::Accepted,
        Vec::new(),
    )?;
    Ok(crate::CliResponse {
        envelope,
        workspace_git_status: None,
        status_mode: None,
        listing: None,
        branch_repos: None,
        fetch_repos: None,
        merge_response: None,
        stash_bundles: None,
        local_family: None,
        summary: Some(summary),
    })
}

/// Compatibility helper for old direct unit tests. Runtime selector filtering is delegated to
/// `handle_ls` so @root and @sets stay core-owned.
#[cfg(test)]
pub(crate) fn filter_projects(
    members: Vec<MemberEntry>,
    projects: &[String],
) -> Result<Vec<MemberEntry>, gwz_core::model::ModelError> {
    if projects.is_empty() {
        return Ok(members);
    }
    let mut selected: Vec<MemberEntry> = Vec::new();
    for project in projects {
        match members
            .iter()
            .find(|member| &member.id == project || &member.path == project)
        {
            Some(member) if !selected.iter().any(|chosen| chosen.id == member.id) => {
                selected.push(member.clone());
            }
            Some(_) => {}
            None => {
                return Err(gwz_core::model::ModelError::new(
                    gwz_core::model::ErrorCode::MemberNotFound,
                    format!("unknown project '{project}' (not a member id or path)"),
                ));
            }
        }
    }
    Ok(selected)
}

/// Run `req.command` in each member: cwd = member abspath, with `GWZ_MEMBER_*`/`GWZ_ROOT` env and
/// (argv mode) `{@}` → member path. Child stdio is **inherited** (streamed live); a
/// `=== <path> ===` banner goes to **stderr** per member unless `no_banner`. Runs every member
/// unless `req.continue_on_fail` is false (`--abort-on-error`), which stops at the first failing
/// member. A Ctrl-C is the command's to act on, and stops the loop once the command has ended.
/// Returns one `ExecResult` per member actually run.
pub(crate) fn run_forall(
    req: &ExecRequest,
    no_banner: bool,
    root: &str,
    interrupt: &Interrupt,
) -> Vec<ExecResult> {
    let continue_on_fail = req.continue_on_fail.unwrap_or(false);
    let mut results = Vec::with_capacity(req.members.len());
    for member in &req.members {
        if !no_banner {
            eprintln!("=== {} ===", member.path);
        }
        let result = match run_one(req, member, root, interrupt) {
            // Interrupted before it started.
            Err(ProcessError::Stopped(_)) => break,
            Err(error) => spawn_failure(member, &error.source().unwrap_or(&error).to_string()),
            Ok(result) => result,
        };
        let failed = !is_success(&result);
        results.push(result);
        if interrupt.cancel().is_cancelled() || (failed && !continue_on_fail) {
            break;
        }
    }
    results
}

fn run_one(
    req: &ExecRequest,
    member: &MemberEntry,
    root: &str,
    interrupt: &Interrupt,
) -> Result<ExecResult, ProcessError> {
    let command = match req.mode {
        ExecMode::Argv => {
            // Substitute `{@}` → member path in each argv element.
            let mut args = req
                .command
                .iter()
                .map(|arg| arg.replace("{@}", &member.path));
            let Some(program) = args.next() else {
                return Ok(spawn_failure(member, "empty command"));
            };
            Program::new(program).args(args)
        }
        ExecMode::Shell => {
            let script = req.command.first().cloned().unwrap_or_default();
            let (program, flag) = if cfg!(windows) {
                ("cmd", "/C")
            } else {
                ("sh", "-c")
            };
            Program::new(program).arg(flag).arg(script)
        }
    };
    let waiting = interrupt.wait_out();
    let status = command
        .current_dir(&member.abspath)
        .env("GWZ_MEMBER_ID", &member.id)
        .env("GWZ_MEMBER_PATH", &member.path)
        .env("GWZ_MEMBER_ABSPATH", &member.abspath)
        .env("GWZ_ROOT", root)
        .env(
            "GWZ_TARGET_KIND",
            match member.target_kind {
                Some(gwz_core::TargetKind::Root) => "root",
                _ => "member",
            },
        )
        .hand_over(&waiting.call)?;
    waiting.ended(status);
    Ok(ExecResult {
        id: member.id.clone(),
        path: member.path.clone(),
        exit_code: status.code().map(i64::from),
        signal: signal_of(&status),
        spawn_error: None,
    })
}

fn spawn_failure(member: &MemberEntry, message: &str) -> ExecResult {
    ExecResult {
        id: member.id.clone(),
        path: member.path.clone(),
        exit_code: None,
        signal: None,
        spawn_error: Some(message.to_owned()),
    }
}

fn signal_of(status: &ExitStatus) -> Option<i64> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal().map(i64::from)
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

/// A member succeeded iff it exited 0, with no signal and no spawn failure.
pub(crate) fn is_success(result: &ExecResult) -> bool {
    result.spawn_error.is_none() && result.signal.is_none() && result.exit_code == Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str, path: &str) -> MemberEntry {
        MemberEntry {
            id: id.to_owned(),
            path: path.to_owned(),
            abspath: std::env::temp_dir().to_string_lossy().into_owned(),
            materialized: true,
            target_kind: Some(gwz_core::TargetKind::Member),
            note: None,
        }
    }

    fn request(
        mode: ExecMode,
        command: &[&str],
        members: Vec<MemberEntry>,
        continue_on_fail: bool,
    ) -> ExecRequest {
        ExecRequest {
            meta: gwz_core::RequestMeta::default(),
            mode,
            command: command.iter().map(|arg| arg.to_string()).collect(),
            members,
            continue_on_fail: continue_on_fail.then_some(true),
        }
    }

    #[cfg(windows)]
    fn substitution_command() -> Vec<&'static str> {
        vec![
            "cmd",
            "/C",
            r#"if "{@}"=="repos/app" (exit /B 0) else (exit /B 1)"#,
        ]
    }

    #[cfg(not(windows))]
    fn substitution_command() -> Vec<&'static str> {
        vec!["test", "{@}", "=", "repos/app"]
    }

    #[cfg(windows)]
    fn member_env_script() -> &'static str {
        r#"if "%GWZ_MEMBER_PATH%"=="repos/app" if "%GWZ_MEMBER_ID%"=="mem_app" if "%GWZ_ROOT%"=="/root" exit /B 0 & exit /B 1"#
    }

    #[cfg(not(windows))]
    fn member_env_script() -> &'static str {
        r#"[ "$GWZ_MEMBER_PATH" = "repos/app" ] && [ "$GWZ_MEMBER_ID" = "mem_app" ] && [ "$GWZ_ROOT" = "/root" ]"#
    }

    #[cfg(windows)]
    fn failure_command() -> Vec<&'static str> {
        vec!["cmd", "/C", "exit /B 1"]
    }

    #[cfg(not(windows))]
    fn failure_command() -> Vec<&'static str> {
        vec!["false"]
    }

    #[test]
    fn argv_substitutes_at_token() {
        // The child checks its argv, proving `{@}` is replaced with the member path.
        let results = run_forall(
            &request(
                ExecMode::Argv,
                &substitution_command(),
                vec![member("mem_app", "repos/app")],
                false,
            ),
            true,
            "/root",
            &Interrupt::default(),
        );
        assert_eq!(results[0].exit_code, Some(0));
        assert!(is_success(&results[0]));
    }

    #[test]
    fn shell_sees_member_env() {
        let results = run_forall(
            &request(
                ExecMode::Shell,
                &[member_env_script()],
                vec![member("mem_app", "repos/app")],
                false,
            ),
            true,
            "/root",
            &Interrupt::default(),
        );
        assert_eq!(
            results[0].exit_code,
            Some(0),
            "GWZ_MEMBER_* / GWZ_ROOT are exported"
        );
    }

    #[test]
    fn spawn_failure_is_recorded() {
        let results = run_forall(
            &request(
                ExecMode::Argv,
                &["definitely-not-a-real-binary-zzz"],
                vec![member("mem_app", "repos/app")],
                false,
            ),
            true,
            "/root",
            &Interrupt::default(),
        );
        assert!(results[0].spawn_error.is_some());
        assert_eq!(results[0].exit_code, None);
        assert!(!is_success(&results[0]));
    }

    #[test]
    fn non_zero_exit_is_a_failure() {
        let results = run_forall(
            &request(
                ExecMode::Argv,
                &failure_command(),
                vec![member("mem_app", "repos/app")],
                false,
            ),
            true,
            "/root",
            &Interrupt::default(),
        );
        assert_eq!(results[0].exit_code, Some(1));
        assert!(!is_success(&results[0]));
    }

    #[test]
    fn filter_projects_matches_id_or_path_and_errors_on_unknown() {
        let members = vec![
            member("mem_app", "repos/app"),
            member("mem_lib", "repos/lib"),
        ];
        assert_eq!(
            filter_projects(members.clone(), &[]).unwrap().len(),
            2,
            "empty = all"
        );
        let by_id = filter_projects(members.clone(), &["mem_app".to_owned()]).unwrap();
        assert_eq!(by_id.len(), 1);
        assert_eq!(by_id[0].id, "mem_app");
        let by_path = filter_projects(members.clone(), &["repos/lib".to_owned()]).unwrap();
        assert_eq!(by_path[0].id, "mem_lib", "matched by path");
        assert!(
            filter_projects(members, &["nope".to_owned()]).is_err(),
            "unknown project errors"
        );
    }

    #[test]
    fn stops_at_first_failure_unless_continue() {
        let two = || vec![member("mem_a", "a"), member("mem_b", "b")];
        // First member exits 1; default stops after one result.
        let stopped = run_forall(
            &request(ExecMode::Argv, &failure_command(), two(), false),
            true,
            "/root",
            &Interrupt::default(),
        );
        assert_eq!(stopped.len(), 1, "stopped at the first failure");
        // continue_on_fail runs the rest.
        let all = run_forall(
            &request(ExecMode::Argv, &failure_command(), two(), true),
            true,
            "/root",
            &Interrupt::default(),
        );
        assert_eq!(all.len(), 2, "continue_on_fail runs every member");
    }
}
