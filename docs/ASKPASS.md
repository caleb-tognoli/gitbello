# Sign-in and passphrase prompts

When git or ssh needs something no credential helper or ssh agent supplies,
such as an HTTPS username and password or token, an SSH key's passphrase,
an SSH password or one-time code, or trust for a host ssh hasn't seen, it
asks gitbello instead of failing. Only runs the user starts may ask. This doc
describes the helper, the prompt broker, who may ask and the dialog.

## The helper

`gitbello-askpass` (`rust/crates/gitbello-core/src/bin/gitbello-askpass.rs`)
is a small std-only executable, a bin of `gitbello-core` that uses nothing
from its library. It ships beside the gdext library:

- `cargo xtask build` copies it into `godot/bin/<os>/<profile>`.
- The `[dependencies]` of `godot/gitbello.gdextension` make exports put it
  beside the app (`Contents/Frameworks` in the macOS bundle).
- The release workflow, the Windows installer and the Linux `install.sh`
  ship it too.

git runs it as `GIT_ASKPASS` and ssh as `SSH_ASKPASS` (with
`SSH_ASKPASS_REQUIRE=force`), with the prompt as its only argument. ssh
older than OpenSSH 8.4 gets no `SSH_ASKPASS` (no ssh prompts there: use
ssh-agent): before 8.4 a server's keyboard-interactive text reaches the
helper as sent, so a server could write `Password for 'https://github.com': `
and get a remembered token; 8.4+ puts `(user@host) ` before it, which the
broker reads as that host's code or password. The scope runs the ssh git
picks (`GIT_SSH_COMMAND`, `core.sshCommand`, `GIT_SSH`, else `ssh`) with
`-V` once per ssh command (`askpass/ssh_version.rs`); an unreadable version
counts as old. It:

1. reads `GITBELLO_ASKPASS_ADDR` (a `127.0.0.1` address),
   `GITBELLO_ASKPASS_TOKEN` and `GITBELLO_ASKPASS_RUN` from its environment;
2. connects (5 s at most) and sends one request (`askpass/frame.rs`): four
   length-prefixed fields (the protocol version, the token, the run, the
   prompt), each at most 64 KiB;
3. reads the reply, a status byte and one field. On an answer it prints the
   answer up to its first line break, then a newline, and exits 0. On a
   cancel, a refused or dropped connection, a missing or non-loopback
   environment, or a bad reply, it exits 1, which git and ssh take as no
   answer.

On Windows it is a GUI-subsystem program, so it never opens a console
window; git and ssh still read its stdout through the pipe they hand it.

## The prompt broker

`askpass::PromptBroker` (`src/askpass/broker.rs`) answers the helper. The
runtime owns one and the CLI makes its own.

- **Listener:** started on first use, bound to `127.0.0.1` on a free port.
  It serves at most 64 connections at once and closes any more unanswered.
  A connection has 5 s to send its request. The wait for the user's answer
  that follows has no limit: a prompt waits until it is answered or
  cancelled, or until its run stops.
- **Token:** 128 bits drawn when the broker starts, from std's
  per-thread hash keys, which std seeds from the OS's random source (two
  fresh threads, 64 bits each). It is compared in constant time. A request
  with a wrong token is closed without a reply. A request for a run that is
  unknown or has ended gets a cancel.
- **Prompt text** is untrusted (a server writes part of an SSH prompt).
  `askpass::PromptKind::parse` (`src/askpass/prompt.rs`) reads it into a
  kind, and anything that doesn't match a known shape is `Other`, shown as
  plain text:

  | Kind | Prompt | Secret | Shared and reused |
  |---|---|---|---|
  | `Username` | git: `Username for 'https://host': ` | no | by URL |
  | `Password` | git: `Password for 'https://user@host': ` | yes | by URL |
  | `Passphrase` | ssh `… for key '/k': `, ssh-keygen `… for "/k": `, ssh-add `… for /k: ` | yes | by key file (never without one) |
  | `SshPassword` | `user@host's password: `, `(user@host) Password: ` | yes | by user and host |
  | `Code` | `(user@host) Verification code: ` (keyboard-interactive) | yes | never |
  | `HostKey` | ssh's new-host question: host, key type, SHA256 fingerprint | no | by host and fingerprint; Trust answers `yes` |
  | `Other` | anything else | yes | never |

## Scopes: who may ask

A scope stands for one run. Every git or ssh process started in it gets
the helper's environment, with `GITBELLO_ASKPASS_RUN=<scope>.<process>`,
where the process number counts each git process of the run.

