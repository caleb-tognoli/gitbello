#!/usr/bin/env bash
# Builds the throwaway repository unsaved_edits_screenshots.tscn expects in
# $1/shop ($1 must not exist yet): diff_editing_prep.sh's src/player.gd with
# its uncommitted changes, an untracked notes.txt, an ignored build.log, a
# branch `release`, and a worktree `../shop-login` with a change of its own.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
if [ -e "$1" ]; then
	echo "unsaved_edits_prep: $1 exists" >&2
	exit 1
fi
mkdir -p "$1"
repo="$1/shop"
bash "$here/diff_editing_prep.sh" "$repo" > /dev/null
git -C "$repo" branch release
git -C "$repo" worktree add -q -b login ../shop-login
printf 'extends Node\n\nfunc sign_in() -> void:\n\tpass\n' > "$1/shop-login/login.gd"
printf 'Things to try next.\n' > "$repo/notes.txt"
printf '*.log\n' >> "$repo/.git/info/exclude"
printf 'compiled in 4.2 s\n0 warnings\n' > "$repo/build.log"
git -C "$repo" status --short
