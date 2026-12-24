#!/bin/sh
# Builds the Files view benchmark's repository in <new dir>/repo: 20,000
# committed files in nested folders (20 top folders, 10 subfolders each, 100
# files in each subfolder) and a large ignored tree: 50,000 files in
# node_modules (500 packages), and in every subfolder two ignored files and
# an ignored folder.
# Usage: tests/perf/files_bench_prep.sh <new dir>
set -e
dir="$1"
if [ -z "$dir" ] || [ -e "$dir" ]; then
	echo "usage: $0 <new dir>" >&2
	exit 2
fi
mkdir -p "$dir/repo"
cd "$dir/repo"
git init -q -b main
printf 'node_modules/\nobj/\n*.log\n' > .gitignore
for top in $(seq -w 1 20); do
	for sub in $(seq -w 1 10); do
		folder="module-$top/part-$sub"
		mkdir -p "$folder/obj"
		for file in $(seq -w 1 100); do
			echo "$top $sub $file" > "$folder/file-$file.txt"
		done
		echo "log" > "$folder/build.log"
		echo "log" > "$folder/test.log"
		echo "o" > "$folder/obj/out.o"
	done
done
git add -A
git -c user.name=Bench -c user.email=bench@example.com commit -q -m "Base"
for package in $(seq -w 1 500); do
	folder="node_modules/package-$package/lib"
	mkdir -p "$folder"
	for file in $(seq -w 1 100); do
		echo "$package $file" > "$folder/$file.js"
	done
done
echo "$dir/repo: $(git ls-files | wc -l) tracked files"
