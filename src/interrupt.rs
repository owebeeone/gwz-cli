//! What a Ctrl-C does to `gwz`.
//!
//! | While this runs | Ctrl-C |
//! |---|---|
//! | `git commit`, `git tag`, `git worktree add` | ends it; `gwz` reports what it has done, then ends |
//! | a commit or a tag that `gwz` makes itself | is heard when that is made, in less than a second; `gwz` reports what it has done, then ends |
//! | libgit2, at work with a remote that is a folder on this machine | ends `gwz` at once: nothing else can stop libgit2 at any moment |
//! | another part of `fetch`, `pull`, `clone`, `push`, `tag`, `materialize`, `repo clone`, `init` with sources | ends a credential helper or a connection; no other repository is started; `gwz` records and reports what it has done, then ends |
//! | a pager, a `gwz forall` command | is the program's to act on; `gwz` waits for it, then ends |
//! | anything else | ends `gwz` at once, and any quiet program with it |
//!
//! The manifest, the lock and their marker are never written while libgit2 works
//! with a remote, so in those commands a first Ctrl-C does not cut that short.
//!
//! A second Ctrl-C ends `gwz` at once, except in the second (`GRACE` in
//! `gwz-process`) that an ended `git commit` gets with its hooks: they still have
//! the terminal, so it may reach only them. A `gwz` started with SIGINT ignored, as
//! in the background of a script, goes on ignoring it.
//!
//! What else ends `gwz` by a signal (a closed terminal, `kill`) does so at once, but not in
//! the middle of a commit or a tag that it makes itself, or while it writes an index: that
//! would leave lock files, and
//! Git then refuses to work in the repository. So that is finished first, also at a second
//! Ctrl-C.

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use gwz_connect::{CallContext, Cancel, CancelGuard, Connector, Several};
use gwz_core::git::{Git2Backend, SharedTerminal, sign_in_rules};
use gwz_http::Http;
use gwz_ssh::Ssh;

/// The Ctrl-C of this run, and the terminal that the programs it can end use.
/// Made once, where the program starts, and lent to whoever starts programs.
#[derive(Default)]
pub(crate) struct Interrupt {
    cancel: Cancel,
    /// None in the background of a script. The shell starts such a job in the
    /// script's own process group, with SIGINT ignored and nothing to read. If
    /// its programs got the terminal, the script would lose the keyboard, and
    /// with it the Ctrl-C.
    terminal: Option<SharedTerminal>,
    /// Whether a Ctrl-C reached `gwz` itself. One typed while a program has the
    /// terminal reaches only that program, and `gwz-process` cancels.
    received: Arc<AtomicBool>,
    /// What reaches remotes, for the whole run: its operations share the connections.
    connector: Option<Arc<dyn Connector>>,
    home: Option<PathBuf>,
    finishing: Finishing,
}

/// Lets nothing end `gwz` in the middle of a piece of work.
#[derive(Clone, Default)]
struct Finishing {
    at_work: Arc<Mutex<()>>,
    signals: platform::OtherSignals,
}

impl Finishing {
    fn run(&self, work: &mut dyn FnMut()) {
        let _at_work = self.finished();
        let _put_off = self.signals.put_off();
        work();
    }

    /// Waits for the work. While the answer lives, no other begins.
    fn finished(&self) -> MutexGuard<'_, ()> {
        self.at_work.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Shown at once, whatever the command prints; on a terminal in place of the progress line.
fn warn(text: &str) {
    let mut stderr = std::io::stderr().lock();
    let clear = match stderr.is_terminal() {
        true => "\r\x1b[K",
        false => "",
    };
    let _ = writeln!(stderr, "{clear}warning: {text}");
}

impl Interrupt {
    /// Installs the handler. The default action stands if that fails, which it
    /// does when SIGINT is ignored.
    pub(crate) fn listen() -> Self {
        let mut interrupt = Self::default();
        let cancel = interrupt.cancel.clone();
        let received = Arc::clone(&interrupt.received);
        let finishing = interrupt.finishing.clone();
        finishing.signals.listen();
        let handler = move || {
            // Whoever starts a program registers a callback first, and looks at
            // the signal after that. So if nobody was waiting, no such program
            // is running, and one that is about to start will not: ending here
            // leaves none behind. Otherwise the main thread has a program to
            // see out, and ends the process afterwards.
            if platform::is_second(&cancel, &received) || !cancel.cancel() {
                let _finished = finishing.finished();
                platform::end(false);
            }
        };
        let heard = ctrlc::try_set_handler(handler).is_ok();
        if heard {
            platform::note_signals(&interrupt.received);
        }
        if heard || std::io::stdin().is_terminal() {
            interrupt.terminal = Some(SharedTerminal::default());
        }
        interrupt
    }

