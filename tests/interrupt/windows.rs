//! A program on a pseudo-console.
#![allow(unsafe_code, reason = "std cannot start a program on a pseudo-console")]

use std::ffi::OsString;
use std::io::{Write, pipe};
use std::mem::{size_of, size_of_val, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::thread;

use windows_sys::Win32::Foundation::{
    HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, SetConsoleCtrlHandler,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    GetProcessId, InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::*;

/// A program on a console of its own.
pub struct Session {
    console: HPCON,
    keyboard: File,
    program: OwnedHandle,
    screen: Arc<Mutex<Vec<u8>>>,
}

impl Session {
    /// Starts `command`, with its output in the file `answer` if one is given.
    pub fn start(command: &Command, answer: Option<&PathBuf>) -> Self {
        let (keys, keyboard) = pipe().unwrap();
        let (mut shown, output) = pipe().unwrap();
        let size = COORD { X: 200, Y: 30 };
        let mut console: HPCON = 0;
        // SAFETY: the pipes are open, and `console` outlives the call.
        let created = unsafe {
            let (keys, output) = (keys.as_raw_handle(), output.as_raw_handle());
            CreatePseudoConsole(size, keys, output, 0, &mut console)
        };
        assert_eq!(created, 0);
        // A program started in the background can be told to ignore Ctrl-C, and
        // so would all it starts, these tests included.
        // SAFETY: without a function this only clears that flag.
        unsafe { SetConsoleCtrlHandler(None, 0) };
        let screen: Arc<Mutex<Vec<u8>>> = Arc::default();
        let to = Arc::clone(&screen);
        thread::spawn(move || {
            let mut buffer = [0; 1024];
            while let Ok(count @ 1..) = shown.read(&mut buffer) {
                to.lock().unwrap().extend_from_slice(&buffer[..count]);
            }
        });
        let program = start_on(console, command, answer);
        // SAFETY: `into_raw_handle` gives up the only owner.
        let keyboard = unsafe { File::from_raw_handle(keyboard.into_raw_handle()) };
        Self {
            console,
            keyboard,
            program,
            screen,
        }
    }

    pub fn press_ctrl_c(&mut self) {
        self.keyboard.write_all(b"\x03").unwrap();
    }

    pub fn id(&self) -> u32 {
        // SAFETY: the handle of the program is open.
        unsafe { GetProcessId(self.program.as_raw_handle()) }
    }

    pub fn screen(&self) -> String {
        String::from_utf8_lossy(&self.screen.lock().unwrap()).into_owned()
    }

    /// Waits for the end of the program.
    pub fn end(&mut self) -> End {
        let program = self.program.as_raw_handle();
        // SAFETY: the handle is open.
        eventually("the program ends", || unsafe {
            WaitForSingleObject(program, 0) == WAIT_OBJECT_0
        });
        let mut code = 0;
        // SAFETY: the handle is open and `code` outlives the call.
        assert_ne!(unsafe { GetExitCodeProcess(program, &mut code) }, 0);
        match code {
            130 => End::Interrupted,
            code => End::Code(code as i32),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: both were made by this session and are closed only here.
        unsafe {
            TerminateProcess(self.program.as_raw_handle(), 1);
            ClosePseudoConsole(self.console);
        }
    }
}

fn wide(text: impl Into<OsString>) -> Vec<u16> {
    text.into().encode_wide().chain([0]).collect()
}

/// This process's environment with the changes of `command`.
fn environment(command: &Command) -> Vec<u16> {
    let mut all: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    for (name, value) in command.get_envs() {
        all.retain(|(old, _)| !old.eq_ignore_ascii_case(name));
        if let Some(value) = value {
            all.push((name.to_owned(), value.to_owned()));
        }
    }
    all.sort_by_key(|(name, _)| name.to_ascii_uppercase());
    let mut block = Vec::new();
    for (mut line, value) in all {
        line.push("=");
        line.push(value);
        block.extend(wide(line));
    }
    block.push(0);
    block
}

fn start_on(console: HPCON, command: &Command, answer: Option<&PathBuf>) -> OwnedHandle {
    // No argument here has a quote in it, or a backslash at its end.
    let mut line = OsString::from(format!("\"{}\"", command.get_program().display()));
    for argument in command.get_args() {
        line.push(format!(" \"{}\"", argument.display()));
    }
    let mut line = wide(line);
    let folder = wide(command.get_current_dir().unwrap());
    let environment = environment(command);
    let answer = answer.map(|answer| File::create(answer).unwrap());
    let mut memory = [0usize; 64];
    let mut size = size_of_val(&memory);
    let list = memory.as_mut_ptr().cast();
    // SAFETY: the memory is larger than a list of one needs, or the first call
    // fails; all zeros is the start value of both structs; the rest outlives
    // the calls. Invalid streams make the program open the console's own.
    unsafe {
        assert_ne!(InitializeProcThreadAttributeList(list, 1, 0, &mut size), 0);
        let attribute = PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize;
        let value = console as *const _;
        let size = size_of::<HPCON>();
        let set = UpdateProcThreadAttribute(list, 0, attribute, value, size, null_mut(), null());
        assert_ne!(set, 0);
        let mut startup: STARTUPINFOEXW = zeroed();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
        if let Some(answer) = &answer {
            let answer = answer.as_raw_handle();
            let inherit = HANDLE_FLAG_INHERIT;
            assert_ne!(SetHandleInformation(answer, inherit, inherit), 0);
            startup.StartupInfo.hStdOutput = answer;
        }
        startup.lpAttributeList = list;
        let mut started: PROCESS_INFORMATION = zeroed();
        let created = CreateProcessW(
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            i32::from(answer.is_some()),
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast(),
            folder.as_ptr(),
            &raw const startup.StartupInfo,
            &mut started,
        );
        assert_ne!(created, 0, "{}", std::io::Error::last_os_error());
        drop(OwnedHandle::from_raw_handle(started.hThread));
        OwnedHandle::from_raw_handle(started.hProcess)
    }
}
