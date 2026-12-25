//! `gwz` with GWZ's own SSH instead of libgit2's, for development.
//!
//! It signs in with the first key of the SSH agent and compares the server with
//! `~/.ssh/known_hosts`. Every other address goes the way it does in `gwz`:
//!
//! ```sh
//! cargo run --example gwz_over_ssh -- fetch --target repos/a
//! ```

use std::env;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gwz_ssh::{Settings, Ssh};

fn main() {
    let set = |name| env::var_os(name).filter(|value| !value.is_empty());
    let home = set("HOME").map(PathBuf::from).or_else(env::home_dir);
    let Some(home) = home else {
        eprintln!("set HOME to your home folder");
        std::process::exit(2);
    };
    let agent = set("SSH_AUTH_SOCK").map(PathBuf::from).or_else(service);
    // The default of `--ssh-timeout`, which this program does not hand on yet.
    let limit = gwz_core::git::DEFAULT_SERVER_TIMEOUT_MS.unsigned_abs();
    gwz::run(Some(Arc::new(Ssh::new(Settings {
        home,
        agent,
        connect_limit: Some(Duration::from_millis(limit.into())),
    }))));
}

/// Where the agent of Windows answers, which no variable tells.
fn service() -> Option<PathBuf> {
    cfg!(windows).then(|| PathBuf::from(r"\\.\pipe\openssh-ssh-agent"))
}
