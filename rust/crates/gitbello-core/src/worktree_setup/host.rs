//! A setup in a worktree on an SSH host (docs/SSH.md, Worktree setup): the
//! files are copied and the command runs there, in a session of its own.

use std::path::PathBuf;

use super::{cancelled, label, Tail, SETUP_COMMAND};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::ssh::{is_stand_in, quote, quote_path, Location, LostRequest, OwnSession, RemoteError};

/// A setup running on one host.
pub struct HostSetup {
    session: OwnSession,
    /// The environment comes from the login's shell; the stand-in's would be
    /// this computer's user's, as when it looks for git.
    login_env: bool,
}

impl HostSetup {
    /// Connects to the host of `target`.
    pub fn open(target: &Location, cancel: &CancelToken) -> Result<Self, GitError> {
        Ok(Self {
            session: OwnSession::open(&target.host, cancel)
                .map_err(|err| remote_error(SETUP_COMMAND, err))?,
            login_env: !is_stand_in(&target.host),
        })
    }

    /// The request to stop before anything else happens in the worktree,
    /// once the connection was lost while it ran.
    pub fn take_lost(&mut self) -> Option<LostRequest> {
        self.session.take_lost()
    }

    /// [`super::copy_entries`] on the host, in one request.
    pub fn copy(
        &mut self,
        from: &Location,
        to: &Location,
        entries: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<usize, GitError> {
        let mut code = format!(
            "{COPY}\ngb_from={}\ngb_to={}\n",
            quote_path(&from.path),
            quote_path(&to.path)
        );
        for (index, entry) in entries.iter().enumerate() {
            let entry = quote(entry.to_string_lossy().trim_end_matches('/'));
            code.push_str(&format!(
                "gb_put \"$gb_from\"/{entry} \"$gb_to\"/{entry} || {{ echo {index} >&4; exit 1; }}\n"
            ));
        }
        code.push_str("echo \"$gb_copied\" >&4");
        let (exit, answer, output) = self.run(SETUP_COMMAND, &code, cancel)?;
        let answer: Option<usize> = answer.trim().parse().ok();
        match (exit, answer) {
            (0, Some(copied)) => Ok(copied),
            (_, failed) => Err(GitError::new(
                match failed.and_then(|index| entries.get(index)) {
                    Some(entry) => label(&format!("copy {}", entry.display())),
                    None => label("copy"),
                },
                GitErrorKind::Io,
                output,
            )),
        }
    }

    /// [`super::run_command`] on the host: through `sh -c` in `dir`, with
    /// the environment the login's own shell sets up.
    pub fn command(
        &mut self,
        dir: &Location,
        command: &str,
        cancel: &CancelToken,
    ) -> Result<String, GitError> {
        let mut code = format!("cd -- {} || exit 1\n", quote_path(&dir.path));
        if self.login_env {
            code.push_str(LOGIN_ENV);
        }
        code.push_str(&format!(
            "cd -- {} || exit 1\nunset GB_LIB GB_GIT\nCI=1\nexport CI\nexec sh -c {} 4>&-",
            quote_path(&dir.path),
            quote(command)
        ));
        let name = label(command);
        let (exit, _, output) = self.run(&name, &code, cancel)?;
        if exit == 0 {
            return Ok(output);
        }
        let mut error = GitError::new(name, GitErrorKind::Other, output);
        error.exit_code = Some(exit);
        Err(error)
    }

    /// Runs `code`: its exit code, what it wrote to fd 4 and the end of its
    /// output.
    fn run(
        &mut self,
        name: &str,
        code: &str,
        cancel: &CancelToken,
    ) -> Result<(i32, String, String), GitError> {
        let mut output = Tail::default();
        let (exit, answer) = self
            .session
            .run(code, cancel, &mut |bytes| output.push(bytes))
            .map_err(|err| remote_error(name, err))?;
        Ok((exit, answer, output.text()))
    }
}

/// Stops what a lost connection left running in a worktree.
pub fn stop_lost(lost: &LostRequest) -> Result<(), GitError> {
    lost.stop().map_err(|err| remote_error(SETUP_COMMAND, err))
}

fn remote_error(name: &str, err: RemoteError) -> GitError {
    match err {
        RemoteError::Cancelled { .. } => cancelled(),
        other => GitError::new(name, GitErrorKind::SshConnect, other.to_string()),
    }
}

/// `gb_put <source> <target>` copies as `copy_path` does: what is there is
/// kept, links are followed, modes stay. A copy gets its name once it is
/// whole, so a setup stopped halfway leaves no part of a file for the next
/// to keep.
const COPY: &str = r#"gb_copied=0
gb_part=
trap 'rm -rf -- "$gb_part"; exit 143' HUP INT TERM
gb_put() {
  if [ -d "$1" ] && [ -d "$2" ]; then
    for gb_f in "$1"/.* "$1"/*; do
      case ${gb_f##*/} in .|..) continue ;; esac
      [ -e "$gb_f" ] || [ -L "$gb_f" ] || continue
      gb_put "$gb_f" "$2/${gb_f##*/}" || return 1
    done
    return 0
  fi
  if [ -e "$2" ] || [ -L "$2" ]; then
    [ -d "$1" ] || return 0
    printf '%s: not a folder\n' "$2" >&2
    return 1
  fi
  mkdir -p -- "$(dirname -- "$2")" || return 1
  gb_part="$2.gb-$$.tmp"
  if cp -RLp -- "$1" "$gb_part"; then
    gb_n=$(find "$gb_part" -type f | wc -l)
    if mv -- "$gb_part" "$2"; then
      gb_part=
      gb_copied=$(( gb_copied + gb_n ))
      return 0
    fi
  fi
  rm -rf -- "$gb_part"
  gb_part=
  return 1
}"#;

/// Takes over the environment of the login's own shell, started as a login
/// and interactive one: nvm and its like hook into `.bashrc` or `.zshrc`,
/// which other shells skip. The shell gets 10 s, its output is dropped, and
/// if it fails the session's own environment stays.
const LOGIN_ENV: &str = r#"gb_env="$GB_LIB.env"
gb_sh=$(command -v sh)
rm -f -- "$gb_env"
printf 'export -p > "%s.part" && mv -f "%s.part" "%s"\n' "$gb_env" "$gb_env" "$gb_env" > "$gb_env.sh"
case ${SHELL##*/} in
  csh|tcsh) "$SHELL" -ic "$gb_sh '$gb_env.sh'" </dev/null >/dev/null 2>&1 4>&- & ;;
  *) "${SHELL:-/bin/sh}" -i -l -c "$gb_sh '$gb_env.sh'" </dev/null >/dev/null 2>&1 4>&- & ;;
esac
gb_p=$!
( gb_n=0
  while [ "$gb_n" -lt 10 ]; do sleep 1; gb_n=$(( gb_n + 1 )); done
  kill -KILL "$gb_p" ) >/dev/null 2>&1 4>&- &
gb_w=$!
wait "$gb_p" 2>/dev/null
kill "$gb_w" 2>/dev/null
wait "$gb_w" 2>/dev/null
if [ -s "$gb_env" ]; then . "$gb_env"; fi
"#;
