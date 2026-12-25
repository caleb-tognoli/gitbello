//! The protocol gitbello speaks with `sh` on an SSH host (docs/SSH.md).
//!
//! ssh runs [`REMOTE_COMMAND`], which reads a length line and then that many
//! bytes: the bootstrap script, which it evaluates. The script writes a
//! helper library to a temp folder, reports the git executables it found and
//! prints a ready mark, then loops on requests:
//!
//! ```text
//! H<code length> <stdin length> <mark>\n<code bytes><stdin bytes>
//! ```
//!
//! Each request runs as its own process (its own process group where the
//! host allows) with the stdin bytes as its stdin. Its stdout and stderr go
//! straight to ssh's own two streams, so they stream as they come; each
//! stream starts with `<mark>P<pid>\n` (stdout) or `<mark>S\n` (stderr) and
//! ends with `<mark>E<exit code>\n`. The mark is random per request, so no
//! output can end a stream early. Cancelling sends [`kill_code`] for the
//! request's pid over another session: TERM to its process group, so git's
//! own children (remote helpers, hooks, the ssh inside a fetch) stop too.
//! (Nothing else reads the session's stdin while a request runs: two
//! readers of one pipe break Git Bash's pipes, which the stand-in uses.)
//!
//! Only POSIX sh and common tools (`dd`, `wc`, `cat`, `head`, `stat`,
//! `mktemp`) run on the host, so Linux, the BSDs, macOS and busybox hosts work.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// What ssh runs on the host (through the login shell, so it avoids
/// newlines and `!`, which csh would trip on): read the bootstrap script's
/// length, then the script, byte by byte (`read` and `dd bs=1` never read
/// past what they are asked for), and evaluate it.
pub const REMOTE_COMMAND: &str =
    r#"sh -c 'IFS= read -r n && eval "$(dd bs=1 count=$n 2>/dev/null)"'"#;

/// The code that stops request `pid` and its process group.
pub fn kill_code(pid: u32) -> String {
    format!("kill -TERM -{pid} 2>/dev/null || kill -TERM {pid} 2>/dev/null; exit 0")
}

/// Stops request `pid` and all it started for sure: TERM, then KILL to what
/// is left after 2 s. Not for git, which leaves lock files when killed.
pub fn stop_code(pid: u32) -> String {
    format!(
        "kill -TERM -{pid} 2>/dev/null || kill -TERM {pid} 2>/dev/null\n\
         gb_n=0\n\
         while kill -0 -{pid} 2>/dev/null && [ \"$gb_n\" -lt 20 ]; do\n\
           gb_n=$(( gb_n + 1 )); sleep 0.1 2>/dev/null || sleep 1\n\
         done\n\
         kill -KILL -{pid} 2>/dev/null\n\
         exit 0"
    )
}

/// [`stop_code`] for a request whose connection was lost, if it still runs:
/// `pid` may be another program's by now, so its arguments must hold `mark`.
pub fn stop_lost_code(pid: u32, mark: &str) -> String {
    format!(
        "if [ -r /proc/{pid}/cmdline ]; then gb_a=$(tr '\\000' ' ' < /proc/{pid}/cmdline)\n\
         else gb_a=$(ps -o args= -p {pid} 2>/dev/null); fi\n\
         case $gb_a in *{mark}*) ;; *) exit 0 ;; esac\n{}",
        stop_code(pid)
    )
}

/// `code` for a request that must not outlive its connection. sshd sends no
/// signal when a connection without a terminal closes, so a loop beside the
/// code writes a byte to stdout every 2 s; once that fails, it stops the
/// request's process group (TERM, then KILL). The code's stdout goes to
/// stderr, and what it writes to fd 4 follows the bytes on stdout.
pub fn held_code(code: &str) -> String {
    HELD.replace("__CODE__", code)
}

const HELD: &str = r#"gb_beat() {
  trap '' PIPE
  while sleep 2 >/dev/null 2>&1; do printf . 2>/dev/null || break; done
  trap '' TERM
  kill -TERM "-$$" 2>/dev/null || kill -TERM "$$" 2>/dev/null
  sleep 2 >/dev/null 2>&1
  kill -KILL "-$$" 2>/dev/null
}
gb_beat 2>/dev/null 3<&- &
gb_b=$!
(
__CODE__
) 4>&1 >&2 3<&-
gb_rc=$?
kill "$gb_b" 2>/dev/null
wait "$gb_b" 2>/dev/null
exit "$gb_rc"
"#;

