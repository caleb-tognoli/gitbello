#!/usr/bin/env bash
# Builds the throwaway repository change_counts_screenshots.tscn expects in
# $1 (which must not exist yet), with uncommitted changes to:
#   src/main.rs     one line of code (line counts only)
#   docs/guide.md   a hard-wrapped paragraph with one word changed and the
#                   lines after it re-wrapped (lines and words)
#   notes/todo.txt  two items reworded (lines, words and characters once the
#                   script adds `notes/` to the characters list)
#   book/ch1.tex    a sentence reworded (words only, once the script leaves
#                   `*.tex` out of the lines list)
#   big.md          every word of 6,000 lines replaced (an estimate)
set -euo pipefail
dir="$1"
if [ -e "$dir" ]; then
	echo "change_counts_prep: $dir exists" >&2
	exit 1
fi
mkdir -p "$dir/src" "$dir/docs" "$dir/notes" "$dir/book"
cd "$dir"
git init -q -b main
git config user.name "Visual Test"
git config user.email "visual@example.invalid"
git config core.autocrlf false
cat > src/main.rs <<'EOF'
fn main() {
    let args = std::env::args();
    println!("{} arguments", args.len());
}
EOF
cat > docs/guide.md <<'EOF'
# Guide

Counting lines says little about prose: a paragraph wrapped at a fixed
width moves every line after an edit, so the diff shows each of them as
changed even when a single word is new. Word counts tell the reader how
much really changed.

The rest of the guide stays as it was.
EOF
cat > notes/todo.txt <<'EOF'
- write the release notes
- review the colour settings
- ship it
EOF
cat > book/ch1.tex <<'EOF'
\chapter{Beginnings}
It was a quiet morning when the first letter arrived.
\end{document}
EOF
for i in $(seq 1 6000); do echo "alpha$i beta$i gamma$i"; done > big.md
git add -A
git commit -q -m "First"
cat > src/main.rs <<'EOF'
fn main() {
    let args: Vec<String> = std::env::args().collect();
    println!("{} arguments", args.len());
}
EOF
cat > docs/guide.md <<'EOF'
# Guide

Counting lines says little about prose: a paragraph wrapped at a
fixed width moves every line after an edit, so the diff shows each of
them as changed even when a single word is new. Word counts show the
reader how much really changed.

The rest of the guide stays as it was.
EOF
cat > notes/todo.txt <<'EOF'
- write the release notes for 1.4
- review the colour settings
- ship it on Friday
EOF
cat > book/ch1.tex <<'EOF'
\chapter{Beginnings}
It was a grey, quiet morning when the first of the letters arrived.
\end{document}
EOF
for i in $(seq 1 6000); do echo "delta$i epsilon$i zeta$i"; done > big.md
echo "change_counts_prep: built $dir"
