use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::*;

pub(crate) fn build_info() -> &'static str {
    static VALUE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VALUE
        .get_or_init(|| {
            format!(
                "{}\ncli: {}\ncore {}: {}",
                env!("CARGO_PKG_VERSION"),
                env!("GWZ_BUILD_PROVENANCE"),
                gwz_core::VERSION,
                gwz_core::BUILD_PROVENANCE
            )
        })
        .as_str()
}

#[cfg(test)]
pub(crate) fn usage_text() -> String {
    <Cli as clap::CommandFactory>::command()
        .render_long_help()
        .to_string()
}

#[derive(Clone, Debug, Parser)]
#[command(
    name = "gwz",
    version,
    about = "Manage GWZ multi-repository workspaces",
    long_about = CLI_LONG,
    after_long_help = CLI_AFTER,
    override_help = crate::help::ROOT_HELP,
    arg_required_else_help = true,
    subcommand_required = true
)]
pub(crate) struct Cli {
    #[command(flatten, next_help_heading = "Global Options")]
    pub(crate) global: GlobalArgs,

    #[command(subcommand)]
    pub(crate) command: CommandArgs,
}

#[derive(Clone, Debug, Default, Args)]
pub(crate) struct GlobalArgs {
    #[arg(
        long,
        global = true,
        value_name = "PATH",
        help = "Use only this SSH private-key file; no agent fallback"
    )]
    pub(crate) identity: Option<String>,

    #[arg(long = "remote-identity", global = true, value_name = "NAME=PATH", value_parser = parse_remote_identity,
        help = "Override SSH identity for this remote name across selected repositories; repeatable")]
    pub(crate) remote_identities: Vec<gwz_core::RemoteSshIdentity>,
    #[arg(
        long,
        global = true,
        value_name = "path",
        help = "Workspace root (does not change operand base)",
        long_help = "Workspace root. Defaults to the current directory when not supplied. This selects the workspace for the operation; it does not change the base directory for relative operands. Relative paths remain relative to the directory where gwz was invoked."
    )]
    pub(crate) root: Option<String>,

    #[arg(
        long = "target",
        global = true,
        value_name = "selector",
        help = "Select repositories (does not change operand base)",
        long_help = "Select repositories such as `@root`, `@all`, a member id, or a member path. This limits which repositories participate; it does not change the base directory for relative operands. May be supplied more than once."
    )]
    pub(crate) targets: Vec<String>,

    #[arg(
        long = "no-target",
        global = true,
        value_name = "selector",
        help = "Exclude a workspace target",
        long_help = "Exclude a workspace target after includes are expanded. May be supplied more than once."
    )]
    pub(crate) exclude_targets: Vec<String>,

    #[arg(
        long = "member",
        global = true,
        value_name = "selector",
        help = "Compatibility alias for --target",
        long_help = "Compatibility alias for `--target`. Selects a workspace target by selector and may be supplied more than once."
    )]
    pub(crate) members: Vec<String>,

    #[arg(
        long = "no-member",
        global = true,
        value_name = "selector",
        help = "Compatibility alias for --no-target",
        long_help = "Compatibility alias for `--no-target`. Excludes a workspace target and may be supplied more than once."
    )]
    pub(crate) exclude_members: Vec<String>,

    #[arg(
        long = "member-path",
        global = true,
        value_name = "member-path",
        help = "Select a workspace target by member path",
        long_help = "Compatibility path selector. Selects a workspace target by member path and may be supplied more than once."
    )]
    pub(crate) paths: Vec<String>,

    #[arg(
        long = "no-member-path",
        global = true,
        value_name = "member-path",
        help = "Exclude a workspace target by member path",
        long_help = "Compatibility path exclusion. Excludes a workspace target by member path and may be supplied more than once."
    )]
    pub(crate) exclude_paths: Vec<String>,

    #[arg(
        long,
        global = true,
        help = "Select all workspace targets",
        long_help = "Select all workspace targets (`@all`). May be combined with target exclusions."
    )]
    pub(crate) all: bool,

    #[arg(
        long,
        global = true,
        help = "Plan the operation without mutating state",
        long_help = "Plan the operation without mutating workspace metadata or member repositories."
    )]
    pub(crate) dry_run: bool,

    #[arg(
        long,
        global = true,
        help = "Allow operations to complete partially",
        long_help = "Allow operations to complete for members that can proceed even when another selected member fails."
    )]
    pub(crate) partial: bool,

    #[arg(
        long,
        global = true,
        help = "Allow destructive behavior when required",
        long_help = "Allow destructive behavior when required. GWZ refuses destructive changes unless this is explicit."
    )]
    pub(crate) force: bool,

    #[arg(
        long,
        global = true,
        value_enum,
        value_name = "mode",
        help = "Select workspace sync behavior",
        long_help = "Select workspace sync behavior. The default policy is fast-forward only."
    )]
    pub(crate) sync: Option<SyncArg>,

    #[arg(
        long,
        global = true,
        value_name = "name",
        help = "Select the git remote name",
        long_help = "Select the git remote name used by operations that contact remotes. On `fetch` it selects the remote each selected repository contacts. On `pull` and `push` a ready local clone family name binds to that workspace instead; on `merge` the name is family-only (`gwz merge --remote <name> [<ref>]`)."
    )]
    pub(crate) remote: Option<String>,

    #[arg(
        long,
        global = true,
        value_name = "n",
        value_parser = parse_positive_i64,
        help = "Global ceiling on concurrent member operations (default 50)",
        long_help = "Global ceiling on the total number of member repositories processed concurrently across all hosts. Defaults to 50. Per-host concurrency is bounded separately by --max-per-host."
    )]
    pub(crate) jobs: Option<i64>,

    #[arg(
        long = "max-per-host",
        global = true,
        value_name = "n",
        value_parser = parse_positive_i64,
        help = "Max concurrent connections to any one host (default 32)",
        long_help = "Maximum concurrent network operations against a single remote host, so a host is not overloaded. Members whose host cannot be parsed (e.g. local paths) are bounded only by --jobs. Defaults to 32."
    )]
    pub(crate) max_per_host: Option<i64>,

    #[arg(
        long = "progress-interval",
        global = true,
        value_name = "ms",
        value_parser = parse_non_negative_i64,
        help = "Min milliseconds between progress events per repo (0 = every update)",
        long_help = "Minimum milliseconds between member progress events per repository. Coalesces high-frequency Git transfer updates; 0 emits every update. Defaults to 100."
    )]
    pub(crate) progress_interval: Option<i64>,

    #[arg(
        long,
        global = true,
        help = "Render one JSON response",
        long_help = "Render one structured JSON response for the operation."
    )]
    pub(crate) json: bool,

    #[arg(
        long,
        global = true,
        help = "Render newline-delimited JSON events",
        long_help = "Render newline-delimited JSON records for streaming operation consumers."
    )]
    pub(crate) jsonl: bool,

    #[arg(
        long,
        global = true,
        help = "Show transport authentication diagnostics",
        long_help = "Show one line for each remote that was contacted: how it was signed in to and, over SSH, how many connections were opened and used again, and where the time went. JSON has the first part always, and the second, for each call, with this option."
    )]
    pub(crate) verbose: bool,

    #[arg(
        long = "ssh-timeout",
        global = true,
        value_name = "secs",
        value_parser = parse_non_negative_i64,
        help = "Abort a stalled SSH/network read after N seconds (0 = no timeout, default 9)",
        long_help = "Maximum seconds to wait on a stalled SSH/network read before failing. Without a limit a host that does not answer would hang the command forever. 0 disables the timeout, for the host only: an SSH agent always has 2 minutes for an answer, and a credential helper 5. Over HTTPS and HTTP, connecting always ends after 60 seconds and signing in after 5 minutes. Defaults to 9."
    )]
    pub(crate) ssh_timeout: Option<i64>,

    #[arg(
        long = "core-process",
        global = true,
        value_enum,
        value_name = "where",
        help = "Run the core of gwz `inside` this process (default) or in a `child` process",
        long_help = "Where the part of gwz runs that works on your repositories and holds no credentials, in a command that reaches remotes: `inside` this process, or in a `child` process, which then gets from remotes only what the command needs. Any other command ignores this option and runs in one process. In a `child`, a command that clones reaches only hosts that you or the workspace have named before, unless the setting `core.cloneHosts` is `any`. The setting `core.process` in `~/.gwz.conf/config` is the default, and is `inside` unless you change it."
    )]
    pub(crate) core_process: Option<CoreProcessArg>,
}

