//! A credential helper is asked only about the host that is then given the
//! answer, whatever the address or a redirect says.

use super::*;
use std::net::ToSocketAddrs;
use std::process::Stdio;

const UNAUTHORIZED: &[u8] =
    b"HTTP/1.1 401 Fixture\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\n\
      Content-Length: 0\r\nConnection: close\r\n\r\n";

/// Asks for a sign-in and counts the requests, and those that carried one.
struct Asking {
    server: Server,
    /// Whether each request carried a credential.
    signed_in: Arc<Mutex<Vec<bool>>>,
}

impl Asking {
    fn new() -> Self {
        let signed_in = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&signed_in);
        let server = Server::new(move |mut stream| {
            let request = read_request(&mut stream);
            seen.lock()
                .unwrap()
                .push(request.contains("Authorization: "));
            let _ = stream.write_all(UNAUTHORIZED);
        });
        Self { server, signed_in }
    }

    fn take(&self) -> Vec<bool> {
        std::mem::take(&mut self.signed_in.lock().unwrap())
    }
}

/// Sends every request on to `place`.
fn redirecting(place: String) -> Server {
    redirecting_after(false, place)
}

/// Asks for a sign-in before it does, if `asks`.
fn redirecting_after(asks: bool, place: String) -> Server {
    Server::new(move |mut stream| {
        let request = read_request(&mut stream);
        if asks && !request.contains("Authorization: ") {
            let _ = stream.write_all(UNAUTHORIZED);
            return;
        }
        let service = request.split("service=").nth(1).unwrap_or_default();
        let service = service.split(' ').next().unwrap();
        let _ = write!(
            stream,
            "HTTP/1.1 302 Fixture\r\nLocation: {place}/info/refs?service={service}\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n"
        );
    })
}

/// A workspace whose only helper writes down what it is asked, and answers.
fn answering() -> (Workspace, PathBuf) {
    let workspace = Workspace::new();
    let asked = workspace.path("asked").replace('\\', "/");
    workspace.set_helper(&format!(
        "!cat >>'{asked}'; echo username=u; echo password={SECRET} #"
    ));
    (workspace, PathBuf::from(asked))
}

/// The lines with this key that the helper has been given, each once.
fn lines(asked: &Path, key: &str) -> BTreeSet<String> {
    let text = fs::read_to_string(asked).unwrap_or_default();
    let values = text.lines().filter_map(|line| line.strip_prefix(key));
    values.map(str::to_owned).collect()
}

fn only(value: &str) -> BTreeSet<String> {
    BTreeSet::from([value.to_owned()])
}

#[test]
fn a_helper_is_asked_only_about_the_host_of_the_address() {
    let (workspace, asked) = answering();
    let asking = Asking::new();
    let host = asking.server.address;
    for (user, name) in [
        ("gianni%40example.com", "gianni@example.com"),
        ("a%20b%5Cc", "a b\\c"),
        ("github.com%2f", "github.com/"),
        ("github.com%3f", "github.com?"),
        ("x%40github.com%23", "x@github.com#"),
        ("x:p%40ss", "x"),
        ("x:%40github.com%2f", "x"),
    ] {
        let url = format!("http://{user}@{host}/a.git");
        workspace.every_command_with(&url, PATIENT, &[], &[], "SignInRefused");
        assert_eq!(lines(&asked, "host="), only(&host.to_string()), "{url}");
        assert_eq!(lines(&asked, "username="), only(name), "{url}");
        assert!(asking.take().contains(&true), "{url}");
        fs::remove_file(&asked).unwrap();
    }
    let port = host.port();
    for separator in ["%2f", "%3f", "%23", "?", "%5c"] {
        let url = format!("http://github.com{separator}.localhost:{port}/a.git");
        workspace.every_command_reports(&url, PATIENT, "InvalidRequest");
        assert!(asking.take().is_empty(), "{url}");
        assert!(!asked.exists(), "{url}");
    }
}

/// On its own host a server may send gwz on. Elsewhere it gets no sign-in, not
/// even one of the host that the address names.
#[test]
fn a_redirect_gets_no_answer_that_is_for_another_host() {
    // WinHTTP is told of a redirect to HTTPS only, which needs a certificate that
    // the system trusts.
    if cfg!(windows) {
        return;
    }
    let (workspace, asked) = answering();
    let asking = Asking::new();
    let host = asking.server.address;
    for place in ["", "x:%40github.com%2f@", "x%40github.com%2f@"] {
        let server = redirecting(format!("http://{place}{host}/a.git"));
        workspace.every_command_reports(&server.url("http"), PATIENT, "SignInRefused");
        assert_eq!(lines(&asked, "host="), only(&host.to_string()), "{place}");
        fs::remove_file(&asked).unwrap();
        asking.take();
    }
    let port = host.port();
    for name in ["localhost", "github.com%2f.localhost", "u:p@localhost"] {
        let server = redirecting(format!("http://{name}:{port}/a.git"));
        let url = server.url("http");
        // Linux and macOS 15 do not look up a name that holds a slash; macOS 26 does.
        let slashed = ("github.com/.localhost", port).to_socket_addrs();
        let unknown = name.contains('%') && slashed.is_err();
        let code = ["SignInRefused", "RemoteUnreachable"][usize::from(unknown)];
        let answers = workspace.every_command_with(&url, PATIENT, &[], &[], code);
        assert!(!asked.exists(), "{name}");
        // Only what the server put into the address itself.
        let signed_in = asking.take().contains(&true);
        assert_eq!(signed_in, name.starts_with("u:"), "{name}");
        for answer in answers {
            assert!(
                unknown || answer.contains("leads to another host"),
                "{answer}"
            );
        }
    }
}

