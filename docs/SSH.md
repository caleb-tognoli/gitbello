# Repositories on SSH hosts

A repository can live on another machine reached over SSH. git runs on that host, and gitbello's own file reads and writes go to the host over the same connection. This file covers the core: locations, the transport, connecting and host keys, and the file layer. The code is in `gitbello-core/src/ssh/` and `src/files.rs`.

## Locations

An SSH repository is the string `ssh://[user@]host[:port]/abs/path` wherever a repository path goes. `ssh::Location::parse` reads it:

- `ssh:/` and backslashes are accepted, and `/~/…` keeps `~` (the remote home).
- Port 22 is the same as no port.
- A host or user starting with `-` is refused, so a name can never be read as an ssh option.
- The display form is `user@host:/path`, or the URL when the port isn't 22.
- `library::path_key` keys an SSH location by its URL, with the host lowercased and `:22` dropped. The path keeps its case.

## Transport

`GitRunner::command` parses each repository path. For an SSH location, `execute` and `stream` send the command to `ssh::run` and `ssh::stream` instead of spawning git, so every git call still goes through `GitRunner`. The command sent to the host is:

1. `unset` the variables the runner scrubs locally.
2. `export` the runner's base environment (`GIT_TERMINAL_PROMPT=0`, `LC_ALL=C`, `GIT_PAGER=cat`, the no-op editor and so on), `GIT_OPTIONAL_LOCKS=0` for reads, then the command's own variables.
3. `exec "$GB_GIT" -C <path> -c core.quotepath=false -c color.ui=false <args>`, every argument quoted for `sh`.

Variables are passed through literally. A variable whose value is a local path (`GIT_INDEX_FILE`, say) must name a path on the host when the repository is on one. The caller passes host paths; nothing is translated.

Errors keep their usual classification. A failure to reach the host is `GitErrorKind::SshConnect`, and the message is the connect error's. The command log records SSH commands the same way as local ones.

### Sessions

Each host has a pool of up to 4 kept-open sessions (`MAX_SESSIONS`). A request takes a free session or opens a new one, so commands to one host can run side by side. A session idle for 3 minutes is closed (`IDLE`; a reaper runs every 30 s). A request costs one round trip, not a connect.

A session is `ssh -o BatchMode=yes -o ConnectTimeout=<s> -o ServerAliveInterval=15 -o ServerAliveCountMax=3 -T -o ForwardAgent=<yes|no> [-p port] [-l user] host <command>`:

- On Windows it uses System32's OpenSSH. Elsewhere it uses `ssh` on `PATH`. `ssh::configure(Settings)` can name another ssh, with extra arguments and environment (the Docker test passes `-F`).
- `ForwardAgent` is set per host (`ssh::configure_host`). It is off unless turned on.
- ConnectTimeout is 10 s (`CONNECT_TIMEOUT`), and 4 s for quick checks such as Home rows (`QUICK_CONNECT_TIMEOUT`).

### Protocol

ssh runs one fixed remote command, `sh -c 'IFS= read -r n && eval "$(dd bs=1 count=$n 2>/dev/null)"'`, which reads a length and then that many bytes of script. That script (`protocol::BOOTSTRAP`):

1. Makes a temp folder and writes the file functions there (`protocol::LIBRARY`). It checks once whether `stat` is GNU or BSD.
2. Finds git: the first one at 2.40 or newer among the login shell's `command -v git`, the plain `PATH`'s, `/opt/homebrew/bin/git`, `/usr/local/bin/git` and `/usr/bin/git`. A session that already knows its host's git checks that path alone.
3. Prints `<mark>G<path>\t<version>`, `<mark>U<uname -s>`, and then `<mark>R` on both streams once it is ready.
4. Loops on requests. Each request is `H<code length> <stdin length> <mark>\n`, followed by the code and the stdin bytes. Lengths count bytes, so stdin can hold any bytes: NUL, CR/LF, more than a pipe buffer.

Each request runs in a child `sh` of its own process group (`setsid` where the host has it, otherwise `set -m`). The child prints `<mark>P<pid>` on stdout and `<mark>S` on stderr, and runs the code with `GB_GIT` set. When it ends, the loop prints `<mark>E<exit code>` on both streams. The mark is `GB` plus 32 random hex digits, new per session. `protocol::StreamParser` cuts the marks out of the byte stream, including a mark split across reads, and passes everything else through untouched.

