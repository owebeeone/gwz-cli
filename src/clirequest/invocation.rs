use crate::*;

use super::*;

impl Cli {
    pub(crate) fn validate(&self) -> Result<(), CliError> {
        if self.global.json && self.global.jsonl {
            return Err(CliError::new("--json and --jsonl are mutually exclusive"));
        }
        if let CommandArgs::Status(status) = &self.command {
            status.validate(&self.global)?;
        }
        // The URL clone keeps its own refusal. A local clone (`gwz local
        // clone`) is a family operation: core owns whether `dry_run` is
        // servable there (it refuses it today, before any allocation), and the
        // Python driver already passes it through, so the driver must not
        // answer ahead of core.
        if matches!(&self.command, CommandArgs::Clone(_)) && self.global.dry_run {
            return Err(CliError::new("--dry-run is not supported for clone"));
        }
        Ok(())
    }

    pub(crate) fn output_mode(&self) -> OutputMode {
        if matches!(&self.command, CommandArgs::Status(status) if status.porcelain) {
            OutputMode::Porcelain
        } else if self.global.json {
            OutputMode::Json
        } else if self.global.jsonl {
            OutputMode::Jsonl
        } else {
            OutputMode::Human
        }
    }

    pub(crate) fn request_meta(
        &self,
        request_id: &str,
        caller_cwd: &std::path::Path,
    ) -> Result<gwz_core::RequestMeta, CliError> {
        let workspace = self
            .global
            .root
            .as_deref()
            .map(|root| {
                gwz_core::workspace_ops::resolve_invocation_path(caller_cwd, root).and_then(
                    |root| {
                        Ok(gwz_core::WorkspaceRef {
                            root: Some(gwz_core::workspace_ops::path_text(
                                &root,
                                "workspace root",
                            )?),
                            workspace_id: None,
                        })
                    },
                )
            })
            .transpose()
            .map_err(CliError::from_model)?;
        Ok(gwz_core::RequestMeta {
            request_id: request_id.to_owned(),
            schema_version: "gwz.protocol/v0".to_owned(),
            workspace,
            selection: self.selection(),
            policy: self.policy(),
            dry_run: self.global.dry_run.then_some(true),
            transport: (self.global.identity.is_some()
                || !self.global.remote_identities.is_empty())
            .then(|| gwz_core::TransportOptions {
                default_identity: self.global.identity.clone(),
                remote_identities: self.global.remote_identities.clone(),
                url_scheme: None,
            }),
            invocation: Some(gwz_core::InvocationContext {
                caller_cwd: gwz_core::workspace_ops::path_text(caller_cwd, "working directory")
                    .map_err(CliError::from_model)?,
            }),
            ..Default::default()
        })
    }

    pub(crate) fn selection(&self) -> Option<gwz_core::Selection> {
        let mut targets = Vec::new();
        if self.global.all {
            targets.push("@all".to_owned());
        }
        targets.extend(self.global.targets.clone());
        targets.extend(self.global.members.clone());
        targets.extend(self.global.paths.clone());

        let mut exclude_targets = self.global.exclude_targets.clone();
        exclude_targets.extend(self.global.exclude_members.clone());
        exclude_targets.extend(self.global.exclude_paths.clone());

        if !targets.is_empty() || !exclude_targets.is_empty() {
            Some(gwz_core::Selection {
                targets,
                exclude_targets,
                ..Default::default()
            })
        } else {
            None
        }
    }

    pub(crate) fn policy(&self) -> Option<gwz_core::OperationPolicy> {
        Some(gwz_core::OperationPolicy {
            partial: self
                .global
                .partial
                .then_some(gwz_core::PartialBehavior::Partial),
            destructive: self
                .global
                .force
                .then_some(gwz_core::DestructiveBehavior::Allow),
            sync: self.global.sync.map(Into::into),
            remote: self.global.remote.clone(),
            concurrency: self.global.jobs,
            max_connections_per_host: self.global.max_per_host,
            progress_min_interval_ms: Some(
                self.global
                    .progress_interval
                    .unwrap_or(DEFAULT_PROGRESS_MIN_INTERVAL_MS),
            ),
            ..Default::default()
        })
    }

