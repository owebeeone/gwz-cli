//! Everyday commands on a computer without Git: every one of them works, and where only
//! Git can do the work, gwz says why and changes nothing.
//!
//! gwz runs with an empty folder as its `PATH` and a home of its own. The repositories
//! are looked at with libgit2.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use git2::{Repository, Signature};

// The crate's temp-dir helper, shared with the unit tests.
#[path = "../src/tests/temp_dir.rs"]
mod temp_dir;

use temp_dir::TempDir;

/// A workspace with the member `app`, whose remote is a folder.
struct Place {
    folder: TempDir,
}

impl Place {
    fn new() -> Self {
        let place = Self {
            folder: TempDir::new("without-git"),
        };
        for name in ["home/.gwz.conf", "no-programs", "ws"] {
            fs::create_dir_all(place.at(name)).unwrap();
        }
        let person = "[user]\n\tname = A Person\n\temail = a@example.invalid\n";
        fs::write(
            place.at("home/.gitconfig"),
            format!("{person}[init]\n\tdefaultBranch = main\n"),
        )
        .unwrap();
        let mut options = git2::RepositoryInitOptions::new();
        options.bare(true).initial_head("main");
        let remote = Repository::init_opts(place.at("remote.git"), &options).unwrap();
        let tree = remote.treebuilder(None).unwrap().write().unwrap();
        let tree = remote.find_tree(tree).unwrap();
        let someone = Signature::now("Someone", "s@example.invalid").unwrap();
        remote
            .commit(Some("HEAD"), &someone, &someone, "first", &tree, &[])
            .unwrap();
        place.works(&["init"]);
        place.works(&["repo", "clone", &place.remote(), "app"]);
        place
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn remote(&self) -> String {
        self.at("remote.git").to_str().unwrap().to_owned()
    }

    fn app(&self) -> Repository {
        Repository::open(self.at("ws/app")).unwrap()
    }

    fn settings(&self, text: &str) {
        fs::write(self.at("home/.gwz.conf/config"), text).unwrap();
    }

    fn gwz(&self, arguments: &[&str]) -> Output {
        self.gwz_in(&self.at("ws"), &self.at("no-programs"), arguments)
    }

    fn gwz_in(&self, folder: &Path, programs: &Path, arguments: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_gwz"));
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().to_uppercase().starts_with("GIT_") || name == "EMAIL" {
                command.env_remove(name);
            }
        }
        let home = self.at("home");
        command
            .current_dir(folder)
            .env("PWD", folder)
            .env("PATH", programs)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("XDG_CONFIG_HOME", home.join("none"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(arguments);
        command.output().unwrap()
    }

    fn works(&self, arguments: &[&str]) -> String {
        done(arguments, &self.gwz(arguments))
    }

    /// The member `zoo` beside `app`, each with a change, and `zoo` with a hook for Git.
    fn zoo_needs_git(&self) {
        self.works(&["repo", "clone", &self.remote(), "zoo"]);
        self.change("one.txt", "1\n");
        fs::write(self.at("ws/zoo/one.txt"), "1\n").unwrap();
        self.works(&["add", "zoo/one.txt"]);
        let zoo = Repository::open(self.at("ws/zoo")).unwrap();
        let mut config = zoo.config().unwrap();
        config.set_str("hook.mine.event", "any").unwrap();
    }

    /// The command fails for want of Git, says `why`, and changes no commit and no tag.
    fn needs_git(&self, arguments: &[&str], why: &str) {
        let state = || {
            let app = self.app();
            let head = app.head().unwrap().peel_to_commit().unwrap().id();
            let tags = app.tag_names(None).unwrap().len();
            (head, tags, staged(&app))
        };
        let before = state();
        let output = self.gwz(arguments);
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{arguments:?}");
        let expected = format!("needs the program git, which was not found: {why}");
        assert!(said.contains(&expected), "{arguments:?}: {said}");
        assert_eq!(state(), before, "{arguments:?}");
    }

    fn change(&self, name: &str, text: &str) {
        fs::write(self.at("ws/app").join(name), text).unwrap();
        self.works(&["add", &format!("app/{name}")]);
    }
}

fn done(arguments: &[&str], output: &Output) -> String {
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{arguments:?}: {error}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn staged(repository: &Repository) -> Vec<(Vec<u8>, git2::Oid)> {
    let index = repository.index().unwrap();
    index.iter().map(|entry| (entry.path, entry.id)).collect()
}

fn subject(repository: &Repository) -> String {
    let commit = repository.head().unwrap().peel_to_commit().unwrap();
    commit.summary().unwrap().unwrap().to_owned()
}

#[test]
fn every_everyday_command_works() {
    let place = Place::new();
    place.change("one.txt", "1\n");
    assert!(place.works(&["status"]).contains("one.txt"));
    assert!(place.works(&["diff", "--cached"]).contains("one.txt"));
    place.works(&["commit", "-m", "one"]);
    assert_eq!(subject(&place.app()), "one");
    place.works(&["--target", "app", "tag", "light"]);
    place.works(&["--target", "app", "tag", "v1", "-m", "release one"]);
    let app = place.app();
    let note = app.revparse_single("refs/tags/v1").unwrap();
    assert_eq!(
        note.as_tag().unwrap().message().unwrap(),
        Some("release one\n")
    );
    place.works(&["--target", "app", "tag", "--delete", "light"]);

    place.works(&["--target", "app", "branch", "--create", "side", "--switch"]);
    place.change("two.txt", "2\n");
    place.works(&["commit", "-m", "two"]);
    place.works(&["--target", "app", "materialize", "--switch", "main"]);
    place.change("three.txt", "3\n");
    place.works(&["commit", "-m", "three"]);
    place.works(&["--target", "app", "merge", "side"]);
    let app = place.app();
    assert_eq!(
        app.head().unwrap().peel_to_commit().unwrap().parent_count(),
        2
    );

    let all = place.works(&["--target", "app", "log"]);
    for subject in ["first", "one", "two", "three"] {
        assert!(all.contains(subject), "{all}");
    }
    let one = place.works(&["log", "--", "app/one.txt"]);
    assert!(one.contains(" one"), "{one}");
    assert!(!one.contains(" two") && !one.contains(" three"), "{one}");

    place.works(&["--target", "app", "push"]);
    place.works(&["--target", "app", "tag", "--push", "v1"]);
    place.works(&["--target", "app", "fetch"]);
    place.works(&["--target", "app", "pull", "--head"]);
    let remote = Repository::open(place.at("remote.git")).unwrap();
    let pushed = remote.head().unwrap().target();
    assert_eq!(pushed, place.app().head().unwrap().target());
    assert!(remote.find_reference("refs/tags/v1").is_ok());
}

#[test]
fn what_only_git_can_do_fails_with_the_reason_and_changes_nothing() {
    let place = Place::new();
    place.change("one.txt", "1\n");
    let commit = ["commit", "-m", "one"];
    place.needs_git(&["commit", "-a", "-m", "one"], "only git does commit -a");
    place.needs_git(
        &["--target", "app", "tag", "-s", "v1", "-m", "x"],
        "a signature was asked for",
    );

    let hook = place.at("ws/app/.git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    cfg_if::cfg_if! {
        if #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook, PermissionsExt::from_mode(0o755)).unwrap();
        }
    }
    place.needs_git(&commit, "the hook pre-commit has to run");
    fs::remove_file(&hook).unwrap();

    let sign = |on| {
        let mut config = place.app().config().unwrap();
        config.set_bool("commit.gpgSign", on).unwrap();
    };
    sign(true);
    place.needs_git(&commit, "commit.gpgSign asks for a signature");
    sign(false);

    place.settings("[git]\n\tcommits = program\n");
    let setting = "git.commits in ~/.gwz.conf/config is program";
    place.needs_git(&commit, setting);
    place.needs_git(&["--target", "app", "tag", "v1"], setting);
    place.settings("[git]\n\tcommits = auto\n");
    place.works(&commit);
}

/// Also if only the last of several repositories needs Git.
#[test]
fn what_one_repository_needs_git_for_stops_the_command_before_the_first() {
    let place = Place::new();
    place.works(&["repo", "clone", &place.remote(), "zoo"]);
    let zoo = || Repository::open(place.at("ws/zoo")).unwrap();
    place.works(&["--target", "zoo", "tag", "old"]);
    place.works(&["--target", "app", "tag", "old"]);
    place.change("one.txt", "1\n");
    fs::write(place.at("ws/zoo/one.txt"), "1\n").unwrap();
    place.works(&["add", "zoo/one.txt"]);
    let mut config = zoo().config().unwrap();
    config.set_bool("commit.gpgSign", true).unwrap();
    config.set_bool("tag.gpgSign", true).unwrap();
    let state = || {
        let tags = zoo().tag_names(None).unwrap().len();
        (zoo().head().unwrap().target(), tags, staged(&zoo()))
    };
    let before = state();
    place.needs_git(&["commit", "-m", "one"], "commit.gpgSign asks for");
    place.needs_git(&["tag", "v1"], "tag.gpgSign asks for");
    // A hook that runs for every change of a reference.
    config.set_bool("tag.gpgSign", false).unwrap();
    config.set_str("hook.mine.event", "any").unwrap();
    place.needs_git(&["tag", "--delete", "old"], "the hook hook.mine.event has");
    assert_eq!(state(), before);
}

/// A lock that another command holds, or that one left when it crashed.
#[test]
fn a_repository_that_is_locked_is_named_before_the_first_commit() {
    let place = Place::new();
    place.zoo_needs_git();
    let zoo = Repository::open(place.at("ws/zoo")).unwrap();
    let lock = place.at("ws/zoo/.git/index.lock");
    fs::write(&lock, "").unwrap();
    let before = place.app().head().unwrap().target();
    let fails = |arguments: &[&str]| {
        let output = place.gwz(arguments);
        let said = String::from_utf8_lossy(&output.stderr);
        let expected = "index.lock' exists: another command";
        assert!(said.contains(expected), "{arguments:?}: {said}");
        assert!(!said.contains("program git"), "{arguments:?}: {said}");
        assert_eq!(place.app().head().unwrap().target(), before);
    };
    // Whoever would make the commit: Git, for the hook.
    fails(&["commit", "-m", "one"]);
    zoo.config().unwrap().remove("hook.mine.event").unwrap();
    fails(&["commit", "-m", "one"]);
    let zoo_alone = ["--target", "zoo", "commit", "-m", "one"];
    fails(&[&zoo_alone[..], &["-a"]].concat());
    place.settings("[git]\n\tcommits = program\n");
    fails(&zoo_alone);
    place.settings("");
    fs::remove_file(&lock).unwrap();
    place.works(&["commit", "-m", "one"]);
}

/// The special forms of Git are its own.
#[test]
fn a_path_in_a_form_of_git_says_that_only_git_can_look_for_it() {
    let place = Place::new();
    let output = place.gwz(&["--target", "app", "log", "--", "app/:(icase)ONE.TXT"]);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("only Git can look for"), "{said}");
}

cfg_if::cfg_if! {
    if #[cfg(unix)] {
        /// As on a Mac without the developer tools.
        #[test]
        fn a_git_that_does_not_work_is_no_git() {
            use std::os::unix::fs::PermissionsExt;
            let place = Place::new();
            place.zoo_needs_git();
            let programs = place.at("programs");
            fs::create_dir(&programs).unwrap();
            let git = programs.join("git");
            fs::write(&git, "#!/bin/sh\necho 'no developer tools' >&2\nexit 1\n").unwrap();
            let heads = || {
                ["ws/app", "ws/zoo", "ws"].map(|name| {
                    let repository = Repository::open(place.at(name)).unwrap();
                    let tags = repository.tag_names(None).unwrap().len();
                    (repository.head().ok().and_then(|head| head.target()), tags)
                })
            };
            let before = heads();
            for (mode, said_by_git) in [(0o755, "no developer tools"), (0o644, "ermission denied")] {
                fs::set_permissions(&git, PermissionsExt::from_mode(mode)).unwrap();
                for arguments in [&["commit", "-m", "one"][..], &["tag", "v1", "-m", "one"]] {
                    let output = place.gwz_in(&place.at("ws"), &programs, arguments);
                    let said = String::from_utf8_lossy(&output.stderr);
                    for part in ["which does not work: the hook hook.mine.event", said_by_git] {
                        assert!(said.contains(part), "{arguments:?} {mode:o}: {said}");
                    }
                    assert_eq!(heads(), before, "{arguments:?}");
                }
            }
        }

        /// A condition of Git's configuration counts for a folder by the name that the user
        /// came there by, and by its real one. A commit says the same by gwz and by Git.
        #[test]
        fn a_folder_has_the_name_that_the_user_came_there_by() {
            let place = Place::new();
            std::os::unix::fs::symlink(place.at("ws"), place.at("link")).unwrap();
            let home = place.at("home");
            fs::write(home.join("linked"), "[user]\n\temail = link@example.invalid\n").unwrap();
            let config = home.join(".gitconfig");
            let usual = fs::read_to_string(&config).unwrap();
            let programs = std::env::var_os("PATH").unwrap();
            let programs = Path::new(&programs);
            let real = place.at("ws").canonicalize().unwrap();
            for (condition, from, author) in [
                (place.at("link"), "link", "link@example.invalid"),
                (place.at("link"), "ws", "a@example.invalid"),
                (real.clone(), "link", "link@example.invalid"),
                (real.clone(), "ws", "link@example.invalid"),
            ] {
                let condition = condition.display();
                fs::write(
                    &config,
                    format!("{usual}[includeIf \"gitdir:{condition}/\"]\n\tpath = linked\n"),
                )
                .unwrap();
                for commits in ["auto", "program"] {
                    place.settings(&format!("[git]\n\tcommits = {commits}\n"));
                    let subject = format!("{commits} {condition} {from}");
                    place.change("one.txt", &subject);
                    let arguments = ["commit", "-m", &subject];
                    done(&arguments, &place.gwz_in(&place.at(from), programs, &arguments));
                    let app = place.app();
                    let commit = app.head().unwrap().peel_to_commit().unwrap();
                    assert_eq!(commit.author().email().unwrap(), author, "{subject}");
                }
            }
        }
    }
}
