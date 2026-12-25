class_name CaretBlink
extends RefCounted
## Blinking text carets: every text field's, through one hook, and the rate
## the diff's own caret (`DiffCaret`) follows.

## Seconds a caret shows, then hides (Godot's own rate).
const INTERVAL: float = 0.65
## The screenshot scripts: a caret stays steady there, so no shot misses it.
const STEADY_SCENES: String = "res://tests/visual/"

## Whether carets blink.
static var on: bool = true


## Makes the caret of every text field in `tree` blink, now and as fields
## are added.
static func install(tree: SceneTree) -> void:
	if tree.node_added.is_connected(_on_node_added):
		return
	for argument: String in OS.get_cmdline_args():
		if argument.begins_with(STEADY_SCENES):
			on = false
	tree.node_added.connect(_on_node_added)
	_blink_below(tree.root)


static func _blink_below(node: Node) -> void:
	for child: Node in node.get_children(true):
		_on_node_added(child)
		_blink_below(child)


static func _on_node_added(node: Node) -> void:
	if node is LineEdit:
		(node as LineEdit).caret_blink_interval = INTERVAL
		(node as LineEdit).caret_blink = on
	elif node is TextEdit:
		(node as TextEdit).caret_blink_interval = INTERVAL
		(node as TextEdit).caret_blink = on
