#!/usr/bin/env bash
# Builds the repository `files_editing_screenshots.tscn` types in, once per
# theme (`<dir>/dark/shop` and `<dir>/light/shop`), and a good one to try
# typing in the Files view by hand: a merge stopped on a conflict in
# src/config.gd, local changes in src/player.gd and docs/guide.md, an empty
# committed src/empty.gd and a new empty src/new_item.gd, a clean
# src/shop.gd, a file over 4 MB, a UTF-16 one, a branch `release`, and a
# worktree `../shop-login` with two changed files.
#
#   tests/visual/files_editing_prep.sh <new directory>
#
# The directory must not exist: the script only ever writes inside it.
set -euo pipefail

root="${1:?usage: files_editing_prep.sh <new directory>}"
if [ -e "$root" ]; then
	echo "files_editing_prep: $root exists; pass a new directory" >&2
	exit 2
fi
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1

build() {
	mkdir -p "$1/src" "$1/docs" "$1/data"
	cd "$1"
	git init -q -b main .
	git config user.name "Ada Lovelace"
	git config user.email "ada@example.com"
	git config core.autocrlf false
	git config commit.gpgsign false
	printf 'extends CharacterBody2D\n## The player: moves, jumps and collects coins.\n\nconst SPEED: float = 220.0\nconst JUMP: float = -420.0\n\nvar coins: int = 0\n\n\nfunc _physics_process(delta: float) -> void:\n\tvelocity += get_gravity() * delta\n\tif Input.is_action_just_pressed("jump") and is_on_floor():\n\t\tvelocity.y = JUMP\n\tmove_and_slide()\n\n\nfunc collect(value: int) -> void:\n\tcoins += value\n' > src/player.gd
	printf 'extends Node\n## Sells what the player can pay for.\n\nvar prices: Dictionary[String, int] = {"sword": 40, "potion": 5}\n\n\nfunc buy(item: String, coins: int) -> int:\n\tif coins < prices[item]:\n\t\treturn coins\n\treturn coins - prices[item]\n' > src/shop.gd
	printf 'class_name Config\n\nconst VOLUME: float = 0.8\nconst LANGUAGE: String = "en"\nconst FULLSCREEN: bool = false\n' > src/config.gd
	: > src/empty.gd
	printf '# Shop guide\n\nBuy a sword before the first boss.\n\n## Prices\n\n- Sword: 40 coins\n- Potion: 5 coins\n' > docs/guide.md
	printf '\xff\xfeh\x00i\x00\n\x00' > data/strings.txt
	awk 'BEGIN { for (i = 0; i < 80000; i++) printf "%06d the quick brown fox jumps over the lazy dog again\n", i }' > data/level.txt
	git add -A
	git commit -q -m "Add the shop"
	git branch release
	git checkout -q -b settings
	sed -i 's/VOLUME: float = 0.8/VOLUME: float = 0.5/' src/config.gd
	git commit -q -am "Lower the default volume"
	git checkout -q main
	sed -i 's/VOLUME: float = 0.8/VOLUME: float = 1.0/' src/config.gd
	git commit -q -am "Raise the default volume"
	git worktree add -q -b login ../shop-login
	printf 'extends Node\n\n\nfunc sign_in() -> void:\n\tpass\n' > ../shop-login/src/shop.gd
	printf '# Shop guide\n\nSign in first.\n' > ../shop-login/docs/guide.md
	git merge -q settings > /dev/null || true
	sed -i 's/SPEED: float = 220.0/SPEED: float = 260.0/' src/player.gd
	sed -i 's/Potion: 5 coins/Potion: 6 coins/' docs/guide.md
	: > src/new_item.gd
	git status --short
}

for theme in dark light; do
	mkdir -p "$root/$theme"
	(build "$(cd "$root/$theme" && pwd)/shop")
done
