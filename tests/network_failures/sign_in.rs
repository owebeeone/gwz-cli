//! A credential helper is asked only about the host that is then given the
//! answer, whatever the address or a redirect says.

use super::*;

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
            let _ = stream.write_all(
                b"HTTP/1.1 401 Fixture\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\n\
                  Content-Length: 0\r\nConnection: close\r\n\r\n",
            );
        });
        Self { server, signed_in }
    }

    fn take(&self) -> Vec<bool> {
        std::mem::take(&mut self.signed_in.lock().unwrap())
    }
}

/// Sends every request on to `place`.
fn redirecting(place: String) -> Server {
    Server::new(move |mut stream| {
        let request = read_request(&mut stream);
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
        // Linux does not look up a name that holds a slash.
        let unknown = cfg!(target_os = "linux") && name.contains('%');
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
