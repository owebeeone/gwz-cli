//! A credential helper is asked only about the host that a remote's address names,
//! and what it answers, or what the address itself holds, goes to no other host.
//!
//! Every server listens on this machine at a port the system picked, every password
//! is made up, and gwz sees none of the user's settings.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

// The crate's temp-dir helper, shared with the unit tests.
#[path = "../src/tests/temp_dir.rs"]
mod temp_dir;

use temp_dir::TempDir;

const ASK: &str = "HTTP/1.1 401 Fixture\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\n\
                   Content-Length: 0\r\nConnection: close\r\n\r\n";
const REFUSED: &str =
    "the server refused the user name and password from the Git credential helper";
const ELSEWHERE: &str = "the server redirects to another address, where gwz signs in to nobody";
const LINE_END: &str = "it holds a control character or a line end";

#[test]
fn a_helper_is_asked_only_about_the_host_of_the_address() {
    let workspace = Workspace::new();
    let asking = Asking::new();
    let port = asking.server.address.port();
    for host in ["127.0.0.1", "localhost"] {
        for (user, name) in [
            ("", None),
            ("x@", Some("x")),
            ("first%40example.com@", Some("first@example.com")),
            ("a%20b%5Cc@", Some("a b\\c")),
            ("github.com%2f@", Some("github.com/")),
            ("github.com%3f@", Some("github.com?")),
            ("github.com%23@", Some("github.com#")),
            ("github.com%5C@", Some("github.com\\")),
            ("github.com\\@", Some("github.com\\")),
            ("x%40github.com%2f@", Some("x@github.com/")),
        ] {
            // The user name is read alike before each host.
            if host == "127.0.0.1" && !["", "github.com%2f@"].contains(&user) {
                continue;
            }
            let url = format!("http://{user}{host}:{port}/a.git");
            workspace.every_command_fails(&url, REFUSED);
            let asked = workspace.asked();
            assert_eq!(lines(&asked, "host="), only(&format!("{host}:{port}")));
            let names = name.map(only).unwrap_or_default();
            assert_eq!(lines(&asked, "username="), names, "{url}");
            asking.saw_only_answers_for(&[&format!("{host}:{port}")]);
        }
    }
}

#[test]
fn an_ipv6_address_is_a_host_too() {
    let Ok(listener) = TcpListener::bind("[::1]:0") else {
        return;
    };
    let workspace = Workspace::new();
    let asking = Asking::at(listener);
    let host = asking.server.address.to_string();
    workspace.every_command_fails(&format!("http://{host}/a.git"), REFUSED);
    assert_eq!(lines(&workspace.asked(), "host="), only(&host));
    asking.saw_only_answers_for(&[&host]);
}

/// A name that holds a line end would add a statement of its own to the question.
#[test]
fn a_user_name_cannot_name_a_host() {
    let workspace = Workspace::new();
    let asking = Asking::new();
    let port = asking.server.address.port();
    for user in ["x%0ahost=github.com", "x%0d%0ahost=github.com"] {
        let url = format!("http://{user}@localhost:{port}/a.git");
        workspace.every_command_fails(&url, LINE_END);
        assert_eq!(workspace.asked(), "");
    }
}

/// Decoded, the address has its host in two places. As it is written it has a password.
#[test]
fn a_password_that_looks_like_a_host_is_a_password() {
    let workspace = Workspace::new();
    let asking = Asking::new();
    let port = asking.server.address.port();
    let url = format!("http://x:%40localhost%3a9%2f@localhost:{port}/a.git");
    workspace.every_command_fails(&url, REFUSED);
    // It is asked about the server that refused the password, and about no other.
    let asked = workspace.asked();
    let host = format!("host=localhost:{port}");
    let mut hosts = asked.lines().filter(|line| line.starts_with("host="));
    assert!(
        !asked.is_empty() && hosts.all(|line| line == host),
        "{asked}"
    );
    let sent = asking.take();
    assert!(sent.iter().any(|it| it == "x:@localhost:9/"), "{sent:?}");
    let answer = format!(":for-localhost:{port}");
    let expected = |it: &String| it.is_empty() || it == "x:@localhost:9/" || it.ends_with(&answer);
    assert!(sent.iter().all(expected), "{sent:?}");
}