/// As in 1.0.22, where the repository is public.
#[test]
fn a_repository_that_has_moved_to_another_host_is_still_read() {
    if cfg!(windows) {
        return;
    }
    let (workspace, asked) = answering();
    let bare = workspace.path("app.git");
    let new = Server::new(move |mut stream| {
        read_request(&mut stream);
        advertise(&mut stream, &bare);
    });
    let old = redirecting(format!("http://localhost:{}/a.git", new.address.port()));
    let member = workspace.member();
    workspace.git(&member, &["remote", "set-url", "origin", &old.url("http")]);
    for command in [
        &["tag", "--list", "--remote", "origin"][..],
        &["fetch"],
        &["push", "--dry-run"],
    ] {
        workspace.succeeds(&[&["--target", "repos/app"], command].concat());
    }
    assert!(!asked.exists());
}

/// The user name and password in the address are for its host alone, and the
/// repository's own settings keep them.
#[test]
fn a_sign_in_in_the_address_does_not_go_along_to_another_host() {
    if cfg!(windows) {
        return;
    }
    let (workspace, asked) = answering();
    let asking = Asking::new();
    let elsewhere = format!("http://localhost:{}/a.git", asking.server.address.port());
    let old = redirecting_after(true, elsewhere);
    let url = format!("http://u:p@{}/a.git", old.address);
    for answer in workspace.every_command_with(&url, PATIENT, &[], &[], "SignInRefused") {
        assert!(answer.contains("leads to another host"), "{answer}");
    }
    assert!(asking.take().is_empty());
    assert!(!asked.exists());

    // A public one is read and written.
    let bare = workspace.path("app.git");
    let signed_in = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&signed_in);
    let new = Server::new(move |mut stream| {
        let (request, body) = read_whole_request(&mut stream);
        seen.fetch_or(request.contains("Authorization: "), Ordering::SeqCst);
        let service = request.split("git-").nth(1).unwrap();
        let service = service.split(' ').next().unwrap();
        if request.starts_with("GET ") {
            return advertise_for(&mut stream, &bare, service);
        }
        let mut git = Command::new("git")
            .args([service, "--stateless-rpc", &bare])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        git.stdin.take().unwrap().write_all(&body).unwrap();
        let answer = git.wait_with_output().unwrap().stdout;
        respond(&mut stream, &format!("{service}-result"), &answer);
    });
    let old = redirecting(format!("http://localhost:{}/a.git", new.address.port()));
    let url = format!("http://u:p@{}/a.git", old.address);
    let member = workspace.member();
    workspace.git(&member, &["remote", "set-url", "origin", &url]);
    workspace.succeeds(&["push", "--target", "repos/app"]);
    workspace.succeeds(&["tag", "--list", "--remote", "origin"]);
    let seed = PathBuf::from(workspace.path("seed"));
    let app = workspace.path("app.git");
    workspace.git(&seed, &["pull", "-q", &app, "main"]);
    workspace.commit(&seed);
    workspace.git(&seed, &["tag", "new"]);
    workspace.git(&seed, &["push", "-q", &app, "HEAD:main", "new"]);
    workspace.succeeds(&["fetch", "--target", "repos/app"]);
    // Fails unless the fetch wrote the branch that follows the remote.
    let tracking = ["merge-base", "--is-ancestor", "new", "origin/main"];
    workspace.git(&member, &tracking);
    workspace.succeeds(&["repo", "clone", &url, "repos/copy"]);
    for repository in [member, workspace.root.join("repos/copy")] {
        let kept = [
            "config",
            "--get",
            "--fixed-value",
            "remote.origin.url",
            &url,
        ];
        workspace.git(&repository, &kept);
        workspace.git(
            &repository,
            &["rev-parse", "-q", "--verify", "main@{upstream}"],
        );
    }
    assert!(!signed_in.load(Ordering::SeqCst));
}

/// As plain Git: the setting of the user holds for every call to a remote.
#[test]
fn a_redirect_to_another_host_is_not_followed_where_the_settings_say_no() {
    if cfg!(windows) {
        return;
    }
    let (workspace, _) = answering();
    let asking = Asking::new();
    let old = redirecting(format!(
        "http://localhost:{}/a.git",
        asking.server.address.port()
    ));
    let set = ["config", "--global", "http.followRedirects", "false"];
    workspace.git(workspace.temp.path(), &set);
    workspace.every_command_reports(&old.url("http"), PATIENT, "RemoteProtocolError");
    assert!(asking.take().is_empty());
}

/// Decoded, this address has its host in two places.
#[test]
fn a_helper_is_not_asked_about_an_address_that_can_be_read_in_two_ways() {
    // WinHTTP gives the address as it is written.
    if cfg!(windows) {
        return;
    }
    let (workspace, asked) = answering();
    let asking = Asking::new();
    let host = asking.server.address;
    let url = format!("http://x:%40127.0.0.1%3a9%2f@{host}/a.git");
    for answer in workspace.every_command_with(&url, PATIENT, &[], &[], "SignInRefused") {
        assert!(answer.contains("cannot be told for certain"), "{answer}");
    }
    assert!(!asked.exists());
}