    pub(crate) fn command_request(
        &self,
        meta: gwz_core::RequestMeta,
        workspace_root: String,
        current_dir: &std::path::Path,
    ) -> Result<CliRequest, CliError> {
        match &self.command {
            CommandArgs::Auth {
                command:
                    AuthCommandArgs::Identity {
                        remote_name,
                        key_path,
                        unset,
                    },
            } => Ok(CliRequest::RemoteIdentity(
                gwz_core::RemoteIdentityRequest {
                    meta,
                    remote: remote_name.clone(),
                    private_key_path: key_path.clone(),
                    op: if *unset {
                        gwz_core::RemoteIdentityOp::Unset
                    } else if key_path.is_some() {
                        gwz_core::RemoteIdentityOp::Set
                    } else {
                        gwz_core::RemoteIdentityOp::Get
                    },
                },
            )),
            CommandArgs::Hook(args) => args.request(),
            CommandArgs::Init(args) => args.request(
                meta,
                workspace_root,
                self.global.root.is_some(),
                current_dir,
            ),
            CommandArgs::Clone(args) => args.request(meta),
            CommandArgs::Add(args) => args.request(meta, current_dir),
            CommandArgs::Repo(args) => args.request(meta),
            CommandArgs::Status(args) => args.request(meta),
            CommandArgs::Ls(args) => args.request(meta),
            CommandArgs::Forall(args) => {
                if self.global.json || self.global.jsonl {
                    return Err(CliError::new("forall does not support --json/--jsonl"));
                }
                if self.global.partial && args.abort_on_error {
                    return Err(CliError::new(
                        "--partial and --abort-on-error cannot be combined",
                    ));
                }
                let (mode, command) = match (&args.command_string, args.command.is_empty()) {
                    (Some(script), true) => (gwz_core::ExecMode::Shell, vec![script.clone()]),
                    (None, false) => (gwz_core::ExecMode::Argv, args.command.clone()),
                    (Some(_), false) => {
                        return Err(CliError::new(
                            "use either `-c <string>` or `-- <cmd>`, not both",
                        ));
                    }
                    (None, true) => {
                        return Err(CliError::new(
                            "no command (use `-- <cmd>` or `-c <string>`)",
                        ));
                    }
                };
                Ok(CliRequest::Forall {
                    meta,
                    projects: args.projects.clone(),
                    mode,
                    command,
                    continue_on_fail: !args.abort_on_error,
                    no_banner: args.no_banner,
                })
            }
            CommandArgs::Snapshot(args) => match args.name.clone() {
                Some(name) if !args.list => Ok(CliRequest::Snapshot(gwz_core::SnapshotRequest {
                    meta,
                    snapshot_id: name,
                    source: args.source(),
                })),
                _ if args.branch.is_some() => Err(CliError::new(
                    "--branch requires a snapshot name and cannot be combined with --list",
                )),
                _ => Ok(CliRequest::ListSnapshots(gwz_core::ListSnapshotsRequest {
                    meta,
                })),
            },
            CommandArgs::Tag(args) => {
                let op = if args.push {
                    gwz_core::TagOp::Push
                } else if args.fetch {
                    gwz_core::TagOp::Fetch
                } else if args.delete {
                    gwz_core::TagOp::Delete
                } else if args.list || args.name.is_none() {
                    gwz_core::TagOp::List
                } else {
                    gwz_core::TagOp::Create
                };
                Ok(CliRequest::Tag(gwz_core::TagRequest {
                    meta,
                    op,
                    name: args.name.clone(),
                    message: args.message.clone(),
                    signed: args.signed.then_some(true),
                    remote: self.global.remote.clone(),
                    all: None,
                }))
            }
            CommandArgs::Branch(args) => args.request(if args.merge.is_some() {
                self.merge_meta(meta)
            } else {
                meta
            }),
            CommandArgs::Merge(args) => {
                // Design §6: on merge the global `--remote` names a family
                // member, not a Git remote. The engine rejects a request that
                // still carries `policy.remote`, so the token MOVES from the
                // policy into the selector rather than being copied.
                let local_source_name = self.global.remote.clone();
                let mut meta = self.merge_meta(meta);
                if local_source_name.is_some()
                    && let Some(policy) = &mut meta.policy
                {
                    policy.remote = None;
                }
                args.request(meta, local_source_name)
            }
            // `--force` on `local dispose` is the existing global switch; the
            // hazards it authorizes are this command's operands (design §5.2).
            CommandArgs::Local(args) => args.request(meta, self.global.force),
            CommandArgs::Stash(args) => args.request(meta),
            CommandArgs::Materialize(args) => args.request(meta),
            CommandArgs::Pull(args) => args.request(meta),
            // Design §7 (operator ruling 2026-09-06, §11 item 20): the push
            // token is encoded ONCE, in `PushRequest.remote`, so it MOVES out
            // of the policy rather than being copied and both drivers send
            // the same bytes. Core reads the request field first and still
            // honours a policy-only token from an older caller, so this
            // decides what is sent, not what core binds.
            CommandArgs::Push(args) => {
                let mut meta = meta;
                if let Some(policy) = &mut meta.policy {
                    policy.remote = None;
                }
                Ok(CliRequest::Push(gwz_core::PushRequest {
                    remote: self.global.remote.clone(),
                    refspec: None,
                    remote_check: args.remote_check(),
                    meta,
                }))
            }
            // Unlike push, the remote token is NOT moved out of the policy:
            // `FetchRequest` has no `remote` field (GwzFetchPlan.md D4/§2.3),
            // so `--remote` rides in `meta.policy.remote` exactly as it does
            // under `gwz pull`, and core resolves it there.
            CommandArgs::Fetch => Ok(CliRequest::Fetch(gwz_core::FetchRequest { meta })),
            CommandArgs::Capture => Ok(CliRequest::Capture(gwz_core::CaptureRequest { meta })),
            CommandArgs::Commit(args) => {
                // DR-5 fold (review P2-1): `--all` is the `@all` selector under every verb,
                // but a hand used to `git commit --all` expects `-a`; say so once, on stderr,
                // in human mode, so the changed meaning is never silent.
                if self.global.all && matches!(self.output_mode(), OutputMode::Human) {
                    eprintln!(
                        "gwz: note: --all selects every workspace target; to stage tracked modifications first, use -a"
                    );
                }
                args.request(meta)
            }
            CommandArgs::Diff(args) => {
                let workspace_cwd = workspace_relative_cwd(&workspace_root, current_dir);
                args.request(meta, workspace_cwd)
            }
            CommandArgs::Log(args) => {
                let workspace_cwd = workspace_relative_cwd(&workspace_root, current_dir);
                args.request(meta, workspace_cwd)
            }
        }
    }

    fn merge_meta(&self, mut meta: gwz_core::RequestMeta) -> gwz_core::RequestMeta {
        if self.global.progress_interval.is_none()
            && let Some(policy) = &mut meta.policy
        {
            policy.progress_min_interval_ms = None;
        }
        meta
    }
}