#[test]
fn an_address_with_two_readings_of_its_host_is_refused_before_anything_is_sent() {
    let workspace = Workspace::new();
    let asking = Asking::new();
    let port = asking.server.address.port();
    let rule = format!("url.http://github.com%2f.localhost:{port}/.insteadOf");
    workspace.git(
        workspace.temp.path(),
        &["config", "--global", &rule, "short:"],
    );
    for url in [
        format!("http://github.com%2f.localhost:{port}/a.git"),
        format!("http://github.com%3f.localhost:{port}/a.git"),
        format!("http://github.com%23.localhost:{port}/a.git"),
        format!("http://github.com%5c.localhost:{port}/a.git"),
        format!("http://github.com%40localhost:{port}/a.git"),
        format!("HTTP://github.com?.localhost:{port}/a.git"),
        format!("http://github.com#@localhost:{port}/a.git"),
        format!("http://github.com?@localhost:{port}/a.git"),
        "short:a.git".to_owned(),
        // Numbers: macOS reads the first one as 127.0.0.1, others as 87.0.0.1.
        format!("http://0127.0.0.1:{port}/a.git"),
        format!("http://127.0.0.01:{port}/a.git"),
        format!("http://x:p@127.1:{port}/a.git"),
        format!("http://0x7f.0.0.1:{port}/a.git"),
        format!("http://2130706433:{port}/a.git"),
        format!("http://127.0.0.1.:{port}/a.git"),
    ] {
        // `clone` and `repo clone` refuse some of them earlier, in other words.
        workspace.every_command_fails(&url, "InvalidRequest");
        assert_eq!(workspace.asked(), "", "{url}");
        assert!(asking.take().is_empty(), "{url}");
    }
}

/// On its own address a server may send gwz on to any place, and gwz signs in there.
#[test]
fn a_redirect_on_the_same_server_is_followed_and_signed_in_to() {
    let workspace = Workspace::new();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&sent);
    let server = Server::new(move |mut stream| {
        let (request, _) = read_request(&mut stream);
        let path = request.split(' ').nth(1).unwrap();
        let Some(rest) = path.strip_prefix("/a.git") else {
            seen.lock().unwrap().push(sign_in(&request));
            let _ = stream.write_all(ASK.as_bytes());
            return;
        };
        let host = header(&request, "host").unwrap();
        let _ = write!(
            stream,
            "HTTP/1.1 302 Fixture\r\nLocation: http://{host}/b.git{rest}\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n"
        );
    });
    workspace.every_command_fails(&server.url(""), REFUSED);
    let host = server.address.to_string();
    assert_eq!(lines(&workspace.asked(), "host="), only(&host));
    let (sent, own) = (sent.lock().unwrap(), format!("u:for-{host}"));
    assert!(sent.contains(&own), "{sent:?}");
    assert!(
        sent.iter().all(|it| *it == own || it.is_empty()),
        "{sent:?}"
    );
}

/// Such an address could be read as one of another host.
#[test]
fn a_redirect_to_an_address_with_a_user_name_is_not_followed() {
    let workspace = Workspace::new();
    let asking = Asking::new();
    let host = asking.server.address;
    for user in ["x", "u:p", "x:%40github.com%2f", "x%0ahost=github.com:p"] {
        for asks_first in [false, true] {
            let server = redirecting(asks_first, format!("http://{user}@{host}/b.git"));
            let why = "the server redirects to an address that can be read in more than one way";
            workspace.every_command_fails(&server.url("u:own-password@"), why);
            assert_eq!(workspace.asked(), "");
            assert_eq!(asking.take(), [""; 0]);
        }
    }
}

/// Neither another host nor another port of the same one gets an answer of its own.
#[test]
fn a_redirect_to_another_server_gets_no_sign_in() {
    a_redirect_leads_elsewhere(false);
}

/// Nor the one that the old server has been given.
#[test]
fn a_sign_in_to_the_old_server_does_not_go_along_with_a_redirect() {
    a_redirect_leads_elsewhere(true);
}