fn parse_remote_identity(value: &str) -> Result<gwz_core::RemoteSshIdentity, String> {
    let (remote, path) = value
        .split_once('=')
        .ok_or("expected NAME=PATH for --remote-identity")?;
    Ok(gwz_core::RemoteSshIdentity {
        remote: remote.into(),
        private_key_path: path.into(),
    })
}

#[derive(Clone, Debug, Subcommand)]
pub(crate) enum CommandArgs {
    #[command(about = "Manage local SSH identity configuration")]
    Auth {
        #[command(subcommand)]
        command: AuthCommandArgs,
    },
    #[command(
        about = "Stage file contents across workspace repos (multi-repo git add)",
        long_about = STAGE_LONG,
        after_long_help = STAGE_AFTER
    )]
    Add(StageArgs),
    #[command(
        about = "Manage git branches across workspace members",
        long_about = BRANCH_LONG,
        after_long_help = BRANCH_AFTER
    )]
    Branch(BranchArgs),
    #[command(about = "Record the live worktree state into the lock (no mutation)")]
    Capture,
    #[command(
        about = "Clone a workspace from a URL and materialize its members",
        long_about = CLONE_LONG,
        after_long_help = CLONE_AFTER,
        override_usage = "gwz clone <url> [directory]"
    )]
    Clone(CloneArgs),
    #[command(
        about = "Commit staged changes across the selected targets (root included only when selected; default selection includes the root and every member)"
    )]
    Commit(CommitArgs),
    #[command(
        about = "Show workspace changes as one unified diff (multi-repo git diff)",
        long_about = DIFF_LONG,
        after_long_help = DIFF_AFTER
    )]
    Diff(DiffArgs),
    #[command(
        about = "Fetch every selected repository's remote and report what moved (no integration)",
        long_about = FETCH_LONG,
        after_long_help = FETCH_AFTER
    )]
    Fetch,
    #[command(
        about = "Run a command in selected workspace targets: gwz forall [projects…] -- <cmd>  |  -c <string>"
    )]
    Forall(ForallArgs),
    #[command(
        about = "Serve another tool's hooks for the workspace a session starts in",
        long_about = HOOK_LONG
    )]
    Hook(HookArgs),
    #[command(
        about = "Create a workspace or initialize one from source URLs",
        long_about = INIT_LONG,
        after_long_help = INIT_AFTER
    )]
    Init(InitArgs),
    #[command(
        about = "Create, inspect and retire the local clone family",
        long_about = LOCAL_LONG,
        after_long_help = LOCAL_AFTER
    )]
    Local(LocalArgs),
    #[command(about = "List workspace targets (id, path; absolute or --local)")]
    Ls(LsArgs),
    #[command(
        about = "Show unified commit history across workspace repositories",
        long_about = LOG_LONG,
        after_long_help = LOG_AFTER
    )]
    Log(LogArgs),
    #[command(
        about = "Materialize workspace members to a target",
        long_about = MATERIALIZE_LONG,
        after_long_help = MATERIALIZE_AFTER
    )]
    Materialize(MaterializeArgs),
    #[command(
        about = "Merge a source ref across selected workspace repositories",
        override_usage = "gwz merge [source] [--dry-run] [--ff-only] [--no-ff] [--filesystem-strict] [-m <message>]\n       gwz merge --remote <name> [<ref>] [--wait <secs>]\n       gwz merge --status [merge-id]\n       gwz merge --continue\n       gwz merge --abort [--preserve]\n       gwz merge --gc [merge-id]"
    )]
    Merge(MergeArgs),
    #[command(
        about = "Update workspace members to an explicit target",
        long_about = PULL_LONG,
        after_long_help = PULL_AFTER
    )]
    Pull(PullArgs),
    #[command(
        about = "Push workspace target refs",
        long_about = PUSH_LONG,
        after_long_help = PUSH_AFTER
    )]
    Push(PushArgs),
    #[command(
        about = "Manage workspace repository members",
        long_about = REPO_LONG,
        after_long_help = REPO_AFTER
    )]
    Repo(RepoArgs),
    #[command(
        about = "Record the current workspace selection",
        long_about = SNAPSHOT_LONG,
        after_long_help = SNAPSHOT_AFTER
    )]
    Snapshot(SnapshotArgs),
    #[command(
        about = "Manage coordinated git stashes across workspace members",
        long_about = STASH_LONG,
        after_long_help = STASH_AFTER
    )]
    Stash(StashArgs),
    #[command(
        about = "Show workspace git status",
        long_about = STATUS_LONG,
        after_long_help = STATUS_AFTER
    )]
    Status(StatusArgs),
    #[command(
        about = "Manage git tags across workspace repos (create/list/delete)",
        long_about = TAG_LONG,
        after_long_help = TAG_AFTER
    )]
    Tag(TagArgs),
}