    /// Has every backend made from now on reach remotes through `connector`, or else over
    /// HTTPS, HTTP and SSH, where a server may be silent for `silence`. Without a home
    /// folder an address over SSH is refused. `soon` tells that the command is about to.
    pub(crate) fn reach_remotes(
        &mut self,
        connector: Option<Arc<dyn Connector>>,
        silence: Option<Duration>,
        soon: bool,
    ) {
        let ssh = gwz_ssh::Settings::from_environment(silence);
        self.home = ssh.as_ref().map(|settings| settings.home.clone());
        let home = self.home.clone();
        self.connector = connector.or_else(|| {
            let version = env!("CARGO_PKG_VERSION");
            let http = gwz_http::Settings::from_environment(silence, version);
            let http = Http::new(http).warning(warn);
            if soon {
                http.get_ready();
            }
            let http = http.ruled_by(move || sign_in_rules(home.as_deref()));
            let mut own: Vec<Arc<dyn Connector>> = vec![Arc::new(http)];
            own.extend(ssh.map(|ssh| Arc::new(Ssh::new(ssh)) as Arc<dyn Connector>));
            Some(Arc::new(Several(own)))
        });
    }

    /// A backend whose programs this Ctrl-C ends, and `gwz` itself if libgit2 is
    /// at work with a remote that is a folder.
    pub(crate) fn backend(&self) -> Git2Backend {
        let received = Arc::clone(&self.received);
        let finishing = self.finishing.clone();
        let mut backend = Git2Backend::for_operation(self.cancel.clone(), self.terminal.clone())
            .ending_process_with(move || platform::end(!received.load(Ordering::SeqCst)))
            .finishing_with(move |work| finishing.run(work));
        if let Some(home) = &self.home {
            backend = backend.with_home(home.clone());
        }
        match &self.connector {
            Some(connector) => backend.reaching_remotes_through(Arc::clone(connector)),
            None => backend,
        }
    }

    /// For the calls to remotes that this Ctrl-C ends.
    pub(crate) fn call(&self) -> CallContext {
        CallContext::new(self.cancel.clone(), None)
    }

    pub(crate) fn home(&self) -> Option<&std::path::Path> {
        self.home.as_deref()
    }

    pub(crate) fn lends_terminal(&self) -> bool {
        self.terminal.is_some()
    }

    /// What reaches remotes. Without [`reach_remotes`](Self::reach_remotes) nothing does.
    pub(crate) fn connector(&self) -> Arc<dyn Connector> {
        let nothing = || Arc::new(Several(Vec::new())) as Arc<dyn Connector>;
        self.connector.clone().unwrap_or_else(nothing)
    }

    pub(crate) fn cancel(&self) -> &Cancel {
        &self.cancel
    }

    /// For a program that is given the terminal to itself. While the answer
    /// lives, a Ctrl-C is left to the program, and `gwz` waits.
    pub(crate) fn wait_out(&self) -> Waiting {
        Waiting {
            _guard: self.cancel.on_cancel(|| {}),
            call: self.call(),
            received: Arc::clone(&self.received),
        }
    }