fn a_redirect_leads_elsewhere(asks_first: bool) {
    let workspace = Workspace::new();
    let asking = Asking::new();
    let port = asking.server.address.port();
    for name in ["localhost", "127.0.0.1"] {
        let to = format!("http://{name}:{port}/a.git");
        let old = redirecting(asks_first, to.clone());
        for user in ["", "u:own-password@"] {
            workspace.every_command_fails(&old.url(user), ELSEWHERE);
            let sent = asking.take();
            assert!(sent.iter().all(String::is_empty), "{to} {sent:?}");
            let hosts = lines(&workspace.asked(), "host=");
            let old = only(&old.address.to_string());
            assert!(hosts.is_empty() || hosts == old, "{to} {hosts:?}");
        }
    }
}

/// The user's settings put a sign-in into the address. It is for the old host only,
/// whether they name all of the address or its start.
#[test]
fn a_sign_in_from_the_settings_does_not_go_along_with_a_redirect() {
    let asking = Asking::new();
    let to = format!("http://localhost:{}/a.git", asking.server.address.port());
    let old = redirecting(true, to);
    for (key, end) in [
        ("insteadOf", "/a.git"),
        ("insteadOf", "/"),
        ("pushInsteadOf", "/a.git"),
    ] {
        let workspace = Workspace::new();
        let rule = format!("url.http://own:secret@{}{end}.{key}", old.address);
        let plain = format!("http://{}{end}", old.address);
        let set = ["config", "--global", &rule, &plain];
        workspace.git(workspace.temp.path(), &set);
        workspace.every_command_fails(&old.url(""), ELSEWHERE);
        let sent = asking.take();
        assert!(sent.iter().all(String::is_empty), "{rule} {sent:?}");
        // The same for an address that is only for pushes.
        let member = workspace.member();
        let push = ["remote", "set-url", "--push", "origin", &old.url("")];
        workspace.git(&member, &push);
        workspace.commit(&member);
        let push = ["push", "--target", "repos/app"];
        let output = workspace.gwz().args(push).output().unwrap();
        assert!(text(&output).contains(ELSEWHERE), "{output:?}");
        let sent = asking.take();
        assert!(sent.iter().all(String::is_empty), "{rule} {sent:?}");
    }
}

#[test]
fn a_redirect_to_another_scheme_is_refused() {
    let workspace = Workspace::new();
    let server = redirecting(true, "ftp://127.0.0.1/a.git".to_owned());
    workspace.every_command_fails(&server.url("u:p@"), "RemoteProtocolError");
}

/// As in 1.0.22, for each command, and the settings keep the address.
#[test]
fn a_public_repository_behind_a_redirect_to_another_host_works() {
    let workspace = Workspace::new();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let new = serving(&workspace, false, &sent);
    let old = redirecting(false, format!("http://localhost:{}", new.address.port()));
    for user in ["", "u@", "u:own-password@"] {
        workspace.every_command_works(&format!("http://{user}{}/app.git", old.address));
    }
    // The user's settings may put a sign-in into the address.
    for end in ["/", "/app.git"] {
        let rule = format!("url.http://u:own-password@{}{end}.insteadOf", old.address);
        let plain = format!("http://{}{end}", old.address);
        let set = ["config", "--global", &rule, &plain];
        workspace.git(workspace.temp.path(), &set);
        workspace.every_command_works(&format!("http://{}/app.git", old.address));
    }
    assert_eq!(workspace.asked(), "");
    assert!(sent.lock().unwrap().iter().all(String::is_empty));
    // Every call obeys the setting, as plain Git.
    let no = ["config", "--global", "http.followRedirects", "false"];
    workspace.git(workspace.temp.path(), &no);
    let url = format!("http://{}/app.git", old.address);
    let why = "the server redirects to another address, and gwz does not follow that here";
    workspace.every_command_fails(&url, why);
}

