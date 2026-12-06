extends SmokeTest
## `WindowMemory.fit`: where a saved window opens on the screens there are
## now. Pure rect arithmetic, no window is moved.

const MIN: Vector2i = Vector2i(960, 600)


func run() -> void:
	var left: Rect2i = Rect2i(0, 0, 1920, 1040)
	var right: Rect2i = Rect2i(1920, 0, 2560, 1400)
	var both: Array[Rect2i] = [left, right]
	var primary_only: Array[Rect2i] = [left]

	var saved: Rect2i = Rect2i(100, 80, 1400, 900)
	expect_eq(WindowMemory.fit(saved, both, left, MIN), saved, "a window on a screen stays where it was")
	var on_right: Rect2i = Rect2i(2200, 120, 1600, 1000)
	expect_eq(WindowMemory.fit(on_right, both, left, MIN), on_right, "on the second screen too")
	var hanging: Rect2i = Rect2i(1800, 100, 1000, 700)
	expect_eq(WindowMemory.fit(hanging, primary_only, left, MIN), hanging,
			"a window partly off the screen stays while its top edge shows")

	# The second screen unplugged: the saved size, centred on the primary.
	expect_eq(WindowMemory.fit(on_right, primary_only, left, MIN), Rect2i(160, 20, 1600, 1000),
			"a window on a screen that is gone is centred on the primary")
	var big: Rect2i = Rect2i(2000, 0, 2400, 1300)
	expect_eq(WindowMemory.fit(big, primary_only, left, MIN), left,
			"too big for the primary: shrunk to it")
	expect_eq(WindowMemory.fit(Rect2i(-5000, -5000, 400, 300), both, left, MIN), Rect2i(480, 220, 960, 600),
			"never below the minimum size")
	expect_eq(WindowMemory.fit(Rect2i(-5000, 0, 1400, 900), both, Rect2i(0, 0, 800, 500), MIN),
			Rect2i(0, 0, 800, 500), "unless the primary is smaller")
	expect_eq(WindowMemory.fit(Rect2i(100, -100, 1000, 700), both, left, MIN), Rect2i(460, 170, 1000, 700),
			"a title bar above every screen counts as off")

	# A smaller display in the same place: shrunk into it.
	var laptop: Array[Rect2i] = [Rect2i(0, 0, 1366, 728)]
	expect_eq(WindowMemory.fit(Rect2i(200, 50, 1800, 1000), laptop, laptop[0], MIN), Rect2i(0, 0, 1366, 728),
			"too big for its screen: shrunk into it")
	expect_eq(WindowMemory.fit(Rect2i(600, 50, 1000, 900), laptop, laptop[0], MIN), Rect2i(366, 0, 1000, 728),
			"too tall: only the height shrinks, and it moves fully onto the screen")
	await get_tree().process_frame
