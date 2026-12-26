use clap::Args;
use gwz_git_url::{Platform, parse};

use crate::*;

use super::*;

/// `gwz clone <url> [directory]`: the URL form, and only the URL form. A second
/// working copy of this workspace on the same machine is `gwz local clone`
/// (operator ruling 2026-09-06, design §11 item 28): the two share a name and
/// almost nothing else, so the local flags this command once carried are gone
/// rather than aliased.
#[derive(Clone, Debug, Args)]
pub(crate) struct CloneArgs {
    #[arg(
        value_name = "url",
        help = "Git URL of the workspace root repository",
        long_help = "Git URL of the workspace root repository."
    )]
    pub(crate) url: String,

    #[arg(
        value_name = "directory",
        help = "Target directory for the cloned workspace",
        long_help = "Target directory for the cloned workspace. Defaults to a directory named after the workspace repository."
    )]
    pub(crate) dir: Option<String>,

    #[arg(
        long = "url-scheme",
        value_name = "scheme",
        value_enum,
        help = URL_SCHEME_HELP,
        long_help = URL_SCHEME_LONG_HELP
    )]
    pub(crate) url_scheme: Option<UrlSchemeArg>,
}

impl InitArgs {
    pub(crate) fn request(
        &self,
        meta: gwz_core::RequestMeta,
        workspace_root: String,
        explicit_root: bool,
        current_dir: &std::path::Path,
    ) -> Result<CliRequest, CliError> {
        if self.update {
            if !self.urls.is_empty() {
                return Err(CliError::new(
                    "--update cannot be combined with source URLs",
                ));
            }
            if !self.path_prefix.trim().is_empty() {
                return Err(CliError::new("--update cannot be combined with --path"));
            }
            Ok(CliRequest::UpdateBootstrap {
                meta,
                commit: self.commit,
            })
        } else {
            let (workspace_root, urls) =
                self.split_directory_operand(workspace_root, explicit_root, current_dir)?;
            self.create_request(meta, workspace_root, urls)
        }
    }

    /// `gwz init foo` creates the workspace in `foo`, as `git init foo` does. The
    /// first operand is that directory unless it is a source: URL-shaped, or an
    /// existing local Git repository or file. Later operands are always sources.
    fn split_directory_operand<'a>(
        &'a self,
        workspace_root: String,
        explicit_root: bool,
        current_dir: &std::path::Path,
    ) -> Result<(String, &'a [String]), CliError> {
        let Some((first, rest)) = self.urls.split_first() else {
            return Ok((workspace_root, &self.urls));
        };
        if is_init_source(first, current_dir) {
            return Ok((workspace_root, &self.urls));
        }
        if explicit_root {
            return Err(CliError::new(format!(
                "'{first}' names a workspace directory, which cannot be combined with --root"
            )));
        }
        let directory = gwz_core::workspace_ops::resolve_invocation_path(current_dir, first)
            .map_err(CliError::from_model)?;
        Ok((directory.to_string_lossy().into_owned(), rest))
    }

    fn create_request(
        &self,
        meta: gwz_core::RequestMeta,
        workspace_root: String,
        urls: &[String],
    ) -> Result<CliRequest, CliError> {
        if urls.is_empty() {
            Ok(CliRequest::CreateWorkspace(
                gwz_core::CreateWorkspaceRequest {
                    meta,
                    workspace_root,
                    workspace_id: None,
                },
            ))
        } else {
            Ok(CliRequest::InitFromSources(
                gwz_core::InitFromSourcesRequest {
                    meta,
                    workspace_root,
                    sources: urls
                        .iter()
                        .cloned()
                        .map(|url| {
                            Ok(gwz_core::SourceUrl {
                                path: init_source_path(&self.path_prefix, &url)?,
                                url,
                                remote_name: None,
                                branch: None,
                            })
                        })
                        .collect::<Result<Vec<_>, CliError>>()?,
                    target: Some(gwz_core::MaterializeTarget {
                        kind: gwz_core::MaterializeTargetKind::Head,
                        name: None,
                        commit: None,
                    }),
                    workspace_id: None,
                },
            ))
        }
    }
}

impl CloneArgs {
    pub(crate) fn request(&self, meta: gwz_core::RequestMeta) -> Result<CliRequest, CliError> {
        let mut meta = meta;
        apply_url_scheme(&mut meta, self.url_scheme)?;
        let url = self.url.clone();
        let target = match &self.dir {
            Some(dir) => dir.clone(),
            None => repo_name_from_url(&url)?,
        };
        Ok(CliRequest::CloneWorkspace { meta, url, target })
    }
}

/// A source operand is URL-shaped (`scheme://...`, `file:...`, or text with a
/// colon whose prefix is longer than one letter and holds no slash or
/// backslash), or an existing local path that git could clone: a file (a
/// bundle) or a repository directory.
///
/// This is not `gwz_git_url::parse`'s question. It decides whether `init` may
/// create a directory of this name, and keeps 1.0.21's answer on every
/// platform: text that could be an address but fails to read as a source here,
/// such as `a:b`, stays a directory name.
pub(crate) fn is_init_source(operand: &str, current_dir: &std::path::Path) -> bool {
    if operand.contains("://") || operand.starts_with("file:") {
        return true;
    }
    if let Some(colon) = operand.find(':') {
        let before = &operand[..colon];
        if before.len() > 1 && !before.contains(['/', '\\']) {
            return true;
        }
    }
    let path = current_dir.join(operand);
    if path.is_file() {
        return true;
    }
    path.join(".git").exists() || (path.join("HEAD").is_file() && path.join("objects").is_dir())
}

pub(crate) fn init_source_path(path_prefix: &str, url: &str) -> Result<Option<String>, CliError> {
    let prefix = path_prefix
        .replace('\\', "/")
        .trim_matches(|value| value == '/')
        .to_owned();
    if prefix.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(format!("{prefix}/{}", repo_name_from_url(url)?)))
}

pub(crate) fn repo_name_from_url(url: &str) -> Result<String, CliError> {
    parse(url, Platform::native())
        .repo_name()
        .map(str::to_owned)
        .ok_or_else(|| CliError::new("source URL does not include a repository name"))
}
