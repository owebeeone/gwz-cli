//! `gwz` with GWZ's own HTTPS and HTTP instead of libgit2's, for development.
//!
//! SSH goes the way it does in `gwz`. HTTPS cannot sign in yet, so it reaches what
//! anybody may read:
//!
//! ```sh
//! cargo run --example gwz_over_https -- fetch --target repos/a
//! ```

use std::env;
use std::sync::Arc;
use std::time::Duration;

use gwz_connect::{CallContext, Choice, Connector, Exchange, Failure, FailureKind, Service, Shape};
use gwz_git_url::Address;
use gwz_http::Http;
use gwz_ssh::Ssh;

/// Each serves the addresses that the other does not.
struct Both {
    http: Http,
    /// `None` without a home folder.
    ssh: Option<Ssh>,
}

impl Both {
    fn serving(&self, address: &Address) -> Option<&dyn Connector> {
        let ssh = self.ssh.as_ref().map(|ssh| ssh as &dyn Connector);
        let mut both = [Some(&self.http as &dyn Connector), ssh]
            .into_iter()
            .flatten();
        both.find(|one| one.shape(address).is_some())
    }
}

impl Connector for Both {
    fn shape(&self, address: &Address) -> Option<Shape> {
        self.serving(address)?.shape(address)
    }

    fn open(
        &self,
        context: &CallContext,
        address: &Address,
        service: Service,
        choice: &Choice,
    ) -> Result<Box<dyn Exchange>, Failure> {
        let nobody = || Failure::new(FailureKind::Protocol, "nothing here serves the address");
        let one = self.serving(address).ok_or_else(nobody)?;
        one.open(context, address, service, choice)
    }
}

fn main() {
    let silence = silence();
    // Read before `git2` starts, which sets the variables for certificates itself.
    let http = gwz_http::Settings::from_environment(silence, env!("CARGO_PKG_VERSION"));
    gwz::run(Some(Arc::new(Both {
        http: Http::new(http),
        ssh: gwz_ssh::Settings::from_environment(silence).map(Ssh::new),
    })));
}

/// The value of `--ssh-timeout`, before `gwz` reads its options and complains of a wrong
/// one. 0 is no limit.
fn silence() -> Option<Duration> {
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let value = match argument.strip_prefix("--ssh-timeout") {
            Some("") => arguments.next(),
            Some(value) => value.strip_prefix('=').map(str::to_owned),
            None => None,
        };
        if let Some(seconds) = value.and_then(|value| value.parse().ok()) {
            return (seconds > 0).then(|| Duration::from_secs(seconds));
        }
    }
    Some(Duration::from_secs(9))
}
