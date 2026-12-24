#!/usr/bin/env bash
# Builds the repository `palette_screenshots.tscn` captures: a few docs and
# source files in folders, two of them named main (an app script and a Rust
# entry point), one commit, then a local edit to src/app/main.gd, an
# untracked notes file and docs/setup.md deleted.
#
#   tests/visual/palette_prep.sh <new directory>
#
# The directory must not exist: the script only ever writes inside it.
set -euo pipefail

repo="${1:?usage: palette_prep.sh <new directory>}"
if [ -e "$repo" ]; then
	echo "palette_prep: $repo exists; pass a new directory" >&2
	exit 2
fi
mkdir -p "$repo/docs" "$repo/src/app" "$repo/src/core" "$repo/tests" "$repo/notes"
cd "$repo"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
git init -q -b main .
git config commit.gpgsign false

printf '# Palette demo\n' > README.md
printf '# Guide\n\nHow to use it.\n' > docs/guide.md
printf '# Mainline\n' > docs/mainline.md
printf '# Setup\n' > docs/setup.md
printf 'extends Node\n\nfunc _ready() -> void:\n\tpass\n' > src/app/main.gd
printf 'extends Control\n' > src/app/palette.gd
printf 'fn main() {}\n' > src/core/main.rs
printf 'extends SmokeTest\n' > tests/main_test.gd
git add -A
GIT_AUTHOR_NAME="Ada Lovelace" GIT_AUTHOR_EMAIL="ada@example.com" GIT_AUTHOR_DATE="2026-12-01T10:00:00" \
GIT_COMMITTER_NAME="Ada Lovelace" GIT_COMMITTER_EMAIL="ada@example.com" GIT_COMMITTER_DATE="2026-12-01T10:00:00" \
	git commit -q -m "Add the demo files"

printf 'extends Node\n\nfunc _ready() -> void:\n\tprint("ready")\n' > src/app/main.gd
printf 'Main ideas\n' > "notes/main ideas.txt"
rm docs/setup.md
echo "palette_prep: built $repo"
