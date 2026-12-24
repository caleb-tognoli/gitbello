//! Files for the smoke tests (`godot/tests/smoke/smoke_test.gd`).

use godot::prelude::*;

/// Reads and writes files the way the core does. Godot's `FileAccess` opens
/// a file so that nobody can replace it meanwhile, with a handle every
/// process started meanwhile inherits: on Windows, a git that starts on a job
/// thread while a test reads a file keeps it open until it ends, and the git
/// command that replaces the file fails ("unable to unlink old '…'").
#[derive(GodotClass)]
#[class(no_init, base = Object)]
pub struct TestFiles {}

#[godot_api]
impl TestFiles {
    /// The file's text; empty when it can't be read.
    #[func]
    fn read(path: GString) -> GString {
        let bytes = gitbello_core::files::read(path.to_string()).unwrap_or_default();
        GString::from(String::from_utf8_lossy(&bytes).as_ref())
    }

    /// Writes the file, creating it if needed; returns the error, or "".
    #[func]
    fn write(path: GString, content: PackedByteArray) -> GString {
        match gitbello_core::files::write(path.to_string(), content.as_slice()) {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err.to_string().as_str()),
        }
    }
}
