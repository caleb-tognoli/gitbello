#!/bin/sh
# Builds the file tree benchmark's repository in <new dir>/repo: one commit,
# then 20,000 new files in nested folders (20 top folders, 10 subfolders
# each, 100 files in each subfolder) left uncommitted.
# Usage: tests/perf/tree_bench_prep.sh <new dir>
set -e
dir="$1"
if [ -z "$dir" ] || [ -e "$dir" ]; then
	echo "usage: $0 <new dir>" >&2
	exit 2
fi
mkdir -p "$dir/repo"
cd "$dir/repo"
git init -q -b main
echo "bench" > README.md
git add README.md
git -c user.name=Bench -c user.email=bench@example.com commit -q -m "Base"
for top in $(seq -w 1 20); do
	for sub in $(seq -w 1 10); do
		folder="module-$top/part-$sub"
		mkdir -p "$folder"
		for file in $(seq -w 1 100); do
			echo "$top $sub $file" > "$folder/file-$file.txt"
		done
	done
done
echo "$dir/repo: $(git status --porcelain -uall | wc -l) changed files"