/// A new random request mark: `GB` and 32 hex digits.
pub fn new_mark() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let word = |salt: u64| {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(nanos);
        hasher.write_u64(count);
        hasher.write_u64(salt);
        hasher.write_u32(std::process::id());
        hasher.finish()
    };
    format!("GB{:016x}{:016x}", word(1), word(2))
}

/// `text` as one sh word: `'…'`, a quote inside written `'\''`.
pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// A host path as one sh word: `~` and `~/…` expand to the login's home.
pub fn quote_path(path: &str) -> String {
    if path == "~" {
        return r#""$HOME""#.to_owned();
    }
    match path.strip_prefix("~/") {
        Some(rest) => format!(r#""$HOME"/{}"#, quote(rest)),
        None => quote(path),
    }
}

/// Whether `name` can be an environment variable's name in sh.
pub fn is_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// The first bytes sent to [`REMOTE_COMMAND`]: the script's length, then it.
pub fn launch_frame(script: &str) -> Vec<u8> {
    let mut frame = format!("{}\n", script.len()).into_bytes();
    frame.extend_from_slice(script.as_bytes());
    frame
}

/// One request.
pub fn request(code: &str, stdin: &[u8], mark: &str) -> Vec<u8> {
    let mut frame = format!("H{} {} {mark}\n", code.len(), stdin.len()).into_bytes();
    frame.extend_from_slice(code.as_bytes());
    frame.extend_from_slice(stdin);
    frame
}

/// How the bootstrap looks for git on the host. Each candidate found is
/// reported as `<mark>G<path>\t<git --version>`; the connection picks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitProbe {
    /// The login shell's `command -v git` (it may set up `PATH`; skipped
    /// when `login` is false), the plain `PATH`'s, then the usual folders.
    Search { login: bool },
    /// A git found before first, then the plain `PATH`'s and the usual
    /// folders: a reconnect skips starting a login shell.
    Known(String),
    /// Report this path and version text as the only git (the stand-in's
    /// `oldgit` host).
    Fake { path: String, version: String },
}

/// The usual places git is installed in on hosts (Homebrew on macOS first).
const USUAL_GITS: &[&str] = &[
    "/opt/homebrew/bin/git",
    "/usr/local/bin/git",
    "/usr/bin/git",
];