/// The helper signs in, for each command and form of address.
#[test]
fn a_private_repository_works() {
    let workspace = Workspace::new();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let new = serving(&workspace, true, &sent);
    let port = new.address.port();
    let base = format!("url.http://localhost:{port}/.insteadOf");
    workspace.git(
        workspace.temp.path(),
        &["config", "--global", &base, "short:"],
    );
    for url in [
        format!("http://127.0.0.1:{port}/app.git"),
        format!("http://localhost:{port}/app.git"),
        format!("http://LocalHost:{port}/app.git"),
        format!("http://a%40b.c@localhost:{port}/app.git"),
        format!("http://DOM%5Ca%20b@localhost:{port}/app.git"),
        "short:app.git".to_owned(),
    ] {
        workspace.every_command_works(&url);
        assert!(!workspace.asked().is_empty(), "{url}");
    }
    // A password in the address needs no helper.
    let own = format!("http://u:for-%40me%2F@localhost:{port}/app.git");
    workspace.every_command_works(&own);
    assert_eq!(workspace.asked(), "");
    // Reads at one address and writes at another.
    let member = workspace.member();
    let read = workspace.path("app.git");
    let write = format!("http://127.0.0.1:{port}/app.git");
    workspace.git(&member, &["remote", "set-url", "origin", &read]);
    workspace.git(&member, &["remote", "set-url", "--push", "origin", &write]);
    workspace.commit(&member);
    workspace.succeeds(&["push", "--target", "repos/app"]);
    assert!(!workspace.asked().is_empty());
}

/// Hands each connection to `answer`, one after the other, until dropped.
struct Server {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    fn new(answer: impl FnMut(TcpStream) + Send + 'static) -> Self {
        Self::at(TcpListener::bind("127.0.0.1:0").unwrap(), answer)
    }

    fn at(listener: TcpListener, mut answer: impl FnMut(TcpStream) + Send + 'static) -> Self {
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let worker = thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let stream = stream.unwrap();
                let patience = Some(Duration::from_secs(30));
                stream.set_read_timeout(patience).unwrap();
                answer(stream);
            }
        });
        Self {
            address,
            stop,
            worker: Some(worker),
        }
    }

    fn url(&self, user: &str) -> String {
        format!("http://{user}{}/a.git", self.address)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the worker's accept.
        drop(TcpStream::connect(self.address));
        drop(self.worker.take().map(JoinHandle::join));
    }
}

/// Asks for a sign-in, refuses every one, and keeps what each request carried.
struct Asking {
    server: Server,
    sent: Arc<Mutex<Vec<String>>>,
}

impl Asking {
    fn new() -> Self {
        Self::at(TcpListener::bind("127.0.0.1:0").unwrap())
    }

    fn at(listener: TcpListener) -> Self {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&sent);
        let server = Server::at(listener, move |mut stream| {
            let (request, _) = read_request(&mut stream);
            seen.lock().unwrap().push(sign_in(&request));
            let _ = stream.write_all(ASK.as_bytes());
        });
        Self { server, sent }
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.sent.lock().unwrap())
    }

    /// The helper puts the host that it was asked about into its answer.
    fn saw_only_answers_for(&self, hosts: &[&str]) {
        let answers: BTreeSet<String> = self
            .take()
            .iter()
            .filter_map(|sent| Some(sent.split_once(":for-")?.1.to_owned()))
            .collect();
        assert_eq!(
            answers,
            hosts.iter().map(|host| (*host).to_owned()).collect()
        );
    }
}

/// Sends every request on to the same path below `place`, or to `place` itself if it
/// names a repository. Asks for a sign-in before it does, and with it once more, if
/// `asks`: libgit2 sends one along only to an address that comes with a question.
fn redirecting(asks: bool, place: String) -> Server {
    Server::new(move |mut stream| {
        let (request, _) = read_request(&mut stream);
        if asks && sign_in(&request).is_empty() {
            let _ = stream.write_all(ASK.as_bytes());
            return;
        }
        let path = request.split(' ').nth(1).unwrap();
        let path = match place.ends_with(".git") {
            true => &path[path.find(".git").unwrap() + 4..],
            false => path,
        };
        let ask = match asks {
            true => "WWW-Authenticate: Basic realm=\"fixture\"\r\n",
            false => "",
        };
        let _ = write!(
            stream,
            "HTTP/1.1 302 Fixture\r\n{ask}Location: {place}{path}\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n"
        );
    })
}

