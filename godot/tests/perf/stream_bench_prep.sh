#!/bin/bash
# Builds the repository stream_bench.tscn reads: `<dir>/repo`, whose HEAD~1
# edits 1,000 files (60-line scripts, a few lines changed in each) with a
# 1.9 MB file in the middle of the list (`m/10-big.txt`, edited every 400
# lines), and whose HEAD is a one-line commit (the one History opens on).
# Usage: stream_bench_prep.sh <new dir>
set -e
D=$1
if [ -z "$D" ] || [ -e "$D" ]; then
	echo "usage: stream_bench_prep.sh <new dir>" >&2
	exit 2
fi
mkdir -p "$D/repo"
cd "$D/repo"
git init -q -b main
G="git -c user.name=Bench -c user.email=bench@example.com -c commit.gpgsign=false -c core.autocrlf=false"
# $1: 0 for the first version, 1 for the edited one.
write_files() {
	awk -v edit="$1" 'BEGIN {
		for (f = 0; f < 1000; f++) {
			if (f == 500) continue
			dir = sprintf("m/%02d", int(f / 50))
			path = sprintf("%s/f%04d.gd", dir, f)
			printf "class_name F%d\nextends Node\n\n", f > path
			for (i = 0; i < 20; i++) {
				printf "func step_%d(delta: float) -> float:\n", i > path
				if (edit && (i == f % 17 || i == (f + 7) % 19))
					printf "\treturn delta * %d.0 + 1.0  # tuned\n", i > path
				else
					printf "\treturn delta * %d.0\n", i > path
			}
			close(path)
		}
		path = "m/10-big.txt"
		for (i = 0; i < 34000; i++) {
			if (edit && i % 400 == 7)
				printf "%06d the big file line, tuned in this commit, and padded out to fifty bytes\n", i > path
			else
				printf "%06d the big file line, padded out to fifty bytes or so\n", i > path
		}
		close(path)
	}'
}
for d in $(seq -w 0 19); do mkdir -p "m/$d"; done
write_files 0
$G add -A
$G commit -qm "Start"
write_files 1
$G add -A
$G commit -qm "Tune a thousand files"
echo "bench" > NOTES.txt
$G add -A
$G commit -qm "Notes"
ls -l m/10-big.txt
git diff --shortstat HEAD~2 HEAD~1