    /// Ends the process: with `code`, or after a Ctrl-C as one that died of it,
    /// also when the handler has not run yet.
    pub(crate) fn exit(&self, code: i32) -> ! {
        let received = self.received.load(Ordering::SeqCst);
        if received || self.cancel.is_cancelled() {
            let _ = std::io::stdout().flush();
            platform::end(!received);
        }
        platform::leave(code)
    }
}

/// See [`Interrupt::wait_out`].
pub(crate) struct Waiting {
    pub(crate) call: CallContext,
    received: Arc<AtomicBool>,
    _guard: CancelGuard,
}

impl Waiting {
    /// To be called when the program has ended. The Ctrl-C that ended it has
    /// reached `gwz` as well, but the handler runs on a thread of its own and
    /// may be a moment behind; this waits for it.
    pub(crate) fn ended(&self, status: ExitStatus) {
        if platform::may_be_ending(&self.received, status) {
            let _ = self.call.wait_until(Instant::now() + HANDLER);
        }
    }
}

/// Far longer than the handler takes. On Windows a failed program costs this.
const HANDLER: Duration = Duration::from_millis(100);

/// The call of a quiet program that no Ctrl-C ends by itself: `gwz` ends at
/// once, and the program with it.
pub(crate) fn unheard() -> CallContext {
    CallContext::new(Cancel::new(), None)
}

#[cfg(unix)]
mod platform {
    use std::sync::atomic::AtomicUsize;

    use super::{Arc, AtomicBool, Cancel, ExitStatus, Ordering, Write as _};
    use rustix::process::{Signal, kill_current_process_group};
    use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
    use signal_hook::flag;
    use signal_hook::low_level::emulate_default_handler;

    /// The signals that end `gwz` by themselves, and can be put off.
    #[derive(Clone)]
    pub(super) struct OtherSignals {
        ends: Arc<AtomicBool>,
        /// The last one, or 0.
        came: Arc<AtomicUsize>,
    }

    impl Default for OtherSignals {
        fn default() -> Self {
            Self {
                ends: Arc::new(AtomicBool::new(true)),
                came: Arc::default(),
            }
        }
    }

    impl OtherSignals {
        /// Without this, or if it fails, nothing puts them off.
        pub(super) fn listen(&self) {
            for signal in [SIGHUP, SIGQUIT, SIGTERM] {
                // As under `nohup`.
                if is_ignored(signal) {
                    continue;
                }
                // First it is noted and then `ends` is read, and `PutOff` does the two in
                // the other order. So one of them always sees it.
                let number = usize::try_from(signal).unwrap_or_default();
                if flag::register_usize(signal, Arc::clone(&self.came), number).is_ok() {
                    let _ = flag::register_conditional_default(signal, Arc::clone(&self.ends));
                }
            }
        }

        /// Until the answer is dropped, which ends the process if one of them came.
        pub(super) fn put_off(&self) -> PutOff<'_> {
            self.ends.store(false, Ordering::SeqCst);
            PutOff(self)
        }
    }

