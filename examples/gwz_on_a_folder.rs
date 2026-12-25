//! `gwz` with a scripted connector instead of a network, for development.
//!
//! Every remote that names a host is one of the bare repositories in the folder
//! `GWZ_FOLDER`, by the path of its address, whatever the host:
//!
//! ```sh
//! GWZ_FOLDER=~/bare cargo run --example gwz_on_a_folder -- clone https://any.invalid/a.git
//! ```

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

use gwz_connect::{FailureKind, Service, Shape};
use gwz_connect_testkit::{Fake, Step};

fn main() {
    let Some(folder) = std::env::var_os("GWZ_FOLDER").map(PathBuf::from) else {
        eprintln!("set GWZ_FOLDER to a folder of bare repositories");
        std::process::exit(2);
    };
    let fake = Fake::new(Shape::Requests, move |address, service| {
        let repository = folder.join(address.path().trim_start_matches('/'));
        if !repository.exists() {
            return vec![Step::Fail(FailureKind::ServerRefused)];
        }
        let (program, list) = match service {
            Service::UploadPackList => ("upload-pack", true),
            Service::UploadPack => ("upload-pack", false),
            Service::ReceivePackList => ("receive-pack", true),
            Service::ReceivePack => ("receive-pack", false),
        };
        if list {
            let title = format!("# service=git-{program}\n");
            let mut answer = format!("{:04x}{title}0000", title.len() + 4).into_bytes();
            answer.extend(git(program, &["--advertise-refs"], &repository, &[]));
            return vec![Step::Open, Step::Answer(answer)];
        }
        let reply = move |request: &[u8]| git(program, &[], &repository, request);
        vec![Step::Open, Step::Take, Step::Reply(Box::new(reply))]
    });
    gwz::run(Some(Arc::new(fake)));
}

/// What one of Git's server programs answers to one request.
fn git(program: &str, options: &[&str], repository: &PathBuf, request: &[u8]) -> Vec<u8> {
    let mut child = Command::new("git")
        .args([program, "--stateless-rpc"])
        .args(options)
        .arg(repository)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("git starts");
    let mut input = child.stdin.take().expect("the input is a pipe");
    std::thread::scope(|scope| {
        // Git may refuse before it has read everything.
        scope.spawn(move || {
            let _ = input.write_all(request);
        });
        child.wait_with_output().expect("git runs").stdout
    })
}
