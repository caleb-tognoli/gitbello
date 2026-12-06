#!/usr/bin/env bash
# Builds the throwaway repository moved_lines_screenshots.tscn expects in $1
# (which must not exist yet): src/parser.py, where the last commit moves
# `tokens` and `skip_blank` below `render` (one line of `skip_blank`
# edited on the way), and an uncommitted change that moves `parse_header`
# into `Parser` (re-indented) beside a one-line edit.
set -euo pipefail
dir="$1"
if [ -e "$dir" ]; then
	echo "moved_lines_prep: $dir exists" >&2
	exit 1
fi
mkdir -p "$dir/src"
cd "$dir"
git init -q -b main
git config user.name "Visual Test"
git config user.email "visual@example.invalid"
git config core.autocrlf false
cat > src/parser.py <<'EOF'
"""A small parser for header lines and their bodies."""

import re


def parse_header(line):
    parts = line.split(":", 1)
    name = parts[0].strip().lower()
    return name, parts[1].strip() if len(parts) > 1 else ""


class Parser:
    def __init__(self, text):
        self.text = text
        self.position = 0

    def tokens(self):
        words = re.findall(r"\w+", self.text)
        return [word.lower() for word in words]

    def skip_blank(self):
        while self.position < len(self.text) and self.text[self.position] == " ":
            self.position += 1
        return self.position

    def body(self):
        return self.text[self.position:]

    def render(self):
        return "<p>" + self.body() + "</p>"
EOF
git add -A
git commit -q -m "Add the parser"
python - <<'EOF'
import re
p = "src/parser.py"
s = open(p, newline="").read()
block = s[s.index("    def tokens"):s.index("    def body")]
s = s.replace(block, "")
block = block.replace('self.text[self.position] == " ":', 'self.text[self.position].isspace():')
s = s.rstrip("\n") + "\n\n" + block.rstrip("\n") + "\n"
open(p, "w", newline="").write(s)
EOF
git commit -q -am "Move the scanning helpers below render"
python - <<'EOF'
p = "src/parser.py"
s = open(p, newline="").read()
header = s[s.index("def parse_header"):s.index("class Parser")]
s = s.replace(header, "")
indented = "".join(("    " + l if l.strip() else l) for l in header.rstrip("\n").splitlines(True))
s = s.replace("    def body(self):", indented.replace("def parse_header(line)", "def parse_header(self, line)") + "\n\n    def body(self):")
s = s.replace('"<p>"', '"<p class=\'body\'>"')
open(p, "w", newline="").write(s)
EOF
git --no-pager diff --stat
