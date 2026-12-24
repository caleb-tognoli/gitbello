class_name Steps
extends RefCounted
## Tells the repository tab where Back returns to (docs/UX.md, "Back and
## forward"). A worktree view shares one with its views, and each runs what
## jumps through `run`: following a link, opening a file, another view.
## Moving through a list's rows is no step.

## A step left `place` (`WorktreeView.here()`).
signal taken(place: Dictionary)

## The place on screen, `{worktree, view, key, state}`, or empty while there
## is none worth returning to; set by the worktree view.
var place: Callable = Callable()
## Its `{worktree, view, key}` alone, which is quicker to tell.
var spot: Callable = Callable()

## Inside `run` or `quietly`: one jump through several routes is one step.
var _depth: int = 0


## Runs `jump`, a step when another place shows after it.
func run(jump: Callable) -> void:
	if _depth > 0 or not place.is_valid():
		jump.call()
		return
	var from: Dictionary = place.call()
	quietly(jump)
	if not from.is_empty() and not _same(from, spot.call()):
		taken.emit(from)


## Runs `jump` without a step (Back itself).
func quietly(jump: Callable) -> void:
	_depth += 1
	jump.call()
	_depth -= 1


static func _same(from: Dictionary, now: Dictionary) -> bool:
	for id: String in ["worktree", "view", "key"]:
		if from.get(id) != now.get(id):
			return false
	return true
