//! What is at a folder on a host before something is put there (Clone's
//! folder field, the clone itself): one round trip.

use super::{quote_path, Location, RemoteError};
use crate::git::CancelToken;

/// What a new repository would find at a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderState {
    /// Nothing there; it and its missing parents can be made.
    Missing,
    /// An empty folder.
    Empty,
    /// A folder with files in it.
    Taken,
    /// A file there, or in place of one of its parents.
    NotAFolder,
    /// The login may not write there (or, for a folder with files, read it).
    Denied,
}

/// Finds the nearest folder that exists, then prints the state's letter and
/// the folder with `~` and links resolved.
const PROBE: &str = r#"gb_at=__PATH__
gb_rest=
while [ ! -d "$gb_at" ]; do
  if [ -e "$gb_at" ] || [ -L "$gb_at" ]; then printf 'n%s%s' "$gb_at" "$gb_rest"; exit 0; fi
  gb_rest=/${gb_at##*/}$gb_rest
  gb_at=${gb_at%/*}
  [ -n "$gb_at" ] || gb_at=/
done
cd -P -- "$gb_at" 2>/dev/null || { printf 'd%s%s' "$gb_at" "$gb_rest"; exit 0; }
gb_real_at=$(pwd -P)
gb_full=${gb_real_at%/}$gb_rest
gb_kind=e
if [ -n "$gb_rest" ]; then gb_kind=m; else
  for gb_f in * .[!.]* ..?*; do
    if [ -e "$gb_f" ] || [ -L "$gb_f" ]; then gb_kind=t; break; fi
  done
fi
[ "$gb_kind" = t ] || [ -w . ] || gb_kind=d
printf '%s%s' "$gb_kind" "${gb_full:-/}"
"#;

/// Looks at `location`; also returns it as an absolute path with the links
/// in its existing folders resolved.
pub fn probe(
    location: &Location,
    cancel: Option<&CancelToken>,
) -> Result<(FolderState, Location), RemoteError> {
    let code = PROBE.replace("__PATH__", &quote_path(&location.path));
    let output = super::run(&location.host, &code, b"", cancel, &mut |_| {})?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut chars = text.chars();
    let state = match chars.next() {
        Some('m') => FolderState::Missing,
        Some('e') => FolderState::Empty,
        Some('t') => FolderState::Taken,
        Some('n') => FolderState::NotAFolder,
        _ => FolderState::Denied,
    };
    let path = chars.as_str();
    let resolved = if path.starts_with('/') {
        location.with_path(path)
    } else {
        location.clone()
    };
    Ok((state, resolved))
}
