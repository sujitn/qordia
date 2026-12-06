//! Calls from pages to the runtime. They run on one thread, so a page's calls take effect in the
//! order it made them, and off the event loop, because a call may wait for the desktop agent
//! while its messages go to pages, which Tauri does on the event loop.

use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::thread;

use qordia_core::Limit;
use qordia_permissions::Command;
use qordia_runtime::{Caller, RuntimeError, to_platform_error};
use qordia_types::PlatformError;
use qordia_windows::Kind;
use serde_json::Value;
use tauri::ipc::{Invoke, InvokeBody, InvokeError, InvokeResolver};
use tauri::{AppHandle, Manager, Runtime};

use crate::launcher::LAUNCHER;
use crate::{desk, page_of};

struct Call<R: Runtime> {
    caller: Caller,
    command: Command,
    args: Value,
    resolver: InvokeResolver<R>,
}

struct Calls<R: Runtime>(SyncSender<Call<R>>);

/// Starts the thread that passes calls to the runtime `app` manages, for as long as the app runs.
pub(crate) fn start<R: Runtime>(app: &AppHandle<R>) -> std::io::Result<()> {
    let (queue, calls) = sync_channel::<Call<R>>(Limit::QueueDepth.max());
    app.manage(Calls(queue));
    let app = app.clone();
    let calling = move || {
        for call in calls {
            run(&app, call);
        }
    };
    let thread = thread::Builder::new().name("qordia-calls".to_owned());
    thread.spawn(calling).map(drop)
}

fn run<R: Runtime>(app: &AppHandle<R>, call: Call<R>) {
    let Call {
        caller,
        command,
        args,
        resolver,
    } = call;
    let Some(desk) = desk(app) else {
        return resolver.invoke_error(to_platform_error(&RuntimeError::Starting).into());
    };
    let reply = |answer: Result<_, PlatformError>| {
        resolver.respond(answer.map_err(InvokeError::from));
    };
    desk.call(&caller, command, &args, Box::new(reply));
}

/// Queues `command`, as a page called it.
pub(crate) fn queue<R: Runtime>(command: Command, invoke: Invoke<R>) {
    let Invoke {
        message, resolver, ..
    } = invoke;
    let webview = message.webview();
    let caller = match (webview.label(), page_of(webview.label())) {
        (LAUNCHER, _) => Caller::Launcher,
        (_, Some((Kind::App, instance))) => Caller::App(instance),
        (_, Some((Kind::Module, instance))) => Caller::Module(instance),
        (_, None) => {
            let refused = to_platform_error(&RuntimeError::NotAnApp(command));
            return resolver.invoke_error(refused.into());
        }
    };
    let args = match message.payload() {
        InvokeBody::Json(args) => args.clone(),
        InvokeBody::Raw(_) => Value::Null,
    };
    let call = Call {
        caller,
        command,
        args,
        resolver,
    };
    let Calls(calls) = &*webview.state::<Calls<R>>();
    if let Err(TrySendError::Full(call) | TrySendError::Disconnected(call)) = calls.try_send(call) {
        let full = Limit::QueueDepth.check(Limit::QueueDepth.max() + 1);
        let error = full.map_err(|error| to_platform_error(&error));
        call.resolver.respond(error.map_err(InvokeError::from));
    }
}