    pub(super) struct PutOff<'a>(&'a OtherSignals);

    impl Drop for PutOff<'_> {
        fn drop(&mut self) {
            self.0.ends.store(true, Ordering::SeqCst);
            let came = self.0.came.load(Ordering::SeqCst);
            if let Ok(signal @ 1..) = i32::try_from(came) {
                let _ = emulate_default_handler(signal);
            }
        }
    }

    fn is_ignored(signal: i32) -> bool {
        let mut now = std::mem::MaybeUninit::<libc::sigaction>::uninit();
        // SAFETY: with no new action it only writes the present one, to a place of that type,
        // which is read only if it was written.
        unsafe {
            libc::sigaction(signal, std::ptr::null(), now.as_mut_ptr()) == 0
                && now.assume_init().sa_sigaction == libc::SIG_IGN
        }
    }

    /// Sets `received` as soon as the signal comes, before the handler runs.
    pub(super) fn note_signals(received: &Arc<AtomicBool>) {
        let _ = flag::register(SIGINT, Arc::clone(received));
    }

    /// The first one may have reached only the program with the terminal. `ctrlc`
    /// can get here before the signal is noted.
    pub(super) fn is_second(cancel: &Cancel, received: &AtomicBool) -> bool {
        received.store(true, Ordering::SeqCst);
        cancel.is_cancelled()
    }

    pub(super) fn may_be_ending(received: &AtomicBool, _status: ExitStatus) -> bool {
        received.load(Ordering::SeqCst)
    }

    /// Dies of SIGINT, which a shell must see to stop a script.
    ///
    /// The shell must also have had the signal itself. The terminal sends it to
    /// the whole foreground group, but a program that `gwz` lends the terminal
    /// to is a group of its own. `tell_group` passes it on to the group that
    /// would have had it: the script, and what `gwz` is in a pipeline with.
    pub(super) fn end(tell_group: bool) -> ! {
        if tell_group {
            let _ = kill_current_process_group(Signal::INT);
        }
        let _ = emulate_default_handler(SIGINT);
        leave(130)
    }

    /// Without what libraries have for the end of a process. Threads may still be at work,
    /// and the crypto library ends the process as crashed if one of them uses it then.
    pub(super) fn leave(code: i32) -> ! {
        let _ = std::io::stdout().flush();
        signal_hook::low_level::exit(code)
    }
}

#[cfg(not(unix))]
mod platform {
    use super::{Arc, AtomicBool, Cancel, ExitStatus, Ordering};

    /// Nothing here can put off what else ends a process.
    #[derive(Clone, Default)]
    pub(super) struct OtherSignals;

    impl OtherSignals {
        pub(super) fn listen(&self) {}

        /// The answer is for the other systems.
        pub(super) fn put_off(&self) -> Self {
            self.clone()
        }
    }

    pub(super) fn note_signals(_received: &Arc<AtomicBool>) {}

    /// `gwz` can see its program die of a Ctrl-C, and cancel, before the same
    /// Ctrl-C gets here.
    pub(super) fn is_second(_cancel: &Cancel, received: &AtomicBool) -> bool {
        received.swap(true, Ordering::SeqCst)
    }

    pub(super) fn may_be_ending(_received: &AtomicBool, status: ExitStatus) -> bool {
        !status.success()
    }

    /// Everything on a console gets its Ctrl-C, the shell included.
    pub(super) fn end(_tell_group: bool) -> ! {
        leave(130)
    }

