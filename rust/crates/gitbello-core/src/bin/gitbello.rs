//! The `gitbello` command (docs/COMMAND.md): opens what its arguments name
//! in the running app, or starts the app with it. Says what is wrong in the
//! terminal: exit code 1 for something that can't be opened, 2 for
//! arguments it doesn't know.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use gitbello_core::git::GitRunner;
use gitbello_core::open_request::{parse_command, resolve, Command, HELP};
use gitbello_core::single_instance::{app_beside, send, start_app, Place, Sent, WAIT};

fn main() -> ExitCode {
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let asked = match parse_command(&args) {
        Ok(Command::Help) => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Ok(Command::Version) => {
            println!("gitbello {}", gitbello_core::VERSION);
            return ExitCode::SUCCESS;
        }
        Ok(Command::Open(asked)) => asked,
        Err(err) => {
            eprintln!("gitbello: {err}\nRun gitbello --help for what it can open.");
            return ExitCode::from(2);
        }
    };
    let opened = env::current_dir()
        .map_err(|err| format!("can't read the current folder: {err}"))
        .and_then(|cwd| {
            resolve(&asked, &cwd, &GitRunner::discover()).map_err(|err| err.to_string())
        })
        .and_then(|request| {
            let place = Place::of_app().ok_or("no folder for gitbello's data")?;
            match send(&place, &request, WAIT) {
                Sent::Taken => Ok(()),
                Sent::NoAnswer => Err("gitbello is running but doesn't answer".to_owned()),
                Sent::NotRunning => {
                    let app = app().ok_or("the gitbello app isn't beside this command")?;
                    start_app(&app, &request)
                        .map_err(|err| format!("can't start {}: {err}", app.display()))
                }
            }
        });
    match opened {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("gitbello: {err}");
            ExitCode::from(1)
        }
    }
}

/// The app to start: `GITBELLO_APP` (tests), else the one this command was
/// installed with. The command may be a link to where it really is.
fn app() -> Option<PathBuf> {
    if let Some(app) = env::var_os("GITBELLO_APP") {
        return Some(PathBuf::from(app));
    }
    app_beside(&env::current_exe().ok()?.canonicalize().ok()?) // fs: local this program
}
