#!/usr/bin/env bash
# Builds the two repositories `conflict_states_screenshots.tscn` captures:
#
# - `<dir>/repo` on `main`: merging `topic` conflicts on setup.txt (topic
#   deleted it), legacy.cfg (main deleted it) and logo.png (binary changed on
#   both sides); cherry-picking `hotfix` conflicts on login.rs; reverting
#   `revertable` (an older commit of main whose line a later commit changed
#   again) conflicts on login.rs too.
# - `<dir>/rebase` on `series`, rebasing onto `main`, stopped at a conflict.
#
#   tests/visual/conflict_states_prep.sh <new directory>
#
# Then run the script with --repo=<dir>/repo --rebase-repo=<dir>/rebase. The
# directory must not exist: the script only ever writes inside it.
set -euo pipefail

dir="${1:?usage: conflict_states_prep.sh <new directory>}"
if [ -e "$dir" ]; then
	echo "conflict_states_prep: $dir exists; pass a new directory" >&2
	exit 2
fi
mkdir -p "$dir"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1

day=0
# commit <subject>
commit() {
	day=$((day + 1))
	local date="2026-10-$(printf '%02d' $(( (day % 28) + 1 )))T10:00:00"
	git add -A
	GIT_AUTHOR_DATE="$date" GIT_COMMITTER_DATE="$date" git commit -q -m "$1"
}

init() {
	mkdir -p "$1"
	cd "$1"
	git init -q -b main .
	git config commit.gpgsign false
	git config user.name "Ada Lovelace"
	git config user.email "ada@example.com"
}

# Small 16x16 PNGs: blue, red, green.
blue=iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAFklEQVR4nGNwa7pDEmIY1TCqYfhqAACyrqQQtGCyNwAAAABJRU5ErkJggg==
red=iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAFklEQVR4nGO4E+VGEmIY1TCqYfhqAACbKnwQMMqvOwAAAABJRU5ErkJggg==
green=iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAFklEQVR4nGMI2JJCEmIY1TCqYfhqAABPWWgQNxQO1wAAAABJRU5ErkJggg==

init "$dir/repo"
printf 'fn login() {\n    let timeout = 30;\n    let retries = 3;\n    connect(timeout, retries)\n}\n' > login.rs
printf 'install\nconfigure\n' > setup.txt
printf 'mode = old\n' > legacy.cfg
printf '%s' "$blue" | base64 -d > logo.png
commit "Start the service"

git branch topic
git branch hotfix

printf 'fn login() {\n    let timeout = 30;\n    let retries = 5;\n    connect(timeout, retries)\n}\n' > login.rs
commit "Raise the login retry limit for slow networks"
git branch revertable
printf 'fn login() {\n    let timeout = 30;\n    let retries = 8;\n    connect(timeout, retries)\n}\n' > login.rs
printf 'install\nconfigure\nverify\n' > setup.txt
git rm -q legacy.cfg
printf '%s' "$red" | base64 -d > logo.png
commit "Retry more and verify the setup"

git checkout -q topic
git rm -q setup.txt
printf 'mode = new\n' > legacy.cfg
printf '%s' "$green" | base64 -d > logo.png
commit "Drop the setup notes and switch the legacy mode"

git checkout -q hotfix
printf 'fn login() {\n    let timeout = 60;\n    let retries = 2;\n    connect(timeout, retries)\n}\n' > login.rs
commit "Fix the login timeout on slow connections"
git checkout -q main

init "$dir/rebase"
printf 'alpha\nbeta\ngamma\n' > notes.txt
commit "Start the notes"
git branch series
printf 'alpha\nbeta on main\ngamma\n' > notes.txt
commit "Reword beta on main"
git checkout -q series
printf 'alpha\nbeta in the series\ngamma\n' > notes.txt
commit "Reword beta in the series"
printf 'alpha\nbeta in the series\ngamma\ndelta\n' > notes.txt
commit "Add delta"
git rebase -q main >/dev/null 2>&1 || true
if [ ! -d .git/rebase-merge ] && [ ! -d .git/rebase-apply ]; then
	echo "conflict_states_prep: the rebase did not stop" >&2
	exit 1
fi
echo "conflict_states_prep: built $dir/repo and $dir/rebase"
