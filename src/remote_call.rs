//! The commands that reach remotes, and where the core of GWZ runs them: in this process or,
//! if the user has settled it so, in a child, `gwz core --stdio`.
//!
//! Both ways a command and its answer are the same bytes. A child has no connection of its
//! own: it asks this process, which gives it what the command needs and nothing else.

use std::ffi::OsString;

use gwz_core::Cbor;
use gwz_core::cbor::DecodeError;
use gwz_core::git::{CoreProcess, core_process};
use gwz_core::model::{ErrorCode, ModelError};
use gwz_core::operation::EventSink;
use gwz_core::workspace_ops::{ChildCore, RemoteMethod, be_the_core, read_answer};

use crate::interrupt::Interrupt;
use crate::{CliError, CliRequest, CliResponse, new_operation_id};

/// The version of both processes, which have to be the same.
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The arguments that make `gwz` the child. The third is there if the programs that the
/// child starts may use the terminal.
const CORE: [&str; 2] = ["core", "--stdio"];
const TERMINAL: &str = "--terminal";

/// `request`, if it is one that reaches remotes.
pub(crate) fn remote_method(request: &CliRequest) -> Option<RemoteMethod> {
    let method = match request.clone() {
        CliRequest::CloneWorkspace { meta, url, target } => {
            RemoteMethod::CloneWorkspace(gwz_core::CloneWorkspaceRequest { meta, url, target })
        }
        CliRequest::InitFromSources(request) => RemoteMethod::InitFromSources(request),
        CliRequest::CloneRepoMember(request) => RemoteMethod::CloneRepoMember(request),
        CliRequest::Materialize(request) => RemoteMethod::Materialize(request),
        CliRequest::PullHead(request) => RemoteMethod::PullHead(request),
        CliRequest::PullSnapshot(request) => RemoteMethod::PullSnapshot(request),
        CliRequest::Push(request) => RemoteMethod::Push(request),
        CliRequest::Fetch(request) => RemoteMethod::Fetch(request),
        CliRequest::Tag(request) => RemoteMethod::Tag(request),
        _ => return None,
    };
    Some(method).filter(RemoteMethod::reaches_remotes)
}

/// Runs `method` where the user wants it: `chosen` on the command line, or else settled in
/// the user's file.
pub(crate) fn execute(
    method: RemoteMethod,
    chosen: Option<CoreProcess>,
    interrupt: &Interrupt,
    events: &dyn EventSink,
) -> Result<CliResponse, CliError> {
    let (settled, hosts) = core_process(interrupt.home()).map_err(|failure| {
        CliError::from_model(ModelError::new(
            ErrorCode::InvalidRequest,
            failure.to_string(),
        ))
    })?;
    let respond = responder(&method);
    let (backend, call) = (interrupt.backend(), interrupt.call());
    let operation_id = new_operation_id();
    let answer = match chosen.unwrap_or(settled) {
        CoreProcess::Inside => method.run(&backend, &call, &operation_id, events),
        CoreProcess::Child => {
            let failed = |error: std::io::Error| {
                CliError::from_model(ModelError::new(ErrorCode::InternalError, error.to_string()))
            };
            let program = std::env::current_exe().map_err(failed)?;
            let mut arguments: Vec<_> = CORE.map(OsString::from).into();
            arguments.extend(interrupt.lends_terminal().then(|| TERMINAL.into()));
            let core = ChildCore {
                program: &program,
                arguments: &arguments,
                version: VERSION,
                connector: interrupt.connector(),
                hosts,
            };
            let answer = core.run(&method, &backend, &call, &operation_id, events);
            if answer.is_err() && call.cancel().is_cancelled() {
                // As `gwz` ends where libgit2 is at work in a folder and cannot be stopped.
                interrupt.exit(1);
            }
            answer.map_err(CliError::from_model)?
        }
    };
    respond(&answer)
}

/// Makes what is shown of a method's answer.
fn responder(method: &RemoteMethod) -> fn(&[u8]) -> Result<CliResponse, CliError> {
    fn read<T>(
        answer: &[u8],
        response: fn(&Cbor) -> Result<T, DecodeError>,
        shown: fn(T) -> CliResponse,
    ) -> Result<CliResponse, CliError> {
        let response = read_answer(answer, response);
        response.map(shown).map_err(CliError::from_model)
    }
    macro_rules! envelope {
        ($response:ident) => {
            |answer| {
                read(answer, gwz_core::$response::from_cbor, |response| {
                    CliResponse::envelope(response.response)
                })
            }
        };
    }
    match method {
        RemoteMethod::CloneWorkspace(_) => envelope!(CloneWorkspaceResponse),
        RemoteMethod::InitFromSources(_) => envelope!(InitFromSourcesResponse),
        RemoteMethod::CloneRepoMember(_) => envelope!(CloneRepoMemberResponse),
        RemoteMethod::Materialize(_) => envelope!(MaterializeResponse),
        RemoteMethod::PullHead(_) => envelope!(PullHeadResponse),
        RemoteMethod::PullSnapshot(_) => envelope!(PullSnapshotResponse),
        RemoteMethod::Push(_) => envelope!(PushResponse),
        RemoteMethod::Fetch(_) => |answer| {
            read(
                answer,
                gwz_core::FetchResponse::from_cbor,
                CliResponse::fetch,
            )
        },
        RemoteMethod::Tag(_) => {
            |answer| read(answer, gwz_core::TagResponse::from_cbor, CliResponse::tag)
        }
    }
}

/// Is the core for the process that started this one, if that is what the arguments ask for.
pub(crate) fn be_the_core_if_asked() {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let (terminal, arguments) = match arguments.split_last() {
        Some((last, rest)) if last == TERMINAL => (true, rest),
        _ => (false, &arguments[..]),
    };
    if arguments != CORE {
        return;
    }
    // The client hears the Ctrl-C as well, and says what it means here.
    let _ = ctrlc::try_set_handler(|| {});
    let home = gwz_ssh::Settings::from_environment(None).map(|settings| settings.home);
    match be_the_core(VERSION, home, terminal.then(Default::default)) {
        Ok(()) => std::process::exit(0),
        Err(problem) => {
            if let Some(problem) = problem {
                eprintln!("gwz core: {problem}");
            }
            std::process::exit(1)
        }
    }
}