/// Serves the workspace's bare repositories for reading and writing, to those who
/// sign in if they are `private`.
fn serving(workspace: &Workspace, private: bool, sent: &Arc<Mutex<Vec<String>>>) -> Server {
    let base = workspace.temp.path().to_owned();
    let sent = Arc::clone(sent);
    Server::new(move |mut stream| {
        let (request, body) = read_request(&mut stream);
        let signed = sign_in(&request);
        let known = !private || signed.contains(":for-");
        sent.lock().unwrap().push(signed);
        if !known {
            let _ = stream.write_all(ASK.as_bytes());
            return;
        }
        let path = request.split(' ').nth(1).unwrap();
        let name = &path[1..path.find(".git").unwrap() + 4];
        let service = match request.contains("git-receive-pack") {
            true => "receive-pack",
            false => "upload-pack",
        };
        let mut git = Command::new("git");
        git.args([service, "--stateless-rpc"]);
        let (kind, mut answer) = if request.starts_with("GET ") {
            git.arg("--advertise-refs");
            let line = format!("# service=git-{service}\n");
            let start = format!("{:04x}{line}0000", line.len() + 4);
            ("advertisement", start.into_bytes())
        } else {
            ("result", Vec::new())
        };
        let mut git = git
            .arg(base.join(name))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = git.stdin.take().unwrap().write_all(&body);
        answer.extend(git.wait_with_output().unwrap().stdout);
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\
             Content-Type: application/x-git-{service}-{kind}\r\n\r\n",
            answer.len()
        );
        let _ = stream.write_all(&answer);
    })
}

/// The value of a header, whose name may be written in small or large letters.
fn header<'a>(request: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = request.lines().filter_map(|line| line.split_once(": "));
    lines.find_map(|(key, value)| key.eq_ignore_ascii_case(name).then_some(value))
}

/// Reads one HTTP request: its headers and its body. Closing with bytes unread can
/// reset the connection before the client sees the answer.
fn read_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
    fn until(stream: &mut TcpStream, end: &[u8]) -> String {
        let mut text = Vec::new();
        let mut byte = [0];
        while !text.ends_with(end) && matches!(stream.read(&mut byte), Ok(1)) {
            text.push(byte[0]);
        }
        String::from_utf8_lossy(&text).into_owned()
    }
    let headers = until(stream, b"\r\n\r\n");
    let mut body = Vec::new();
    if header(&headers, "transfer-encoding") == Some("chunked") {
        while let Ok(length @ 1..) = usize::from_str_radix(until(stream, b"\r\n").trim(), 16) {
            let mut chunk = vec![0; length + 2];
            let _ = stream.read_exact(&mut chunk);
            body.extend_from_slice(&chunk[..length]);
        }
        until(stream, b"\r\n");
    } else {
        let length = header(&headers, "content-length");
        let length = length.map_or(0, |length| length.parse().unwrap());
        body.resize(length, 0);
        let _ = stream.read_exact(&mut body);
    }
    (headers, body)
}

/// The user name and password that a request carries, or nothing.
fn sign_in(request: &str) -> String {
    let basic = header(request, "authorization").and_then(|value| value.strip_prefix("Basic "));
    let Some(code) = basic else {
        return String::new();
    };
    let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut bits, mut count, mut text) = (0u32, 0, Vec::new());
    for letter in code.trim().trim_end_matches('=').bytes() {
        let value = letters.iter().position(|it| *it == letter).unwrap();
        bits = bits << 6 | u32::try_from(value).unwrap();
        count += 6;
        if count >= 8 {
            count -= 8;
            text.push((bits >> count & 0xff) as u8);
        }
    }
    String::from_utf8(text).unwrap()
}

/// The values of the lines with this key that the helper has been given, each once.
fn lines(asked: &str, key: &str) -> BTreeSet<String> {
    let values = asked.lines().filter_map(|line| line.strip_prefix(key));
    values.map(str::to_owned).collect()
}

fn only(value: &str) -> BTreeSet<String> {
    BTreeSet::from([value.to_owned()])
}

fn text(output: &Output) -> String {
    let [out, err] = [&output.stdout, &output.stderr].map(|it| String::from_utf8_lossy(it));
    format!("{out}{err}")
}

/// A workspace with one member. Its credential helper writes down what it is asked,
/// and answers with the user name `u` and the password `for-HOST`.
struct Workspace {
    temp: TempDir,
    root: PathBuf,
}

