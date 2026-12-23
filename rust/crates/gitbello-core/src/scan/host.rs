//! [`super::scan`] on an SSH host: one sh request walks the folders there,
//! so a scan costs a round trip however many folders it reads. The rules
//! are the local walk's.

use std::collections::BTreeMap;

use super::{hit, worktree_main, ScanHit, PROGRESS_EVERY, SKIPPED};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::ssh::{self, quote, quote_path, Location, RemoteError};

/// The walk. It prints NUL-ended records, a letter and a folder: `r` a
/// repository, `b` a bare one, `w` a folder with a `.git` file, followed by
/// a record with the git dir the file names (resolved when it exists).
/// Every [`PROGRESS_EVERY`] folders it prints `<folders> <found>` on stderr.
/// The globs leave hidden folders out. sh functions share their variables:
/// only `$1` (the folder) and `$2` (its depth) are a call's own. `C:/x` is
/// Git for Windows' on the stand-in, whose sh would name it otherwise.
const WALK: &str = r#"LC_ALL=C
gb_root=$(gb_real __ROOT__) || exit $?
[ -d "$gb_root" ] || exit 6
gb_seen=0
gb_found=0
gb_hit() { gb_found=$((gb_found + 1)); printf '%s%s\000' "$1" "$2"; }
gb_scan() {
  gb_seen=$((gb_seen + 1))
  [ $((gb_seen % __EVERY__)) -ne 0 ] || printf '%s %s\n' "$gb_seen" "$gb_found" >&2
  if [ -d "$1/.git" ] && [ ! -L "$1/.git" ]; then gb_hit r "$1"; return 0; fi
  if [ -f "$1/.git" ] && [ ! -L "$1/.git" ]; then
    gb_line=
    { IFS= read -r gb_line < "$1/.git"; } 2>/dev/null
    case $gb_line in gitdir:*)
      gb_dir=${gb_line#gitdir:}
      gb_dir=${gb_dir# }
      gb_hit w "$1"
      case $gb_dir in
        [A-Za-z]:*) ;;
        *) gb_dir=$(cd -P -- "$1" 2>/dev/null && cd -P -- "$gb_dir" 2>/dev/null && pwd -P) || gb_dir=${gb_line#gitdir:} ;;
      esac
      printf '%s\000' "$gb_dir"
      return 0 ;;
    esac
  elif [ -f "$1/HEAD" ] && [ -d "$1/objects" ] && [ -d "$1/refs" ]; then
    gb_hit b "$1"; return 0
  fi
  [ "$2" -lt __DEPTH__ ] || return 0
  for gb_sub in "${1%/}"/*; do
    case ${gb_sub##*/} in __SKIPPED__) continue ;; esac
    [ -d "$gb_sub" ] && [ ! -L "$gb_sub" ] || continue
    gb_scan "$gb_sub" $(($2 + 1))
  done
}
gb_scan "$gb_root" 0
printf '%s %s\n' "$gb_seen" "$gb_found" >&2
"#;

pub(super) fn scan(
    root: &Location,
    depth: usize,
    cancel: &CancelToken,
    mut progress: impl FnMut(usize, usize),
) -> Result<Vec<ScanHit>, GitError> {
    let skipped: Vec<String> = SKIPPED.iter().map(|name| quote(name)).collect();
    let code = WALK
        .replace("__EVERY__", &PROGRESS_EVERY.to_string())
        .replace("__DEPTH__", &depth.to_string())
        .replace("__SKIPPED__", &skipped.join("|"))
        // Last: a folder's name may hold any text.
        .replace("__ROOT__", &quote_path(&root.path));
    let mut partial = Vec::new();
    let output = ssh::run(&root.host, &code, b"", Some(cancel), &mut |bytes| {
        partial.extend_from_slice(bytes);
        while let Some(end) = partial.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = partial.drain(..=end).collect();
            if let Some((folders, found)) = counts(&String::from_utf8_lossy(&line)) {
                progress(folders, found);
            }
        }
    })
    .map_err(|err| match err {
        RemoteError::Cancelled { .. } => GitError::new("scan", GitErrorKind::Cancelled, ""),
        other => GitError::new("scan", GitErrorKind::SshConnect, other.to_string()),
    })?;
    let message = match output.code {
        0 => return Ok(hits(root, &output.stdout)),
        2 => "no such folder".to_owned(),
        3 => "permission denied".to_owned(),
        6 => "not a folder".to_owned(),
        code => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            format!("exit {code}: {}", stderr.trim())
        }
    };
    Err(GitError::new(
        "scan",
        GitErrorKind::Io,
        format!("{root}: {message}"),
    ))
}