### Cancel

Cancelling a request sends `kill -TERM -<pid>` (the process group, so git's own children go too) over another session of the same host, opened past the cap if needed. If the kill can't be sent, or the request still hasn't ended 10 s later, the session is marked broken and closed. That ends git once it next writes to the closed connection; sshd sends no signal when a connection without a terminal closes, so a command that prints nothing would run on (a [worktree setup](#worktree-setup) watches for that itself). A dropped `ssh::RemoteStream` cancels its request and drains it.

On the Windows stand-in, Git for Windows starts an alias's shell outside the process group, so a child of git can outlive the kill there. Real hosts are Linux or macOS, where the group kill reaches every child; the Docker test checks this.

### Connection state

`ssh::state(host)` returns a `ConnState`:

- `NotConnected`
- `Connected`
- `Reconnecting { error }`
- `Disconnected { error, since, retry_in }`

After a failed connect, the pool waits before it tries again, starting at 5 s and doubling to 60 s (`BACKOFF_FIRST`, `BACKOFF_MAX`). Requests made in between fail at once with the last error. `ssh::retry(host)` clears the wait. `ssh::connect(host, timeout)` returns the host's git path, its version and its system.

## Connecting and host keys

ssh never prompts (BatchMode). Its failures are classified from its stderr (`ssh::classify`) into `ConnectClass`:

| class | when |
|---|---|
| `UnknownHostKey { key_type, fingerprint }` | the host's key is in no known_hosts |
| `ChangedHostKey { fingerprint }` | the key differs from the known one; ssh's warning is kept in the message |
| `AuthFailed` | the key or agent was refused |
| `PasswordOnly` | the host offers only password or keyboard-interactive login |
| `Unreachable` | refused, timed out, no route, or the name doesn't resolve |
| `GitMissing` | no git on the host |
| `GitTooOld { version }` | the git found is older than 2.40 |
| `Other` | anything else, with ssh's message |

The fingerprint of an unknown key comes from a second, verbose attempt (`ssh -v … -o StrictHostKeyChecking=yes exit`), which logs the server's key before it stops.

`ssh::trust(host, fingerprint)` adds the key to the user's own known_hosts, the first `UserKnownHostsFile` that `ssh -G` reports:

- It connects once more with an empty scratch known_hosts and `StrictHostKeyChecking=accept-new`, so ssh writes the key it negotiated there.
- It takes the key whose SHA-256 fingerprint matches the one shown. If the host no longer offers that key, nothing is written.
- The line is written under the name ssh looks up (`HostKeyAlias`, else `HostName`, as `[name]:port` off port 22). It is hashed with `ssh-keygen -H` when `HashKnownHosts` is `yes`.
- ssh-keyscan isn't used because Windows' ssh-keyscan fails on key exchanges that its ssh handles.

A changed key is never replaced: the user fixes known_hosts themself, as ssh's warning says.

## Stand-in hosts

Once a test calls `ssh::enable_stand_in()`, or `GITBELLO_SSH_STANDIN=1` is set, hosts named `*.standin` run the same protocol through a local `sh` (Git Bash's on Windows, where host paths are `/c/…`). No ssh server is needed. The pool is the process's, so tests running side by side share a host's sessions, and a test that changes a host's settings closes them: each test uses a host name of its own (`each_answering_stand_in_host_belongs_to_one_test` checks it). A few names fake failures:

| host | behaves like |
|---|---|
| `offline.standin` | refuses connections |
| `newkey.standin` | an unknown host key, until trusted |
| `changed.standin` | a changed host key |
| `nokey.standin` | takes only passwords |
| `oldgit.standin` | has git 2.39 |

Trusting `newkey.standin` writes to the stand-in's own known_hosts in the temp folder, never the user's.

`Core.set_ssh_stand_in_down(host, down)` makes a stand-in host stop answering, as a dropped connection does, and answer again (tests and visual scripts). `Core.restore_settings`, which the smoke runner calls before each test, puts every stand-in host back up (`ssh::reset_stand_in`). Turning on the stand-in itself stays on for the process; it only changes `*.standin` names.

## On Home

- **Library.** An entry keeps its `ssh://` URL. Per-host settings live in library.toml's `[hosts."<host key>"]` tables (`forward_agent = true`, `clone_folder`), applied with `ssh::configure_host` when the library loads and when they change.
- **Open on SSH host…** (`repo.open_ssh`, in Home's Add menu and the palette; `SshOpenForm`):
  - The Host field suggests the library's hosts, then the `Host` names of `~/.ssh/config` without wildcards and the unhashed names in `~/.ssh/known_hosts` (`ssh::hosts::suggestions`).
  - The Path field lists the folders of the folder typed so far on the host (`files::folders`: one `sh` loop, repositories marked), after a short pause.
  - Pasting `user@host:/path`, `host:~/path` or an `ssh://` URL into either field fills both (`ssh::hosts::split_paste`).
  - Forward my ssh agent sets the host's `forward_agent`.
  - A check (`Runtime::check_ssh`, 10 s to connect) runs once typing pauses. Its row says "Repository · <branch>" (the root after it for a subfolder or a linked worktree, which opens its repository), or the connect error's short label: "Can't reach <host>", "Unknown host key" with the key's type and fingerprint and **Trust** (`Runtime::trust_ssh_host`, then the check runs again), "Host key changed", "Login refused", "git missing", "git too old", "Not a repository", "Folder not found". Open lights up once it finds a repository.
- **Clone… and Scan folder… on a host** (`LocationField`, `HostFolders` and `SshCheckRow`, the last two shared with Open on SSH host…):
  - The check (`Runtime::check_ssh_folder`) connects, then looks at the folder in one request (`ssh::folder::probe`): missing, empty, taken, not a folder or no access, and its absolute path with `~` and links resolved, which is what the form submits.
  - A clone runs `git clone` on the host, in the folder's parent (made first). It uses the host's git, network and sign-in: gitbello's sign-in dialogs answer for this computer's git only, so a remote that needs a password there fails with git's error. Forward my ssh agent lets the host's git use this computer's keys. The remote's own host key must already be known on the host: git's ssh can't ask there, and gitbello never accepts it. A failed clone's card has Open terminal, at the login's home, to set either up.
  - Cancel stops git's process group on the host, and git removes what it had cloned. The folder last cloned into is kept per host (`clone_folder` in its `[hosts]` table).
  - A scan (`scan/host.rs`) is one `sh` walk on the host with the local scan's rules, however many folders it reads: it prints each repository, and for a `.git` file the git dir it names, so linked worktrees fold into their main repository as here. Progress comes on stderr every 64 folders.
- **Cards** show a host chip (a server icon and the host name) after the name, and the path as `user@host:/path` in the tooltip.
- **Background reads.** SSH cards' summaries, Activity's reads and, last, the cards' linked worktrees go through their own lane (`runtime/ssh_hosts.rs`): one read per host at a time, four at most, each with the 4 s quick connect, so local cards never wait behind a host and a dead host costs one timeout for all its cards (the pool's backoff answers the rest at once). A card that can't be read dims its chip and shows the connect error's short label, ssh's message in its tooltip: Retry on "Can't reach" (`Runtime::retry_ssh_host` reads that host's cards again now), Trust on "Unknown host key". Failed ones are read again the next time Home shows. Activity shows such a repository's row with the dimmed chip and the label across the week.
- **Card menu.** Forward my ssh agent (a check, SSH repositories only); Show in file manager and Change location… are greyed "On an SSH host"; Open terminal opens ssh.

## In a repository tab

- **Paths.** The paths git prints on the host (`rev-parse --show-toplevel`, `--git-dir`, `--git-common-dir`, `worktree list`) come back as `ssh://` URLs of the same host (`ssh::on_host_of`, in the three backend functions that read them), so the worktree strip lists the host's worktrees and every caller gets URLs. A stand-in's Git Bash `C:/…` becomes `/c/…`.
- **Polling.** An SSH repository is `WatchMode::Ssh` ("ssh"): no watcher, polled every 2 s on screen in a focused window, every 10 s on screen in an unfocused one, every 60 s otherwise or minimized (`PollIntervals`; the first two stretched to 4 times the last status; ARCHITECTURE §3.6). A worktree on a host is never taken for deleted when a job fails. The tab card says "SSH host" after a server icon; the tab shows the host chip after its title.
- **Disconnected.** While the host's `ConnState` is `Disconnected` or `Reconnecting`, a strip under the worktree row says "Disconnected from <host> · retrying in N s" with Retry (and the error's label and Trust for an unknown key) (`DisconnectedBar`, reading `RepoSession.ssh_state` each second). Polls go on at the pool's backoff and the tab keeps what it showed; Retry (`RepoSession.retry_ssh`) connects at once and reads again. When the host answers, the strip goes and the tab reads everything again. Poll errors of kind `ssh_connect` make no toast. Meanwhile the actions of the repository's families (Repository, Worktree, Branch, Commit, Changes, History, Shelves, Search, Compare, …) are greyed "Disconnected from <host>", except those that only show, select, move or copy what is shown, and Open terminal.
- **Opening while the host is away.** Saved SSH tabs come back at launch like local ones, without asking the host ([STARTUP.md](STARTUP.md)). A repository whose host can't be reached when it opens keeps its tab, saved too: the page says why, under the disconnected strip, and the runtime opens it once the host answers (`Runtime::open_on_hosts`: when the pool's backoff is over, Retry cleared it, or another request got through, and at least a second after the last try). Until a host has answered, one of its worktrees at a time tries it, and two hosts at most beside the tab on screen (`CONNECTING_OPENS`), so hosts that time out never take the workers local tabs need. Only the first failure, or one for another reason, is reported (`OpenFailed`). An error from git on the host (not a repository, say) is final, as for a local folder.
- **Greyed "On an SSH host"** (one gate, `ActionRegistry.set_gate`): Show in file manager (repository, worktree, tab, tree, Changes, Search and the file a diff shows, and an Ignore rules chip).
- **Editing files** works as in a local tab: see [below](#editing-files).
- **Open and Open in ▸** hand an app a copy on this computer: see [below](#opening-files-in-apps).
- **Worktree setup** copies files and runs its command on the host: see [below](#worktree-setup).
- **Open terminal** runs `ssh -t -o ForwardAgent=yes|no [-p port] [-l user] host 'cd <path> && exec "${SHELL:-sh}" -l'` in a local terminal (`launch::launch_ssh_terminal`): Windows Terminal (`wt --`), else ssh in a new console; Terminal.app through a temporary `.command` script; on Linux gnome-terminal `--`, xfce4-terminal `-x`, kitty, or `<terminal> -e`. The remote path is quoted once for the host's shell; each layer quotes again. A custom terminal command may use `{command}`: as a word of its own it becomes the ssh command's words, inside a longer word one quoted line. A command without `{command}` opens the platform's terminal for SSH tabs.

### Worktrees

New worktree, Move, Lock and Delete give git the host's own paths (`files::host_path`). The folder template expands on the host (`worktrees::worktree_path`): a relative one goes under the main worktree there, an absolute one is a path there, and one with a drive letter falls back to the default. The form doesn't ask the host whether the folder is taken, since that would hold up typing: the create does, takes `-2`, `-3`…, and its toast names the folder. The folder button is hidden (the system's dialog can't show the host); ✎ takes a path on the host.

### Worktree setup

A new worktree's setup ([UX.md](UX.md)) runs on the host (`worktree_setup::HostSetup`). The form, Run setup, Run again and Undo are those of a local repository.

- **Its own session.** A long install takes none of the host's 4 sessions: a setup opens one outside the pool (`ssh::OwnSession`) and closes it when done. `OwnSession::run` returns the exit code and passes the output on as it comes; the setup keeps the last 16 KB.
- **Copy.** One request copies every entry from the main worktree by the local rules: files already there are kept, links are followed, modes stay, and the first entry that fails stops the setup. Each file or folder is copied under a temporary name and then moved, so a setup stopped halfway leaves no part of a file for the next one to keep.
- **Environment.** Tools such as nvm put themselves on `PATH` in `.bashrc` or `.zshrc`, which a shell that isn't interactive skips. So the login's own shell is started once as a login and interactive shell (`$SHELL -i -l -c`, `-ic` for csh and tcsh) in the worktree, writes its environment to a file, and the command runs with that and `CI=1` through plain `sh -c`. The shell's output is dropped. If it fails or takes more than 10 s, the session's own environment is used. Shell functions (`nvm use`) don't carry over, as on this computer. A stand-in host skips this.
- **Cancel** (Undo, quitting) sends TERM to the setup's process group and KILL to what is left after 2 s (`protocol::stop_code`). git requests get TERM alone: a killed git leaves lock files. Undo waits for the setup to end before it deletes the worktree.
- **A dropped connection** fails the setup with "Disconnected from <host>" and stops it on the host. A loop beside the command writes a byte to the connection every 2 s (`protocol::held_code`); once that fails it stops the group. When the network goes without a word, sshd may take many minutes to notice, so the runtime remembers the lost request, and Run again and Undo first stop it if that process still runs (its arguments hold the request's mark).

## Files

`gitbello_core::files` mirrors the `std::fs` calls gitbello makes on repository paths:

- `read`, `read_to_string`, `read_limited(path, max)` (the bytes and whether more followed) and `read_tail(path, max)`
- `write`, `append`, `create_new` (fails with `AlreadyExists`), `copy` (on one host), `set_executable`
- `metadata`, `try_exists`, `exists`, `read_dir`, `remove_file`, `remove_dir_all`, `create_dir_all`, `canonicalize`
- `rename` (`CrossesDevices` between hosts, or between a host and disk)
- batches: `read_many(paths, max)`, `read_many_files` (whole files, links skipped) and `metadata_many`, one round trip per host with a result per path; `write_many(files)`, a round trip per 64 files or 4 MB, with a result per file
- `host_config_dir(repo)`: the host user's `$XDG_CONFIG_HOME`, else `~/.config`
- `host_path(path)` (the path as the host's tools take it), `is_absolute` (an `ssh://` URL is absolute on every platform) and `absent_as_none` (`NotFound` becomes `None`, any other error stays one)

A local path goes to `std::fs`. An ssh:// path runs the matching function on the host over the same sessions. The host side uses only POSIX tools (`dd`, `stat`, `ls`, `mv`, `mkdir`, `rm`, `cd -P`), so it works on Linux and macOS. Errors map to the same `io::ErrorKind`s, such as `NotFound`, `PermissionDenied`, `IsADirectory`, `AlreadyExists` and `NotADirectory`. A host that can't be reached gives `NotConnected`: callers that ask whether something is there use `try_exists` or `absent_as_none`, so a dropped host reads as an error, never as "no merge in progress" or "file gone".

Writes on a host are atomic: `write` and `copy` write a temporary file beside the target and `mv` it over, keeping an existing file's mode. `write` follows links, so a link stays one and its target is written. Where the move fails or would change the owner (a folder that can't be written, another user's file, a file mounted by itself into a container), it writes the file in place instead; the host has the whole text by then, so a connection that drops can't leave half a file. `create_new` writes with `noclobber`; `append` sends the whole text first, then appends it with one write, so two appends never interleave.

### Editing files

Typing in diffs, All files cards, Search's preview and the resolver, Replace, Ignore… and the Ignore rules window all write the host's files through this layer.

- **Typing** edits the draft in memory, so a key costs no round trip. Reading the draft's file and saving it are jobs.
- **A dropped host** leaves the draft alone: typing goes on and Save is greyed "Disconnected from <host>" until it answers. A save the drop catches fails with a toast and the text stays unsaved. A host that can't be reached is never read as an empty, deleted or changed file (`GitError::file` turns `NotConnected` into `SshConnect`). Once it is back, a file changed meanwhile shows the usual changed-on-disk strip.
- **Undo** of a save, a replace or an ignore rule that the drop catches stays on the undo stack, to run again.
- **Replace** reads and writes 64 files a request. A host that drops halfway stops it: the toast says how many it replaced and "Stopped before the last file: Disconnected from <host>", and its Undo covers the files written, those of the dropped request included (one that was never written is left as it is).
- **Ignore rules** are the host's: `info/exclude` and the global file (`core.excludesFile` as git on the host has it, else `git/ignore` in `host_config_dir`), never this computer's. `info/exclude` is named after the host instead of "My computer" ([IGNORE_RULES.md](IGNORE_RULES.md)).

### Opening files in apps

An app on this computer can't open a file on a host, so Open and Open in ▸ give it a copy, and what it saves there goes back to the host. This holds for every way to open a file: the file lists' and diffs' menus, the Files view, Search, Definitions, an image's sides, the resolver, a Markdown link, Open file on an Ignore rules chip and on a Folded files source. A version from the index, a commit or a shelf opens as a [read-only file](DIFF_VIEW.md#open-in-the-default-app), as in a local repository. While the host can't be reached Open is greyed "Disconnected from <host>".

- **Copies** (`host_copies::Store`) are in `<data dir>/host-copies` (beside a scratch `GITBELLO_CONFIG`), each alone in a folder, so an app shows the file's own name (characters Windows doesn't allow are replaced; the record keeps the real path). On Linux and macOS only the user can read them. A record beside each holds the host's path, the worktree and the SHA-256 of what was last downloaded or sent.
- **Opening again** gives the same copy while the host's file is unchanged, or while the copy holds something unsent (its toast comes back). Otherwise a fresh one is downloaded into a new folder. Downloads have no size limit; one that takes more than a second shows a toast with Cancel.
- **Noticing a save** (`host_copies::keeper`): a thread looks at the copies' size and time once a second and takes a text once it has held still for 0.9 s (5 s for an empty file, which many programs leave for a moment). It sees a save in place and a new file moved over the old one alike. A deleted copy is never taken for a delete.
- **Sending** (`runtime/host_copies.rs`) is a write job of the worktree the file was opened from, so none runs beside a checkout or a save there. The host's file is compared first, by content: unchanged since the copy was made, it is written and the status refreshes, without a toast. Another program can still write between the check and the write.
- **What a toast asks** (`HostCopyToasts`), one per copy:
  - "<file> changed on <host>": Overwrite or Discard
  - "<file> is no longer on <host>": Recreate (with its folders) or Discard
  - "The worktree of <file> is no longer on <host>": it is not created again; Try again or Discard
  - "Could not send <file> to <host>", with the error: Try again or Discard
- **Overwrite, Recreate and Discard** have Undo in their toast, and in Edit → Undo while the tab is open; it lasts for the session and refuses once the host's file changed again. Discard gives up what the copy holds now and leaves the copy alone: the next save asks again.
- **× means later:** the toast comes back with the next save, and at the next launch.
- **The host is away:** saves wait, also with the tab closed. One toast per host says "2 files waiting for <host>" with Retry (Trust for an unknown key), and "Sent 2 files to <host>" once they went out.
- **Launch and quit:** quitting never asks. At launch the copies are compared with their records without connecting to a host, and a toast per host names the ones never sent ("2 files not sent to <host>"), with Send and Discard; nothing is sent before Send, except a new save.
- **Cleanup:** a copy with nothing unsent is deleted at launch 7 days after it was last opened, saved or sent; its folder and record stay 90 days more, so a save from an app left open is still noticed. One with something unsent stays.
- **Two gitbello processes:** the one holding the folder's lock looks after the copies; the other takes over when it quits.
- An app sees the file without its project, so a code editor's language features are limited.

### Files in core

- **One layer.** Every file core reads or writes in a worktree or git dir goes through `files`: untracked diffs, images, the Markdown preview and its pictures, Search and its replacements, blame's skipped commits, merge and rebase state, decoded text, Compare, All files, the operation log, scratch indexes and message files (commit, amend, absorb, moves, restack, shelves), resolver block choices, patches, discard backups and line endings. `cargo xtask fs-access` (in `check` and `quick`) fails on `std::fs`, `File::open`/`create`, `OpenOptions` and `Path`'s `exists`, `is_file`, `is_dir`, `metadata`, `read_dir`, `canonicalize` and the like in core outside `files.rs`. A line on local paths only (the temp folder, gitbello's config) says `// fs: local` on it or on the comment line above; files that only touch local paths are listed in `rust/xtask/src/fs_access_allow.txt`, each with a reason; `#[cfg(test)]` code is skipped.
- **Paths for git.** git on the host reads paths from its environment and arguments, so those are the host's own: `GIT_INDEX_FILE`, `-F <message file>`, `--ignore-revs-file`, the rebase todo copied by `GIT_SEQUENCE_EDITOR` all pass `files::host_path`. Files in the git dir come from `rev-parse --git-path` mapped back to URLs (`CliBackend::git_file`). The runner translates nothing.
- **Batches.** What reads many small files reads them in one round trip: a merge or rebase's state (its markers and message files), Search's files in chunks of 256, branch reflogs for the stack bar, the line-endings scan, file sizes for All files and the hidden-moves check.
- **Local on purpose.** Decoded text (an encoding change) diffs copies in the local temp folder with `git diff --no-index`. Blame passes up to 200 skipped commits as `--ignore-rev`; past that it writes the list to a file, in the temp folder for a local repository and in the git dir on a host.
- **Quiet polls** (`runtime/host_stamps.rs`). A status that finds nothing new is followed by one request without git (`files::host_stamp`, `gb_stamps`): the size, modification and change times and inode of the files the status lists, of those with hidden edits, and of the repository's `config`, `info/exclude` and `info/attributes`. The same as when they were last read: the open diff, line endings, commit groups, Compare, Blame, Line history, Search and conflicts are not read again. Everything is read when they can't vouch for it: a file changed within 2 s of the host's clock (times are whole seconds), a listed folder (a submodule, a nested repository), more than 1,000 files, a job that failed since, or a refresh asked for (F5, focus). The ignore rules viewer, an open amend, a Search with Include ignored, and the Files view's ignored files (its open file too when git ignores it) are read after every status. A poll is then `status`, the refs and the operation.
- **Edited files no diff shows** (`runtime/draft/disk.rs`), kept for their undo history or their unsaved edits, are looked at after every status with one request (`files::host_file_stamps`, `gb_stampeach`): the same facts for each file alone, and only the files that changed since are read. Without such files there is no request.
- **Never on the main thread.** The stamps the main thread checks on each refresh read no files on a host: an open diff loads again after each status that isn't quiet, and one that finds what is shown (a hash the load job works out, compared on the main thread; a load for another file or a diff option always shows) keeps the generation it showed (its pictures, image sides and line states; nothing draws again, and image sides are read again only once the diff changed); line endings and Folded files' attributes are keyed by path, and a blame of the working copy reloads when HEAD moves. `read_cache` keeps a host repository's paths for 30 s and never its remotes (there is no stamp to check them by).

## Checking a host

- `gitbello-cli ssh-check <host|url> [--trust <fingerprint>] [--timeout s] [--standin]` connects as the app does. It prints the connect error's class and fingerprint, or the git it found and the connect, first-command and round-trip times.
- `gitbello-cli ssh-bench <repo>... [--file <path>] [--search <text>] [--runs N] [--standin] [--ssh-config <file>]` times a status refresh, history's first rows, a file's diff and a Search on each repository given, a folder or an `ssh://` URL, side by side; then, with that diff open in a tab, a refresh and a host's quiet poll with their git commands.
- `gitbello-cli search <url> <text> --replace <text> --ssh-config <file>` times Replace all on a host (it writes the files: throwaway repositories only).
- `tools/ssh_test_host.sh up|rekey|latency|put|down` runs a throwaway sshd with git in Docker (alpine 3.21, container `gb-ssh-b1-sshd`, port 2221). `up` writes a scratch folder (`GB_SSH_SCRATCH`) with a fresh client key, an ssh_config and an `env.sh`. With that sourced, the opt-in `ssh_docker::` core test runs against it; without it, the test skips. `latency <ms>` delays the host's replies (`tc netem`; `off` again), and `put <dir> <name>` copies a repository to `ssh://gbdocker/home/git/<name>` for `ssh-bench --ssh-config <scratch>/ssh_config`:

```sh
GB_SSH_SCRATCH=/tmp/gb-ssh sh tools/ssh_test_host.sh up
. /tmp/gb-ssh/env.sh
cargo test -p gitbello-core --test core ssh_docker:: -- --nocapture
GB_SSH_SCRATCH=/tmp/gb-ssh sh tools/ssh_test_host.sh down
```

Over that container on a Windows machine, a connect took 128 ms, a request's round trip about 3 ms, `git status` 4 ms and a cancel 119 ms.

On a clone of gitbello there, a status refresh took 136 ms (238 ms locally, where Windows' git is slower), history's first rows 13 ms, a diff 5 ms and a Search over 33 files 70 ms; with 40 ms added to each round trip, 259, 94, 45 and 196 ms. Replace all over 250 files took 1.1 s, and 1.5 s with 40 ms added ([perf.md](perf.md#repositories-on-ssh-hosts)).
