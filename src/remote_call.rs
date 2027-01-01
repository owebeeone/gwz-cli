//! The commands that reach remotes, and where the core of GWZ runs them: in this process or,
//! if the user has settled it so, in a child, `gwz core --stdio`.
//!
//! Both ways a command and its answer are the same bytes. A child has no connection of its
//! own: it asks this process, which gives it what the command needs and nothing else.

use gwz_connect::FailureKind;
use gwz_core::cbor::{DecodeError, encode, try_decode};
use gwz_core::git::{CloneHosts, CoreProcess, core_process};
use gwz_core::model::{ErrorCode, ModelError};
use gwz_core::operation::EventSink;
use gwz_core::workspace_ops::{RemoteMethod, read_answer, was_cancelled};
use gwz_core::{Cbor, OperationEvent, TagOp};
use gwz_process::Program;
use gwz_wire::{Call, Core, accept, serve};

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
    Some(match request.clone() {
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
        CliRequest::Tag(request)
            if request.remote.is_some() || matches!(request.op, TagOp::Push | TagOp::Fetch) =>
        {
            RemoteMethod::Tag(request)
        }
        _ => return None,
    })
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
    let answer = match chosen.unwrap_or(settled) {
        CoreProcess::Inside => {
            let (backend, call) = (interrupt.backend(), interrupt.call());
            method.run(&backend, &call, &new_operation_id(), events)
        }
        CoreProcess::Child => in_a_child(&method, hosts, interrupt, events)?,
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

fn in_a_child(
    method: &RemoteMethod,
    hosts: CloneHosts,
    interrupt: &Interrupt,
    events: &dyn EventSink,
) -> Result<Vec<u8>, CliError> {
    let failed = |text: String| {
        let text = format!("the core of gwz in a process of its own: {text}");
        CliError::from_model(ModelError::new(ErrorCode::InternalError, text))
    };
    let connector = method.admitted(&interrupt.backend(), interrupt.connector(), hosts);
    let (name, request) = method.to_message();
    let call = Call {
        method: name.to_owned(),
        request,
    };
    let gwz = std::env::current_exe().map_err(|error| failed(error.to_string()))?;
    let terminal = interrupt.lends_terminal().then_some(TERMINAL);
    let program = Program::new(gwz).args(CORE).args(terminal);
    let context = &interrupt.call();
    let mut told = |event: &[u8]| {
        // One that cannot be read is no reason to give up the command.
        let event = try_decode(event).and_then(|event| OperationEvent::from_cbor(&event));
        if let Ok(event) = event {
            events.deliver(event);
        }
    };
    let served = program.talk(context, |output, input| {
        serve(context, output, input, VERSION, &connector, call, &mut told)
    });
    // A core that libgit2 keeps busy with a folder ends without an answer when it is cancelled.
    if !matches!(served, Ok(Ok(_))) && context.cancel().is_cancelled() {
        interrupt.exit(1);
    }
    let answer = served
        .map_err(|error| failed(error.to_string()))?
        .map_err(|failure| failed(failure.to_string()))?;
    if was_cancelled(&answer) {
        interrupt.cancel().cancel();
    }
    Ok(answer)
}

/// Sends the events of the one call to the client.
struct Events<'a>(&'a Core);

impl EventSink for Events<'_> {
    fn deliver(&self, event: OperationEvent) {
        self.0.event(&encode(&event.to_cbor()));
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
    let (core, call) = match accept(std::io::stdin(), std::io::stdout(), VERSION) {
        Ok(accepted) => accepted,
        Err(failure) => {
            // A client that has ended needs no message.
            if failure.kind() != FailureKind::ConnectionLost {
                eprintln!("gwz core: {failure}");
            }
            std::process::exit(1);
        }
    };
    let interrupt = Interrupt::of_core(core.cancel(), core.connector(), terminal);
    let answer = RemoteMethod::run_message(
        &call.method,
        &call.request,
        &interrupt.backend(),
        &interrupt.call(),
        &new_operation_id(),
        &Events(&core),
    );
    core.answer(&answer);
    std::process::exit(0)
}
