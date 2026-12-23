class_name ListKeys
extends RefCounted
## The keys every list answers to for its selected row: the Menu key or
## Shift+F10 open its menu, Delete runs its delete, remove or discard.


## Whether `event` presses the Menu key or Shift+F10.
static func is_menu(event: InputEvent) -> bool:
	var key: InputEventKey = event as InputEventKey
	if key == null or not key.pressed or key.echo:
		return false
	return key.keycode == KEY_MENU or (key.keycode == KEY_F10 and key.shift_pressed \
			and not key.is_command_or_control_pressed() and not key.alt_pressed)


## Whether `event` presses Delete alone.
static func is_delete(event: InputEvent) -> bool:
	var key: InputEventKey = event as InputEventKey
	return key != null and key.pressed and not key.echo and key.keycode == KEY_DELETE \
			and key.get_modifiers_mask() == 0


## Where `tree`'s selected item opens its menu from the keyboard: under it, at
## a screen position, scrolled into view first.
static func menu_position(tree: Tree) -> Vector2:
	var item: TreeItem = tree.get_selected()
	tree.scroll_to_item(item)
	var rect: Rect2 = tree.get_item_area_rect(item)
	return tree.get_screen_position() + Vector2(rect.position.x, rect.end.y)
