#!/usr/bin/env bash
# Builds the throwaway repository unsaved_edits_screenshots.tscn expects in
# $1 (which must not exist yet): diff_editing_prep.sh's src/player.gd with
# its uncommitted changes, plus an untracked notes.txt to switch to.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
bash "$here/diff_editing_prep.sh" "$1" > /dev/null
printf 'Things to try next.\n' > "$1/notes.txt"
git -C "$1" status --short