impl Workspace {
    fn new() -> Self {
        let temp = TempDir::new("sign");
        fs::create_dir_all(temp.path().join("home/.ssh")).unwrap();
        let asked = temp.path().join("asked");
        let asked = asked.to_str().unwrap().replace('\\', "/");
        let root = temp.path().join("workspace");
        fs::create_dir(&root).unwrap();
        fs::write(
            temp.path().join("home/.gitconfig"),
            format!(
                "[user]\nname = Fixture\nemail = fixture@example.invalid\n\
                 [init]\ndefaultBranch = main\n[credential]\nhelper = \"!f() {{ \
                 q=$(cat); printf '%s\\\\n' \\\"$q\\\" >>'{asked}'; echo username=u; echo password=for-$(\
                 printf '%s\\\\n' \\\"$q\\\" | sed -n 's/^host=//p' | tail -1); }}; f\"\n"
            ),
        )
        .unwrap();
        let workspace = Self { temp, root };
        let temp = workspace.temp.path();
        let app = workspace.path("app.git");
        let seed = workspace.path("seed");
        workspace.git(temp, &["init", "-q", "--bare", &app]);
        workspace.git(temp, &["init", "-q", &seed]);
        workspace.commit(Path::new(&seed));
        workspace.git(Path::new(&seed), &["push", "-q", &app, "HEAD:main"]);
        workspace.succeeds(&["init", "--path", "repos", &app]);
        let member = workspace.member();
        workspace.git(&member, &["checkout", "-q", "-B", "main"]);
        workspace.git(&member, &["branch", "-q", "-u", "origin/main"]);
        workspace
    }

    fn path(&self, name: &str) -> String {
        self.temp.path().join(name).to_str().unwrap().to_owned()
    }

    fn member(&self) -> PathBuf {
        self.root.join("repos/app")
    }

    /// Each question that the helper has been asked since the last call.
    fn asked(&self) -> String {
        let file = self.path("asked");
        let asked = fs::read_to_string(&file).unwrap_or_default();
        let _ = fs::remove_file(file);
        asked
    }

    /// Runs each command that contacts a remote with `url` as the remote. Every one
    /// must fail and say `why`. Gives back what they said.
    fn every_command_fails(&self, url: &str, why: &str) -> Vec<String> {
        let member = self.member();
        self.commit(&member);
        self.git(&member, &["remote", "set-url", "origin", url]);
        let clone = self.path("clone");
        let commands = [
            &["fetch", "--target", "repos/app"][..],
            &["push", "--target", "repos/app"],
            &["pull", "--target", "repos/app"],
            &[
                "--target",
                "repos/app",
                "tag",
                "--list",
                "--remote",
                "origin",
            ],
            &[
                "--target",
                "repos/app",
                "tag",
                "--fetch",
                "--remote",
                "origin",
            ],
            &["repo", "clone", url, "repos/copy"],
            &["clone", url, &clone],
            // Reads the manifest from the remote before it clones.
            &["--target", "repos/app", "clone", url, &clone],
        ];
        let run = |command: &&[&str]| {
            let output = self.gwz().args(*command).output().unwrap();
            let answer = text(&output);
            assert!(!output.status.success(), "{url} {command:?} {answer}");
            assert!(answer.contains(why), "{url} {command:?} {answer}");
            format!("{command:?} {answer}")
        };
        commands.iter().map(run).collect()
    }

