//! `gwz` with GWZ's own SSH instead of libgit2's, for development.
//!
//! It signs in with `--identity`, or with the keys of the SSH agent, or with a password
//! from Git's credential helper, and compares the server with `~/.ssh/known_hosts`. Every other address goes the way it does in `gwz`:
//!
//! ```sh
//! cargo run --example gwz_over_ssh -- fetch --target repos/a
//! ```

use std::env;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gwz_ssh::{AgentPlace, Limits, Settings, Ssh};

fn main() {
    let set = |name| env::var_os(name).filter(|value| !value.is_empty());
    let home = set("HOME").map(PathBuf::from).or_else(env::home_dir);
    let Some(home) = home else {
        eprintln!("set HOME to your home folder");
        std::process::exit(2);
    };
    let agent = AgentPlace::Usual(set("SSH_AUTH_SOCK").map(PathBuf::from));
    let mut limits = Limits::default();
    if let Some(seconds) = ssh_timeout() {
        limits.silence = (seconds > 0).then(|| Duration::from_secs(seconds));
    }
    gwz::run(Some(Arc::new(Ssh::new(Settings {
        home,
        agent,
        git: Some("git".into()),
        limits,
    }))));
}

/// The value of `--ssh-timeout`, before `gwz` reads its options and complains of a wrong
/// one. 0 is no limit.
fn ssh_timeout() -> Option<u64> {
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let value = match argument.strip_prefix("--ssh-timeout") {
            Some("") => arguments.next(),
            Some(value) => value.strip_prefix('=').map(str::to_owned),
            None => None,
        };
        if value.is_some() {
            return value.and_then(|value| value.parse().ok());
        }
    }
    None
}
