//! A credential helper is asked only about the host that is then given the
//! answer, whatever the address or a redirect says.

use super::*;

const ELSEWHERE: &str = "the server redirects to another address, where gwz signs in to nobody";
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
                .push(header(&request, "authorization").is_some());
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
        if asks && header(&request, "authorization").is_none() {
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
    ] {
        let url = format!("http://{user}@{host}/a.git");
        workspace.every_command_with(&url, PATIENT, &[], &[], "SignInRefused");
        assert_eq!(lines(&asked, "host="), only(&host.to_string()), "{url}");
        assert_eq!(lines(&asked, "username="), only(name), "{url}");
        assert!(asking.take().contains(&true), "{url}");
        fs::remove_file(&asked).unwrap();
    }
    // With a password in the address too, once that was refused.
    for user in ["x:p%40ss", "x:%40github.com%2f"] {
        let url = format!("http://{user}@{host}/a.git");
        workspace.every_command_with(&url, PATIENT, &[], &[], "SignInRefused");
        assert!(asking.take().contains(&true), "{url}");
        assert_eq!(lines(&asked, "host="), only(&host.to_string()), "{url}");
        assert_eq!(lines(&asked, "username="), only("x"), "{url}");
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

/// Another host or port than the address names gets no sign-in, whatever the server puts
/// into the new address.
#[test]
fn a_redirect_gets_no_answer_that_is_for_another_server() {
    let (workspace, asked) = answering();
    let asking = Asking::new();
    let (host, port) = (asking.server.address, asking.server.address.port());
    for place in [host.to_string(), format!("localhost:{port}")] {
        let server = redirecting(format!("http://{place}/a.git"));
        let url = server.url("http");
        for answer in workspace.every_command_with(&url, PATIENT, &[], &[], "SignInRefused") {
            assert!(answer.contains(ELSEWHERE), "{answer}");
        }
        assert!(!asking.take().contains(&true), "{place}");
    }
    // One with a user name in it could be read as another host, and is not followed.
    for user in ["x:%40github.com%2f", "x%40github.com%2f", "u:p"] {
        let server = redirecting(format!("http://{user}@{host}/a.git"));
        workspace.every_command_reports(&server.url("http"), PATIENT, "RemoteProtocolError");
        assert!(asking.take().is_empty(), "{user}");
    }
    assert!(!asked.exists());
}

/// As in 1.0.22, where the repository is public.
#[test]
fn a_repository_that_has_moved_to_another_host_is_still_read() {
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
    let (workspace, asked) = answering();
    let asking = Asking::new();
    let elsewhere = format!("http://localhost:{}/a.git", asking.server.address.port());
    let old = redirecting_after(true, elsewhere);
    let url = format!("http://u:p@{}/a.git", old.address);
    for answer in workspace.every_command_with(&url, PATIENT, &[], &[], "SignInRefused") {
        assert!(answer.contains(ELSEWHERE), "{answer}");
    }
    assert!(!asking.take().contains(&true));
    assert!(!asked.exists());

    // A public one is read and written.
    let bare = workspace.path("app.git");
    let signed_in = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&signed_in);
    let new = Server::new(move |mut stream| {
        let (request, body) = read_whole_request(&mut stream);
        seen.fetch_or(
            header(&request, "authorization").is_some(),
            Ordering::SeqCst,
        );
        serve(&mut stream, &request, &body, &bare);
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

/// Decoded, this address has its host in two places. The helper is asked about the one
/// that is connected to, and after the password of the address was refused.
#[test]
fn a_helper_is_asked_about_no_host_that_the_address_only_encodes() {
    let (workspace, asked) = answering();
    let asking = Asking::new();
    let host = asking.server.address;
    let url = format!("http://x:%40127.0.0.1%3a9%2f@{host}/a.git");
    for answer in workspace.every_command_with(&url, PATIENT, &[], &[], "SignInRefused") {
        assert!(
            answer.contains("from the Git credential helper"),
            "{answer}"
        );
        assert!(!answer.contains(SECRET), "{answer}");
    }
    assert_eq!(lines(&asked, "host="), only(&host.to_string()));
    assert_eq!(lines(&asked, "username="), only("x"));
}