/// The script [`REMOTE_COMMAND`] evaluates.
pub fn bootstrap(mark: &str, probe: &GitProbe) -> String {
    let mut lines = Vec::new();
    match probe {
        GitProbe::Search { login: false } => {}
        GitProbe::Search { login: true } => {
            lines.push(
                r#"gb_git "$("${SHELL:-/bin/sh}" -lc 'command -v git' </dev/null 2>/dev/null | tail -n 1)""#
                    .to_owned(),
            );
        }
        GitProbe::Known(path) => lines.push(format!("gb_git {}", quote(path))),
        GitProbe::Fake { path, version } => lines.push(format!(
            r#"printf '%sG%s\t%s\n' "$gb_m" {} {}"#,
            quote(path),
            quote(version)
        )),
    }
    if !matches!(probe, GitProbe::Fake { .. }) {
        lines.push(r#"gb_git "$(command -v git 2>/dev/null)""#.to_owned());
        for usual in USUAL_GITS {
            lines.push(format!("gb_git {usual}"));
        }
    }
    BOOTSTRAP
        .replace("__MARK__", &quote(mark))
        .replace("__LIB__", LIBRARY.trim())
        .replace("__PROBE__", &lines.join("\n"))
}

const BOOTSTRAP: &str = r#"gb_m=__MARK__
gb_dir=$(mktemp -d 2>/dev/null || mktemp -d -t gitbello) || exit 97
trap 'rm -rf "$gb_dir"' EXIT
trap 'exit 1' HUP INT TERM PIPE
exec 3<&0
GB_LIB=$gb_dir/lib.sh
export GB_LIB
cat > "$GB_LIB" <<'GB_LIB_END'
__LIB__
GB_LIB_END
if stat -c %s / >/dev/null 2>&1; then echo 'gb_stat_gnu=1' >> "$GB_LIB"; fi
gb_git() {
  [ -n "$1" ] && [ -x "$1" ] && [ ! -d "$1" ] || return 0
  printf '%sG%s\t%s\n' "$gb_m" "$1" "$("$1" --version 2>/dev/null </dev/null | head -n 1)"
}
__PROBE__
printf '%sU%s\n' "$gb_m" "$(uname -s 2>/dev/null)"
if command -v setsid >/dev/null 2>&1; then gb_setsid=1; else gb_setsid=; set -m 2>/dev/null; fi
gb_take() {
  : > "$2" || return 1
  gb_have=0
  while [ "$gb_have" -lt "$1" ]; do
    gb_bs=$(( $1 - gb_have ))
    [ "$gb_bs" -gt 65536 ] && gb_bs=65536
    dd bs="$gb_bs" count=1 <&3 >> "$2" 2>/dev/null || return 1
    gb_now=$(wc -c < "$2")
    gb_now=$(( gb_now + 0 ))
    [ "$gb_now" -gt "$gb_have" ] || return 1
    gb_have=$gb_now
  done
}
gb_child='printf "%sP%s\n" "$1" "$$"; printf "%sS\n" "$1" >&2; . "$GB_LIB"; . "$2"'
printf '%sR\n' "$gb_m"
printf '%sR\n' "$gb_m" >&2
while IFS= read -r gb_h <&3; do
  gb_h=${gb_h#"${gb_h%%H*}"}
  set -f
  set -- ${gb_h#H}
  set +f
  [ $# -eq 3 ] || exit 98
  gb_take "$1" "$gb_dir/c" || exit 0
  gb_in=/dev/null
  if [ "$2" -gt 0 ]; then gb_take "$2" "$gb_dir/i" || exit 0; gb_in=$gb_dir/i; fi
  gb_k=$3
  if [ -n "$gb_setsid" ]; then
    setsid sh -c "$gb_child" gb "$gb_k" "$gb_dir/c" < "$gb_in" &
  else
    sh -c "$gb_child" gb "$gb_k" "$gb_dir/c" < "$gb_in" &
  fi
  gb_p=$!
  wait "$gb_p"
  gb_rc=$?
  rm -f "$gb_dir/c" "$gb_dir/i"
  printf '%sE%s\n' "$gb_k" "$gb_rc"
  printf '%sE%s\n' "$gb_k" "$gb_rc" >&2
done
"#;

/// Functions every request can call (sourced from the temp folder). The
/// file calls exit with 2 not found, 3 permission denied, 4 is a folder,
/// 5 already exists, 6 not a folder (see `files.rs`).
const LIBRARY: &str = r#"
gb_read() { [ -e "$1" ] || exit 2; [ -d "$1" ] && exit 4; [ -r "$1" ] || exit 3; exec cat -- "$1"; }
gb_head() { [ -e "$1" ] || exit 2; [ -d "$1" ] && exit 4; [ -r "$1" ] || exit 3; exec head -c "$2" -- "$1"; }
gb_sha256() {
  [ -e "$1" ] || exit 2
  [ -d "$1" ] && exit 4
  [ -r "$1" ] || exit 3
  if command -v sha256sum >/dev/null 2>&1; then sha256sum < "$1"
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 < "$1"
  else echo none; fi
}
gb_mode() {
  if [ -n "$gb_stat_gnu" ]; then stat -L -c %a -- "$1"; else stat -L -f %Lp -- "$1"; fi
}
gb_follow() {
  gb_p=$1
  gb_n=0
  while [ -L "$gb_p" ]; do
    gb_n=$(( gb_n + 1 ))
    [ "$gb_n" -le 40 ] || exit 1
    gb_to=$(readlink "$gb_p") || exit 1
    case $gb_to in /*) gb_p=$gb_to ;; *) gb_p=$(dirname -- "$gb_p")/$gb_to ;; esac
  done
}
gb_write() {
  gb_follow "$1"
  [ -d "$gb_p" ] && exit 4
  gb_d=$(dirname -- "$gb_p")
  [ -d "$gb_d" ] || exit 2
  if [ -e "$gb_p" ]; then
    [ -w "$gb_p" ] || exit 3
    if [ ! -w "$gb_d" ] || [ ! -O "$gb_p" ]; then cat > "$gb_p" || exit 1; return 0; fi
  fi
  [ -w "$gb_d" ] || exit 3
  gb_t="$gb_p.gb-$$.tmp"
  cat > "$gb_t" || { rm -f -- "$gb_t"; exit 1; }
  if [ -e "$gb_p" ]; then gb_o=$(gb_mode "$gb_p") && chmod -- "$gb_o" "$gb_t" 2>/dev/null; fi
  mv -f -- "$gb_t" "$gb_p" 2>/dev/null && return 0
  # A file that can't be moved over (one mounted by itself into a container).
  [ -f "$gb_p" ] && cat -- "$gb_t" > "$gb_p"; gb_rc=$?
  rm -f -- "$gb_t"
  [ "$gb_rc" -eq 0 ] || exit 1
}
gb_writemany() {
  gb_all="$GB_LIB.$$.w"
  gb_one="$GB_LIB.$$.p"
  cat > "$gb_all" || exit 1
  gb_at=1
  while [ $# -ge 2 ]; do
    tail -c "+$gb_at" -- "$gb_all" 2>/dev/null | head -c "$2" > "$gb_one"
    gb_at=$(( gb_at + $2 ))
    if [ $(( $(wc -c < "$gb_one") )) -eq "$2" ]; then
      ( gb_write "$1" < "$gb_one" ) 2>/dev/null; printf '%s\n' "$?"
    else printf '1\n'; fi
    shift 2
  done
  rm -f -- "$gb_all" "$gb_one"
}
gb_append() {
  [ -d "$1" ] && exit 4
  gb_d=$(dirname -- "$1")
  [ -d "$gb_d" ] || exit 2
  if [ -e "$1" ]; then [ -w "$1" ] || exit 3; else [ -w "$gb_d" ] || exit 3; fi
  gb_t="$1.gb-$$.tmp"
  cat > "$gb_t" || { rm -f -- "$gb_t"; exit 1; }
  cat -- "$gb_t" >> "$1"; gb_rc=$?
  rm -f -- "$gb_t"
  [ "$gb_rc" -eq 0 ] || exit 1
}
gb_create() {
  gb_d=$(dirname -- "$1")
  [ -d "$gb_d" ] || exit 2
  [ -e "$1" ] || [ -L "$1" ] && exit 5
  [ -w "$gb_d" ] || exit 3
  ( set -C; cat > "$1" ) 2>/dev/null || { [ -e "$1" ] && exit 5; exit 1; }
}
gb_tail() { [ -e "$1" ] || exit 2; [ -d "$1" ] && exit 4; [ -r "$1" ] || exit 3; exec tail -c "$2" -- "$1"; }
gb_cp() {
  [ -e "$1" ] || exit 2
  [ -d "$1" ] && exit 4
  gb_t="$2.gb-$$.tmp"
  cp -- "$1" "$gb_t" 2>/dev/null || { rm -f -- "$gb_t"; exit 3; }
  mv -f -- "$gb_t" "$2" || { rm -f -- "$gb_t"; exit 1; }
}
gb_chmodx() {
  [ -e "$1" ] || exit 2
  if [ "$2" = 1 ]; then chmod -- a+x "$1" || exit 3; else chmod -- a-x "$1" || exit 3; fi
}
gb_readmany() {
  gb_links=$1; gb_max=$2; shift 2
  gb_t="$GB_LIB.$$.r"
  for gb_f; do
    if [ "$gb_links" = 0 ] && [ -L "$gb_f" ]; then printf '7 0\n'; continue; fi
    if [ ! -e "$gb_f" ]; then printf '2 0\n'; continue; fi
    if [ -d "$gb_f" ]; then printf '4 0\n'; continue; fi
    if [ ! -r "$gb_f" ]; then printf '3 0\n'; continue; fi
    if head -c "$gb_max" -- "$gb_f" > "$gb_t" 2>/dev/null; then
      gb_n=$(wc -c < "$gb_t"); printf '0 %s\n' $(( gb_n + 0 )); cat -- "$gb_t"
    else printf '1 0\n'; fi
  done
  rm -f -- "$gb_t"
}
gb_statmany() {
  for gb_f; do
    gb_o=$( (gb_stat "$gb_f") 2>/dev/null ) && { printf '%s\n' "$gb_o"; continue; }
    gb_rc=$?
    printf 'e %s\n' "$gb_rc"
  done
}
gb_stamps() {
  date +%s
  for gb_f; do if [ -d "$gb_f" ]; then echo d; break; fi; done
  if [ -n "$gb_stat_gnu" ]; then stat -L -c '%s %Y %Z %i' -- "$@" 2>/dev/null
  else stat -L -f '%z %m %c %i' -- "$@" 2>/dev/null; fi
  return 0
}
gb_stampeach() {
  date +%s
  for gb_f; do
    shift
    if [ -f "$gb_f" ]; then printf 1; set -- "$@" "$gb_f"
    elif [ -e "$gb_f" ]; then printf x; else printf 0; fi
  done
  echo
  [ $# = 0 ] && return 0
  if [ -n "$gb_stat_gnu" ]; then stat -L -c '%s %Y %Z %i' -- "$@" 2>/dev/null
  else stat -L -f '%z %m %c %i' -- "$@" 2>/dev/null; fi
  return 0
}
gb_stat() {
  [ -e "$1" ] || exit 2
  if [ -d "$1" ]; then gb_k=d; elif [ -f "$1" ]; then gb_k=f; else gb_k=o; fi
  if [ -L "$1" ]; then gb_l=1; else gb_l=0; fi
  if [ -n "$gb_stat_gnu" ]; then gb_s=$(stat -L -c '%s %Y %a' -- "$1") || exit 1
  else gb_s=$(stat -L -f '%z %m %Lp' -- "$1") || exit 1; fi
  printf '%s %s %s\n' "$gb_k" "$gb_l" "$gb_s"
}
gb_ls() {
  [ -e "$1" ] || exit 2
  [ -d "$1" ] || exit 6
  cd -- "$1" 2>/dev/null || exit 3
  for gb_f in .* *; do
    case $gb_f in .|..) continue ;; esac
    if [ -L "$gb_f" ]; then gb_l=l; else gb_l=-; fi
    if [ -d "$gb_f" ]; then gb_k=d; elif [ -f "$gb_f" ]; then gb_k=f
    elif [ -e "$gb_f" ] || [ -L "$gb_f" ]; then gb_k=o; else continue; fi
    printf '%s%s%s\000' "$gb_k" "$gb_l" "$gb_f"
  done
}
gb_rm() {
  [ -e "$1" ] || [ -L "$1" ] || exit 2
  if [ -d "$1" ] && [ ! -L "$1" ]; then exit 4; fi
  rm -f -- "$1" 2>/dev/null || exit 3
}
gb_rmtree() { [ -e "$1" ] || [ -L "$1" ] || exit 2; rm -rf -- "$1" || exit 3; }
gb_mv() {
  [ -e "$1" ] || [ -L "$1" ] || exit 2
  if [ -d "$2" ] && [ ! -L "$2" ]; then [ -d "$1" ] || exit 4; rmdir -- "$2" 2>/dev/null || exit 5; fi
  mv -f -- "$1" "$2" || exit 1
}
gb_mkdir() { if [ -e "$1" ] && [ ! -d "$1" ]; then exit 5; fi; mkdir -p -- "$1" || exit 3; }
gb_real() {
  if [ -d "$1" ]; then cd -P -- "$1" 2>/dev/null || exit 3; pwd -P; return; fi
  [ -e "$1" ] || exit 2
  gb_d=$(dirname -- "$1"); gb_b=$(basename -- "$1")
  cd -P -- "$gb_d" 2>/dev/null || exit 3
  gb_r=$(pwd -P)
  [ "$gb_r" = / ] && gb_r=
  printf '%s/%s\n' "$gb_r" "$gb_b"
}
"#;

/// Splits one of a request's streams (stdout or stderr) into its output,
/// cutting out the marks. Bytes before the start mark (left over from an
/// earlier request) are dropped; a mark split across reads is held back
/// until it is whole.
#[derive(Debug)]
pub struct StreamParser {
    mark: Vec<u8>,
    buf: Vec<u8>,
    phase: Phase,
    /// The host process id from stdout's start mark.
    pub pid: Option<u32>,
    /// The exit code from the end mark.
    pub code: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Seek,
    Data,
    Done,
}

impl StreamParser {
    pub fn new(mark: &str) -> Self {
        Self {
            mark: mark.as_bytes().to_vec(),
            buf: Vec::new(),
            phase: Phase::Seek,
            pid: None,
            code: None,
        }
    }

    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// Takes the next bytes read; appends the request's output among them
    /// to `out`.
    pub fn feed(&mut self, bytes: &[u8], out: &mut Vec<u8>) {
        if self.phase == Phase::Done {
            return;
        }
        self.buf.extend_from_slice(bytes);
        loop {
            match find(&self.buf, &self.mark) {
                Some(at) => {
                    // A whole mark: its tag and line must have arrived too.
                    let tag_at = at + self.mark.len();
                    let Some(newline) = self.buf[tag_at..].iter().position(|&b| b == b'\n') else {
                        self.flush_before(at, out);
                        return;
                    };
                    if self.phase == Phase::Data {
                        out.extend_from_slice(&self.buf[..at]);
                    }
                    let line = String::from_utf8_lossy(&self.buf[tag_at..tag_at + newline]);
                    let (tag, value) = line.split_at(line.len().min(1));
                    match tag {
                        "P" => {
                            self.pid = value.trim().parse().ok();
                            self.phase = Phase::Data;
                        }
                        "S" => self.phase = Phase::Data,
                        "E" => {
                            self.code = Some(value.trim().parse().unwrap_or(-1));
                            self.phase = Phase::Done;
                        }
                        // Not one of ours after all: keep it as output.
                        _ => {
                            if self.phase == Phase::Data {
                                out.extend_from_slice(&self.buf[at..=tag_at + newline]);
                            }
                        }
                    }
                    self.buf.drain(..tag_at + newline + 1);
                    if self.phase == Phase::Done {
                        self.buf.clear();
                        return;
                    }
                }
                None => {
                    // Keep what could be the start of a mark.
                    let keep = self.mark.len().saturating_sub(1).min(self.buf.len());
                    let cut = (self.buf.len() - keep..=self.buf.len())
                        .find(|&i| self.mark.starts_with(&self.buf[i..]))
                        .unwrap_or(self.buf.len());
                    self.flush_before(cut, out);
                    return;
                }
            }
        }
    }

    /// Passes (or, before the start mark, drops) everything before `at`.
    fn flush_before(&mut self, at: usize, out: &mut Vec<u8>) {
        if self.phase == Phase::Data {
            out.extend_from_slice(&self.buf[..at]);
        }
        self.buf.drain(..at);
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// The lines the bootstrap prints before it is ready, from stdout.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ready {
    /// Each git executable found: its path and its `git --version` line.
    pub gits: Vec<(String, String)>,
    /// `uname -s`.
    pub system: String,
}

/// Looks for the bootstrap's ready mark in what stdout sent so far: the
/// report once it has come (anything else printed before it is ignored:
/// login banners, profile noise).
pub fn parse_ready(stdout: &[u8], mark: &str) -> Option<Ready> {
    let text = String::from_utf8_lossy(stdout);
    let ready = format!("{mark}R\n");
    let end = text.find(&ready)?;
    let mut report = Ready::default();
    for line in text[..end].lines() {
        let Some(at) = line.find(mark) else {
            continue;
        };
        let rest = &line[at + mark.len()..];
        if let Some(found) = rest.strip_prefix('G') {
            if let Some((path, version)) = found.split_once('\t') {
                report
                    .gits
                    .push((path.to_owned(), version.trim().to_owned()));
            }
        } else if let Some(system) = rest.strip_prefix('U') {
            report.system = system.trim().to_owned();
        }
    }
    Some(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_words_and_home_paths_for_sh() {
        assert_eq!(quote("plain"), "'plain'");
        assert_eq!(quote("it's $HOME `x`"), r"'it'\''s $HOME `x`'");
        assert_eq!(quote_path("/srv/a b"), "'/srv/a b'");
        assert_eq!(quote_path("~"), r#""$HOME""#);
        assert_eq!(quote_path("~/it's"), r#""$HOME"/'it'\''s'"#);
        assert!(is_env_name("GIT_INDEX_FILE") && is_env_name("_x1"));
        assert!(!is_env_name("1A") && !is_env_name("A-B") && !is_env_name(""));
    }

    #[test]
    fn frames_carry_lengths_in_bytes() {
        assert_eq!(launch_frame("echo ü"), b"7\necho \xc3\xbc".to_vec());
        let frame = request("cat", b"\0\r\n", "GBm");
        assert_eq!(frame, b"H3 3 GBm\ncat\0\r\n".to_vec());
        assert_ne!(new_mark(), new_mark());
        assert_eq!(new_mark().len(), 34);
        let script = bootstrap("GBm", &GitProbe::Known("/opt/git's/git".to_owned()));
        assert!(script.starts_with("gb_m='GBm'\n"));
        assert!(script.contains(r"gb_git '/opt/git'\''s/git'"));
        assert!(script.contains("gb_git /usr/bin/git"));
        assert!(!script.contains("-lc"));
        assert!(!script.contains("__"));
        let fake = bootstrap(
            "GBm",
            &GitProbe::Fake {
                path: "/usr/bin/git".to_owned(),
                version: "git version 2.39.5".to_owned(),
            },
        );
        assert!(!fake.contains("gb_git /usr/bin/git") && fake.contains("2.39.5"));
    }

    /// Feeds `chunks` to a parser, returning the output, pid and code.
    fn parse(mark: &str, chunks: &[&[u8]]) -> (Vec<u8>, Option<u32>, Option<i32>) {
        let mut parser = StreamParser::new(mark);
        let mut out = Vec::new();
        for chunk in chunks {
            parser.feed(chunk, &mut out);
        }
        (out, parser.pid, parser.code)
    }

    #[test]
    fn the_parser_cuts_marks_out_however_the_reads_split() {
        let mark = "GBabc123";
        let whole: &[u8] =
            b"junk from before\nGBabc123P4711\nline 1\n\0bin\r\nGBabc12 not a mark\nGBabc123E3\n";
        let expected = b"line 1\n\0bin\r\nGBabc12 not a mark\n".to_vec();
        assert_eq!(
            parse(mark, &[whole]),
            (expected.clone(), Some(4711), Some(3))
        );
        // Every split point, and byte by byte.
        for at in 0..whole.len() {
            let (a, b) = whole.split_at(at);
            assert_eq!(
                parse(mark, &[a, b]),
                (expected.clone(), Some(4711), Some(3)),
                "split at {at}"
            );
        }
        let bytes: Vec<&[u8]> = whole.chunks(1).collect();
        assert_eq!(parse(mark, &bytes), (expected, Some(4711), Some(3)));

        // stderr's start mark; output without a final newline.
        assert_eq!(
            parse(mark, &[b"GBabc123S\nfatal: x", b"GBabc123E128\n"]),
            (b"fatal: x".to_vec(), None, Some(128))
        );
        // Killed before it started: no start mark, only the end.
        assert_eq!(
            parse(mark, &[b"GBabc123E143\n"]),
            (Vec::new(), None, Some(143))
        );
        // Nothing after the end mark is taken.
        assert_eq!(
            parse(mark, &[b"GBabc123S\nx", b"GBabc123E0\nGBabc123S\nlater"]),
            (b"x".to_vec(), None, Some(0))
        );
    }

    #[test]
    fn the_ready_report_ignores_what_comes_before_it() {
        let out = b"Welcome!\nGBmG/usr/bin/git\tgit version 2.39.5\nGBmG/opt/homebrew/bin/git\tgit version 2.47.1\nGBmULinux\nGBmR\n";
        assert_eq!(parse_ready(&out[..out.len() - 2], "GBm"), None);
        let ready = parse_ready(out, "GBm").unwrap();
        assert_eq!(ready.system, "Linux");
        assert_eq!(
            ready.gits,
            vec![
                ("/usr/bin/git".to_owned(), "git version 2.39.5".to_owned()),
                (
                    "/opt/homebrew/bin/git".to_owned(),
                    "git version 2.47.1".to_owned()
                ),
            ]
        );
    }
}