impl CommandArgs {
    /// Whether it is for reaching remotes, so that a connection can be got ready for.
    pub(crate) fn is_about_remotes(&self) -> bool {
        matches!(
            self,
            Self::Clone(_) | Self::Fetch | Self::Pull(_) | Self::Push(_)
        )
    }
}

#[derive(Clone, Debug, Subcommand)]
pub(crate) enum AuthCommandArgs {
    #[command(about = "Read or change a remote's local key path for selected repositories")]
    Identity {
        #[arg(value_name = "REMOTE")]
        remote_name: String,
        #[arg(long = "set", value_name = "PATH", conflicts_with = "unset")]
        key_path: Option<String>,
        #[arg(long)]
        unset: bool,
    },
}

#[derive(Clone, Debug, Args)]
pub(crate) struct InitArgs {
    #[arg(
        long,
        help = "Refresh GWZ-managed root bootstrap files",
        long_help = "Refresh GWZ-managed root bootstrap files in the current workspace root, including AGENTS_GWZ.md, and ensure AGENTS.md points agents to it. Existing AGENTS.md instructions are preserved. Refuses locally edited managed files unless global --force is supplied."
    )]
    pub(crate) update: bool,

    #[arg(
        long,
        requires = "update",
        help = "Commit accepted configuration and updated bootstrap files, preserving unrelated staged work"
    )]
    pub(crate) commit: bool,

    #[arg(
        long = "path",
        default_value = "",
        value_name = "path-prefix",
        help = "Workspace-relative prefix for initialized source repositories",
        long_help = "Workspace-relative prefix for initialized source repositories. Defaults to an empty prefix, so repositories are created directly under the workspace root."
    )]
    pub(crate) path_prefix: String,

    #[arg(
        value_name = "directory|url",
        help = "Directory to create the workspace in, then Git source URLs to add as initial members",
        long_help = "Directory to create the workspace in, then Git source URLs to add as initial workspace members. The first operand is the workspace directory unless it is a URL (`scheme://...` or `[user@]host:path`) or an existing Git repository; the directory is created when it does not exist. Every other operand is a source URL, and a source URL may be supplied more than once."
    )]
    pub(crate) urls: Vec<String>,
}

