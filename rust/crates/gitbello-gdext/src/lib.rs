//! Godot bindings for gitbello. Type conversion and forwarding only; all logic
//! belongs in `gitbello-core`.

mod app_core;
mod commit_groups;
mod convert;
mod live_resize;
mod open_with;
mod profiles;
mod push_branches;
mod repo_session;
mod runtime_cell;
mod ssh_hosts;
mod stack;
mod title_frame;

// gdext requires an `unsafe impl` for the extension entry point. It lives in its
// own module so the `unsafe_code` allowance stays this narrow.
#[allow(unsafe_code)]
mod entry {
    use godot::prelude::*;

    struct GitbelloExtension;

    #[gdextension]
    unsafe impl ExtensionLibrary for GitbelloExtension {
        fn on_stage_init(stage: InitStage) {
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
}
