extends Node
## Retry's flow in Changes, History and Shelves with its shots (see
## `diff_retry_flow.gd`). Arguments: `--fixtures=<CLI fixture dir>`
## `--retry-preview=<out dir>` [`--retry-baseline`].

const FLOW: GDScript = preload("res://tests/visual/diff_retry_flow.gd")


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var test: SmokeTest = FLOW.new() as SmokeTest
	add_child(test)
	await test.run()
	print("RETRY PREVIEW ", "PASSED" if test.failures.is_empty() else str(test.failures))
	get_tree().quit(0 if test.failures.is_empty() else 1)