    /// Here all other threads end first, and nothing of a library runs.
    pub(super) fn leave(code: i32) -> ! {
        std::process::exit(code)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
    use std::process::Command;

    use super::*;

    /// The signal is noted at once, and the handler, which cancels, runs later. The
    /// test runs itself again as the program that ends.
    #[test]
    fn a_signal_whose_handler_has_not_run_yet_still_ends_the_process_as_interrupted() {
        const VARIABLE: &str = "GWZ_TEST_EXIT_AFTER_SIGNAL";
        if std::env::var_os(VARIABLE).is_some() {
            let interrupt = Interrupt::default();
            interrupt.received.store(true, Ordering::SeqCst);
            interrupt.exit(1);
        }
        let name = std::thread::current().name().unwrap().to_owned();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([&name, "--exact"])
            .env(VARIABLE, "1")
            .process_group(0)
            .status()
            .unwrap();
        assert_eq!(status.signal(), Some(signal_hook::consts::SIGINT));
    }

    /// The test runs itself again as the program that works, and sends it the signals.
    #[test]
    fn work_with_lock_files_is_finished_before_a_signal_ends_the_process() {
        use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
        use std::io::BufRead as _;
        const VARIABLE: &str = "GWZ_TEST_WORKS_DURING_SIGNALS";
        if let Some(ignored) = std::env::var_os(VARIABLE) {
            // A background job of a script ignores the last two, and so would this.
            for signal in [SIGHUP, SIGTERM, SIGINT, SIGQUIT] {
                let action = match ignored == "ignored" && signal == SIGHUP {
                    true => libc::SIG_IGN,
                    false => libc::SIG_DFL,
                };
                // SAFETY: a plain system call.
                unsafe { libc::signal(signal, action) };
            }
            let interrupt = Interrupt::listen();
            interrupt.finishing.run(&mut || {
                println!("\nat work");
                let mut line = String::new();
                std::io::stdin().read_line(&mut line).unwrap();
                println!("\nfinished");
            });
            println!("\nafter it");
            std::io::stdin().read_line(&mut String::new()).unwrap();
            interrupt.exit(0);
        }
        let name = std::thread::current().name().unwrap().to_owned();
        for (ignored, during, after, ends, last) in [
            ("no", &[SIGTERM][..], None, Some(SIGTERM), "finished"),
            ("no", &[SIGHUP, SIGHUP], None, Some(SIGHUP), "finished"),
            ("no", &[SIGQUIT], None, Some(SIGQUIT), "finished"),
            ("no", &[SIGINT, SIGINT], None, Some(SIGINT), "finished"),
            ("no", &[], Some(SIGTERM), Some(SIGTERM), "after it"),
            ("ignored", &[SIGHUP], Some(SIGHUP), None, "after it"),
        ] {
            let mut program = Command::new(std::env::current_exe().unwrap())
                .args([&name, "--exact", "--nocapture"])
                .env(VARIABLE, ignored)
                .process_group(0)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let id = rustix::process::Pid::from_child(&program);
            let send = |signal| {
                let signal = rustix::process::Signal::from_named_raw(signal).unwrap();
                rustix::process::kill_process(id, signal).unwrap();
                // Time for the handler, which would end it here.
                std::thread::sleep(Duration::from_millis(50));
            };
            let mut keys = program.stdin.take().unwrap();
            let lines = std::io::BufReader::new(program.stdout.take().unwrap()).lines();
            let mut seen = Vec::new();
            for line in lines {
                let line = line.unwrap();
                match line.as_str() {
                    "at work" => {
                        during.iter().copied().for_each(send);
                        let _ = keys.write_all(b"\n");
                    }
                    "after it" => {
                        after.into_iter().for_each(send);
                        // One that came before ends it without more, if it is not lost.
                        let long = Instant::now() + Duration::from_secs(10);
                        while !during.is_empty() && ends.is_some() && Instant::now() < long {
                            if program.try_wait().unwrap().is_some() {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        let _ = keys.write_all(b"\n");
                    }
                    _ => {}
                }
                seen.push(line);
            }
            let status = program.wait().unwrap();
            assert_eq!(status.signal(), ends, "{during:?} {after:?}: {seen:?}");
            let told = ["at work", "finished", "after it"];
            let told: Vec<_> = seen
                .iter()
                .map(String::as_str)
                .filter(|line| told.contains(line))
                .collect();
            assert_eq!(told[1], "finished", "{during:?}");
            // The handler of a Ctrl-C has a thread of its own, which ends it a moment later.
            if !during.contains(&SIGINT) {
                assert_eq!(*told.last().unwrap(), last, "{during:?} {after:?}");
            }
        }
    }

    /// A command may be done while threads still use the crypto library, which ends the
    /// process as crashed if its own end comes first. That is rare, so what is tested is
    /// that nothing runs at the end.
    #[test]
    fn nothing_of_a_library_runs_when_a_command_ends() {
        const VARIABLE: &str = "GWZ_TEST_EXIT_WITH_A_HANDLER";
        extern "C" fn handler() {
            std::process::abort();
        }
        if std::env::var_os(VARIABLE).is_some() {
            // SAFETY: the handler is a function of this program and takes nothing.
            assert_eq!(unsafe { libc::atexit(handler) }, 0);
            print!("all of it");
            Interrupt::default().exit(7);
        }
        let name = std::thread::current().name().unwrap().to_owned();
        let ended = Command::new(std::env::current_exe().unwrap())
            .args([&name, "--exact", "--nocapture"])
            .env(VARIABLE, "1")
            .output()
            .unwrap();
        assert_eq!(ended.status.code(), Some(7), "{}", ended.status);
        assert!(ended.stdout.ends_with(b"all of it"));
    }
}
