#!/usr/bin/env bash
# Builds the repositories `chip_flow_screenshots.tscn` captures: <dir>/wt
# with 28 worktrees (<dir>/wt-*), <dir>/ignore with a dozen nested
# .gitignore files and <dir>/shelves with 22 shelves on main and 2 on topic.
#
#   tests/visual/chip_flow_prep.sh <new directory>
#
# The directory must not exist: the script only ever writes inside it.
set -euo pipefail

dir="${1:?usage: chip_flow_prep.sh <new directory>}"
if [ -e "$dir" ]; then
	echo "chip_flow_prep: $dir exists; pass a new directory" >&2
	exit 2
fi
mkdir -p "$dir"
dir="$(cd "$dir" && pwd)"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME="Ada Example" GIT_AUTHOR_EMAIL="ada@example.com"
export GIT_COMMITTER_NAME="Ada Example" GIT_COMMITTER_EMAIL="ada@example.com"

start() {
	mkdir -p "$1"
	git -C "$1" init -q -b main .
	git -C "$1" config commit.gpgsign false
	echo "# $(basename "$1")" > "$1/README.md"
	git -C "$1" add -A
	git -C "$1" commit -q -m "Start"
}

start "$dir/wt"
for name in api-gateway billing checkout-redesign docs-refresh experiments \
		feature-flags hotfix-login inventory-sync mobile-push onboarding \
		perf-tuning release-2-4 search-rewrite telemetry accessibility-audit \
		analytics-export auth-tokens cache-warmup dark-mode-polish email-digest \
		image-uploads legacy-cleanup notifications payments-retry rate-limits \
		reports-v2 sso-okta webhooks-retry; do
	git -C "$dir/wt" worktree add -q -b "$name" "$dir/wt-$name"
done

start "$dir/ignore"
echo "*.log" > "$dir/ignore/.gitignore"
for folder in app/web app/mobile services/api services/billing tools/build \
		tools/release docs/site packages/ui packages/core packages/icons scripts; do
	mkdir -p "$dir/ignore/$folder"
	printf 'dist/\n*.tmp\n' > "$dir/ignore/$folder/.gitignore"
	echo "x" > "$dir/ignore/$folder/a.tmp"
done
git -C "$dir/ignore" add -A
git -C "$dir/ignore" commit -q -m "Ignore rules"

start "$dir/shelves"
shelve() {
	echo "$2" >> "$dir/shelves/README.md"
	git -C "$dir/shelves" stash push -q -m "$2"
}
git -C "$dir/shelves" checkout -q -b topic
shelve topic "topic: try the new layout"
shelve topic "topic: half-done rename"
git -C "$dir/shelves" checkout -q main
for i in $(seq 1 22); do
	shelve main "work in progress $i"
done
echo "chip_flow_prep: built $dir/wt (28 worktrees), $dir/ignore, $dir/shelves"
