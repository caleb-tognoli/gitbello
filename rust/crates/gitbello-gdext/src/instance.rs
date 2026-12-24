//! One gitbello at a time (docs/COMMAND.md): the app's launch, before
//! Godot opens a window, and what later launches ask of it.

use std::sync::{Mutex, OnceLock, PoisonError};

use gitbello_core::open_request::OpenRequest;
use gitbello_core::single_instance::{launch, Instance, Launch, Place, WAIT};

/// What Godot is started with to do something other than show the app.
const TOOL_ARGS: &[&str] = &[
    "--headless",
    "--editor",
    "-e",
    "--project-manager",
    "-p",
    "--script",
    "-s",
    "--import",
    "--export-release",
    "--export-debug",
    "--export-pack",
];

static INSTANCE: OnceLock<Instance> = OnceLock::new();
/// What this launch itself was asked to open, until it is taken.
static FIRST: Mutex<Option<OpenRequest>> = Mutex::new(None);
static NO_ANSWER: OnceLock<()> = OnceLock::new();

/// Runs before Godot creates its window. A launch while the app runs hands
/// its request over and ends here, with nothing shown.
pub fn start() {
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let request = OpenRequest::from_app_args(&args);
    if let Some(place) = takes_part(&args).then(Place::of_app).flatten() {
        match launch(
            &place,
            request.as_ref().unwrap_or(&OpenRequest::Focus),
            WAIT,
        ) {
            Launch::Run(instance) => {
                if let Some(instance) = instance {
                    let _ = INSTANCE.set(instance);
                }
            }
            Launch::HandedOver => std::process::exit(0),
            // Said once there is a window (`Boot`).
            Launch::NoAnswer => {
                let _ = NO_ANSWER.set(());
            }
        }
    }
    *first() = request;
}

/// Whether this process is the app as people run it: development builds
/// (the editor's, `cargo xtask run`, tests) run beside it.
/// `GITBELLO_SINGLE_INSTANCE=1|0` overrides.
fn takes_part(args: &[String]) -> bool {
    match std::env::var("GITBELLO_SINGLE_INSTANCE").as_deref() {
        Ok("1") => return true,
        Ok("0") => return false,
        _ => {}
    }
    let engine = args.iter().take_while(|arg| *arg != "--");
    !cfg!(debug_assertions)
        && !engine
            .into_iter()
            .any(|arg| TOOL_ARGS.contains(&arg.as_str()))
}

fn first() -> std::sync::MutexGuard<'static, Option<OpenRequest>> {
    FIRST.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What this launch and later ones asked to open since the last call.
pub fn take() -> Vec<OpenRequest> {
    let mut asked: Vec<OpenRequest> = first().take().into_iter().collect();
    if let Some(instance) = INSTANCE.get() {
        asked.extend(instance.take());
    }
    asked
}

/// The app is quitting: later launches wait for [`release`].
pub fn close() {
    if let Some(instance) = INSTANCE.get() {
        instance.close();
    }
}

/// The scene has saved everything: a waiting launch runs, also while this
/// process waits for a push to end.
pub fn release() {
    if let Some(instance) = INSTANCE.get() {
        instance.release();
    }
}

/// Whether another gitbello runs that doesn't answer.
pub fn no_answer() -> bool {
    NO_ANSWER.get().is_some()
}