    /// Clones from `url`, pushes there, and gets what is new there.
    fn every_command_works(&self, url: &str) {
        let member = self.member();
        self.git(&member, &["remote", "set-url", "origin", url]);
        let seed = PathBuf::from(self.path("seed"));
        let app = self.path("app.git");
        let news = |tag: &str| {
            self.git(&seed, &["pull", "-q", "--ff-only", &app, "main"]);
            self.commit(&seed);
            self.git(&seed, &["tag", "-f", tag]);
            self.git(&seed, &["push", "-q", "-f", &app, "HEAD:main", tag]);
        };
        news("fetched");
        self.succeeds(&["fetch", "--target", "repos/app"]);
        self.git(
            &member,
            &["merge-base", "--is-ancestor", "fetched", "origin/main"],
        );
        news("pulled");
        self.succeeds(&["pull", "--target", "repos/app"]);
        self.git(&member, &["merge-base", "--is-ancestor", "pulled", "HEAD"]);
        self.commit(&member);
        self.succeeds(&["push", "--target", "repos/app"]);
        // The push also moved the branch that follows the remote.
        self.git(&member, &["diff", "--quiet", "HEAD", "origin/main"]);
        let head = self.git(&member, &["rev-parse", "HEAD"]);
        assert_eq!(self.git(&member, &["rev-parse", "origin/main"]), head);
        assert_eq!(self.git(Path::new(&app), &["rev-parse", "main"]), head);
        self.git(Path::new(&app), &["tag", "-f", "listed"]);
        let tag = ["--target", "repos/app", "tag"];
        let list = [&tag[..], &["--list", "--remote", "origin"]].concat();
        assert!(self.succeeds(&list).contains("listed"), "{url}");
        self.git(&member, &["tag", "-d", "pulled"]);
        self.succeeds(&[&tag[..], &["--fetch", "--remote", "origin"]].concat());
        self.git(
            &member,
            &["rev-parse", "-q", "--verify", "refs/tags/pulled"],
        );

        let copies = fs::read_dir(self.root.join("repos")).unwrap().count();
        let copy = format!("repos/copy{copies}");
        self.succeeds(&["repo", "clone", url, &copy]);
        for repository in [&member, &self.root.join(copy)] {
            let kept = self.git(repository, &["config", "--get", "remote.origin.url"]);
            assert_eq!(kept, url);
            let settings = fs::read_to_string(repository.join(".git/config")).unwrap();
            assert!(!settings.contains("[url"), "{url} {settings}");
            self.git(
                repository,
                &["rev-parse", "-q", "--verify", "main@{upstream}"],
            );
        }
        // The manifest is read from the remote before the clone, and is not there.
        let clone = self.path("clone");
        let read = ["--target", "repos/app", "clone", url, &clone];
        let output = self.gwz().args(read).output().unwrap();
        let missing = text(&output).contains("remote has no workspace manifest");
        assert!(missing, "{url} {}", text(&output));
    }

    fn commit(&self, repository: &Path) {
        let commit = ["commit", "-q", "--allow-empty", "-m", "fixture"];
        self.git(repository, &commit);
    }

    fn succeeds(&self, args: &[&str]) -> String {
        let output = self.gwz().args(args).output().unwrap();
        assert!(output.status.success(), "{args:?} {}", text(&output));
        text(&output)
    }