/// A progress line's `<folders> <found>`; `None` for anything else on
/// stderr.
fn counts(line: &str) -> Option<(usize, usize)> {
    let (folders, found) = line.trim().split_once(' ')?;
    Some((folders.parse().ok()?, found.parse().ok()?))
}

/// The walk's records as hits, linked worktrees with their main repository.
fn hits(root: &Location, stdout: &[u8]) -> Vec<ScanHit> {
    let mut hits: BTreeMap<String, ScanHit> = BTreeMap::new();
    let mut records = stdout
        .split(|&b| b == 0)
        .map(|record| String::from_utf8_lossy(record).into_owned())
        .filter(|record| !record.is_empty());
    while let Some(record) = records.next() {
        let (kind, folder) = record.split_at(1);
        let folder = root.with_path(folder).to_path_buf();
        if kind != "w" {
            hit(&mut hits, &folder, kind == "b");
            continue;
        }
        let git_dir = records.next().unwrap_or_default();
        let git_dir = git_dir.trim();
        // Still relative: the file names a folder that is gone.
        let known = git_dir.starts_with('/') || git_dir.contains(':');
        let main = known
            .then(|| worktree_main(&root.printed(git_dir).to_path_buf()))
            .flatten();
        match main {
            Some((main, bare)) => {
                // The main folder's separators, as its own record has them.
                let main = Location::parse(&main).map_or(main, |l| l.to_path_buf());
                hit(&mut hits, &main, bare).worktrees.push(folder);
            }
            // A submodule or a separate git dir: its own repository.
            None => {
                hit(&mut hits, &folder, false);
            }
        }
    }
    hits.into_values().collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn worktrees_join_their_main_repository() {
        let root = Location::parse_str("ssh://me@box/srv").unwrap();
        let out = b"r/srv/app\0w/srv/app-fix\0/srv/app/.git/worktrees/app-fix\0\
            b/srv/store.git\0w/srv/store-main\0/srv/store.git/worktrees/main\0\
            w/srv/sub\0/srv/top/.git/modules/sub\0w/srv/gone\0../lost/.git/worktrees/gone\0\
            w/srv/away-fix\0/home/me/away/.git/worktrees/away-fix\0";
        let found: Vec<(String, Vec<String>, bool)> = hits(&root, out)
            .into_iter()
            .map(|h| {
                let text = |p: &PathBuf| p.to_string_lossy().into_owned();
                (
                    text(&h.path),
                    h.worktrees.iter().map(text).collect(),
                    h.bare,
                )
            })
            .collect();
        let hit = |path: &str, worktrees: &[&str], bare: bool| {
            let url = |p: &str| format!("ssh://me@box{p}");
            let worktrees = worktrees.iter().map(|w| url(w)).collect();
            (url(path), worktrees, bare)
        };
        assert_eq!(
            found,
            [
                hit("/home/me/away", &["/srv/away-fix"], false),
                hit("/srv/app", &["/srv/app-fix"], false),
                hit("/srv/gone", &[], false),
                hit("/srv/store.git", &["/srv/store-main"], true),
                hit("/srv/sub", &[], false),
            ]
        );
        assert_eq!(counts("128 7\n"), Some((128, 7)));
        assert_eq!(counts("cd: 3 denied\n"), None);
    }
}
