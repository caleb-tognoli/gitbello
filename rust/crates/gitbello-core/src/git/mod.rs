//! Access to the system `git` executable. Every git process is spawned by [`GitRunner`].

mod cancel;
mod error;
mod log;
mod progress;
mod runner;
mod tally;
mod version;

pub use cancel::CancelToken;
pub use error::{GitError, GitErrorKind};
pub(crate) use log::CommandFinished;
pub use log::{
    carry_run, current_run, enter_run, CommandLog, CommandOutcome, CommandRecord, EnteredRun,
};
pub use progress::{LineSplitter, Progress};
pub use runner::{Access, GitCommand, GitOutput, GitRunner, GitStream};
pub use tally::TALLY_ENV;
pub use version::{GitVersion, MIN_GIT_VERSION};
