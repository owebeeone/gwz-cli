use crate::*;

// Default coalescing for member_progress events: at most one per member per
// 100 ms. Set as a request option so a driver can tune or disable it (0).
pub(crate) const DEFAULT_PROGRESS_MIN_INTERVAL_MS: i64 = 100;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CliInvocation {
    pub(crate) request: CliRequest,
    pub(crate) output: OutputMode,
    pub(crate) verbose: bool,
    pub(crate) start_dir: std::path::PathBuf,
    /// Where the core runs, if the command line says so.
    pub(crate) core_process: Option<gwz_core::git::CoreProcess>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CliRequest {
    RemoteIdentity(gwz_core::RemoteIdentityRequest),
    CreateWorkspace(gwz_core::CreateWorkspaceRequest),
    UpdateBootstrap {
        meta: gwz_core::RequestMeta,
        commit: bool,
    },
    CloneWorkspace {
        meta: gwz_core::RequestMeta,
        url: String,
        target: String,
    },
    /// `gwz local clone <name> [dest]`: a second working copy of this
    /// workspace on the same machine, registered in the local clone family.
    CloneLocalWorkspace(gwz_core::CloneLocalWorkspaceRequest),
    /// `gwz local list | dispose | disband`.
    LocalFamily(gwz_core::LocalFamilyRequest),
    InitFromSources(gwz_core::InitFromSourcesRequest),
    AddExistingRepo(gwz_core::AddExistingRepoRequest),
    CreateRepo(gwz_core::CreateRepoRequest),
    RepoSync(gwz_core::RepoSyncRequest),
    CloneRepoMember(gwz_core::CloneRepoMemberRequest),
    DetachRepoMember(gwz_core::DetachRepoMemberRequest),
    AttachRepoMember(gwz_core::AttachRepoMemberRequest),
    Materialize(gwz_core::MaterializeRequest),
    Status(gwz_core::StatusRequest),
    Ls {
        request: gwz_core::LsRequest,
        local: bool,
    },
    Forall {
        meta: gwz_core::RequestMeta,
        projects: Vec<String>,
        mode: gwz_core::ExecMode,
        command: Vec<String>,
        continue_on_fail: bool,
        no_banner: bool,
    },
    Snapshot(gwz_core::SnapshotRequest),
    Tag(gwz_core::TagRequest),
    Branch(gwz_core::BranchRequest),
    Merge(gwz_core::MergeRequest),
    Stash(gwz_core::StashRequest),
    PullHead(gwz_core::PullHeadRequest),
    PullSnapshot(gwz_core::PullSnapshotRequest),
    Push(gwz_core::PushRequest),
    /// `gwz fetch`: contact every selected repository's remote and report
    /// what moved. Integrates nothing.
    Fetch(gwz_core::FetchRequest),
    Capture(gwz_core::CaptureRequest),
    Commit(gwz_core::CommitRequest),
    Stage(gwz_core::StageRequest),
    ListSnapshots(gwz_core::ListSnapshotsRequest),
    /// Diff is special: it streams patch bytes and owns its own exit code rather
    /// than returning a rendered response envelope. Boxed to keep the enum small.
    Diff(Box<DiffInvocation>),
    /// Log owns a finite output spool and an EPIPE-aware no-pager lifecycle.
    Log(Box<LogInvocation>),
    /// `gwz hook claude-code ...`: the hook owns its stdin, its single line
    /// of stdout and its exit code, so it never flows through the response
    /// renderer either.
    Hook(HookInvocation),
    /// `gwz claude-code setup`: writes another program's settings file.
    ClaudeCodeSetup(crate::hook::setup::SetupRequest),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OutputMode {
    Human,
    Json,
    Jsonl,
    Porcelain,
}

/// A short verb for the progress line, derived from the request kind. Only the
/// I/O-bound operations emit member events, so only those labels are ever seen.
pub(crate) fn operation_label(request: &CliRequest) -> &'static str {
    match request {
        CliRequest::CloneWorkspace { .. } => "cloning",
        CliRequest::CloneLocalWorkspace(_) => "cloning",
        CliRequest::CloneRepoMember(_) => "cloning",
        CliRequest::Materialize(_) => "materializing",
        CliRequest::InitFromSources(_) => "initializing",
        CliRequest::UpdateBootstrap { .. } => "updating",
        CliRequest::PullSnapshot(_) => "pulling",
        CliRequest::Fetch(_) => "fetching",
        _ => "working",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CliError {
    pub(crate) message: String,
    pub(crate) code: Option<gwz_core::model::ErrorCode>,
    pub(crate) member_id: Option<String>,
    pub(crate) member_path: Option<String>,
    pub(crate) target_kind: Option<String>,
    pub(crate) record_context: Option<Box<gwz_core::MergeRecordCompatibilityContext>>,
    pub(crate) response_meta: Option<Box<gwz_core::ResponseMeta>>,
}
impl Eq for CliError {}

impl CliError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: None,
            member_id: None,
            member_path: None,
            target_kind: None,
            record_context: None,
            response_meta: None,
        }
    }

    /// A rejected-request error carrying the `InvalidRequest` code, so `--json`/
    /// `--jsonl` render it structured (used by the diff argument parser to reject
    /// unsupported git options per D0).
    pub(crate) fn invalid_request(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: Some(gwz_core::model::ErrorCode::InvalidRequest),
            member_id: None,
            member_path: None,
            target_kind: None,
            record_context: None,
            response_meta: None,
        }
    }

    /// Preserve a gwz-core error's code (so `--json`/`--jsonl` can emit it
    /// structured) alongside its message.
    pub(crate) fn from_model(error: gwz_core::model::ModelError) -> Self {
        let target_kind = if error.member_id.as_deref() == Some("@root")
            && error.member_path.as_deref() == Some(".")
        {
            Some("Root".to_owned())
        } else if error.member_id.is_some() || error.member_path.is_some() {
            Some("Member".to_owned())
        } else {
            None
        };
        Self {
            message: error.message,
            code: Some(error.code),
            member_id: error.member_id,
            member_path: error.member_path,
            target_kind,
            record_context: error.record_context,
            response_meta: error.response_meta,
        }
    }

    /// Human rendering: prefix with the error code when present, matching
    /// gwz-core's `ModelError` Display.
    pub(crate) fn human_message(&self) -> String {
        self.human_message_with_transport(false)
    }

    pub(crate) fn human_message_with_transport(&self, show_transport: bool) -> String {
        let mut message = match self.code {
            Some(code) => format!("{code:?}: {}", self.message),
            None => self.message.clone(),
        };
        if show_transport && let Some(meta) = &self.response_meta {
            for line in transport_human_lines(meta.transport.as_deref().unwrap_or_default()) {
                message.push('\n');
                message.push_str(&line);
            }
        }
        message
    }
}

/// The workspace-relative logical cwd (AD10): the physical cwd expressed relative
/// to the workspace root, so path operands resolve remote-safely. `None` means
/// the caller is outside the workspace and must retain its absolute base.
pub(crate) fn workspace_relative_cwd(
    workspace_root: &str,
    current_dir: &std::path::Path,
) -> Option<String> {
    let root = std::path::Path::new(workspace_root);
    // Canonicalize both sides where possible so `..`/symlinks compare correctly;
    // fall back to the raw paths if canonicalization fails (e.g. non-existent).
    let root_abs = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let cwd_abs = std::fs::canonicalize(current_dir).unwrap_or_else(|_| current_dir.to_path_buf());
    match cwd_abs.strip_prefix(&root_abs) {
        // A relative form that is not valid Unicode cannot be sent exactly; the
        // caller then keeps its absolute base, which is sent exactly or refused.
        Ok(rel) => rel.to_str().map(|text| text.replace('\\', "/")),
        Err(_) => None,
    }
}
