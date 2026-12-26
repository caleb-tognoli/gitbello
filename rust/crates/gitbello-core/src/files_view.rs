//! The Files view's models (docs/FILES_VIEW.md): what a version of the
//! repository holds ([`listing`]), the rows of its tree ([`tree`]), the
//! version they are read from ([`version`]), the open files' tabs
//! ([`tabs`]), an open file as read ([`open_file`]), what its text changed
//! since the last commit ([`changes`]) and what is kept between launches
//! ([`saved`]). The runtime's side is `runtime::files_view`.

pub mod changes;
pub mod listing;
pub mod open_file;
pub mod saved;
pub mod tabs;
pub mod tree;
pub mod version;