    fn git(&self, directory: &Path, args: &[&str]) -> String {
        let mut git = Command::new("git");
        self.isolate(git.arg("-C").arg(directory).args(args));
        let output = git.output().unwrap();
        assert!(output.status.success(), "{args:?} {}", text(&output));
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn gwz(&self) -> Command {
        let mut gwz = Command::new(env!("CARGO_BIN_EXE_gwz"));
        self.isolate(gwz.current_dir(&self.root));
        // `GWZ_TEST_CORE=child` runs all of this with the core in a process of its own.
        if let Ok(place) = std::env::var("GWZ_TEST_CORE") {
            gwz.args(["--core-process", &place]);
        }
        gwz
    }

    /// The child sees no key, agent, setting or credential of the user's.
    fn isolate(&self, command: &mut Command) {
        command
            .env("HOME", self.temp.path().join("home"))
            .env("USERPROFILE", self.temp.path().join("home"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("SSH_AUTH_SOCK");
    }
}

#[cfg(unix)]
mod unix {
    //! An `sshd` that asks for a password, one process for each connection.

    use super::*;
    use std::os::fd::OwnedFd;

    const SSHD: &str = "/usr/sbin/sshd";

    #[test]
    fn an_ssh_server_that_asks_for_a_password_gets_one_for_its_own_host_only() {
        if !Path::new(SSHD).exists() {
            eprintln!("not tested: {SSHD} is missing");
            return;
        }
        let workspace = Workspace::new();
        let key = workspace.path("key");
        let made = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f", &key])
            .status()
            .unwrap();
        assert!(made.success());
        let config = workspace.path("sshd_config");
        let visits = Arc::new(Mutex::new(0));
        let visit = Arc::clone(&visits);
        let settings = format!(
            "HostKey {key}\nUsePAM no\nStrictModes no\nPubkeyAuthentication no\n\
             PasswordAuthentication yes\nKbdInteractiveAuthentication no\nPidFile none\n"
        );
        fs::write(&config, settings).unwrap();
        let server = Server::new(move |stream| {
            *visit.lock().unwrap() += 1;
            let mut session = Command::new(SSHD)
                .args(["-i", "-f", &config])
                .stdin(OwnedFd::from(stream.try_clone().unwrap()))
                .stdout(OwnedFd::from(stream))
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let _ = session.wait();
        });
        let port = server.address.port();
        let public = fs::read_to_string(format!("{key}.pub")).unwrap();
        let host_key = public.split(' ').take(2).collect::<Vec<_>>().join(" ");
        let names = [
            "127.0.0.1",
            "localhost",
            "0127.0.0.1",
            "github.com#.localhost",
            "github.com?.localhost",
            "ｇithub.localhost",
        ];
        let known = names.map(|it| format!("[{it}]:{port} {host_key}\n"));
        fs::write(workspace.path("home/.ssh/known_hosts"), known.concat()).unwrap();

        // The last one is asked about as it is written. Only macOS finds this server there.
        let hosts = match cfg!(target_os = "macos") {
            true => &["127.0.0.1", "localhost", "0127.0.0.1"][..],
            false => &["127.0.0.1", "localhost"],
        };
        for host in hosts {
            let url = format!("ssh://x@{host}:{port}/a.git");
            workspace.every_command_fails(&url, "the server refused the password from");
            let hosts = lines(&workspace.asked(), "host=");
            assert_eq!(hosts, only(&format!("{host}:{port}")));
        }
        // What the user sees of it says so too.
        for (form, said) in [
            (&["--json"][..], "\"credential_method\":\"helper\""),
            (&[], "credential=helper"),
        ] {
            let fetch = [form, &["--verbose", "fetch", "--target", "repos/app"]].concat();
            let answer = text(&workspace.gwz().args(fetch).output().unwrap());
            let answer = answer.replace(": \"", ":\"");
            assert!(answer.contains(said), "{answer}");
        }
        workspace.asked();
        // A helper would take the start of these for the host.
        *visits.lock().unwrap() = 0;
        for url in [
            format!("ssh://x@github.com#.localhost:{port}/a.git"),
            format!("ssh://x@github.com?.localhost:{port}/a.git"),
            format!("ssh://x@github.com%23.localhost:{port}/a.git"),
            format!("ssh://x@github.com%3f.localhost:{port}/a.git"),
            format!("ssh://x@github.com%2f.localhost:{port}/a.git"),
            format!("[x@github.com#.localhost:{port}]:a.git"),
            format!("[x:p@github.com/.localhost:{port}]:a.git"),
        ] {
            workspace.every_command_fails(&url, "an unusable host or user name");
            assert_eq!(workspace.asked(), "", "{url}");
        }
        assert_eq!(*visits.lock().unwrap(), 0);
        // Its letters stand for a plain name. Only macOS finds this server there, and not
        // every version of it.
        let url = format!("ssh://x@ｇithub.localhost:{port}/a.git");
        let found = ("ｇithub.localhost", port).to_socket_addrs().is_ok();
        let why = match cfg!(target_os = "macos") && found {
            true => "the host cannot be told for certain from the address",
            false => "",
        };
        workspace.every_command_fails(&url, why);
        assert_eq!(workspace.asked(), "");
        for url in [
            format!("ssh://github.com#@localhost:{port}/a.git"),
            format!("ssh://github.com?@localhost:{port}/a.git"),
        ] {
            workspace.every_command_fails(&url, "");
            let hosts = lines(&workspace.asked(), "host=");
            assert_eq!(hosts, only(&format!("localhost:{port}")), "{url}");
        }
        // Without a scheme.
        let url = format!("[x@localhost:{port}]:a.git");
        workspace.every_command_fails(&url, "the server refused the password from");
        let host = only(&format!("localhost:{port}"));
        assert_eq!(lines(&workspace.asked(), "host="), host);
        // Without a user name the one asked about is `git`.
        let url = format!("[localhost:{port}]:a.git");
        workspace.every_command_fails(&url, "the server refused the password from");
        let asked = workspace.asked();
        assert_eq!(lines(&asked, "host="), host);
        assert_eq!(lines(&asked, "username="), only("git"));
    }
}
