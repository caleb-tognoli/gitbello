//! Godot bindings for gitbello. Type conversion and forwarding only; all logic
//! belongs in `gitbello-core`.

mod app_core;
mod commit_groups;
mod convert;
mod git_log;
mod host_copies;
mod instance;
mod jumps;
mod live_resize;
mod open_with;
mod profiles;
mod push_branches;
mod quitting;
mod repo_session;
mod runtime_cell;
mod ssh_hosts;
mod stack;
mod test_files;
mod title_frame;
mod window_owner;

// gdext requires an `unsafe impl` for the extension entry point. It lives in its
// own module so the `unsafe_code` allowance stays this narrow.
#[allow(unsafe_code)]
mod entry {
    use godot::prelude::*;

    struct GitbelloExtension;

    #[gdextension]
    unsafe impl ExtensionLibrary for GitbelloExtension {
        /// `Core` comes before Godot's window (`instance::start`).
        fn min_level() -> InitLevel {
            InitLevel::Core
        }

        fn on_stage_init(stage: InitStage) {
            if stage == InitStage::Core {
                crate::instance::start();
            }
            if stage == InitStage::Scene {
                ignore_sigpipe();
            }
            if stage == InitStage::MainLoop {
                crate::live_resize::start();
            }
        }

        fn on_stage_deinit(stage: InitStage) {
            if stage == InitStage::MainLoop {
                crate::live_resize::stop();
            }
        }
    }

    /// A write to a pipe whose reader is gone (git's stdin after git exited)
    /// raises SIGPIPE, which ends the whole process: Rust ignores it only in
    /// its own binaries, and Godot leaves it on. Ignored, the write fails
    /// with EPIPE, which the git runner reports as an error.
    #[cfg(unix)]
    fn ignore_sigpipe() {
        extern "C" {
            fn signal(signum: i32, handler: usize) -> usize;
        }
        // SIGPIPE and SIG_IGN are 13 and 1 on Linux and macOS.
        const SIGPIPE: i32 = 13;
        const SIG_IGN: usize = 1;
        // SAFETY: setting a signal's disposition to "ignore" runs no handler
        // code and is what Rust's own runtime does for binaries.
        unsafe {
            signal(SIGPIPE, SIG_IGN);
        }
    }

    #[cfg(not(unix))]
    fn ignore_sigpipe() {}
}