- **Interactive** scopes are for runs the user starts. A prompt reaches
  the UI as `RuntimeEvent::PromptAsked { prompt: PromptRequest }`. The
  request carries `id`, `job`, `repo`, `kind`, the raw `text` and `retry`.
  The request carries the job's `label` too, for the dialog.
  `Runtime::answer_prompt(id, PromptAnswer::Text(secret) | Cancel,
  remember)` answers it, and `RuntimeEvent::PromptClosed { id }` follows.
  `Runtime::answer_sign_in(id, username, password, remember)` answers a
  username prompt and gives the runs waiting on it the password as their
  answer to the password prompt git asks next (`Password for
  'https://<username>@host': `), so a sign-in is one dialog; that password
  lives with those runs (dropped with them, asked for or not) unless
  Remember keeps it. `Runtime::open_prompts()` lists the prompts still
  waiting.
- **Memory-only** scopes are for every other job. They answer from the
  run's own answers and from what gitbello remembers, and never ask. A
  prompt they can't answer gets no answer (not a cancel), so git fails as it
  would without the helper: the error is `AuthFailed` and the run is not
  cancelled. While nothing is remembered they add no environment at all.

The scheduler runs every job in a scope of the runtime's broker
(`JobScheduler::set_prompts`), through a thread-local the runner reads in
`GitRunner::command`. Jobs whose label is in `runtime::PROMPTING_LABELS`
are interactive: fetch, pull, push, push tag(s), fetch tag, deleting a
branch or tag on a remote, push branches, push stack, add remote (it
fetches), the new worktree's fetch, clone, and commit, merge, cherry-pick,
revert, rebase, history edits, continue, skip, restack, apply patch and
creating a tag (git may sign their commits, and an annotated tag, with an
SSH key). Auto-fetch, checks, previews
and refreshes are memory-only. Code that runs git outside a job passes a
scope explicitly with `GitCommand::prompts(scope.handle())`. A job's own
helper threads lose the thread-local scope; to carry it across, take
`askpass::current()` and `enter()` it there. The new worktree's fetch timer
uses `ScopeRef::asking` so a sign-in doesn't count against its time.

A Fetch the user starts while an auto-fetch of the same repository runs
cancels the auto-fetch through the scheduler's normal cancel and starts
once that job has ended (its gate opens when the job's closure is dropped,
run or not), so the two never fight over ref locks. git takes its ref
locks only in the last moment of a fetch. A fetch killed earlier leaves no
lock behind, and the next fetch rewrites `FETCH_HEAD`.

Without a scope, or without the helper on disk (`askpass::helper_path`:
the path set with `askpass::set_helper_path`, else beside the running
executable, also in `../Frameworks` on macOS, never on `PATH`), a command
is unchanged: `GIT_TERMINAL_PROMPT=0` still stops git's own prompts.
An exported app finds the helper beside its executable. Runs from the Godot
editor, whose executable is Godot's, find it only once the app passes the
one in `godot/bin` to `set_helper_path`.

## Sharing, retries, Cancel and Remember

- **Same prompt:** runs waiting on the same prompt (same kind and key) share
  one `PromptAsked` and its answer, even with Remember off.
  `PromptBroker::waiting(id)` says how many runs wait.
- **Within a run:** an answer serves the run's later git processes (Fetch's
  tag read after the fetch, say), so one action never asks twice for the
  same thing.
- **Retry:** the same git process asking the same prompt again (git, or the
  ssh it started, re-asking a passphrase) means the answer didn't work. The
  run's answer and any remembered one are dropped, and the new prompt
  carries `retry: true`.
- **Cancel** cancels the `CancelToken` of every run waiting on the prompt
  before the helper gets its reply, so each run ends as cancelled with no
  error. A run that stops closes its prompts.
- **Remember** (on by default in the UI): a text answer is kept in memory
  until quit, for any later run. The exceptions are host keys (ssh writes
  `known_hosts` itself), one-time codes and unknown prompts. HTTPS sign-ins
  also go to the user's credential helper, which git stores itself after a
  sign-in that worked. A run that ends in `AuthFailed` forgets the
  remembered answers it used or added. When a run succeeds, each key whose
  passphrase it remembered is added to the running ssh agent with
  `ssh-add <key>`, answered from memory through the helper, and stays there
  until the agent stops. That `ssh-add` is the one beside the ssh git uses
  (`GIT_SSH_COMMAND`, `core.sshCommand`, `GIT_SSH`, else Git for Windows'
  own `usr/bin` or `PATH`). When the ssh is another program, or no agent
  is reachable, nothing happens.
- **Secrets** never reach the command log, the tally or errors: the
  helper's variables are set on the process, not its arguments. `Secret`
  hides its bytes from `Debug` and overwrites them when dropped.

## The dialog

