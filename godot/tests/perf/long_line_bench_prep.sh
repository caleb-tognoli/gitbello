#!/bin/sh
# Builds <new dir>/repo for long_line_bench: `app.min.js`, one minified line
# of just under 1 MB (its two versions stay under the 2 MB a diff loads by
# itself) with an edit near its end not committed, `wide.md`, lines of 3,000
# to 12,000 columns with tabs and accents and edits past column 2,000, and
# `plain.gd`, ordinary short lines, edited.
set -eu
dir=${1:?usage: long_line_bench_prep.sh <new dir>}
[ ! -e "$dir" ] || { echo "$dir exists" >&2; exit 2; }
mkdir -p "$dir/repo"
cd "$dir/repo"
git init -q -b main
git config user.name Bench
git config user.email bench@example.com
git config core.autocrlf false
min() {
	awk -v last="$1" 'BEGIN {
		for (i = 0; i < 12000; i++) printf "function f%d(a,b){return a*%d+b.x[\"k%d\"]||null};var v%d=f%d(1,{x:{}});", i, i, i, i, i
		printf "window.app={version:\"%s\"};\n", last
	}'
}
wide() {
	awk -v word="$1" 'BEGIN {
		for (n = 3; n <= 12; n += 3) {
			printf "%d\t", n
			for (i = 0; i < n * 100; i++) printf "perché %d\t", i % 10
			printf "%s è la fine della riga %d\n", word, n
			print "A short line."
		}
	}'
}
plain() {
	awk -v value="$1" 'BEGIN { for (i = 1; i <= 300; i++) printf "var value_%d: int = %d\n", i, (i % 50 ? i : i + value) }'
}
min 1.0.0 > app.min.js
wide prima > wide.md
plain 0 > plain.gd
git add -A
git commit -qm "Add long lines"
min 1.0.1 > app.min.js
wide dopo > wide.md
plain 7 > plain.gd
wc -c app.min.js wide.md plain.gd