#[derive(Clone, Debug, Args)]
pub(crate) struct RepoArgs {
    #[command(subcommand)]
    pub(crate) command: RepoCommandArgs,
}

#[derive(Clone, Debug, Default, Args)]
pub(crate) struct BranchArgs {
    #[arg(
        long,
        help = "List branches across selected workspace members",
        long_help = "List branches across selected workspace members. This is the default branch operation."
    )]
    pub(crate) list: bool,

    #[arg(
        long,
        value_name = "name",
        help = "Create a branch across selected workspace members"
    )]
    pub(crate) create: Option<String>,

    #[arg(
        long,
        value_name = "ref",
        help = "Start point for --create (default HEAD)"
    )]
    pub(crate) from: Option<String>,

    #[arg(long, help = "Switch selected members to the branch after --create")]
    pub(crate) switch: bool,

    #[arg(
        long,
        value_name = "name",
        help = "Delete a branch across selected workspace members"
    )]
    pub(crate) delete: Option<String>,

    #[arg(
        long,
        value_name = "ref",
        help = "Merge a source ref into each selected member's current branch"
    )]
    pub(crate) merge: Option<String>,
}

#[derive(Clone, Debug, Default, Args)]
pub(crate) struct MergeArgs {
    #[arg(
        value_name = "source",
        help = "Source ref resolved independently in each selected repository"
    )]
    pub(crate) source: Option<String>,

    #[arg(
        long = "continue",
        help = "Continue the open coordinated merge after resolving conflicts"
    )]
    pub(crate) resume: bool,
    #[arg(long, help = "Safely roll back the open coordinated merge")]
    pub(crate) abort: bool,
    #[arg(
        long,
        value_name = "merge-id",
        num_args = 0..=1,
        help = "Inspect the open merge, or a retained closed merge by id"
    )]
    pub(crate) status: Option<Option<String>>,
    #[arg(
        long,
        help = "With --abort, preserve safe post-merge commits and local changes"
    )]
    pub(crate) preserve: bool,
    #[arg(
        long,
        value_name = "merge-id",
        num_args = 0..=1,
        help = "Apply retention, or remove one retained merge and its backup refs"
    )]
    pub(crate) gc: Option<Option<String>>,
    #[arg(
        long,
        help = "Require every selected repository to merge by fast-forward"
    )]
    pub(crate) ff_only: bool,
    // A1 activated the v1 record lifecycle, so the no-ff strategy is a public
    // surface. Core still owns every semantic decision behind it.
    #[arg(
        long,
        help = "Always create a merge commit, even when a fast-forward is possible"
    )]
    pub(crate) no_ff: bool,
    // DR-1: crash recovery is a capability, not a gate. A start on a volume
    // that cannot prove durable identity warns and continues; this flag asks
    // core to refuse instead. Start only — core stays the authority.
    #[arg(
        long,
        help = "Refuse to merge when crash recovery is unsupported on this filesystem"
    )]
    pub(crate) filesystem_strict: bool,
    #[arg(
        short = 'm',
        long,
        value_name = "message",
        help = "Use a custom merge commit-message body"
    )]
    pub(crate) message: Option<String>,
    // GwzOpenDecisions D1: GwzLaneCleanFixes R21's `--wait <secs>` on the
    // last family verb that lacked it. The flag lives on `merge`, which is
    // one command for every merge, so it is meaningful only together with
    // the global `--remote <name>`: that is the only merge that takes the
    // family lock. The driver refuses the other spellings when it builds the
    // request (`clirequest::merge`); core refuses them again and stays the
    // authority.
    #[arg(
        long,
        value_name = "secs",
        value_parser = crate::clirequest::parse_wait_seconds,
        help = "With --remote <name>, seconds to keep retrying a busy family lock",
        long_help = "Seconds to keep retrying a busy family lock before reporting it busy, accepted only with --remote <name>. A family merge holds the family lock across the import and the merge itself, so an unattended merge fired while a create, a dispose or another family merge is running would otherwise refuse outright. GWZ retries the try-lock at a short fixed interval until the deadline; there is no blocking acquisition, so the wait stays portable and is bounded by the number you give. Omit it, or pass 0, and a busy lock refuses immediately, exactly as before. A wait that wins the lock rereads the family index before it resolves the source, so a merge that waited behind a create or a dispose is answered by the family that operation left, not by a stale view. An ordinary merge takes no family lock, so `--wait` without `--remote` is refused rather than accepted and ignored."
    )]
    pub(crate) wait: Option<i64>,
}