`gitbello-gdext` forwards the events as `Core.prompt_asked(prompt)` (a
dictionary: `id`, `job`, `job_label`, `repo`, `kind` as `username`, `password`,
`passphrase`, `ssh_password`, `code`, `host_key` or `other`, `text`,
`retry`, and the kind's `url`, `host`, `user`, `key`, `label`, `key_type`
and `fingerprint`) and `Core.prompt_closed(id)`. `Core.answer_prompt`,
`Core.answer_sign_in`, `Core.cancel_prompt` and `Core.open_prompts` call
the runtime; `Core.forget_prompt_answers` forgets what Remember kept
(smoke tests end with it), and `Core.askpass_helper()` names the helper
in use ("" when none is on disk). On start, gdext points the core at the helper
`cargo xtask build` put in `godot/bin/<os>/<profile>` when that file
exists (editor and smoke runs, whose executable is Godot's).

`Prompts` (`godot/app/askpass/prompts.gd`, a child of Main) shows one
prompt at a time in a `PromptDialog` (a `FormDialog`), oldest first, and
answers the core. The dialog opens over the gitbello window that has focus
(a dialog open there has focus itself, so the prompt opens above it), else
the last dialog left open, else the main window; when that window closes,
the prompt opens again elsewhere. It asks the OS for attention when a
prompt arrives while gitbello is in the background. A prompt that closes
elsewhere (its run stopped) closes its dialog or leaves the queue, and
prompts already open when Main starts are shown.

| Kind | Title | Subject chip | Field | Remember | Button |
|---|---|---|---|---|---|
| `username` | Sign in | host | Username, then Password (Token on github.com and gitlab.com) | yes | Sign in |
| `password` | Sign in | user@host | Password or Token | yes | Sign in |
| `passphrase` | Unlock SSH key | key file ("SSH key" without one) | Passphrase | only with a key file | Unlock |
| `ssh_password` | Sign in | user@host | Password | yes | Sign in |
| `code` | Verification code | user@host | Code | no | Sign in |
| `host_key` | Trust new host | host, key type badge; the fingerprint under it | none | no | Trust |
| `other` | git asks | git's text, wrapped, six lines at most | Answer | no | OK |

The subject row ends with the action and the repository, dim ("Push ·
gitbello"). Secret fields (`FormDialog.add_secret`) show dots, with an eye
button at the right end; their values keep spaces. "Didn't work. Try
again." shows over the field when `retry` is set. Remember starts checked.
Every piece of the prompt goes into plain Labels and chips, never rich
text. Cancel, Escape and × cancel the prompt (`Core.cancel_prompt`): its
runs end as cancelled, with no toast. A typed secret leaves its field as
soon as it is sent.

A sign-in that still fails (`auth_failed`) reads "Sign-in to <host>
failed" with Try again (fetch, pull and a push of the current branch) and
Open terminal. After an auto-fetch the line reads "Sign in to <host>" and
Try again runs a Fetch the user starts; `RepoState::sign_in_host` keeps
the host until a fetch works, for Sync's card. `Main._error_message` tells
an auto-fetch's failure by the `job` its error dictionary carries.

## Out of scope

GPG pinentry, repositories on SSH hosts (git runs remotely there, so
`GitRunner` adds the askpass variables only to local commands, `Exec::Local`;
[SSH.md](SSH.md)), a changed host key (ssh refuses it, and it
stays an error), and code signing of the helper.

## Testing

- `tests/askpass.rs`: real git (`credential fill`: username and password, a
  second process of the run, a retry from one process, Cancel, two runs
  sharing a prompt, Remember and its drop after a failed sign-in, a
  memory-only miss failing as `AuthFailed`) and `ssh-keygen -y` on an
  encrypted key (skipped without ssh-keygen). The runtime's fetch asks
  against a local HTTP stub that wants a Basic sign-in, auto-fetch never
  asks, and a Fetch replaces a hanging auto-fetch.
- Unit tests: the framing, prompt parsing on captured lines, tokens, the
  ssh-add lookup, and every label in `PROMPTING_LABELS` being a real job label.
- `askpass_smoke` (wiring): a stub `core.sshCommand` asks a passphrase
  through the helper; the dialog, its retry line, Cancel without a toast,
  and a stopped run closing its dialog.
- `godot/tests/visual/askpass_screenshots.tscn` shoots every kind, the
  retry line, Remember and the eye, the failed sign-in's and the
  auto-fetch's toasts and Sync's card, in both themes, from real runs (the
  same ssh stub, and a stub HTTP proxy posing as github.com).
- `gitbello-cli askpass <root> [--remember] -- <git args>` runs a git
  command with its prompts answered from the terminal. It prints each
  prompt's kind and never the answer. Typing is hidden with `stty` on
  Unix, but visible on Windows.
