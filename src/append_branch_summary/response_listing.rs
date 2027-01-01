use crate::*;

use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ArtifactListing {
    Identities(Vec<gwz_core::RemoteIdentityEntry>),
    Tags(Vec<gwz_core::TagInfo>),
    Snapshots(Vec<gwz_core::SnapshotInfo>),
    Members {
        entries: Vec<gwz_core::MemberEntry>,
        local: bool,
    },
}

/// A `LocalFamilyResponse` as the renderers need it: the op that was asked
/// for, and the rows it answered with. Only `list` produces a listing (design
/// §7), so the op is what tells a table from a mutation that carries none.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LocalFamilyResponseView {
    pub(crate) op: gwz_core::LocalFamilyOp,
    pub(crate) members: Vec<gwz_core::LocalFamilyMemberEntry>,
    /// The observed root the rows' `path`s are relative to (design §7 tag 3,
    /// operator ruling 3 of 2026-09-06), present exactly when `members` is.
    /// Carried verbatim: only the human table joins it with a row's `path`.
    pub(crate) root_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CliResponse {
    pub(crate) envelope: gwz_core::ResponseEnvelope,
    pub(crate) workspace_git_status: Option<gwz_core::WorkspaceGitStatus>,
    pub(crate) status_mode: Option<gwz_core::StatusMode>,
    pub(crate) listing: Option<ArtifactListing>,
    pub(crate) branch_repos: Option<Vec<gwz_core::BranchRepoSummary>>,
    /// `gwz fetch`: one row per selected repository, parallel to the
    /// envelope's members and in the same order.
    pub(crate) fetch_repos: Option<Vec<gwz_core::FetchRepoSummary>>,
    pub(crate) merge_response: Option<gwz_core::MergeResponse>,
    pub(crate) stash_bundles: Option<Vec<gwz_core::StashBundle>>,
    /// `gwz local list|dispose|disband`: the op and its
    /// `LocalFamilyResponse.members`. `Some` for every family response, so a
    /// consumer can tell "not a family response" from "a family response with
    /// nothing to list" — a workspace that holds no family index lists no
    /// members and is not an error.
    pub(crate) local_family: Option<LocalFamilyResponseView>,
    /// forall's trailing summary — rendered verbatim (it already streamed member output live).
    pub(crate) summary: Option<String>,
}

impl CliResponse {
    pub(crate) fn envelope(response: gwz_core::ResponseEnvelope) -> Self {
        Self {
            envelope: response,
            workspace_git_status: None,
            status_mode: None,
            listing: None,
            branch_repos: None,
            fetch_repos: None,
            merge_response: None,
            stash_bundles: None,
            local_family: None,
            summary: None,
        }
    }

    pub(crate) fn tag(response: gwz_core::TagResponse) -> Self {
        match response.tags {
            Some(tags) => Self::listing(response.response, ArtifactListing::Tags(tags)),
            None => Self::envelope(response.response),
        }
    }

    pub(crate) fn branch(response: gwz_core::BranchResponse) -> Self {
        Self {
            envelope: response.response,
            workspace_git_status: None,
            status_mode: None,
            listing: None,
            branch_repos: response.repos,
            fetch_repos: None,
            merge_response: None,
            stash_bundles: None,
            local_family: None,
            summary: None,
        }
    }

    pub(crate) fn fetch(response: gwz_core::FetchResponse) -> Self {
        Self {
            envelope: response.response,
            workspace_git_status: None,
            status_mode: None,
            listing: None,
            branch_repos: None,
            fetch_repos: response.repos,
            merge_response: None,
            stash_bundles: None,
            local_family: None,
            summary: None,
        }
    }

    pub(crate) fn merge(response: gwz_core::MergeResponse) -> Self {
        Self {
            envelope: response.response.clone(),
            workspace_git_status: None,
            status_mode: None,
            listing: None,
            branch_repos: None,
            fetch_repos: None,
            merge_response: Some(response),
            stash_bundles: None,
            local_family: None,
            summary: None,
        }
    }