#[derive(Clone, Debug, Args)]
pub(crate) struct StashArgs {
    #[command(subcommand)]
    pub(crate) command: StashCommandArgs,
}

#[derive(Clone, Debug, Subcommand)]
pub(crate) enum StashCommandArgs {
    #[command(about = "Push a coordinated stash across selected workspace members")]
    Push(StashPushArgs),
    #[command(about = "List coordinated stashes")]
    List(StashListArgs),
    #[command(about = "Apply a coordinated stash")]
    Apply(StashTargetArgs),
    #[command(about = "Pop a coordinated stash")]
    Pop(StashTargetArgs),
    #[command(about = "Drop a coordinated stash")]
    Drop(StashRequiredTargetArgs),
}

#[derive(Clone, Debug, Default, Args)]
pub(crate) struct StashPushArgs {
    #[arg(short = 'u', help = "Include untracked files")]
    pub(crate) include_untracked: bool,

    #[arg(
        short = 'a',
        help = "Include ignored files; the core handler also includes untracked files"
    )]
    pub(crate) include_ignored: bool,

    #[arg(
        short = 'm',
        value_name = "message",
        help = "Message suffix for the stash"
    )]
    pub(crate) message: Option<String>,
}

#[derive(Clone, Debug, Default, Args)]
pub(crate) struct StashListArgs {
    #[arg(long, help = "Include expanded per-member bundle detail")]
    pub(crate) expanded: bool,
}

#[derive(Clone, Debug, Default, Args)]
pub(crate) struct StashTargetArgs {
    #[arg(value_name = "stash-id", help = "Stash id; defaults to latest")]
    pub(crate) stash_id: Option<String>,
}

#[derive(Clone, Debug, Args)]
pub(crate) struct StashRequiredTargetArgs {
    #[arg(value_name = "stash-id", help = "Stash id")]
    pub(crate) stash_id: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub(crate) enum SyncArg {
    FetchOnly,
    FfOnly,
    Merge,
    Rebase,
    Reset,
    DriverSelected,
}

/// See [`gwz_core::git::CoreProcess`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum CoreProcessArg {
    Inside,
    Child,
}

impl From<CoreProcessArg> for gwz_core::git::CoreProcess {
    fn from(value: CoreProcessArg) -> Self {
        match value {
            CoreProcessArg::Inside => Self::Inside,
            CoreProcessArg::Child => Self::Child,
        }
    }
}
