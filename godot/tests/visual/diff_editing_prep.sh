#!/usr/bin/env bash
# Builds the throwaway repository diff_editing_screenshots.tscn expects in
# $1 (which must not exist yet): src/player.gd, indented with tabs, committed
# and then changed in two places with a gap between (lines 4 and 11, and a
# line added at the end).
set -euo pipefail
dir="$1"
if [ -e "$dir" ]; then
	echo "diff_editing_prep: $dir exists" >&2
	exit 1
fi
mkdir -p "$dir/src"
cd "$dir"
git init -q -b main
git config user.name "Visual Test"
git config user.email "visual@example.invalid"
git config core.autocrlf false
tab=$'\t'
{
	echo "extends CharacterBody2D"
	echo "## The player: moves, jumps and collects coins."
	echo ""
	echo "const SPEED: float = 220.0"
	echo "const JUMP: float = -420.0"
	echo ""
	echo "var coins: int = 0"
	echo ""
	echo "func _physics_process(delta: float) -> void:"
	echo "${tab}if not is_on_floor():"
	echo "${tab}${tab}velocity += get_gravity() * delta"
	echo "${tab}if Input.is_action_just_pressed(\"jump\") and is_on_floor():"
	echo "${tab}${tab}velocity.y = JUMP"
	echo "${tab}var direction: float = Input.get_axis(\"left\", \"right\")"
	echo "${tab}velocity.x = direction * SPEED"
	echo "${tab}move_and_slide()"
	for i in $(seq 1 12); do
		echo ""
		echo "func helper_$i() -> int:"
		echo "${tab}return $i"
	done
	echo ""
	echo "func collect(value: int) -> void:"
	echo "${tab}coins += value"
	echo "${tab}print(\"coins: %d\" % coins)"
} > src/player.gd
git add -A
git commit -q -m "Add the player"
sed -i 's/const SPEED: float = 220.0/const SPEED: float = 260.0/' src/player.gd
sed -i 's/velocity += get_gravity() \* delta$/velocity += get_gravity() * delta * 2.0/' src/player.gd
sed -i 's/^\tprint("coins: %d" % coins)$/\tprint("coins: %d" % coins)\n\tcoin_collected.emit(coins)/' src/player.gd
git status --short