    pub(crate) fn stash(response: gwz_core::StashResponse) -> Self {
        Self {
            envelope: response.response,
            workspace_git_status: None,
            status_mode: None,
            listing: None,
            branch_repos: None,
            fetch_repos: None,
            merge_response: None,
            stash_bundles: response.bundles,
            local_family: None,
            summary: None,
        }
    }

    pub(crate) fn local_family(
        op: gwz_core::LocalFamilyOp,
        response: gwz_core::LocalFamilyResponse,
    ) -> Self {
        Self {
            envelope: response.response,
            workspace_git_status: None,
            status_mode: None,
            listing: None,
            branch_repos: None,
            fetch_repos: None,
            merge_response: None,
            stash_bundles: None,
            local_family: Some(LocalFamilyResponseView {
                op,
                members: response.members,
                root_path: response.root_path,
            }),
            summary: None,
        }
    }

    pub(crate) fn listing(response: gwz_core::ResponseEnvelope, listing: ArtifactListing) -> Self {
        Self {
            envelope: response,
            workspace_git_status: None,
            status_mode: None,
            listing: Some(listing),
            branch_repos: None,
            fetch_repos: None,
            merge_response: None,
            stash_bundles: None,
            local_family: None,
            summary: None,
        }
    }
}

/// Human/porcelain text for a tag/snapshot listing.
pub(crate) fn render_listing_text(listing: &ArtifactListing) -> String {
    let plural = |count: usize| if count == 1 { "" } else { "s" };
    match listing {
        ArtifactListing::Identities(entries) => entries
            .iter()
            .map(|entry| {
                format!(
                    "{}\t{}\t{}",
                    entry.member_id,
                    entry.remote,
                    entry.private_key_path.as_deref().unwrap_or("(unset)")
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        ArtifactListing::Tags(tags) => {
            if tags.is_empty() {
                return "no tags".to_owned();
            }
            let mut lines = vec![format!("{} tag{}:", tags.len(), plural(tags.len()))];
            for tag in tags {
                lines.push(format!(
                    "  {}\t({} member{})",
                    tag.name,
                    tag.members,
                    plural(tag.members as usize)
                ));
            }
            lines.join("\n")
        }
        ArtifactListing::Snapshots(snapshots) => {
            if snapshots.is_empty() {
                return "no snapshots".to_owned();
            }
            let mut lines = vec![format!(
                "{} snapshot{}:",
                snapshots.len(),
                plural(snapshots.len())
            )];
            for snapshot in snapshots {
                lines.push(format!(
                    "  {}\t{}\t{}\t({} member{})",
                    snapshot.name,
                    snapshot.created_at,
                    snapshot.created_by,
                    snapshot.members,
                    plural(snapshot.members as usize)
                ));
            }
            lines.join("\n")
        }
        // Members render as raw paths, one per line (no header) — for `for i in $(gwz ls)`.
        //
        // GwzOpenDecisions D3: a row that carries a `note` is exactly a row
        // whose path is NOT on disk — the lock claims it and the filesystem
        // does not have it. Its path was never usable, so it is the one row
        // that is annotated rather than printed bare, and a person reading
        // the list is told why instead of being handed a path that fails.
        ArtifactListing::Members { entries, local } => entries
            .iter()
            .map(|member| {
                let path = if *local {
                    member.path.clone()
                } else {
                    member.abspath.clone()
                };
                match &member.note {
                    Some(note) => format!("{path}\t({note})"),
                    None => path,
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// JSON for a tag/snapshot listing.
pub(crate) fn listing_json(listing: &ArtifactListing) -> serde_json::Value {
    use serde_json::json;
    match listing {
        ArtifactListing::Identities(entries) => {
            json!({ "kind": "identities", "entries": entries.iter().map(|entry| json!({"member_id": entry.member_id, "member_path": entry.member_path, "remote": entry.remote, "private_key_path": entry.private_key_path})).collect::<Vec<_>>() })
        }
        ArtifactListing::Tags(tags) => json!({
            "kind": "tags",
            "entries": tags
                .iter()
                .map(|tag| json!({ "name": tag.name, "members": tag.members }))
                .collect::<Vec<_>>(),
        }),
        ArtifactListing::Snapshots(snapshots) => json!({
            "kind": "snapshots",
            "entries": snapshots
                .iter()
                .map(|snapshot| json!({
                    "name": snapshot.name,
                    "created_at": snapshot.created_at,
                    "created_by": snapshot.created_by,
                    "members": snapshot.members,
                }))
                .collect::<Vec<_>>(),
        }),
        ArtifactListing::Members { entries, .. } => json!({
            "kind": "members",
            "entries": entries
                .iter()
                .map(|member| json!({
                    "id": member.id,
                    "path": member.path,
                    "abspath": member.abspath,
                    "materialized": member.materialized,
                    // D3: null on every ordinary row; human text when the
                    // lock and the filesystem disagree. Read `materialized`,
                    // not this string.
                    "note": member.note,
                }))
                .collect::<Vec<_>>(),
        }),
    }
}

pub(crate) fn render_human_response(response: &CliResponse, verbose: bool) -> String {
    if let Some(merge) = &response.merge_response {
        return render_merge_response(merge);
    }
    if let Some(workspace_status) = &response.workspace_git_status {
        return render_human_status_response(response, workspace_status);
    }
    if let Some(repos) = &response.branch_repos {
        return render_branch_response(response, repos);
    }
    if let Some(bundles) = &response.stash_bundles {
        return render_stash_response(response, bundles);
    }
    if let Some(repos) = &response.fetch_repos {
        return render_fetch_response(response, repos);
    }
    // Only `local list` renders a listing. `dispose`/`disband` carry no rows
    // (design §7), so they fall through to the ordinary envelope below rather
    // than reporting an empty family.
    if let Some(family) = &response.local_family
        && family.op == gwz_core::LocalFamilyOp::List
    {
        return render_local_family_members(&family.members, family.root_path.as_deref());
    }

    let mut lines = vec![format!(
        "status: {:?}",
        response.envelope.meta.aggregate_status
    )];
    if let Some(message) = &response.envelope.meta.message {
        lines.push(message.clone());
    }
    if matches!(
        response.envelope.meta.action,
        gwz_core::ActionKind::CloneWorkspace
            | gwz_core::ActionKind::Materialize
            | gwz_core::ActionKind::PullSnapshot
    ) && let Some(summary) = url_scheme_summary(&response.envelope.members)
    {
        lines.push(summary);
    }
    // A push `Noop` row's message is its reason (push plan §3.6). `--verbose`
    // shows it; otherwise the summary line below stands in for the reasons.
    let push = response.envelope.meta.action == gwz_core::ActionKind::Push;
    for member in &response.envelope.members {
        let mut line = format!(
            "{} {} {:?}",
            member.member_id, member.member_path, member.status
        );
        if let Some(error) = &member.error {
            line.push_str(&format!(" {:?}: {}", error.code, error.message));
        }
        let hidden_reason = push && member.status == gwz_core::MemberStatus::Noop && !verbose;
        if !hidden_reason
            && let Some(message) = member
                .planned
                .as_ref()
                .and_then(|planned| planned.message.as_ref())
        {
            line.push_str(&format!(" {message}"));
        }
        lines.push(line);
    }
    for error in errors_not_on_members(&response.envelope) {
        lines.push(format!("{:?}: {}", error.code, error.message));
    }
    if push && let Some(summary) = unchecked_push_summary(&response.envelope.members) {
        lines.push(summary);
    }
    lines.join("\n")
}
