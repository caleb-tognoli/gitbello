class_name AppTheme
extends RefCounted
## Builds the interface theme from a light or dark palette and an accent
## colour (ARCHITECTURE §3.7), in the style of spritesheetbelli: chrome on a surface
## colour, lists and content sunk into the background, raised buttons and
## fields. Icons are Godot editor SVGs drawn for dark backgrounds; the light
## theme swaps their greys for darker ones (see `LIGHT_ICON_COLORS`).

const DEFAULT_ACCENT: Color = Color("4c9cff")
## The code size `build` uses when given none (`Core.size_limits()`'s
## `code_default`).
const DEFAULT_CODE_SIZE: int = 13
## The lowest diff row height: the 14 px line check box and a gap.
const MIN_CODE_ROW: int = 17
## Height of the loading line along the top of content that loads again.
const LOADING_LINE: int = 3
## The swatches offered in Settings, the default first.
const ACCENT_PRESETS: Array[Color] = [
	Color("4c9cff"), Color("2bb3a8"), Color("5cb85c"), Color("f0a030"),
	Color("ef6b5b"), Color("e0569a"), Color("9d7bff"),
]
const DARK_TEXT: Color = Color("e6e7ea")
const LIGHT_TEXT: Color = Color("1f2329")
## How readable text on selected rows is at least, as a contrast ratio
## (WCAG's AA level for text).
const MIN_CONTRAST: float = 4.5
## Every SVG in here is imported as a DPITexture and recoloured with the theme.
const ICON_DIR: String = "res://themes/icons"
## The app logo. It keeps its own colours in both themes, so it lives outside
## `ICON_DIR` and is never recoloured.
const LOGO: String = "res://themes/branding/logo.svg"
## Icon colours in the light theme, from the Godot editor's
## (editor_color_map.cpp).
const LIGHT_ICON_COLORS: Dictionary[String, String] = {
	"#e0e0e0": "#5a5a5a",  # Common icon colour
	"#ffffff": "#414141",
	"#000000": "#bfbfbf",
	"#808080": "#808080",
	"#b3b3b3": "#363636",
	"#f9f9f9": "#606060",
	"#d6d6d6": "#474747",
	"#474747": "#d6d6d6",
	"#919191": "#6e6e6e",
}
## Icons that keep their colours in the light theme. The file status icons
## are white and tinted with their status colour where drawn.
const ICON_EXCEPTIONS: Array[StringName] = [&"StatusWarning", &"StatusSuccess",
	&"FileAdded", &"FileModified", &"FileDeleted", &"FileRenamed", &"FileConflict"]
## The common icon grey in each theme, to turn pressed icons into the accent.
const DARK_ICON_GREY: Color = Color("e0e0e0")
const LIGHT_ICON_GREY: Color = Color("5a5a5a")
const ARROW_DOWN: Texture2D = preload("res://themes/icons/GuiTreeArrowDown.svg")
const ARROW_RIGHT: Texture2D = preload("res://themes/icons/GuiTreeArrowRight.svg")
const CLOSE: Texture2D = preload("res://themes/icons/Close.svg")
## The side of the tab bar's overflow arrows (a toolbar icon button's height).
const TAB_ARROW_SIZE: int = 24
## The ▾ part of every split button (toolbar, worktree strip, dialogs): the
## ARROW_DOWN icon with this padding each side, so the part is
## 12 + 2 × 8 = 28 px wide, behind a full-height 1 px line.
const SPLIT_ARROW_PADDING: int = 8
## Frames of the busy spinner (see `spinner`).
const SPINNER_FRAMES: int = 8
## Seconds per spinner frame.
const SPINNER_SECONDS: float = 0.08
## Monospace fonts tried in order (the first one installed wins).
const MONO_FONTS: PackedStringArray = [
	"JetBrains Mono", "Cascadia Mono", "Consolas", "SF Mono", "Menlo",
	"DejaVu Sans Mono", "Liberation Mono", "monospace",
]

## The icons recoloured so far, kept loaded so that they stay recoloured.
static var _icons: Dictionary[String, DPITexture] = {}
## The swatches made so far, by colour (see `swatch`).
static var _swatches: Dictionary[Color, DPITexture] = {}
## `tab_arrow`'s textures by chevron and box colour.
static var _tab_arrows: Dictionary[String, DPITexture] = {}
## Spinner frames by `(frame, light)` and dots by colour (see `spinner`, `dot`).
static var _spinners: Dictionary[Vector2i, DPITexture] = {}
static var _dots: Dictionary[Color, DPITexture] = {}
## Scrolling cursors by their SVG and size (see `scroll_cursor`).
static var _cursors: Dictionary[String, Image] = {}
## Check, radio and switch icons by their SVG (see `_add_checks`).
static var _checks: Dictionary[String, DPITexture] = {}
## White copies of icons, by name (see `tintable_icon`).
static var _tintable: Dictionary[StringName, DPITexture] = {}
static var _tinted: Dictionary[String, Texture2D] = {}
## Icons drawn large, by `name:side:colours` (see `large_icon`).
static var _large: Dictionary[String, DPITexture] = {}
## How strongly the changed words of paired lines are tinted, in percent of
## the added or removed colour: the diff's word background, and the
## minimap's word blocks over its row tint. A variable so that
## `tests/visual/word_tint_sheet.tscn` can compare intensities; 40 keeps the
## syntax hues readable on it.
static var word_tint_percent: int = 40


class Palette:
	var light: bool
	var background: Color  ## Window, lists and content
	var surface: Color  ## Toolbars, sidebar, menus, dialogs
	var raised: Color  ## Buttons and fields
	var hover: Color
	var border: Color
	var text: Color
	var text_muted: Color
	var accent: Color
	var accent_text: Color  ## Text in the accent colour
	var error: Color
	## Commits to pull (commits to push are in the accent).
	var incoming: Color
	## How strongly rows and scroll bars are shaded with the text colour.
	var shade: float
	var hovered: Color  ## Over hovered rows, selected or not
	var selected: Color  ## Selected rows while the list is not focused
	var selected_focus: Color
	## How strongly `selected` and `selected_focus` tint the background with
	## the accent, for tints drawn over other colours.
	var selected_alpha: float
	var selected_focus_alpha: float
	var selected_text: Color  ## Readable on both selections
	var head: Color  ## The checked-out branch
	var lanes: Array[Color]
	var label_head: Color
	var label_branch: Color
	var label_remote: Color
	var label_tag: Color
	var added: Color
	var removed: Color
	var modified: Color
	var renamed: Color
	## Moved code in a diff: both ends of a block moved within a file.
	var moved: Color
	## The two sides of a conflict: ours (the checked-out branch) and theirs.
	var ours: Color
	var theirs: Color
	## Syntax colours by token kind name (`string.escape`); kinds left out
	## take their parent's colour or plain text (see `syntax_colors`).
	var syntax: Dictionary[String, Color] = {}


## Fills `p.syntax` from the theme's syntax hues: comments (doc comments
## too) in the muted text colour, the last CSV column in the text colour,
## and the base kinds without a hue of their own sharing one (constants and
## attributes the numbers', tags the variables', headings the macros',
## emphasis the annotations', links and diff headers the types'). Function
## names, operators and punctuation stay plain. No hue is green or red
## except a patch's added and removed lines: they would read as the diff's
## own colours (and are the pair red-green colour blindness confuses).
static func _syntax_palette(p: Palette, hues: Dictionary[String, Color]) -> void:
	p.syntax = hues.duplicate()
	p.syntax["comment"] = p.text_muted
	p.syntax["column.7"] = p.text
	var shared: Dictionary[String, String] = {
		"constant": "number", "attribute": "number", "tag": "variable",
		"markup.heading": "macro", "markup.emphasis": "annotation", "markup.link": "type",
		"diff.header": "type",
	}
	for kind_name: String in shared:
		p.syntax[kind_name] = hues[shared[kind_name]]


## `added` and `removed` replace the theme's colours of added and removed
## lines unless transparent (the user's choice, the same in both themes).
static func palette(light: bool, accent: Color = DEFAULT_ACCENT,
		added: Color = Color.TRANSPARENT, removed: Color = Color.TRANSPARENT) -> Palette:
	var p: Palette = Palette.new()
	p.light = light
	p.accent = accent
	if light:
		p.background = Color("e9eaee")
		p.surface = Color("f6f7f9")
		p.raised = Color("ffffff")
		p.hover = Color("e2e5eb")
		p.border = Color("c9cdd6")
		p.text = LIGHT_TEXT
		p.text_muted = Color("5d6470")
		p.accent_text = accent.darkened(0.35)
		p.error = Color("c43d2b")
		p.incoming = Color(0.6, 0.38, 0.0)
		p.shade = 0.6
		p.selected_alpha = 0.15
		p.selected_focus_alpha = 0.22
		p.selected = p.background.blend(Color(accent, p.selected_alpha))
		p.selected_focus = p.background.blend(Color(accent, p.selected_focus_alpha))
		p.head = Color(0.1, 0.5, 0.22)
		p.lanes = [
			Color(0.13, 0.42, 0.85), Color(0.12, 0.6, 0.25), Color(0.88, 0.45, 0.05),
			Color(0.52, 0.3, 0.86), Color(0.85, 0.2, 0.27), Color(0.05, 0.6, 0.62),
			Color(0.72, 0.58, 0.05), Color(0.85, 0.28, 0.6),
		]
		p.label_head = Color(0.16, 0.52, 0.27)
		p.label_branch = Color(0.2, 0.42, 0.78)
		p.label_remote = Color(0.42, 0.45, 0.52)
		p.label_tag = Color(0.62, 0.45, 0.06)
		p.added = Color(0.1, 0.55, 0.2)
		p.removed = Color(0.78, 0.16, 0.16)
		p.modified = Color(0.7, 0.45, 0.0)
		p.renamed = Color(0.13, 0.4, 0.85)
		p.moved = Color(0.47, 0.32, 0.85)
		p.ours = Color(0.13, 0.42, 0.85)
		p.theirs = Color(0.85, 0.45, 0.05)
		_syntax_palette(p, {
			"keyword": Color(0.55, 0.2, 0.7),
			"type": Color(0.0, 0.45, 0.55),
			"string": Color(0.47, 0.36, 0.2),
			"number": Color(0.7, 0.14, 0.5),
			"macro": Color(0.1, 0.36, 0.8),
			"variable": Color(0.645, 0.32, 0.0),
			"annotation": Color(0.5, 0.38, 0.0),
			"string.escape": Color(0.0, 0.46, 0.42),
			"key": Color(0.13, 0.33, 0.62),
			"diff.added": Color(0.096, 0.48, 0.144),
			"diff.removed": Color(0.75, 0.12, 0.12),
			"column.0": Color(0.1, 0.36, 0.8),
			"column.1": Color(0.645, 0.32, 0.0),
			"column.2": Color(0.55, 0.2, 0.7),
			"column.3": Color(0.47, 0.36, 0.2),
			"column.4": Color(0.0, 0.45, 0.55),
			"column.5": Color(0.7, 0.14, 0.5),
			"column.6": Color(0.5, 0.38, 0.0),
		})
	else:
		p.background = Color("1b1c1f")
		p.surface = Color("25262a")
		p.raised = Color("31333a")
		p.hover = Color("3b3e46")
		p.border = Color("454852")
		p.text = DARK_TEXT
		p.text_muted = Color("9da2ad")
		p.accent_text = accent.lightened(0.45)
		p.error = Color(1.0, 0.55, 0.45)
		p.incoming = Color(0.98, 0.74, 0.35)
		p.shade = 1.0
		p.selected_alpha = 0.18
		p.selected_focus_alpha = 0.26
		p.selected = p.background.blend(Color(accent, p.selected_alpha))
		p.selected_focus = p.background.blend(Color(accent, p.selected_focus_alpha))
		p.head = Color(0.45, 0.8, 0.55)
		p.lanes = [
			Color(0.3, 0.6, 1.0), Color(0.36, 0.8, 0.45), Color(1.0, 0.62, 0.25),
			Color(0.7, 0.5, 1.0), Color(0.95, 0.38, 0.42), Color(0.25, 0.8, 0.8),
			Color(0.92, 0.8, 0.3), Color(0.95, 0.5, 0.75),
		]
		p.label_head = Color(0.22, 0.47, 0.3)
		p.label_branch = Color(0.22, 0.36, 0.6)
		p.label_remote = Color(0.3, 0.31, 0.36)
		p.label_tag = Color(0.5, 0.4, 0.18)
		p.added = Color(0.45, 0.8, 0.5)
		p.removed = Color(0.95, 0.45, 0.45)
		p.modified = Color(0.9, 0.72, 0.35)
		p.renamed = Color(0.45, 0.7, 1.0)
		p.moved = Color(0.67, 0.55, 1.0)
		p.ours = Color(0.35, 0.62, 1.0)
		p.theirs = Color(1.0, 0.62, 0.25)
		_syntax_palette(p, {
			"keyword": Color(0.78, 0.55, 0.95),
			"type": Color(0.4, 0.78, 0.85),
			"string": Color(0.86, 0.75, 0.6),
			"number": Color(0.95, 0.56, 0.78),
			"macro": Color(0.47, 0.69, 1.0),
			"variable": Color(0.95, 0.65, 0.4),
			"annotation": Color(0.9, 0.8, 0.45),
			"string.escape": Color(0.45, 0.84, 0.78),
			"key": Color(0.62, 0.85, 1.0),
			"diff.added": Color(0.5, 0.85, 0.55),
			"diff.removed": Color(0.97, 0.52, 0.52),
			"column.0": Color(0.5, 0.72, 1.0),
			"column.1": Color(0.95, 0.65, 0.4),
			"column.2": Color(0.78, 0.55, 0.95),
			"column.3": Color(0.86, 0.75, 0.6),
			"column.4": Color(0.4, 0.8, 0.85),
			"column.5": Color(0.95, 0.56, 0.78),
			"column.6": Color(0.9, 0.8, 0.45),
		})
	if added.a > 0.0:
		p.added = added
	if removed.a > 0.0:
		p.removed = removed
	p.hovered = Color(p.text, 0.07 * p.shade)
	# Ref labels carry light text in both themes, darkened until it reads.
	p.label_head = _readable_under(DARK_TEXT, p.label_head, Color.TRANSPARENT)
	p.label_branch = _readable_under(DARK_TEXT, p.label_branch, Color.TRANSPARENT)
	p.label_remote = _readable_under(DARK_TEXT, p.label_remote, Color.TRANSPARENT)
	p.label_tag = _readable_under(DARK_TEXT, p.label_tag, Color.TRANSPARENT)
	p.selected_text = readable_text(
			[p.selected, p.selected_focus, p.selected.blend(p.hovered), p.selected_focus.blend(p.hovered)],
			p.text)
	p.selected = _readable_under(p.selected_text, p.selected, p.hovered)
	p.selected_focus = _readable_under(p.selected_text, p.selected_focus, p.hovered)
	return p


## The text colour most readable on every one of `backgrounds`: `text`, or the
## other theme's when it stands out more (a very light accent in the dark theme).
static func readable_text(backgrounds: Array[Color], text: Color) -> Color:
	var best: Color = text
	var best_contrast: float = 0.0
	for candidate: Color in [text, LIGHT_TEXT if text == DARK_TEXT else DARK_TEXT]:
		var contrast: float = INF
		for background: Color in backgrounds:
			contrast = minf(contrast, contrast_ratio(candidate, background))
		if contrast > best_contrast:
			best = candidate
			best_contrast = contrast
	return best


## The WCAG contrast ratio of two opaque colours, from 1 (the same) to 21.
static func contrast_ratio(a: Color, b: Color) -> float:
	var la: float = a.srgb_to_linear().get_luminance()
	var lb: float = b.srgb_to_linear().get_luminance()
	return (maxf(la, lb) + 0.05) / (minf(la, lb) + 0.05)


## The contrast diff text reaches on every background it is drawn on.
const MIN_TEXT_CONTRAST: float = 4.5
## Tables `readable_colors` keeps before it starts over (themes, accents
## and chosen colours each make their own).
const MAX_READABLE_TABLES: int = 256
## `readable_colors` results by `[colors, background, target]`.
static var _readable_tables: Dictionary[Array, PackedColorArray] = {}


## `color` readable on the opaque `background`: its OKLCH hue kept, as much
## of its chroma as sRGB holds, and its lightness moved, as little as it
## takes, until it reaches `target` (towards white or black, whichever
## stands further from the background). A colour that reaches it already is
## returned as it is.
static func readable(color: Color, background: Color, target: float = MIN_TEXT_CONTRAST) -> Color:
	if contrast_ratio(color, background) >= target:
		return color
	var lab: Vector3 = _oklab(color)
	var chroma: float = Vector2(lab.y, lab.z).length()
	var hue: float = atan2(lab.z, lab.y)
	var lighter: bool = contrast_ratio(Color.WHITE, background) >= contrast_ratio(Color.BLACK, background)
	# `fails` short of the target, `reaches` at it or past.
	var fails: float = lab.x
	var reaches: float = 1.0 if lighter else 0.0
	# 12 halvings: lightness within 1/4096, finer than an 8-bit step.
	for i: int in 12:
		var middle: float = (fails + reaches) / 2.0
		if contrast_ratio(_oklch_in_gamut(middle, chroma, hue), background) >= target:
			reaches = middle
		else:
			fails = middle
	var out: Color = _oklch_in_gamut(reaches, chroma, hue)
	out.a = color.a
	return out


## `readable` for each colour of `colors`; transparent ones (plain text)
## stay transparent. Kept for later calls with the same colours and
## background (every diff view shares them; a table takes a few
## milliseconds).
static func readable_colors(colors: PackedColorArray, background: Color,
		target: float = MIN_TEXT_CONTRAST) -> PackedColorArray:
	var key: Array = [colors, background, target]
	if _readable_tables.has(key):
		return _readable_tables[key]
	var out: PackedColorArray = PackedColorArray()
	out.resize(colors.size())
	var done: Dictionary[Color, Color] = {}
	for i: int in colors.size():
		var color: Color = colors[i]
		if color.a == 0.0:
			out[i] = color
			continue
		if not done.has(color):
			done[color] = readable(color, background, target)
		out[i] = done[color]
	if _readable_tables.size() >= MAX_READABLE_TABLES:
		_readable_tables.clear()
	_readable_tables[key] = out
	return out


## The opaque backgrounds diff text is drawn on, by name: lines unchanged,
## added and removed, their changed words, the resolver's ours, theirs and
## base, and the selection over each of these (`selection_<name>`).
static func diff_backgrounds(control: Control) -> Dictionary[StringName, Color]:
	var t: StringName = &"DiffView"
	var under: Color = control.get_theme_color(&"background", t)
	var out: Dictionary[StringName, Color] = {&"unchanged": under}
	for entry: Array in [[&"added", &"added_bg"], [&"removed", &"removed_bg"],
			[&"added_word", &"added_hl_bg"], [&"removed_word", &"removed_hl_bg"],
			[&"moved", &"moved_bg"], [&"moved_word", &"moved_hl_bg"],
			[&"ours", &"ours_bg"], [&"theirs", &"theirs_bg"], [&"base", &"base_bg"]]:
		out[entry[0]] = under.blend(control.get_theme_color(entry[1], t))
	var selection: Color = control.get_theme_color(&"selection_bg", t)
	for name: StringName in out.keys():
		out[StringName("selection_" + name)] = out[name].blend(selection)
	return out


## The syntax colours of `DiffView` (`syntax_colors`, plain kinds
## transparent) made readable on each of `diff_backgrounds`, by name.
static func syntax_color_tables(control: Control) -> Dictionary[StringName, PackedColorArray]:
	var colors: PackedColorArray = syntax_colors(control, &"DiffView", Color.TRANSPARENT)
	var out: Dictionary[StringName, PackedColorArray] = {}
	var backgrounds: Dictionary[StringName, Color] = diff_backgrounds(control)
	for name: StringName in backgrounds:
		out[name] = readable_colors(colors, backgrounds[name])
	return out


## OKLab (lightness, a, b) of an sRGB colour (Björn Ottosson's matrices).
static func _oklab(color: Color) -> Vector3:
	var c: Color = color.srgb_to_linear()
	var l: float = _cbrt(0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b)
	var m: float = _cbrt(0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b)
	var s: float = _cbrt(0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b)
	return Vector3(
			0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
			1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
			0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s)


## Linear sRGB of an OKLab colour, possibly outside [0, 1].
static func _linear_of_oklab(lightness: float, a: float, b: float) -> Vector3:
	var l: float = pow(lightness + 0.3963377774 * a + 0.2158037573 * b, 3.0)
	var m: float = pow(lightness - 0.1055613458 * a - 0.0638541728 * b, 3.0)
	var s: float = pow(lightness - 0.0894841775 * a - 1.2914855480 * b, 3.0)
	return Vector3(
			4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
			-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
			-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s)


## The sRGB colour of OKLCH (`lightness`, `chroma`, `hue`), its chroma
## lowered as little as it takes to fit in sRGB.
static func _oklch_in_gamut(lightness: float, chroma: float, hue: float) -> Color:
	var fits: Callable = func(amount: float) -> bool:
		var linear: Vector3 = _linear_of_oklab(lightness, amount * cos(hue), amount * sin(hue))
		return linear.x >= -0.0001 and linear.y >= -0.0001 and linear.z >= -0.0001 \
				and linear.x <= 1.0001 and linear.y <= 1.0001 and linear.z <= 1.0001
	var c: float = chroma
	if not fits.call(c):
		var low: float = 0.0
		var high: float = chroma
		for i: int in 10:
			var middle: float = (low + high) / 2.0
			if fits.call(middle):
				low = middle
			else:
				high = middle
		c = low
	var rgb: Vector3 = _linear_of_oklab(lightness, c * cos(hue), c * sin(hue)).clamp(Vector3.ZERO, Vector3.ONE)
	return Color(rgb.x, rgb.y, rgb.z).linear_to_srgb()


static func _cbrt(x: float) -> float:
	return signf(x) * pow(absf(x), 1.0 / 3.0)


## The theme colour name of a syntax token kind (`string.escape` →
## `syntax_string_escape`).
static func syntax_color_name(kind_name: String) -> StringName:
	return StringName("syntax_" + kind_name.replace(".", "_"))


## One colour per syntax token kind, in core's id order
## (`RepoSession.syntax_kinds()`): the kind's own `syntax_<name>` colour of
## `theme_type`, else its parent's, else `plain` (drawn as plain text).
static func syntax_colors(control: Control, theme_type: StringName, plain: Color) -> PackedColorArray:
	var kinds: Array[Dictionary] = RepoSession.syntax_kinds()
	var ids: Dictionary[String, int] = {}
	var out: PackedColorArray = PackedColorArray()
	for kind: Dictionary in kinds:
		var name: String = kind["name"]
		var parent: String = kind["parent"]
		var color_name: StringName = syntax_color_name(name)
		var color: Color = plain
		if control.has_theme_color(color_name, theme_type):
			color = control.get_theme_color(color_name, theme_type)
		elif ids.has(parent):
			# Parents come before their children.
			color = out[ids[parent]]
		ids[name] = out.size()
		out.append(color)
	return out


## `background` darkened under light `text` or lightened under dark text, as
## little as it takes to reach `MIN_CONTRAST`, also when shaded as `hovered`.
static func _readable_under(text: Color, background: Color, hovered: Color) -> Color:
	var darken: bool = text.get_luminance() > 0.5
	for i: int in 30:
		var contrast: float = minf(contrast_ratio(text, background),
				contrast_ratio(text, background.blend(hovered)))
		if contrast >= MIN_CONTRAST:
			break
		background = background.darkened(0.05) if darken else background.lightened(0.05)
	return background


static func build(light: bool, accent: Color = DEFAULT_ACCENT,
		added: Color = Color.TRANSPARENT, removed: Color = Color.TRANSPARENT,
		code_size: int = DEFAULT_CODE_SIZE) -> Theme:
	var p: Palette = palette(light, accent, added, removed)
	recolor_icons(light)
	var theme: Theme = Theme.new()
	theme.default_font_size = 14
	_add_panels(theme, p)
	var focus: StyleBoxFlat = _box(Color.TRANSPARENT, 4, Vector4.ZERO, p.accent, 1)
	_add_buttons(theme, p, focus)
	_add_fields(theme, p)
	_add_menus(theme, p)
	_add_lists(theme, p, focus)
	_add_tabs(theme, p)
	_add_shell(theme, p)
	_add_history(theme, p)
	_add_changes(theme, p)
	_add_shell_p2(theme, p)
	_add_changes_p3(theme, p)
	_add_markdown(theme, p)
	_add_home(theme, p)
	_add_shortcuts(theme, p)
	_add_checks(theme, p)
	_add_options(theme, p)
	set_code_size(theme, code_size)
	return theme


## Sets the code's size in `theme`: the diffs' text and row height and the
## Markdown preview's code. Pixels at 100% interface size (`ThemeManager`
## clamps it to the configured range).
static func set_code_size(theme: Theme, size: int) -> void:
	theme.set_font_size(&"font_size", &"DiffView", size)
	theme.set_constant(&"row_height", &"DiffView", code_row_height(size))
	theme.set_font_size(&"code_font_size", &"MarkdownDiff", size)


## A diff row's height for code of `size` pixels: 20 at the default 13, and
## never below `MIN_CODE_ROW` so the line check boxes keep a gap between them.
static func code_row_height(size: int) -> int:
	return maxi(MIN_CODE_ROW, roundi(float(size) * 20.0 / float(DEFAULT_CODE_SIZE)))


static func _add_panels(theme: Theme, p: Palette) -> void:
	theme.set_stylebox(&"panel", &"Panel", _box(p.background))
	theme.set_stylebox(&"panel", &"PanelContainer", _box(p.background))
	theme.set_color(&"font_color", &"Label", p.text)
	theme.set_color(&"default_color", &"RichTextLabel", p.text)
	theme.set_color(&"selection_color", &"RichTextLabel", Color(p.accent, 0.35))
	theme.set_stylebox(&"focus", &"RichTextLabel", StyleBoxEmpty.new())
	var separator: StyleBoxLine = StyleBoxLine.new()
	separator.color = p.border
	theme.set_stylebox(&"separator", &"HSeparator", separator)
	var vseparator: StyleBoxLine = StyleBoxLine.new()
	vseparator.color = p.border
	vseparator.vertical = true
	theme.set_stylebox(&"separator", &"VSeparator", vseparator)
	for type: StringName in [&"HSplitContainer", &"VSplitContainer"]:
		var split: StyleBoxLine = StyleBoxLine.new()
		split.color = p.border
		split.vertical = type == &"HSplitContainer"
		theme.set_stylebox(&"split_bar_background", type, split)
		theme.set_constant(&"separation", type, 5)
		theme.set_constant(&"autohide", type, 0)
	var track: StyleBoxFlat = _box(p.raised, 3, Vector4(0, 3, 0, 3))
	theme.set_stylebox(&"background", &"ProgressBar", track)
	theme.set_stylebox(&"fill", &"ProgressBar", inner_box(track, p.accent))
	theme.set_color(&"font_color", &"ProgressBar", p.text)
	for dialog: StringName in [&"AcceptDialog", &"ConfirmationDialog"]:
		theme.set_stylebox(&"panel", dialog, _box(p.surface, 0, Vector4(12, 12, 12, 12)))
	theme.set_constant(&"buttons_min_width", &"AcceptDialog", 90)
	theme.set_stylebox(&"panel", &"PopupPanel", _box(p.surface, 6, Vector4(12, 10, 12, 10), p.border, 1))
	theme.set_stylebox(&"panel", &"TooltipPanel", _box(p.raised, 4, Vector4(8, 6, 8, 6), p.border, 1))
	theme.set_color(&"font_color", &"TooltipLabel", p.text)
	# TooltipCard: label and key caps, then muted facts
	_variation(theme, &"TooltipCard", &"VBoxContainer")
	theme.set_constant(&"separation", &"TooltipCard", 3)
	_variation(theme, &"TooltipCardRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"TooltipCardRow", 12)
	_variation(theme, &"TooltipCardTitle", &"TooltipLabel")
	_variation(theme, &"TooltipCardFact", &"TooltipLabel")
	theme.set_color(&"font_color", &"TooltipCardFact", p.text_muted)
	# A repo tab's card (RepoTabCard): name and path, then a row per worktree
	_variation(theme, &"RepoTabCard", &"VBoxContainer")
	theme.set_constant(&"separation", &"RepoTabCard", 2)
	theme.set_constant(&"path_width", &"RepoTabCard", 280)
	_variation(theme, &"RepoTabCardTitle", &"TooltipLabel")
	theme.set_font(&"font", &"RepoTabCardTitle", bold_font())
	_variation(theme, &"RepoTabCardDim", &"TooltipLabel")
	theme.set_color(&"font_color", &"RepoTabCardDim", p.text_muted)
	_variation(theme, &"RepoTabCardRowName", &"TooltipLabel")
	_variation(theme, &"RepoTabCardOperation", &"TooltipLabel")
	theme.set_color(&"font_color", &"RepoTabCardOperation", p.error)
	_variation(theme, &"RepoTabCardGrid", &"GridContainer")
	theme.set_constant(&"h_separation", &"RepoTabCardGrid", 12)
	theme.set_constant(&"v_separation", &"RepoTabCardGrid", 3)
	_variation(theme, &"RepoTabCardName", &"HBoxContainer")
	theme.set_constant(&"separation", &"RepoTabCardName", 6)
	_variation(theme, &"TooltipCardKeys", &"HBoxContainer")
	theme.set_constant(&"separation", &"TooltipCardKeys", 2)
	_variation(theme, &"TooltipKeyCap", &"PanelContainer")
	var tooltip_cap: StyleBoxFlat = _box(p.surface, 3, Vector4(4, 0, 4, 1), p.border, 1)
	tooltip_cap.border_width_bottom = 2
	theme.set_stylebox(&"panel", &"TooltipKeyCap", tooltip_cap)
	_variation(theme, &"TooltipKeyCapLabel", &"Label")
	theme.set_color(&"font_color", &"TooltipKeyCapLabel", p.text_muted)
	theme.set_font_size(&"font_size", &"TooltipKeyCapLabel", 11)
	# Labels
	_variation(theme, &"DimLabel", &"Label")
	theme.set_color(&"font_color", &"DimLabel", p.text_muted)
	_variation(theme, &"HeaderLabel", &"Label")
	theme.set_font_size(&"font_size", &"HeaderLabel", 28)
	_variation(theme, &"HeaderSmall", &"Label")
	theme.set_color(&"font_color", &"HeaderSmall", p.text_muted)
	_variation(theme, &"ErrorLabel", &"Label")
	theme.set_color(&"font_color", &"ErrorLabel", p.error)
	_variation(theme, &"WarningLabel", &"Label")
	theme.set_color(&"font_color", &"WarningLabel", p.modified)
	# A warning icon and its WarningLabel
	_variation(theme, &"WarningRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"WarningRow", 6)
	# A host key's fingerprint (the new-host prompt)
	_variation(theme, &"FingerprintLabel", &"DimLabel")
	theme.set_font(&"font", &"FingerprintLabel", mono_font())
	_variation(theme, &"AccentLabel", &"Label")
	theme.set_color(&"font_color", &"AccentLabel", p.accent_text)
	for color: StringName in [&"font_color", &"font_hover_color", &"font_pressed_color",
			&"font_focus_color", &"font_hover_pressed_color"]:
		theme.set_color(color, &"LinkButton", p.accent_text)


## Buttons and everything drawn like them. Icons keep their own colours;
## pressed ones take the accent colour, the same in both themes although the
## light theme's icons are darker.
static func _add_buttons(theme: Theme, p: Palette, focus: StyleBox) -> void:
	var margins: Vector4 = Vector4(10, 4, 10, 4)
	var normal: StyleBoxFlat = _box(p.raised, 4, margins)
	var hover: StyleBoxFlat = _box(p.hover, 4, margins)
	var pressed: StyleBoxFlat = _box(Color(p.accent, 0.35), 4, margins)
	var disabled: StyleBoxFlat = _box(Color(p.raised, 0.5), 4, margins)
	# Same margins as the others so the text doesn't move when hovered
	var flat: StyleBoxEmpty = StyleBoxEmpty.new()
	flat.content_margin_left = margins.x
	flat.content_margin_top = margins.y
	flat.content_margin_right = margins.z
	flat.content_margin_bottom = margins.w
	var icon_grey: Color = LIGHT_ICON_GREY if p.light else DARK_ICON_GREY
	var icon_pressed: Color = p.accent * DARK_ICON_GREY / icon_grey
	icon_pressed.a = 1.0
	var icon_disabled: Color = Color(1, 1, 1, 0.55 if p.light else 0.4)
	for type: StringName in [&"Button", &"MenuButton", &"OptionButton", &"CheckBox", &"CheckButton"]:
		var is_flat: bool = type in [&"MenuButton", &"CheckBox", &"CheckButton"]
		theme.set_stylebox(&"normal", type, (flat as StyleBox) if is_flat else (normal as StyleBox))
		theme.set_stylebox(&"hover", type, hover)
		theme.set_stylebox(&"pressed", type, pressed)
		theme.set_stylebox(&"hover_pressed", type, pressed)
		theme.set_stylebox(&"disabled", type, (flat as StyleBox) if is_flat else (disabled as StyleBox))
		theme.set_stylebox(&"focus", type, focus)
		theme.set_constant(&"h_separation", type, 6)
		for color: StringName in [&"font_color", &"font_hover_color", &"font_focus_color",
				&"font_pressed_color", &"font_hover_pressed_color"]:
			theme.set_color(color, type, p.text)
		theme.set_color(&"font_disabled_color", type, Color(p.text_muted, 0.6))
		for color: StringName in [&"icon_normal_color", &"icon_hover_color", &"icon_focus_color"]:
			theme.set_color(color, type, Color.WHITE)
		theme.set_color(&"icon_pressed_color", type, icon_pressed)
		theme.set_color(&"icon_hover_pressed_color", type, icon_pressed)
		theme.set_color(&"icon_disabled_color", type, icon_disabled)
	# Check boxes stay subtle when on
	for type: StringName in [&"CheckBox", &"CheckButton"]:
		theme.set_stylebox(&"pressed", type, flat)
		theme.set_stylebox(&"hover_pressed", type, hover)
	# Their check icons and colours: `_add_checks`.
	theme.set_icon(&"arrow", &"OptionButton", ARROW_DOWN)
	# Flat until hovered or pressed, like Godot's toolbar buttons
	_variation(theme, &"ToolbarButton", &"Button")
	var tool: Vector4 = Vector4(6, 4, 6, 4)
	theme.set_stylebox(&"normal", &"ToolbarButton", _box(Color.TRANSPARENT, 4, tool))
	theme.set_stylebox(&"hover", &"ToolbarButton", _box(p.hover, 4, tool))
	theme.set_stylebox(&"pressed", &"ToolbarButton", _box(Color(p.accent, 0.25), 4, tool))
	theme.set_stylebox(&"hover_pressed", &"ToolbarButton", _box(Color(p.accent, 0.35), 4, tool))
	theme.set_stylebox(&"disabled", &"ToolbarButton", _box(Color.TRANSPARENT, 4, tool))
	# The main button of a dialog or form, in the accent colour
	_variation(theme, &"PrimaryButton", &"Button")
	var accent_text: Color = readable_text([p.accent, p.accent.lightened(0.08), p.accent.darkened(0.1)], p.text)
	theme.set_stylebox(&"normal", &"PrimaryButton", _box(p.accent, 4, margins))
	theme.set_stylebox(&"hover", &"PrimaryButton", _box(p.accent.lightened(0.08), 4, margins))
	theme.set_stylebox(&"pressed", &"PrimaryButton", _box(p.accent.darkened(0.1), 4, margins))
	theme.set_stylebox(&"hover_pressed", &"PrimaryButton", _box(p.accent.darkened(0.1), 4, margins))
	theme.set_stylebox(&"focus", &"PrimaryButton", _box(Color.TRANSPARENT, 4, Vector4.ZERO, accent_text, 1))
	for color: StringName in [&"font_color", &"font_hover_color", &"font_focus_color",
			&"font_pressed_color", &"font_hover_pressed_color", &"icon_normal_color", &"icon_hover_color",
			&"icon_focus_color", &"icon_pressed_color", &"icon_hover_pressed_color"]:
		theme.set_color(color, &"PrimaryButton", accent_text)
	# A split button (FormDialog.set_menu): the primary button and its ▾ as one
	# control, a thin darker line between them
	_variation(theme, &"SplitPrimaryButton", &"PrimaryButton")
	_variation(theme, &"SplitMenuButton", &"PrimaryButton")
	for state: Array in [[&"normal", p.accent], [&"hover", p.accent.lightened(0.08)],
			[&"pressed", p.accent.darkened(0.1)], [&"hover_pressed", p.accent.darkened(0.1)],
			[&"disabled", p.raised]]:
		var left: StyleBoxFlat = _box(state[1], 4, margins)
		left.corner_radius_top_right = 0
		left.corner_radius_bottom_right = 0
		theme.set_stylebox(state[0], &"SplitPrimaryButton", left)
		var right: StyleBoxFlat = _box(state[1], 4, Vector4(SPLIT_ARROW_PADDING, margins.y, SPLIT_ARROW_PADDING, margins.w))
		right.corner_radius_top_left = 0
		right.corner_radius_bottom_left = 0
		right.border_width_left = 1
		right.border_color = p.border if state[0] == &"disabled" else p.accent.darkened(0.3)
		theme.set_stylebox(state[0], &"SplitMenuButton", right)
	# No focus ring: drawn inside one half only, it made the halves look
	# different sizes (Enter still presses the focused half)
	theme.set_stylebox(&"focus", &"SplitPrimaryButton", StyleBoxEmpty.new())
	theme.set_stylebox(&"focus", &"SplitMenuButton", StyleBoxEmpty.new())
	# The ▾ while the button beside it is greyed: as quiet, but clickable
	_variation(theme, &"SplitMenuButtonQuiet", &"SplitMenuButton")
	for state: Array in [[&"normal", p.raised], [&"hover", p.hover], [&"pressed", p.hover], [&"hover_pressed", p.hover]]:
		var quiet: StyleBoxFlat = _box(state[1], 4, Vector4(SPLIT_ARROW_PADDING, margins.y, SPLIT_ARROW_PADDING, margins.w))
		quiet.corner_radius_top_left = 0
		quiet.corner_radius_bottom_left = 0
		quiet.border_width_left = 1
		quiet.border_color = p.border
		theme.set_stylebox(state[0], &"SplitMenuButtonQuiet", quiet)
	for color: StringName in [&"icon_normal_color", &"icon_hover_color", &"icon_focus_color",
			&"icon_pressed_color", &"icon_hover_pressed_color"]:
		theme.set_color(color, &"SplitMenuButtonQuiet", p.text)
	# A toolbar button with a ▾ part (SplitButton): one raised button, a
	# full-height line before the ▾
	_variation(theme, &"SplitButton", &"Button")
	var split_arrow: int = ARROW_DOWN.get_width() + 2 * SPLIT_ARROW_PADDING
	var split_margins: Vector4 = Vector4(10, 4, 10 + split_arrow, 4)
	# A 1 px border, like Branch's, so it reads as one button in both themes
	for state: Array in [[&"normal", p.raised, p.border], [&"hover", p.hover, p.border],
			[&"pressed", Color(p.accent, 0.35), p.accent], [&"hover_pressed", Color(p.accent, 0.35), p.accent],
			[&"disabled", Color(p.raised, 0.5), p.border]]:
		theme.set_stylebox(state[0], &"SplitButton", _box(state[1], 4, split_margins, state[2], 1))
	theme.set_constant(&"arrow_width", &"SplitButton", split_arrow)
	theme.set_color(&"separator_color", &"SplitButton", p.border)
	# The main button of a dialog that deletes or discards, in the error colour
	_variation(theme, &"DangerButton", &"PrimaryButton")
	var danger_text: Color = readable_text([p.error, p.error.lightened(0.08), p.error.darkened(0.1)], p.text)
	theme.set_stylebox(&"normal", &"DangerButton", _box(p.error, 4, margins))
	theme.set_stylebox(&"hover", &"DangerButton", _box(p.error.lightened(0.08), 4, margins))
	theme.set_stylebox(&"pressed", &"DangerButton", _box(p.error.darkened(0.1), 4, margins))
	theme.set_stylebox(&"hover_pressed", &"DangerButton", _box(p.error.darkened(0.1), 4, margins))
	theme.set_stylebox(&"focus", &"DangerButton", _box(Color.TRANSPARENT, 4, Vector4.ZERO, danger_text, 1))
	for color: StringName in [&"font_color", &"font_hover_color", &"font_focus_color",
			&"font_pressed_color", &"font_hover_pressed_color"]:
		theme.set_color(color, &"DangerButton", danger_text)
	# A secondary button that throws work away (the banner's Abort): text and
	# icon in the error colour
	_variation(theme, &"DangerTextButton", &"Button")
	for color: StringName in [&"font_color", &"font_hover_color", &"font_focus_color",
			&"font_pressed_color", &"font_hover_pressed_color", &"icon_normal_color", &"icon_hover_color",
			&"icon_focus_color", &"icon_pressed_color", &"icon_hover_pressed_color"]:
		theme.set_color(color, &"DangerTextButton", p.error)


## Text fields: raised, outlined, in the accent colour while focused.
static func _add_fields(theme: Theme, p: Palette) -> void:
	var margins: Vector4 = Vector4(8, 5, 8, 5)
	var field: StyleBoxFlat = _box(p.raised, 4, margins, p.border, 1)
	var field_focus: StyleBoxFlat = _box(p.raised, 4, margins, p.accent, 1)
	var read_only: StyleBoxFlat = _box(Color(p.raised, 0.5), 4, margins, p.border, 1)
	for type: StringName in [&"LineEdit", &"TextEdit"]:
		theme.set_stylebox(&"normal", type, field)
		theme.set_stylebox(&"focus", type, field_focus)
		theme.set_stylebox(&"read_only", type, read_only)
		theme.set_color(&"font_color", type, p.text)
		theme.set_color(&"font_placeholder_color", type, Color(p.text_muted, 0.7))
		theme.set_color(&"caret_color", type, p.text)
		theme.set_color(&"selection_color", type, Color(p.accent, 0.35))
		theme.set_color(&"font_selected_color", type, p.text)
	theme.set_color(&"font_uneditable_color", &"LineEdit", Color(p.text_muted, 0.7))
	theme.set_color(&"clear_button_color", &"LineEdit", p.text_muted)
	theme.set_color(&"clear_button_color_pressed", &"LineEdit", p.accent)
	theme.set_color(&"font_readonly_color", &"TextEdit", p.text)
	for color: StringName in [&"up_icon_modulate", &"down_icon_modulate"]:
		theme.set_color(color, &"SpinBox", p.text)
	for color: StringName in [&"up_hover_icon_modulate", &"down_hover_icon_modulate",
			&"up_pressed_icon_modulate", &"down_pressed_icon_modulate"]:
		theme.set_color(color, &"SpinBox", p.accent)
	for color: StringName in [&"up_disabled_icon_modulate", &"down_disabled_icon_modulate"]:
		theme.set_color(color, &"SpinBox", Color(p.text_muted, 0.6))
	_variation(theme, &"ErrorOutput", &"TextEdit")
	theme.set_color(&"font_readonly_color", &"ErrorOutput", p.error)
	theme.set_font(&"font", &"ErrorOutput", mono_font())
	theme.set_font_size(&"font_size", &"ErrorOutput", 12)
	_variation(theme, &"DiagnosticOutput", &"TextEdit")
	theme.set_font(&"font", &"DiagnosticOutput", mono_font())
	theme.set_constant(&"command_width", &"ErrorDetails", 600)
	theme.set_constant(&"min_height", &"ErrorDetails", 110)
	theme.set_constant(&"max_height", &"ErrorDetails", 420)


static func _add_menus(theme: Theme, p: Palette) -> void:
	theme.set_font_size(&"font_size", &"MenuBar", 13)
	theme.set_font_size(&"font_size", &"PopupMenu", 14)
	for color: StringName in [&"font_color", &"font_hover_color", &"font_pressed_color",
			&"font_hover_pressed_color", &"font_focus_color"]:
		theme.set_color(color, &"MenuBar", p.text)
	theme.set_color(&"font_disabled_color", &"MenuBar", Color(p.text_muted, 0.6))
	var item: Vector4 = Vector4(8, 3, 8, 3)
	theme.set_stylebox(&"normal", &"MenuBar", _box(Color.TRANSPARENT, 4, item))
	theme.set_stylebox(&"disabled", &"MenuBar", _box(Color.TRANSPARENT, 4, item))
	theme.set_stylebox(&"hover", &"MenuBar", _box(p.hover, 4, item))
	theme.set_stylebox(&"pressed", &"MenuBar", _box(p.hover, 4, item))
	theme.set_stylebox(&"panel", &"PopupMenu", _box(p.surface, 6, Vector4(4, 4, 4, 4), p.border, 1))
	theme.set_stylebox(&"hover", &"PopupMenu", _box(Color(p.accent, 0.3), 4))
	theme.set_color(&"font_color", &"PopupMenu", p.text)
	theme.set_color(&"font_hover_color", &"PopupMenu", p.text)
	theme.set_color(&"font_disabled_color", &"PopupMenu", Color(p.text_muted, 0.6))
	theme.set_color(&"font_accelerator_color", &"PopupMenu", p.text_muted)
	theme.set_color(&"font_separator_color", &"PopupMenu", p.text_muted)
	var defaults: Theme = ThemeDB.get_default_theme()
	for style: StringName in [&"separator", &"labeled_separator_left", &"labeled_separator_right"]:
		var line: StyleBoxLine = defaults.get_stylebox(style, &"PopupMenu").duplicate() as StyleBoxLine
		if line != null:
			line.color = p.border
			theme.set_stylebox(style, &"PopupMenu", line)
	theme.set_icon(&"submenu", &"PopupMenu", ARROW_RIGHT)
	# The worktree list: smaller state icons with more room around them
	# The strip's list of every worktree: rows with the folder, its branch,
	# the changed files and the commits to push and pull; the shown one marked
	_variation(theme, &"WorktreeListPanel", &"PopupPanel")
	theme.set_stylebox(&"panel", &"WorktreeListPanel", _box(p.surface, 6, Vector4(4, 4, 4, 4), p.border, 1))
	_variation(theme, &"WorktreeListRows", &"VBoxContainer")
	theme.set_constant(&"separation", &"WorktreeListRows", 0)
	_variation(theme, &"WorktreeListLine", &"HBoxContainer")
	theme.set_constant(&"separation", &"WorktreeListLine", 8)
	_variation(theme, &"WorktreeListRow", &"Button")
	var list_row: Vector4 = Vector4(8, 5, 10, 5)
	theme.set_stylebox(&"normal", &"WorktreeListRow", _box(Color.TRANSPARENT, 4, list_row))
	theme.set_stylebox(&"hover", &"WorktreeListRow", _box(Color(p.accent, 0.3), 4, list_row))
	theme.set_stylebox(&"pressed", &"WorktreeListRow", _box(Color(p.accent, 0.15), 4, list_row))
	theme.set_stylebox(&"hover_pressed", &"WorktreeListRow", _box(Color(p.accent, 0.3), 4, list_row))
	theme.set_stylebox(&"focus", &"WorktreeListRow", _box(Color.TRANSPARENT, 4, Vector4.ZERO, p.accent, 1))
	# The first match of the worktree list's filter, which Enter chooses
	_variation(theme, &"WorktreeListRowTarget", &"WorktreeListRow")
	theme.set_stylebox(&"normal", &"WorktreeListRowTarget", _box(Color(p.accent, 0.3), 4, list_row))
	# A counted ref chip's list of refs (`RefsPopover`): the hover background
	# for the mouse, a bar down the left edge for the keys, so the two never
	# look alike
	_variation(theme, &"RefListRow", &"Button")
	theme.set_stylebox(&"normal", &"RefListRow", _box(Color.TRANSPARENT, 4, list_row))
	theme.set_stylebox(&"hover", &"RefListRow", _box(p.hover, 4, list_row))
	theme.set_stylebox(&"pressed", &"RefListRow", _box(p.hover, 4, list_row))
	theme.set_stylebox(&"hover_pressed", &"RefListRow", _box(p.hover, 4, list_row))
	var key_bar: StyleBoxFlat = _box(Color(p.accent, 0.16), 0, Vector4.ZERO)
	key_bar.border_color = p.accent
	key_bar.border_width_left = 3
	theme.set_stylebox(&"focus", &"RefListRow", key_bar)
	theme.set_color(&"text_color", &"RefList", p.text)
	theme.set_color(&"prefix_color", &"RefList", p.text_muted)
	theme.set_color(&"icon_color", &"RefList", p.text_muted)
	theme.set_color(&"head_icon_color", &"RefList", p.accent_text)
	theme.set_color(&"match_color", &"RefList", Color(p.modified, 0.4))
	theme.set_constant(&"icon_size", &"RefList", 16)
	theme.set_constant(&"icon_gap", &"RefList", 6)
	theme.set_constant(&"also_gap", &"RefList", 8)
	_variation(theme, &"WorktreeListChanges", &"Label")
	theme.set_color(&"font_color", &"WorktreeListChanges", p.modified)
	theme.set_font_size(&"font_size", &"WorktreeListChanges", 12)
	# The worktree list's filter, rows, line and footer of actions
	_variation(theme, &"WorktreeListBox", &"VBoxContainer")
	theme.set_constant(&"separation", &"WorktreeListBox", 4)
	_variation(theme, &"WorktreeListFooter", &"HBoxContainer")
	theme.set_constant(&"separation", &"WorktreeListFooter", 2)
	# The list fits its widest row; this is its floor (the filter and footer)
	theme.set_constant(&"width", &"WorktreeList", 260)
	theme.set_constant(&"max_height", &"WorktreeList", 400)
	theme.set_constant(&"empty_height", &"WorktreeList", 48)
	theme.set_constant(&"branch_width", &"WorktreeList", 240)
	theme.set_constant(&"icon_size", &"WorktreeList", 16)
	# A row's grip and its pin, which brightens under the mouse
	theme.set_color(&"grip_color", &"WorktreeList", Color(1, 1, 1, 0.5))
	theme.set_color(&"pin_color", &"WorktreeList", Color(1, 1, 1, 0.6))
	theme.set_color(&"drop_color", &"WorktreeList", p.accent)


## Trees and item lists: sunk into the background, rows shaded with the text
## colour when hovered and in the accent colour when selected.
static func _add_lists(theme: Theme, p: Palette, _focus: StyleBox) -> void:
	var margins: Vector4 = Vector4(4, 3, 4, 3)
	var hovered: StyleBoxFlat = _box(p.hovered, 3, margins)
	var cursor: StyleBoxFlat = _box(Color.TRANSPARENT, 3, margins, p.text_muted, 1)
	for type: StringName in [&"Tree", &"ItemList"]:
		theme.set_stylebox(&"panel", type, _box(p.background, 0, Vector4(4, 4, 4, 4)))
		theme.set_stylebox(&"focus", type, StyleBoxEmpty.new())
		theme.set_stylebox(&"hovered", type, hovered)
		theme.set_stylebox(&"selected", type, _box(p.selected, 3, margins))
		theme.set_stylebox(&"selected_focus", type, _box(p.selected_focus, 3, margins))
		theme.set_stylebox(&"hovered_selected", type, _box(p.selected.blend(p.hovered), 3, margins))
		theme.set_stylebox(&"hovered_selected_focus", type, _box(p.selected_focus.blend(p.hovered), 3, margins))
		theme.set_stylebox(&"cursor", type, cursor)
		theme.set_stylebox(&"cursor_unfocused", type, StyleBoxEmpty.new())
		theme.set_color(&"font_color", type, p.text)
		theme.set_color(&"font_hovered_color", type, p.text)
		theme.set_color(&"font_selected_color", type, p.selected_text)
		theme.set_color(&"font_hovered_selected_color", type, p.selected_text)
		theme.set_color(&"guide_color", type, Color(p.text, 0.0))
	theme.set_stylebox(&"hovered_dimmed", &"Tree", _box(Color(p.text, 0.03 * p.shade), 3, margins))
	theme.set_stylebox(&"button_hover", &"Tree", hovered)
	theme.set_stylebox(&"button_pressed", &"Tree", _box(Color(p.text, 0.3 * p.shade), 3, margins))
	for state: StringName in [&"title_button_normal", &"title_button_hover", &"title_button_pressed"]:
		var title: StyleBoxFlat = _box(p.surface, 0, Vector4(6, 3, 6, 3))
		title.border_color = p.border
		title.border_width_bottom = 1
		if state != &"title_button_normal":
			title.bg_color = p.hover
		theme.set_stylebox(state, &"Tree", title)
	theme.set_color(&"title_button_color", &"Tree", p.text_muted)
	theme.set_color(&"font_disabled_color", &"Tree", Color(p.text_muted, 0.6))
	theme.set_color(&"drop_position_color", &"Tree", p.accent)
	for color: StringName in [&"relationship_line_color", &"parent_hl_line_color", &"children_hl_line_color"]:
		theme.set_color(color, &"Tree", Color(p.border, 0.0))
	theme.set_constant(&"v_separation", &"Tree", 2)
	theme.set_constant(&"item_margin", &"Tree", 14)
	theme.set_constant(&"inner_item_margin_left", &"Tree", 4)
	theme.set_constant(&"inner_item_margin_right", &"Tree", 6)
	theme.set_icon(&"arrow", &"Tree", ARROW_DOWN)
	theme.set_icon(&"arrow_collapsed", &"Tree", ARROW_RIGHT)
	theme.set_constant(&"v_separation", &"ItemList", 4)
	# Scroll bars keep Godot's shapes, in the palette's colours
	var defaults: Theme = ThemeDB.get_default_theme()
	for type: StringName in [&"HScrollBar", &"VScrollBar"]:
		for entry: Array in [
			[&"scroll", Color(p.background, 0.6)],
			[&"grabber", Color(p.text, 0.3 * p.shade)],
			[&"grabber_highlight", Color(p.text, 0.55 * p.shade)],
			[&"grabber_pressed", Color(p.text_muted, 0.75)],
		]:
			var box: StyleBoxFlat = defaults.get_stylebox(entry[0], type).duplicate() as StyleBoxFlat
			if box != null:
				box.bg_color = entry[1]
				theme.set_stylebox(entry[0], type, box)


## The repo tabs on a strip of the window's background. The active one is the
## colour of the toolbar under it, which it joins, with a straight accent line
## along its square top (like the Godot editor's scene tabs).
static func _add_tabs(theme: Theme, p: Palette) -> void:
	_variation(theme, &"TabStrip", &"PanelContainer")
	theme.set_stylebox(&"panel", &"TabStrip", _box(p.background, 0, Vector4(4, 4, 4, 0)))
	var tab: Callable = func(color: Color, top: Color) -> StyleBoxFlat:
		var box: StyleBoxFlat = _box(color, 0, Vector4(12, 6, 8, 6))
		box.border_color = top
		box.border_width_top = 2
		return box
	theme.set_stylebox(&"tab_selected", &"TabBar", tab.call(p.surface, p.accent))
	theme.set_stylebox(&"tab_unselected", &"TabBar", tab.call(Color.TRANSPARENT, Color.TRANSPARENT))
	theme.set_stylebox(&"tab_hovered", &"TabBar", tab.call(Color(p.surface, 0.5), Color.TRANSPARENT))
	theme.set_stylebox(&"tab_disabled", &"TabBar", tab.call(Color.TRANSPARENT, Color.TRANSPARENT))
	theme.set_stylebox(&"tab_focus", &"TabBar", StyleBoxEmpty.new())
	theme.set_stylebox(&"button_pressed", &"TabBar", _box(Color(p.text, 0.25 * p.shade), 3))
	theme.set_stylebox(&"button_highlight", &"TabBar", _box(Color(p.text, 0.15 * p.shade), 3))
	theme.set_color(&"font_color", &"TabBar", p.text)
	theme.set_color(&"font_selected_color", &"TabBar", p.text)
	theme.set_color(&"font_hovered_color", &"TabBar", p.text)
	theme.set_color(&"font_unselected_color", &"TabBar", p.text_muted)
	theme.set_color(&"font_disabled_color", &"TabBar", Color(p.text_muted, 0.6))
	theme.set_color(&"drop_mark_color", &"TabBar", p.accent)
	theme.set_constant(&"h_separation", &"TabBar", 6)
	theme.set_icon(&"close", &"TabBar", CLOSE)
	# The arrows when the tabs overflow: the app's chevrons, muted; hovered,
	# on a toolbar button's hover box (TabBar draws no box of its own).
	for entry: Array in [[&"increment", true], [&"decrement", false]]:
		theme.set_icon(entry[0], &"TabBar", tab_arrow(entry[1], p.text_muted, Color.TRANSPARENT))
		theme.set_icon(StringName("%s_highlight" % entry[0]), &"TabBar", tab_arrow(entry[1], p.text, p.hover))


## The tab bar's overflow arrow (`right` or left): a chevron in `chevron`
## on a rounded square of `box` (transparent for none), as big as a toolbar
## icon button.
static func tab_arrow(right: bool, chevron: Color, box: Color) -> Texture2D:
	var key: String = "%s:%s:%s" % [right, chevron.to_html(), box.to_html()]
	if not _tab_arrows.has(key):
		var side: int = TAB_ARROW_SIZE
		var inset: int = int((side - 16) / 2.0)
		var svg: String = '<svg xmlns="http://www.w3.org/2000/svg" width="%d" height="%d">' % [side, side]
		if box.a > 0.0:
			svg += '<rect x="1" y="1" width="%d" height="%d" rx="4" fill="#%s" fill-opacity="%.3f"/>' % [
					side - 2, side - 2, box.to_html(false), box.a]
		svg += '<path fill="none" stroke="#%s" stroke-opacity="%.3f" stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="%s" transform="translate(%d %d)"/></svg>' % [
				chevron.to_html(false), chevron.a, "m6 4 4 4-4 4" if right else "m10 4-4 4 4 4", inset, inset]
		_tab_arrows[key] = DPITexture.create_from_string(svg)
	return _tab_arrows[key]


## The shell around the repo views: welcome screen, palette,
## toasts, sidebar, git log, jobs and forms.
static func _add_shell(theme: Theme, p: Palette) -> void:
	_variation(theme, &"ShellLayout", &"VBoxContainer")
	theme.set_constant(&"separation", &"ShellLayout", 0)
	theme.set_constant(&"max_tab_width", &"Shell", 320)
	_variation(theme, &"ViewBar", &"PanelContainer")
	var bar: StyleBoxFlat = _box(p.surface, 0, Vector4(8, 3, 8, 9))
	bar.border_color = p.border
	bar.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"ViewBar", bar)
	# While the worktree strip above it is hidden: as much room above the row
	# as below it (the bottom margin holds the border too)
	_variation(theme, &"ViewBarAlone", &"PanelContainer")
	var bar_alone: StyleBoxFlat = bar.duplicate() as StyleBoxFlat
	bar_alone.content_margin_top = bar.content_margin_bottom - bar.border_width_bottom
	theme.set_stylebox(&"panel", &"ViewBarAlone", bar_alone)
	_variation(theme, &"ViewSwitch", &"HBoxContainer")
	theme.set_constant(&"separation", &"ViewSwitch", 4)
	_variation(theme, &"WelcomeBox", &"VBoxContainer")
	theme.set_constant(&"separation", &"WelcomeBox", 14)
	_variation(theme, &"RecentList", &"ItemList")
	theme.set_stylebox(&"panel", &"RecentList", _box(p.surface, 6, Vector4(6, 6, 6, 6), p.border, 1))
	_variation(theme, &"PalettePanel", &"PanelContainer")
	theme.set_stylebox(&"panel", &"PalettePanel", _box(p.surface, 6, Vector4(8, 8, 8, 8), p.border, 1))
	theme.set_constant(&"width", &"CommandPalette", 640)
	theme.set_constant(&"height", &"CommandPalette", 380)
	theme.set_constant(&"top", &"CommandPalette", 56)
	# Toasts: compact raised cards, the same for every kind; the icon's colour
	# tells errors (ToastPanel), successes and progress apart.
	var toast: StyleBoxFlat = _box(p.raised, 8, Vector4(10, 8, 6, 8), p.border, 1)
	toast.shadow_color = Color(0, 0, 0, 0.18 if p.light else 0.35)
	toast.shadow_size = 8
	toast.shadow_offset = Vector2(0, 2)
	for variation: StringName in [&"ToastPanel", &"SuccessToastPanel", &"ProgressToastPanel"]:
		_variation(theme, variation, &"PanelContainer")
		theme.set_stylebox(&"panel", variation, toast)
	theme.set_color(&"success_color", &"Toasts", p.added)
	theme.set_color(&"error_color", &"Toasts", p.error)
	_variation(theme, &"ToastBox", &"VBoxContainer")
	theme.set_constant(&"separation", &"ToastBox", 6)
	_variation(theme, &"ToastRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"ToastRow", 8)
	_variation(theme, &"ToastTexts", &"VBoxContainer")
	theme.set_constant(&"separation", &"ToastTexts", 2)
	# The rows naming what a toast is about (a branch, a worktree folder).
	_variation(theme, &"ToastName", &"HBoxContainer")
	theme.set_constant(&"separation", &"ToastName", 4)
	theme.set_color(&"name_icon_color", &"Toasts", Color(1, 1, 1, 0.6))
	# Undo, Open, Cancel and fixes: text buttons in the accent colour.
	_variation(theme, &"ToastActionButton", &"Button")
	var action_margins: Vector4 = Vector4(8, 2, 8, 2)
	theme.set_stylebox(&"normal", &"ToastActionButton", _box(Color.TRANSPARENT, 4, action_margins))
	theme.set_stylebox(&"hover", &"ToastActionButton", _box(p.hover, 4, action_margins))
	theme.set_stylebox(&"pressed", &"ToastActionButton", _box(Color(p.accent, 0.25), 4, action_margins))
	theme.set_stylebox(&"hover_pressed", &"ToastActionButton", _box(Color(p.accent, 0.35), 4, action_margins))
	for color: StringName in [&"font_color", &"font_hover_color", &"font_focus_color",
			&"font_pressed_color", &"font_hover_pressed_color"]:
		theme.set_color(color, &"ToastActionButton", p.accent_text)
	# The time left of a success, and a job's progress: thin lines.
	_variation(theme, &"ToastCountdown", &"ProgressBar")
	var countdown: StyleBoxFlat = _box(Color.TRANSPARENT, 1, Vector4(0, 1, 0, 1))
	theme.set_stylebox(&"background", &"ToastCountdown", countdown)
	theme.set_stylebox(&"fill", &"ToastCountdown", inner_box(countdown, Color(p.accent, 0.55)))
	_variation(theme, &"ToastProgress", &"ProgressBar")
	var job_track: StyleBoxFlat = _box(p.hover, 2, Vector4(0, 2, 0, 2))
	theme.set_stylebox(&"background", &"ToastProgress", job_track)
	theme.set_stylebox(&"fill", &"ToastProgress", inner_box(job_track, p.accent))
	theme.set_constant(&"seconds", &"Toasts", 6)
	theme.set_constant(&"undo_seconds", &"Toasts", 12)
	theme.set_constant(&"width", &"Toasts", 340)
	theme.set_constant(&"max_height", &"Toasts", 280)
	theme.set_constant(&"height_percent", &"Toasts", 33)
	theme.set_constant(&"edge_margin", &"Toasts", 16)
	_variation(theme, &"SidebarTree", &"Tree")
	theme.set_stylebox(&"panel", &"SidebarTree", _box(p.surface, 0, Vector4(4, 6, 4, 6)))
	_variation(theme, &"SidebarSplit", &"HSplitContainer")
	theme.set_color(&"section_color", &"RepoSidebar", p.text_muted)
	theme.set_color(&"badge_color", &"RepoSidebar", p.text_muted)
	theme.set_color(&"head_color", &"RepoSidebar", p.head)
	theme.set_constant(&"width", &"RepoSidebar", 260)
	theme.set_constant(&"badge_width", &"RepoSidebar", 72)
	_add_git_log(theme, p)
	theme.set_constant(&"progress_width", &"JobsBar", 140)
	theme.set_constant(&"label_width", &"JobsBar", 380)
	theme.set_constant(&"separation", &"JobsBar", 8)
	theme.set_constant(&"width", &"FormDialog", 560)
	# Delete forms: as narrow as their rows
	theme.set_constant(&"narrow_width", &"FormDialog", 360)
	theme.set_constant(&"wide_width", &"FormDialog", 680)
	# A repository's name over its files in a list of items.
	theme.set_type_variation(&"FormHeading", &"Label")
	theme.set_font(&"font", &"FormHeading", bold_font())
	theme.set_constant(&"label_width", &"FormDialog", 140)
	theme.set_constant(&"text_height", &"FormDialog", 90)
	# New worktree's rows under the branch field: about six.
	theme.set_constant(&"branch_list_height", &"FormDialog", 156)
	theme.set_constant(&"note_width", &"FormDialog", 380)
	theme.set_constant(&"separation", &"FormDialog", 8)
	theme.set_constant(&"section_separation", &"FormDialog", 14)
	theme.set_color(&"success_color", &"FormDialog", p.added)
	theme.set_color(&"warning_color", &"FormDialog", p.modified)
	theme.set_color(&"error_color", &"FormDialog", p.error)
	theme.set_constant(&"icon_size", &"FormDialog", 16)
	# Room a dialog leaves around itself in the window (FormDialog.add_list)
	theme.set_constant(&"window_margin", &"FormDialog", 96)
	# A form's scrolling list (FormDialog.add_list): rows on the background
	_variation(theme, &"FormList", &"ScrollContainer")
	theme.set_stylebox(&"panel", &"FormList", _box(p.background, 4, Vector4(8, 6, 4, 6), p.border, 1))
	theme.set_constant(&"scrollbar_v_separation", &"FormList", 6)
	# A fold toggle (chevron and text) lined up with the text around it
	_variation(theme, &"DisclosureButton", &"Button")
	for state: StringName in [&"normal", &"hover", &"pressed", &"hover_pressed", &"focus", &"disabled"]:
		theme.set_stylebox(state, &"DisclosureButton", _box(Color.TRANSPARENT, 0, Vector4(0, 2, 4, 2)))
	theme.set_color(&"font_hover_color", &"DisclosureButton", p.text)
	theme.set_color(&"font_pressed_color", &"DisclosureButton", p.text)
	# A branch, tag or commit named in a dialog ("topic → main")
	_variation(theme, &"RefChip", &"PanelContainer")
	theme.set_stylebox(&"panel", &"RefChip", _box(p.raised, 4, Vector4(8, 3, 10, 3), p.border, 1))
	# The same chip as a button that picks another ref (the merge dialog's
	# source, with a ▾ after its name)
	_variation(theme, &"RefChipButton", &"Button")
	var chip_margins: Vector4 = Vector4(8, 3, 8, 3)
	theme.set_stylebox(&"normal", &"RefChipButton", _box(p.raised, 4, chip_margins, p.border, 1))
	theme.set_stylebox(&"hover", &"RefChipButton", _box(p.hover, 4, chip_margins, p.border, 1))
	theme.set_stylebox(&"pressed", &"RefChipButton", _box(p.hover, 4, chip_margins, p.accent, 1))
	theme.set_stylebox(&"hover_pressed", &"RefChipButton", _box(p.hover, 4, chip_margins, p.accent, 1))
	theme.set_stylebox(&"focus", &"RefChipButton", _box(Color.TRANSPARENT, 4, Vector4.ZERO, p.accent, 1))
	theme.set_stylebox(&"disabled", &"RefChipButton", _box(p.raised, 4, chip_margins, p.border, 1))
	theme.set_color(&"font_hover_color", &"RefChipButton", p.text)
	theme.set_color(&"font_pressed_color", &"RefChipButton", p.text)
	theme.set_color(&"font_hover_pressed_color", &"RefChipButton", p.text)
	theme.set_constant(&"h_separation", &"RefChipButton", 6)
	# One of a dialog's choices: a row with an icon, a title and a hint
	_variation(theme, &"ChoiceRow", &"Button")
	theme.set_stylebox(&"normal", &"ChoiceRow", _box(p.raised, 6, Vector4.ZERO, p.border, 1))
	theme.set_stylebox(&"hover", &"ChoiceRow", _box(p.hover, 6, Vector4.ZERO, p.border, 1))
	theme.set_stylebox(&"pressed", &"ChoiceRow", _box(p.hover, 6, Vector4.ZERO, p.accent, 1))
	theme.set_stylebox(&"hover_pressed", &"ChoiceRow", _box(p.hover, 6, Vector4.ZERO, p.accent, 1))
	theme.set_stylebox(&"focus", &"ChoiceRow", _box(Color.TRANSPARENT, 6, Vector4.ZERO, p.accent, 1))
	_variation(theme, &"ChoiceRowBox", &"MarginContainer")
	for side: String in ["left", "right"]:
		theme.set_constant(&"margin_" + side, &"ChoiceRowBox", 12)
	for side: String in ["top", "bottom"]:
		theme.set_constant(&"margin_" + side, &"ChoiceRowBox", 6)
	_variation(theme, &"ChoiceRowItems", &"HBoxContainer")
	theme.set_constant(&"separation", &"ChoiceRowItems", 12)
	_variation(theme, &"ChoiceRowLines", &"VBoxContainer")
	theme.set_constant(&"separation", &"ChoiceRowLines", 0)
	# A one-line warning in a dialog, tinted
	_variation(theme, &"Callout", &"PanelContainer")
	theme.set_stylebox(&"panel", &"Callout", _box(p.background.blend(Color(p.modified, 0.12)), 4,
			Vector4(8, 6, 8, 6), Color(p.modified, 0.5), 1))
	# What a preview found, in tinted pills (the merge dialog's "No conflicts",
	# "12 files"): the tone's colour on a light wash of it
	theme.set_font_size(&"font_size", &"SummaryBadge", 12)
	theme.set_constant(&"icon_size", &"SummaryBadge", 12)
	theme.set_constant(&"separation", &"SummaryBadge", 4)
	theme.set_constant(&"gap", &"SummaryBadge", 6)
	for entry: Array in [[&"success", p.added, p.added], [&"error", p.error, p.error],
			[&"accent", p.accent_text, p.accent], [&"warning", p.modified, p.modified],
			[&"neutral", p.text_muted, p.text]]:
		theme.set_color(StringName(String(entry[0]) + "_color"), &"SummaryBadge", entry[1])
		theme.set_stylebox(entry[0], &"SummaryBadge", _box(Color(entry[2], 0.16), 9, Vector4(7, 1, 8, 2)))
	# The merge dialog: chips, badges, the strategy, then capped lists
	theme.set_constant(&"width", &"MergeDialog", 540)
	theme.set_constant(&"separation", &"MergeDialog", 10)
	theme.set_constant(&"list_rows", &"MergeDialog", 6)
	theme.set_constant(&"row_height", &"MergeDialog", 24)
	theme.set_constant(&"avatar_size", &"MergeDialog", 16)
	theme.set_font_size(&"chip_font_size", &"MergeDialog", 14)
	theme.set_constant(&"width", &"SettingsDialog", 840)
	theme.set_constant(&"height", &"SettingsDialog", 540)
	theme.set_constant(&"label_width", &"SettingsDialog", 220)


## The Git log tab (docs/GIT_LOG.md).
static func _add_git_log(theme: Theme, p: Palette) -> void:
	var t: StringName = &"GitLog"
	theme.set_constant(&"row_height", t, 30)
	theme.set_constant(&"padding", t, 12)
	theme.set_constant(&"gap", t, 8)
	theme.set_constant(&"icon_size", t, 16)
	theme.set_constant(&"verb_width", t, 112)
	theme.set_constant(&"time_width", t, 36)
	theme.set_constant(&"chip_width", t, 140)
	theme.set_constant(&"details_width", t, 360)
	theme.set_constant(&"picker_width", t, 170)
	theme.set_font_size(&"font_size", t, 13)
	theme.set_font_size(&"chip_size", t, 11)
	theme.set_font_size(&"code_size", t, 12)
	theme.set_font(&"day_font", t, bold_font())
	theme.set_color(&"font_color", t, p.text)
	theme.set_color(&"muted_color", t, p.text_muted)
	theme.set_color(&"dim_color", t, Color(p.text_muted, 0.75))
	theme.set_color(&"ok_color", t, Color(p.text_muted, 0.9))
	theme.set_color(&"failed_color", t, p.error)
	theme.set_color(&"cancelled_color", t, p.text_muted)
	theme.set_color(&"hover_color", t, p.hovered)
	theme.set_color(&"match_color", t, Color(p.modified, 0.4))
	theme.set_stylebox(&"chip", t, _box(Color(p.text, 0.07), 8, Vector4(7, 1, 7, 1)))
	theme.set_stylebox(&"stop_hover", t, _box(p.hover, 4))
	_variation(theme, &"GitLogColumn", &"VBoxContainer")
	theme.set_constant(&"separation", &"GitLogColumn", 0)
	_variation(theme, &"GitLogBarMargins", &"MarginContainer")
	for side: StringName in [&"margin_left", &"margin_right"]:
		theme.set_constant(side, &"GitLogBarMargins", 12)
	for side: StringName in [&"margin_top", &"margin_bottom"]:
		theme.set_constant(side, &"GitLogBarMargins", 8)
	_variation(theme, &"GitLogBar", &"HBoxContainer")
	theme.set_constant(&"separation", &"GitLogBar", 8)
	_variation(theme, &"GitLogDetails", &"PanelContainer")
	theme.set_stylebox(&"panel", &"GitLogDetails", _box(p.surface, 0, Vector4(16, 12, 12, 12)))
	_variation(theme, &"GitLogDetailsBody", &"VBoxContainer")
	theme.set_constant(&"separation", &"GitLogDetailsBody", 6)
	_variation(theme, &"GitLogDetailsHead", &"HBoxContainer")
	theme.set_constant(&"separation", &"GitLogDetailsHead", 8)
	_variation(theme, &"GitLogError", &"Label")
	theme.set_color(&"font_color", &"GitLogError", p.error)
	_variation(theme, &"GitLogText", &"RichTextLabel")
	theme.set_color(&"default_color", &"GitLogText", p.text)
	theme.set_constant(&"line_separation", &"GitLogText", 3)


static func _add_history(theme: Theme, p: Palette) -> void:
	theme.set_color(&"selection_color", &"VirtualList", p.selected_focus)
	theme.set_color(&"cursor_color", &"VirtualList", Color(p.accent, 0.9))
	theme.set_constant(&"row_height", &"VirtualList", 24)
	# Middle-click autoscroll: no scrolling within `dead_zone` px of the click,
	# then `speed_percent` / 100 × (distance past it)^1.5 px/s, at most `max_speed`.
	theme.set_constant(&"dead_zone", &"AutoScroll", 8)
	theme.set_constant(&"speed_percent", &"AutoScroll", 170)
	theme.set_constant(&"max_speed", &"AutoScroll", 6000)
	for i: int in p.lanes.size():
		theme.set_color(StringName("lane_%d" % i), &"GraphView", p.lanes[i])
	theme.set_color(&"node_outline", &"GraphView", p.background)
	theme.set_constant(&"lane_width", &"GraphView", 14)
	theme.set_constant(&"line_width", &"GraphView", 2)
	theme.set_constant(&"node_radius", &"GraphView", 4)
	# Dash length of an edge that skips commits hidden by only-matches.
	theme.set_constant(&"gap_dash", &"GraphView", 3)
	# The lane that lanes past Settings' Graph lanes fold into: grey, faded, dashed.
	theme.set_color(&"overflow", &"GraphView", Color(p.text_muted, 0.6))
	# MergeSketch: a strategy's result in its hover card (lanes and nodes
	# from GraphView), the result's new commits as rings in the accent.
	theme.set_constant(&"step", &"MergeSketch", 18)
	theme.set_constant(&"lane_gap", &"MergeSketch", 22)
	theme.set_constant(&"label_gap", &"MergeSketch", 6)
	theme.set_constant(&"dim_percent", &"MergeSketch", 40)
	theme.set_color(&"result_color", &"MergeSketch", p.accent)
	theme.set_color(&"label_color", &"MergeSketch", p.text_muted)
	theme.set_color(&"background_color", &"MergeSketch", p.raised)
	theme.set_font_size(&"font_size", &"MergeSketch", 12)
	theme.set_color(&"subject_color", &"CommitList", p.text)
	# Dragging commits and labels: the bar in a gap, the outline around a row
	# or label, the card at the pointer with what the drop does.
	theme.set_color(&"drop_color", &"HistoryDrag", p.accent)
	theme.set_constant(&"drop_width", &"HistoryDrag", 2)
	theme.set_stylebox(&"target", &"HistoryDrag", _box(Color(p.accent, 0.12), 4, Vector4.ZERO, p.accent, 2))
	theme.set_constant(&"icon_size", &"HistoryDrag", 16)
	theme.set_constant(&"card_offset", &"HistoryDrag", 14)
	theme.set_constant(&"scroll_edge", &"HistoryDrag", 28)
	_variation(theme, &"HistoryDragCard", &"PanelContainer")
	theme.set_stylebox(&"panel", &"HistoryDragCard", _box(p.raised, 6, Vector4(10, 6, 12, 7), p.border, 1))
	_variation(theme, &"HistoryDragLines", &"VBoxContainer")
	theme.set_constant(&"separation", &"HistoryDragLines", 2)
	for entry: Array in [[&"HistoryDragHint", p.accent_text], [&"HistoryDragBlocked", p.error],
			[&"HistoryDragIdle", p.text_muted]]:
		_variation(theme, entry[0], &"Label")
		theme.set_color(&"font_color", entry[0], entry[1])
	# History search: rows it does not match fade, the query is highlighted
	theme.set_color(&"dim_subject_color", &"CommitList", Color(p.text, 0.4))
	theme.set_color(&"dim_node_color", &"CommitList", Color(1, 1, 1, 0.35))
	theme.set_color(&"match_color", &"CommitList", Color(p.modified, 0.4))
	theme.set_constant(&"padding", &"CommitList", 8)
	theme.set_constant(&"label_gap", &"CommitList", 4)
	theme.set_constant(&"outgoing_icon_size", &"CommitList", 14)
	theme.set_color(&"outgoing_color", &"CommitList", p.accent)
	# Two-line rows: the subject, then avatars and "Author +N · when".
	theme.set_constant(&"two_line_row_height", &"CommitList", 50)
	theme.set_constant(&"line_gap", &"CommitList", 3)
	theme.set_font_size(&"meta_font_size", &"CommitList", 12)
	theme.set_color(&"meta_color", &"CommitList", p.text_muted)
	theme.set_color(&"divider_color", &"CommitList", Color(p.border, 0.7))
	theme.set_constant(&"avatar_size", &"CommitList", 20)
	theme.set_constant(&"avatar_overlap", &"CommitList", 4)
	theme.set_constant(&"avatar_gap", &"CommitList", 6)
	# Compact rows: the author's avatar on the right, after the ref icons.
	theme.set_constant(&"compact_avatar_size", &"CommitList", 18)
	# Compare's Include pill on the left side's section (outlined off, filled on)
	var pill: Vector4 = Vector4(7, 1, 7, 1)
	theme.set_stylebox(&"include_off", &"CommitList", _box(Color.TRANSPARENT, 8, pill, p.border, 1))
	theme.set_stylebox(&"include_off_hover", &"CommitList", _box(p.hover, 8, pill, p.border, 1))
	theme.set_stylebox(&"include_on", &"CommitList", _box(Color(p.accent, 0.3), 8, pill, Color(p.accent, 0.6), 1))
	theme.set_stylebox(&"include_on_hover", &"CommitList", _box(Color(p.accent, 0.4), 8, pill, Color(p.accent, 0.8), 1))
	theme.set_color(&"include_color", &"CommitList", p.text_muted)
	theme.set_color(&"include_on_color", &"CommitList", p.text)
	theme.set_font_size(&"include_font_size", &"CommitList", 11)
	_add_avatars(theme, p)
	_add_ref_chips(theme, p)
	_add_commit_details(theme, p)


## Ref chips (`RefChip`): branches square-cornered, tags round pills,
## each with its icon; a remote branch's "origin/" in a lighter ink.
static func _add_ref_chips(theme: Theme, p: Palette) -> void:
	theme.set_font_size(&"font_size", &"RefChip", 12)
	theme.set_color(&"text_color", &"RefChip", DARK_TEXT)
	theme.set_color(&"prefix_color", &"RefChip", Color(DARK_TEXT, 0.65))
	# A search's text in a chip's name: the list's match colour vanishes on a
	# tag's amber, so a band of the chip's own text colour.
	theme.set_color(&"match_color", &"RefChip", Color(DARK_TEXT, 0.3))
	theme.set_constant(&"icon_size", &"RefChip", 12)
	theme.set_constant(&"icon_gap", &"RefChip", 3)
	theme.set_constant(&"max_width", &"RefChip", 160)
	for entry: Array in [[&"head", p.label_head], [&"branch", p.label_branch], [&"remote", p.label_remote]]:
		theme.set_stylebox(StringName("chip_%s" % entry[0]), &"RefChip", _box(entry[1], 3, Vector4(5, 1, 6, 1)))
	theme.set_stylebox(&"chip_tag", &"RefChip", _box(p.label_tag, 9, Vector4(6, 1, 8, 1)))


## Avatars without a picture: initials on one of these colours, chosen
## from the email (`AvatarPainter`). Muted mid tones with light text in the
## dark theme, pale ones with dark text in the light theme, so they read on
## the lists and the selection without competing with the graph lanes.
static func _add_avatars(theme: Theme, p: Palette) -> void:
	const HUES: Array[float] = [0.02, 0.08, 0.15, 0.30, 0.45, 0.55, 0.66, 0.76, 0.86, 0.94]
	theme.set_constant(&"colors", &"Avatar", HUES.size())
	for i: int in HUES.size():
		var fill: Color = Color.from_ok_hsl(HUES[i], 0.65, 0.76) if p.light 				else Color.from_ok_hsl(HUES[i], 0.42, 0.42)
		var text: Color = Color.from_ok_hsl(HUES[i], 0.70, 0.28) if p.light 				else Color.from_ok_hsl(HUES[i], 0.30, 0.94)
		theme.set_color(StringName("color_%d" % i), &"Avatar", fill)
		theme.set_color(StringName("text_%d" % i), &"Avatar", text)
	# Around avatars that overlap: the list's background.
	theme.set_color(&"ring_color", &"Avatar", p.background)


## The commit details, from most to least prominent: the summary, who and
## when, the hashes, then the message.
static func _add_commit_details(theme: Theme, p: Palette) -> void:
	_variation(theme, &"DetailsInfo", &"VBoxContainer")
	theme.set_constant(&"separation", &"DetailsInfo", 8)
	# Not `CommitSummary`: that is the commit box's field, whose boxes would
	# draw around this label too.
	_variation(theme, &"DetailsSummary", &"RichTextLabel")
	theme.set_font(&"normal_font", &"DetailsSummary", bold_font())
	theme.set_font_size(&"normal_font_size", &"DetailsSummary", 17)
	_variation(theme, &"DetailsRow", &"HFlowContainer")
	theme.set_constant(&"h_separation", &"DetailsRow", 18)
	theme.set_constant(&"v_separation", &"DetailsRow", 4)
	_variation(theme, &"DetailsGroup", &"HBoxContainer")
	theme.set_constant(&"separation", &"DetailsGroup", 6)
	# The people: a card each, avatar beside name (and role) over email.
	_variation(theme, &"DetailsPeople", &"HFlowContainer")
	theme.set_constant(&"h_separation", &"DetailsPeople", 20)
	theme.set_constant(&"v_separation", &"DetailsPeople", 8)
	_variation(theme, &"DetailsPerson", &"HBoxContainer")
	theme.set_constant(&"separation", &"DetailsPerson", 8)
	_variation(theme, &"DetailsPersonLines", &"VBoxContainer")
	theme.set_constant(&"separation", &"DetailsPersonLines", 0)
	_variation(theme, &"DetailsRole", &"Label")
	theme.set_color(&"font_color", &"DetailsRole", p.text_muted)
	theme.set_font_size(&"font_size", &"DetailsRole", 12)
	theme.set_constant(&"avatar_size", &"CommitDetails", 30)
	_variation(theme, &"DetailsRefs", &"HFlowContainer")
	theme.set_constant(&"h_separation", &"DetailsRefs", 4)
	theme.set_constant(&"v_separation", &"DetailsRefs", 4)
	_variation(theme, &"DetailsName", &"Label")
	theme.set_font(&"font", &"DetailsName", bold_font())
	_variation(theme, &"DetailsMeta", &"Label")
	theme.set_color(&"font_color", &"DetailsMeta", p.text_muted)
	theme.set_font_size(&"font_size", &"DetailsMeta", 13)
	_variation(theme, &"DetailsHash", &"Label")
	theme.set_font(&"font", &"DetailsHash", mono_font())
	theme.set_font_size(&"font_size", &"DetailsHash", 13)
	theme.set_color(&"font_color", &"DetailsHash", p.text_muted)
	_variation(theme, &"DetailsParentLink", &"LinkButton")
	theme.set_font(&"font", &"DetailsParentLink", mono_font())
	theme.set_font_size(&"font_size", &"DetailsParentLink", 13)
	theme.set_color(&"font_color", &"DetailsParentLink", p.text_muted)
	theme.set_stylebox(&"focus", &"DetailsParentLink", theme.get_stylebox(&"focus", &"Button"))
	_variation(theme, &"DetailsIconButton", &"ToolbarButton")
	var small: Vector4 = Vector4(3, 2, 3, 2)
	theme.set_stylebox(&"normal", &"DetailsIconButton", _box(Color.TRANSPARENT, 4, small))
	theme.set_stylebox(&"hover", &"DetailsIconButton", _box(p.hover, 4, small))
	theme.set_stylebox(&"pressed", &"DetailsIconButton", _box(Color(p.accent, 0.25), 4, small))
	theme.set_stylebox(&"hover_pressed", &"DetailsIconButton", _box(Color(p.accent, 0.35), 4, small))
	_variation(theme, &"CommitBody", &"RichTextLabel")
	theme.set_font_size(&"normal_font_size", &"CommitBody", 14)
	theme.set_constant(&"line_separation", &"CommitBody", 2)
	# The message's trailers, muted under its text (the keys dimmer).
	theme.set_color(&"trailer_color", &"CommitDetails", p.text_muted)
	theme.set_color(&"trailer_key_color", &"CommitDetails", Color(p.text_muted, 0.7))
	# Links in the summary and the message (as the Markdown preview's).
	theme.set_color(&"link_color", &"CommitDetails", p.accent_text)
	# A cut message's "…" and the space before its "+N lines" chip
	_variation(theme, &"CommitBodyDots", &"Label")
	theme.set_font_size(&"font_size", &"CommitBodyDots", 14)
	theme.set_constant(&"cut_gap", &"CommitBody", 8)
	# Rewording in place: an outline around the summary or message under the
	# mouse, then fields drawn around the same text (no margins inside, so
	# the text stays where it was).
	var hover: StyleBoxFlat = _box(Color.TRANSPARENT, 4, Vector4.ZERO, p.border, 1)
	hover.expand_margin_left = 6
	hover.expand_margin_right = 6
	hover.expand_margin_top = 3
	hover.expand_margin_bottom = 3
	theme.set_stylebox(&"edit_hover", &"CommitDetails", hover)
	var edit: StyleBoxFlat = _box(p.raised, 4, Vector4.ZERO, p.accent, 1)
	edit.expand_margin_left = 6
	edit.expand_margin_right = 6
	edit.expand_margin_top = 3
	edit.expand_margin_bottom = 3
	for type: StringName in [&"DetailsSummaryEdit", &"DetailsBodyEdit"]:
		_variation(theme, type, &"TextEdit")
		theme.set_stylebox(&"normal", type, edit)
		theme.set_stylebox(&"focus", type, edit)
	theme.set_font(&"font", &"DetailsSummaryEdit", bold_font())
	theme.set_font_size(&"font_size", &"DetailsSummaryEdit", 17)
	theme.set_font_size(&"font_size", &"DetailsBodyEdit", 14)
	theme.set_constant(&"line_spacing", &"DetailsBodyEdit", 2)
	# Icons beside the details are dimmed with their text.
	theme.set_color(&"icon_tint", &"CommitDetails", Color(1, 1, 1, 0.65))
	theme.set_constant(&"icon_size", &"CommitDetails", 14)
	# Defaults of the two splits; the user's sizes are saved per repository.
	theme.set_constant(&"details_height", &"CommitDetails", 200)
	theme.set_constant(&"files_width", &"CommitDetails", 300)
	theme.set_constant(&"min_files_width", &"CommitDetails", 180)


static func _add_changes(theme: Theme, p: Palette) -> void:
	_variation(theme, &"DiffHeader", &"PanelContainer")
	theme.set_stylebox(&"panel", &"DiffHeader", _box(p.background, 0, Vector4(8, 4, 8, 4)))
	_variation(theme, &"DiffHeaderRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"DiffHeaderRow", 6)
	theme.set_constant(&"layout_gap", &"DiffHeader", 10)
	# Same pixels after an image's sizes: a quiet grey pill.
	_variation(theme, &"SamePixelsChip", &"Label")
	theme.set_color(&"font_color", &"SamePixelsChip", p.text)
	theme.set_stylebox(&"normal", &"SamePixelsChip", _box(Color(p.text, 0.08), 9, Vector4(8, 1, 8, 1)))
	theme.set_font_size(&"font_size", &"SamePixelsChip", 12)
	# Line counts in the git colours: `+12 −3`
	for entry: Array in [[&"StatAdded", p.added], [&"StatRemoved", p.removed]]:
		_variation(theme, entry[0], &"Label")
		theme.set_color(&"font_color", entry[0], entry[1])
	# A group's or a folder's files in place of a diff (`FilesPage`)
	theme.set_color(&"hover_color", &"FilesPage", p.hovered)
	theme.set_color(&"added_color", &"FilesPage", p.added)
	theme.set_color(&"removed_color", &"FilesPage", p.removed)
	theme.set_constant(&"column_gap", &"FilesPage", 10)
	_variation(theme, &"StatRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"StatRow", 4)
	# Between a diff header's line, word and character counts
	_variation(theme, &"CountDivider", &"VSeparator")
	theme.set_constant(&"separation", &"CountDivider", 9)
	var count_divider: StyleBoxLine = StyleBoxLine.new()
	count_divider.color = p.border
	count_divider.vertical = true
	count_divider.grow_begin = -4.0
	count_divider.grow_end = -4.0
	theme.set_stylebox(&"separator", &"CountDivider", count_divider)
	theme.set_constant(&"files_width", &"ChangesView", 360)
	theme.set_constant(&"separation", &"ChangesView", 6)
	theme.set_constant(&"body_height", &"CommitBox", 96)
	theme.set_constant(&"output_height", &"CommitBox", 120)
	# The summary's character count past 50 (muted) and 72 (warning), inside
	# the field's right edge; the field leaves room for it while it shows.
	var count_room: int = 30
	theme.set_constant(&"count_room", &"CommitBox", count_room)
	# Who commits sits at the summary's left edge: an avatar button (inset
	# from the field's border, the avatar `avatar_size` across) and a divider;
	# the text starts after `identity_room`.
	var identity_room: int = 32
	theme.set_constant(&"identity_room", &"CommitBox", identity_room)
	theme.set_constant(&"identity_inset", &"CommitBox", 2)
	theme.set_constant(&"avatar_size", &"CommitBox", 20)
	_variation(theme, &"CommitSummary", &"LineEdit")
	_variation(theme, &"CommitSummaryCounted", &"CommitSummary")
	for state: StringName in [&"normal", &"focus", &"read_only"]:
		var summary: StyleBox = theme.get_stylebox(state, &"LineEdit").duplicate() as StyleBox
		summary.content_margin_left += identity_room
		theme.set_stylebox(state, &"CommitSummary", summary)
		var counted: StyleBox = summary.duplicate() as StyleBox
		counted.content_margin_right += count_room
		theme.set_stylebox(state, &"CommitSummaryCounted", counted)
	# The fields while the Ungrouped chip is picked: dimmer than read-only,
	# flat, and never focused (CommitBox makes them unfocusable).
	var greyed: StyleBoxFlat = theme.get_stylebox(&"read_only", &"LineEdit").duplicate() as StyleBoxFlat
	greyed.bg_color = Color(p.raised, 0.25)
	greyed.border_color = Color(p.border, 0.5)
	_variation(theme, &"CommitBodyGreyed", &"TextEdit")
	theme.set_stylebox(&"read_only", &"CommitBodyGreyed", greyed)
	theme.set_color(&"font_readonly_color", &"CommitBodyGreyed", Color(p.text_muted, 0.6))
	theme.set_color(&"font_placeholder_color", &"CommitBodyGreyed", Color(p.text_muted, 0.4))
	var greyed_summary: StyleBoxFlat = greyed.duplicate() as StyleBoxFlat
	greyed_summary.content_margin_left += identity_room
	_variation(theme, &"CommitSummaryGreyed", &"CommitSummary")
	theme.set_stylebox(&"read_only", &"CommitSummaryGreyed", greyed_summary)
	theme.set_color(&"font_uneditable_color", &"CommitSummaryGreyed", Color(p.text_muted, 0.6))
	theme.set_color(&"font_placeholder_color", &"CommitSummaryGreyed", Color(p.text_muted, 0.4))
	_variation(theme, &"CommitSummaryCount", &"Label")
	theme.set_color(&"font_color", &"CommitSummaryCount", p.text_muted)
	theme.set_font_size(&"font_size", &"CommitSummaryCount", 11)
	_variation(theme, &"CommitSummaryCountLong", &"CommitSummaryCount")
	theme.set_color(&"font_color", &"CommitSummaryCountLong", p.modified)
	theme.set_font_size(&"font_size", &"CommitSummaryCountLong", 11)
	theme.set_color(&"path_color", &"ChangeList", p.text)
	theme.set_color(&"dir_color", &"ChangeList", p.text_muted)
	for entry: Array in [[&"added", p.added], [&"modified", p.modified], [&"deleted", p.removed],
			[&"renamed", p.renamed], [&"untracked", p.added], [&"conflict", p.error]]:
		theme.set_color(StringName("%s_color" % entry[0]), &"ChangeList", entry[1])
	theme.set_color(&"resolved_color", &"ChangeList", p.added)
	theme.set_color(&"divider_color", &"ChangeList", p.border)
	theme.set_color(&"ignored_color", &"ChangeList", Color(p.text_muted, 0.75))
	theme.set_constant(&"padding", &"ChangeList", 8)
	theme.set_constant(&"code_width", &"ChangeList", 22)
	theme.set_constant(&"icon_size", &"ChangeList", 14)
	# File lists as a tree: each level's indent and the guide line under the
	# arrow of the folder above.
	theme.set_constant(&"indent", &"ChangeList", 16)
	theme.set_color(&"guide_color", &"ChangeList", Color(p.border, 0.7))
	# The `EOL` chip of a file whose only changes are line endings.
	theme.set_color(&"chip_color", &"ChangeList", p.text_muted)
	theme.set_color(&"chip_bg", &"ChangeList", Color(p.text_muted, 0.16))
	theme.set_font_size(&"chip_font_size", &"ChangeList", 10)
	theme.set_constant(&"chip_radius", &"ChangeList", 3)
	# The dot of a file with unsaved edits (its row and the diff's header).
	theme.set_color(&"unsaved_color", &"ChangeList", p.accent)
	# Search's results: file headers like the file lists' rows, then the
	# matching lines in the diff's font, their matches tinted as History's.
	theme.set_color(&"path_color", &"SearchResults", p.text)
	theme.set_color(&"dir_color", &"SearchResults", p.text_muted)
	theme.set_color(&"count_color", &"SearchResults", p.text_muted)
	theme.set_color(&"arrow_color", &"SearchResults", p.text_muted)
	theme.set_color(&"number_color", &"SearchResults", p.text_muted)
	theme.set_color(&"text_color", &"SearchResults", p.text)
	# Context lines around the matches, and the line between their groups.
	theme.set_color(&"context_color", &"SearchResults", p.text_muted)
	theme.set_color(&"context_number_color", &"SearchResults", Color(p.text_muted, 0.6))
	theme.set_color(&"gap_color", &"SearchResults", Color(p.text_muted, 0.35))
	theme.set_color(&"match_bg", &"SearchResults", Color(p.modified, 0.4))
	# With the replace row open: each match struck through on the removed
	# colour, its replacement after it on the added one (the preview too),
	# and the hovered row's Replace button.
	theme.set_color(&"replace_old_bg", &"SearchResults", Color(p.removed, 0.3))
	theme.set_color(&"replace_new_bg", &"SearchResults", Color(p.added, 0.3))
	# The selected match's line in the preview while Find in file's matches
	# are the tinted ones.
	theme.set_color(&"result_line_bg", &"SearchResults", Color(p.text, 0.07))
	theme.set_color(&"strike_color", &"SearchResults", Color(p.text, 0.8))
	theme.set_color(&"button_color", &"SearchResults", p.text)
	theme.set_color(&"button_hover_bg", &"SearchResults", Color(p.text, 0.12))
	theme.set_constant(&"button_size", &"SearchResults", 16)
	theme.set_font_size(&"font_size", &"SearchResults", 12)
	theme.set_constant(&"padding", &"SearchResults", 8)
	theme.set_constant(&"indent", &"SearchResults", 6)
	theme.set_constant(&"gap", &"SearchResults", 6)
	theme.set_constant(&"icon_size", &"SearchResults", 12)
	theme.set_constant(&"number_chars", &"SearchResults", 4)
	# The commit chip before Search's field, and the note under capped results.
	_variation(theme, &"SearchFieldRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"SearchFieldRow", 6)
	_variation(theme, &"SearchCapped", &"Label")
	theme.set_color(&"font_color", &"SearchCapped", p.modified)
	theme.set_font_size(&"font_size", &"SearchCapped", 12)
	theme.set_stylebox(&"normal", &"SearchCapped", _box(Color(p.modified, 0.1), 0, Vector4(10, 5, 10, 5)))
	# The image viewer: a checkerboard behind transparent pixels, each
	# image's outline, the swipe divider and the difference highlight.
	var checker_light: Color = p.background.lerp(Color.WHITE, 0.12 if p.light else 0.06)
	var checker_dark: Color = p.background.lerp(Color.BLACK, 0.06 if p.light else 0.12)
	theme.set_color(&"checker_light", &"ImageDiff", checker_light)
	theme.set_color(&"checker_dark", &"ImageDiff", checker_dark)
	theme.set_color(&"outline_color", &"ImageDiff", p.border)
	theme.set_color(&"divider_color", &"ImageDiff", p.accent)
	theme.set_color(&"changed_color", &"ImageDiff", Color(1.0, 0.2, 0.75) if not p.light else Color(0.85, 0.0, 0.55))
	theme.set_color(&"caption_color", &"ImageDiff", p.text_muted)
	theme.set_color(&"message_color", &"ImageDiff", p.text_muted)
	theme.set_constant(&"checker_size", &"ImageDiff", 8)
	theme.set_constant(&"margin", &"ImageDiff", 12)
	theme.set_constant(&"gap", &"ImageDiff", 12)
	theme.set_constant(&"handle_size", &"ImageDiff", 14)
	theme.set_constant(&"card_preview_height", &"ImageDiff", 200)
	# The find bar floating over a diff's top-right corner.
	_variation(theme, &"DiffFindBar", &"PanelContainer")
	var find_bar: StyleBoxFlat = _box(p.surface, 6, Vector4(4, 4, 4, 4), p.border, 1)
	find_bar.shadow_color = Color(0, 0, 0, 0.25)
	find_bar.shadow_size = 6
	find_bar.shadow_offset = Vector2(0, 2)
	theme.set_stylebox(&"panel", &"DiffFindBar", find_bar)
	theme.set_constant(&"width", &"DiffFindBar", 340)
	theme.set_constant(&"margin", &"DiffFindBar", 8)
	# Behind the zoom bar's buttons, which float over the image.
	_variation(theme, &"ImageZoomBar", &"PanelContainer")
	theme.set_stylebox(&"panel", &"ImageZoomBar", _box(p.background, 4))
	# Diff backgrounds are the git colours blended into the background, so they
	# follow both themes.
	theme.set_font(&"font", &"DiffView", mono_font())
	theme.set_font_size(&"font_size", &"DiffView", 13)
	theme.set_color(&"text_color", &"DiffView", p.text)
	# Under the rows (not drawn by the view): what text is made readable on
	theme.set_color(&"background", &"DiffView", p.background)
	theme.set_color(&"line_number_color", &"DiffView", p.text_muted)
	theme.set_color(&"hunk_color", &"DiffView", p.text_muted)
	theme.set_color(&"hunk_bg", &"DiffView", p.background.blend(Color(p.accent, 0.1)))
	theme.set_color(&"added_bg", &"DiffView", p.background.blend(Color(p.added, 0.16)))
	theme.set_color(&"removed_bg", &"DiffView", p.background.blend(Color(p.removed, 0.16)))
	var word_tint: float = word_tint_percent / 100.0
	theme.set_color(&"added_hl_bg", &"DiffView", p.background.blend(Color(p.added, word_tint)))
	theme.set_color(&"removed_hl_bg", &"DiffView", p.background.blend(Color(p.removed, word_tint)))
	theme.set_color(&"moved_bg", &"DiffView", p.background.blend(Color(p.moved, 0.16)))
	theme.set_color(&"moved_hl_bg", &"DiffView", p.background.blend(Color(p.moved, word_tint)))
	# Search matches (Search's preview), opaque so the text is made readable on
	# them; the selected match's line stronger.
	theme.set_color(&"match_bg", &"DiffView", p.background.blend(Color(p.modified, 0.3)))
	theme.set_color(&"match_current_bg", &"DiffView", p.background.blend(Color(p.modified, 0.62)))
	# Find in file's matches, the same; the current one stronger still.
	theme.set_color(&"find_bg", &"DiffView", p.background.blend(Color(p.modified, 0.32)))
	theme.set_color(&"find_current_bg", &"DiffView", p.background.blend(Color(p.modified, 0.7)))
	theme.set_color(&"added_mark", &"DiffView", p.added)
	theme.set_color(&"removed_mark", &"DiffView", p.removed)
	theme.set_color(&"moved_mark", &"DiffView", p.moved)
	# The Files view's change marks: their lane (the space before the line
	# numbers is part of it), a mark and one under the mouse
	theme.set_color(&"changed_mark", &"DiffView", p.modified)
	theme.set_constant(&"change_lane", &"DiffView", 12)
	theme.set_constant(&"change_mark", &"DiffView", 3)
	theme.set_constant(&"change_mark_hot", &"DiffView", 7)
	theme.set_color(&"gutter_bg", &"DiffView", p.surface)
	theme.set_color(&"empty_bg", &"DiffView", p.surface)
	for kind_name: String in p.syntax:
		theme.set_color(syntax_color_name(kind_name), &"DiffView", p.syntax[kind_name])
	theme.set_color(&"message_color", &"DiffView", p.text_muted)
	theme.set_color(&"selection_bg", &"DiffView", Color(p.accent, 0.35))
	theme.set_color(&"caret_color", &"DiffView", p.text)
	theme.set_color(&"expander_color", &"DiffView", p.text_muted)
	theme.set_color(&"expander_hover_color", &"DiffView", p.text)
	theme.set_color(&"expander_hover_bg", &"DiffView", p.hover)
	# Conflict blocks (the resolver): ours and theirs in their own colours (not
	# the diff's red and green), the base between them, block buttons
	theme.set_color(&"ours_bg", &"DiffView", p.background.blend(Color(p.ours, 0.16)))
	theme.set_color(&"theirs_bg", &"DiffView", p.background.blend(Color(p.theirs, 0.14)))
	theme.set_color(&"ours_mark", &"DiffView", p.ours)
	theme.set_color(&"theirs_mark", &"DiffView", p.theirs)
	theme.set_color(&"base_bg", &"DiffView", p.background.blend(Color(p.text_muted, 0.12)))
	theme.set_color(&"base_mark", &"DiffView", p.text_muted)
	theme.set_color(&"block_header_bg", &"DiffView", p.surface)
	theme.set_color(&"block_header_color", &"DiffView", p.text_muted)
	theme.set_color(&"block_icon_color", &"DiffView", p.error)
	theme.set_color(&"choice_flash", &"DiffView", Color(p.added, 0.3))
	theme.set_color(&"block_button_bg", &"DiffView", p.raised)
	theme.set_color(&"block_button_hover_bg", &"DiffView", p.hover)
	theme.set_color(&"block_button_color", &"DiffView", p.text)
	theme.set_font_size(&"header_font_size", &"DiffView", 13)
	# A conflict without blocks: its icon and the binary sides' sizes
	theme.set_constant(&"card_icon_size", &"DiffView", 32)
	_variation(theme, &"ConflictCardTable", &"GridContainer")
	theme.set_constant(&"h_separation", &"ConflictCardTable", 8)
	theme.set_constant(&"v_separation", &"ConflictCardTable", 2)
	theme.set_constant(&"row_height", &"DiffView", 20)
	theme.set_constant(&"padding", &"DiffView", 8)
	# All files mode (DiffStream): each card's header a tinted band with a
	# divider, level with the file list's header; its chevron flat; group
	# rows banded like the list's; bodies without lines at a fixed height.
	_variation(theme, &"CardHeader", &"PanelContainer")
	# No margin above or below: the card sets the band's height (ListHeader's)
	# and centres its row in it.
	var card_header: StyleBoxFlat = _box(p.surface, 0, Vector4(8, 0, 8, 0))
	card_header.border_color = p.border
	card_header.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"CardHeader", card_header)
	# Collapsed: the same box without the line under it (the next header's
	# top line separates them), so its row stays where it was.
	_variation(theme, &"CardHeaderCollapsed", &"PanelContainer")
	var collapsed_header: StyleBoxFlat = card_header.duplicate() as StyleBoxFlat
	collapsed_header.border_color = p.surface
	theme.set_stylebox(&"panel", &"CardHeaderCollapsed", collapsed_header)
	_variation(theme, &"CardChevron", &"Button")
	var chevron: Vector4 = Vector4(2, 2, 2, 2)
	theme.set_stylebox(&"normal", &"CardChevron", _box(Color.TRANSPARENT, 4, chevron))
	theme.set_stylebox(&"hover", &"CardChevron", _box(p.hover, 4, chevron))
	theme.set_stylebox(&"pressed", &"CardChevron", _box(p.hover, 4, chevron))
	theme.set_stylebox(&"hover_pressed", &"CardChevron", _box(p.hover, 4, chevron))
	theme.set_color(&"icon_normal_color", &"CardChevron", p.text_muted)
	theme.set_color(&"icon_hover_color", &"CardChevron", p.text)
	theme.set_color(&"icon_pressed_color", &"CardChevron", p.text)
	theme.set_constant(&"message_height", &"DiffStream", 120)
	theme.set_constant(&"image_min_height", &"DiffStream", 200)
	theme.set_color(&"group_bg", &"DiffStream", p.surface)
	# The line between files, on each header's and group row's top edge.
	theme.set_color(&"separator_color", &"DiffStream", p.border)
	# Marks over a whole list beside its scroll bar (History's search hits):
	# the selected one stronger and taller
	theme.set_color(&"background", &"MarkStrip", Color(p.text, 0.04))
	theme.set_color(&"mark_color", &"MarkStrip", Color(p.accent, 0.6))
	theme.set_color(&"current_color", &"MarkStrip", p.accent)
	theme.set_constant(&"width", &"MarkStrip", 6)
	theme.set_constant(&"min_mark", &"MarkStrip", 2)
	theme.set_constant(&"current_height", &"MarkStrip", 4)
	# How long a jump (a minimap click, the next change) eases, in ms
	theme.set_constant(&"ease_msec", &"DiffView", 120)
	# The diff's minimap: rows in stronger tints than the diff's, text
	# as faint blocks, a box for the visible rows and a strip of change marks
	theme.set_color(&"background", &"DiffMinimap", p.background)
	theme.set_color(&"border_color", &"DiffMinimap", p.border)
	theme.set_color(&"context_bg", &"DiffMinimap", Color.TRANSPARENT)
	theme.set_color(&"header_bg", &"DiffMinimap", Color(p.accent, 0.18))
	theme.set_color(&"added_bg", &"DiffMinimap", Color(p.added, 0.38))
	theme.set_color(&"removed_bg", &"DiffMinimap", Color(p.removed, 0.38))
	theme.set_color(&"ours_bg", &"DiffMinimap", Color(p.ours, 0.4))
	theme.set_color(&"theirs_bg", &"DiffMinimap", Color(p.theirs, 0.4))
	theme.set_color(&"base_bg", &"DiffMinimap", Color(p.text_muted, 0.25))
	theme.set_color(&"resolved_bg", &"DiffMinimap", Color(p.added, 0.3))
	theme.set_color(&"moved_bg", &"DiffMinimap", Color(p.moved, 0.38))
	theme.set_color(&"added_word", &"DiffMinimap", Color(p.added, word_tint))
	theme.set_color(&"removed_word", &"DiffMinimap", Color(p.removed, word_tint))
	theme.set_color(&"moved_word", &"DiffMinimap", Color(p.moved, word_tint))
	theme.set_color(&"text_color", &"DiffMinimap", Color(p.text, 0.45))
	for kind_name: String in p.syntax:
		var alpha: float = 0.6 if kind_name.begins_with("comment") else 0.75
		theme.set_color(syntax_color_name(kind_name), &"DiffMinimap", Color(p.syntax[kind_name], alpha))
	theme.set_color(&"divider_color", &"DiffMinimap", Color(p.text_muted, 0.7))
	theme.set_color(&"veil_color", &"DiffMinimap", Color(p.background, 0.6))
	theme.set_color(&"slider_color", &"DiffMinimap", Color(p.text, 0.16))
	theme.set_color(&"slider_hover_color", &"DiffMinimap", Color(p.text, 0.26))
	theme.set_color(&"strip_background", &"DiffMinimap", p.surface)
	theme.set_color(&"thumb_color", &"DiffMinimap", Color(p.text, 0.24))
	theme.set_color(&"thumb_hover_color", &"DiffMinimap", Color(p.text, 0.38))
	# Find in file's matches on the strip, over the changes; the current one taller.
	theme.set_color(&"find_color", &"DiffMinimap", Color(p.modified, 0.85))
	theme.set_color(&"find_current_color", &"DiffMinimap", p.text)
	theme.set_constant(&"find_mark", &"DiffMinimap", 2)
	theme.set_constant(&"find_current_mark", &"DiffMinimap", 4)
	theme.set_color(&"selection_color", &"DiffMinimap", Color(p.accent, 0.5))
	theme.set_color(&"added_mark", &"DiffMinimap", p.added)
	theme.set_color(&"removed_mark", &"DiffMinimap", p.removed)
	theme.set_color(&"moved_mark", &"DiffMinimap", p.moved)
	theme.set_color(&"changed_mark", &"DiffMinimap", p.modified)
	theme.set_color(&"conflict_mark", &"DiffMinimap", p.error)
	theme.set_color(&"resolved_mark", &"DiffMinimap", p.added)
	# Sizes: the whole column, its strip, the strip alone (minimap off or a
	# narrow diff), a row and a character, the diff width under which only the
	# strip shows, the strip's thumb and visible-rows shade, and how opaque
	# marks of lines left out of the commit are
	theme.set_constant(&"width", &"DiffMinimap", 100)
	theme.set_constant(&"strip_width", &"DiffMinimap", 6)
	theme.set_constant(&"strip_only_width", &"DiffMinimap", 12)
	theme.set_constant(&"row_height", &"DiffMinimap", 2)
	theme.set_constant(&"char_width", &"DiffMinimap", 1)
	theme.set_constant(&"narrow_width", &"DiffMinimap", 600)
	theme.set_constant(&"min_thumb", &"DiffMinimap", 20)
	theme.set_constant(&"min_shade", &"DiffMinimap", 4)
	theme.set_constant(&"left_out_percent", &"DiffMinimap", 40)
	# All files mode's strip (`StreamStrip`): the notch at each file's start,
	# its width, the room the notches keep left of the marks, and the least
	# gap between two notches
	theme.set_color(&"file_mark_color", &"DiffMinimap", p.text_muted)
	theme.set_constant(&"file_mark_width", &"DiffMinimap", 3)
	theme.set_constant(&"file_mark_height", &"DiffMinimap", 2)
	theme.set_constant(&"file_mark_room", &"DiffMinimap", 4)
	theme.set_constant(&"file_mark_gap", &"DiffMinimap", 4)


## The shell: menu strip, header buttons, worktree chips, the
## branch list, the operation banner, the busy overlay, toasts and panes.
static func _add_shell_p2(theme: Theme, p: Palette) -> void:
	_variation(theme, &"MenuStrip", &"PanelContainer")
	theme.set_stylebox(&"panel", &"MenuStrip", _box(p.background, 0, Vector4(4, 2, 4, 0)))
	# The menu strip as the window's title row (`TitleRow`, Windows): the
	# window buttons reach the top and right edges, so a maximized window's
	# corner pixel is on Close.
	_variation(theme, &"TitleStrip", &"PanelContainer")
	theme.set_stylebox(&"panel", &"TitleStrip", _box(p.background, 0, Vector4(4, 0, 0, 0)))
	# Its minimize, maximize and close buttons, as Windows 11 draws them
	# (`width` x `height` each); Close turns red under the mouse.
	var icon_grey: Color = LIGHT_ICON_GREY if p.light else DARK_ICON_GREY
	for type: StringName in [&"CaptionButton", &"CaptionCloseButton"]:
		_variation(theme, type, &"Button")
		theme.set_constant(&"width", type, 46)
		theme.set_constant(&"height", type, 32)
		theme.set_stylebox(&"normal", type, _box(Color.TRANSPARENT))
		theme.set_stylebox(&"disabled", type, _box(Color.TRANSPARENT))
		theme.set_stylebox(&"focus", type, StyleBoxEmpty.new())
	theme.set_stylebox(&"hover", &"CaptionButton", _box(p.hover))
	theme.set_stylebox(&"pressed", &"CaptionButton", _box(Color(p.text, 0.16)))
	theme.set_stylebox(&"hover_pressed", &"CaptionButton", _box(Color(p.text, 0.16)))
	var close_red: Color = Color("c42b1c")
	theme.set_stylebox(&"hover", &"CaptionCloseButton", _box(close_red))
	theme.set_stylebox(&"pressed", &"CaptionCloseButton", _box(close_red.lightened(0.12)))
	theme.set_stylebox(&"hover_pressed", &"CaptionCloseButton", _box(close_red.lightened(0.12)))
	# Its icon is white (`tintable_icon`): grey until the red shows.
	theme.set_color(&"icon_normal_color", &"CaptionCloseButton", icon_grey)
	theme.set_color(&"icon_focus_color", &"CaptionCloseButton", icon_grey)
	theme.set_color(&"icon_disabled_color", &"CaptionCloseButton", Color(icon_grey, 0.4))
	for color: StringName in [&"icon_hover_color", &"icon_pressed_color", &"icon_hover_pressed_color"]:
		theme.set_color(color, &"CaptionCloseButton", Color.WHITE)
	# How much the title row's menus and buttons keep while the app has no focus.
	theme.set_constant(&"unfocused_percent", &"TitleStrip", 55)
	_variation(theme, &"TitleRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"TitleRow", 0)
	# The status markers after a repo tab's, chip's or Home row's name
	# (StatusMarker, UX.md Status markers)
	theme.set_color(&"conflict_color", &"StatusMarker", p.error)
	theme.set_color(&"unsaved_color", &"StatusMarker", p.accent)
	theme.set_color(&"changes_color", &"StatusMarker", p.modified)
	theme.set_color(&"finished_color", &"StatusMarker", p.text_muted)
	theme.set_constant(&"size", &"StatusMarker", 12)
	# The worktree strip under the tabs, joined to the active tab like a toolbar
	_variation(theme, &"WorktreeStrip", &"PanelContainer")
	# Close to the view bar under it, which keeps the room below
	theme.set_stylebox(&"panel", &"WorktreeStrip", _box(p.surface, 0, Vector4(8, 6, 8, 2)))
	# The bar where a dragged chip would drop.
	theme.set_color(&"drop_color", &"WorktreeStrip", p.accent)
	_variation(theme, &"ChipRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"ChipRow", 2)
	# Chips that wrap (`ChipFlow`): the gaps between chips and between lines
	_variation(theme, &"ChipFlow", &"HFlowContainer")
	theme.set_constant(&"h_separation", &"ChipFlow", 2)
	theme.set_constant(&"v_separation", &"ChipFlow", 2)
	# The thin scroll bar of a `ChipFlow` past its lines: a grabber on no track
	_variation(theme, &"ThinVScrollBar", &"VScrollBar")
	var thin: Vector4 = Vector4(2, 0, 2, 0)
	theme.set_stylebox(&"scroll", &"ThinVScrollBar", _box(Color.TRANSPARENT, 2, thin))
	theme.set_stylebox(&"scroll_focus", &"ThinVScrollBar", _box(Color.TRANSPARENT, 2, thin))
	var grab: Vector4 = Vector4(2, 8, 2, 8)
	theme.set_stylebox(&"grabber", &"ThinVScrollBar", _box(Color(p.text, 0.3 * p.shade), 2, grab))
	theme.set_stylebox(&"grabber_highlight", &"ThinVScrollBar", _box(Color(p.text, 0.55 * p.shade), 2, grab))
	theme.set_stylebox(&"grabber_pressed", &"ThinVScrollBar", _box(Color(p.text_muted, 0.75), 2, grab))
	# Worktree chips: plain text with a hover background, the shown one filled
	var chip: Vector4 = Vector4(10, 4, 10, 4)
	for entry: Array in [[&"WorktreeChip", Color.TRANSPARENT], [&"WorktreeChipHover", p.hover],
			[&"WorktreeChipSelected", Color(p.accent, 0.25)]]:
		_variation(theme, entry[0], &"PanelContainer")
		theme.set_stylebox(&"panel", entry[0], _box(entry[1], 6, chip))
		theme.set_stylebox(&"focus", entry[0], _box(Color.TRANSPARENT, 6, Vector4.ZERO, p.accent, 2))
	theme.set_constant(&"max_width", &"WorktreeChip", 200)
	theme.set_constant(&"separation", &"WorktreeChip", 7)
	theme.set_constant(&"icon_size", &"WorktreeChip", 16)
	theme.set_font(&"temporary_font", &"WorktreeChip", italic_font())
	for entry: Array in [[&"WorktreeChipName", p.text_muted], [&"WorktreeChipNameSelected", p.text],
			[&"WorktreeChipNameMissing", Color(p.text_muted, 0.55)]]:
		_variation(theme, entry[0], &"Label")
		theme.set_color(&"font_color", entry[0], entry[1])
	# A chip's tooltip card: bold folder, branch, dim path, then status lines
	_variation(theme, &"WorktreeTooltip", &"VBoxContainer")
	theme.set_constant(&"separation", &"WorktreeTooltip", 4)
	theme.set_constant(&"icon_size", &"WorktreeTooltip", 16)
	theme.set_constant(&"path_width", &"WorktreeTooltip", 480)
	_variation(theme, &"WorktreeTooltipStatus", &"VBoxContainer")
	theme.set_constant(&"separation", &"WorktreeTooltipStatus", 2)
	_variation(theme, &"WorktreeTooltipTitle", &"TooltipLabel")
	theme.set_font(&"font", &"WorktreeTooltipTitle", bold_font())
	_variation(theme, &"WorktreeTooltipDim", &"TooltipLabel")
	theme.set_color(&"font_color", &"WorktreeTooltipDim", p.text_muted)
	# The button that starts the strip: a chip's corners and height
	_variation(theme, &"WorktreeListButton", &"Button")
	var list_button: Vector4 = Vector4(8, 3, 6, 3)
	theme.set_stylebox(&"normal", &"WorktreeListButton", _box(p.raised, 6, list_button, p.border, 1))
	theme.set_stylebox(&"hover", &"WorktreeListButton", _box(p.hover, 6, list_button, p.border, 1))
	theme.set_stylebox(&"pressed", &"WorktreeListButton", _box(Color(p.accent, 0.35), 6, list_button, p.accent, 1))
	theme.set_stylebox(&"hover_pressed", &"WorktreeListButton", _box(Color(p.accent, 0.35), 6, list_button, p.accent, 1))
	theme.set_stylebox(&"focus", &"WorktreeListButton", _box(Color.TRANSPARENT, 6, Vector4.ZERO, p.accent, 2))
	theme.set_constant(&"arrow_gap", &"WorktreeListButton", 2)
	# Branch and Sync: big raised buttons with room for a ▾ part
	_variation(theme, &"HeaderRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"HeaderRow", 8)
	_variation(theme, &"BigButton", &"Button")
	_variation(theme, &"BigMenuButton", &"BigButton")
	var big_arrow: float = ARROW_DOWN.get_width() + 2 * SPLIT_ARROW_PADDING
	for entry: Array in [[&"BigButton", Vector4(12, 7, 14, 7)], [&"BigMenuButton", Vector4(12, 7, 12 + big_arrow, 7)]]:
		var margins: Vector4 = entry[1]
		theme.set_stylebox(&"normal", entry[0], _box(p.raised, 6, margins, p.border, 1))
		theme.set_stylebox(&"hover", entry[0], _box(p.hover, 6, margins, p.border, 1))
		theme.set_stylebox(&"pressed", entry[0], _box(Color(p.accent, 0.35), 6, margins, p.accent, 1))
		theme.set_stylebox(&"hover_pressed", entry[0], _box(Color(p.accent, 0.35), 6, margins, p.accent, 1))
		theme.set_stylebox(&"disabled", entry[0], _box(Color(p.raised, 0.5), 6, margins, p.border, 1))
		theme.set_stylebox(&"focus", entry[0], _box(Color.TRANSPARENT, 6, Vector4.ZERO, p.accent, 1))
	# New worktree… beside Branch while the worktree strip is hidden: a big
	# button's box around an icon alone
	_variation(theme, &"BigIconButton", &"BigButton")
	var icon_only: Vector4 = Vector4(9, 7, 9, 7)
	theme.set_stylebox(&"normal", &"BigIconButton", _box(p.raised, 6, icon_only, p.border, 1))
	theme.set_stylebox(&"hover", &"BigIconButton", _box(p.hover, 6, icon_only, p.border, 1))
	theme.set_stylebox(&"pressed", &"BigIconButton", _box(Color(p.accent, 0.35), 6, icon_only, p.accent, 1))
	theme.set_stylebox(&"hover_pressed", &"BigIconButton", _box(Color(p.accent, 0.35), 6, icon_only, p.accent, 1))
	theme.set_stylebox(&"disabled", &"BigIconButton", _box(Color(p.raised, 0.5), 6, icon_only, p.border, 1))
	theme.set_font_size(&"font_size", &"BigButton", 15)
	# Leaves room for the view switch beside them in a narrow window
	theme.set_constant(&"max_width", &"BigButton", 320)
	theme.set_constant(&"h_separation", &"BigButton", 8)
	theme.set_constant(&"arrow_width", &"BigButton", ARROW_DOWN.get_width() + 2 * SPLIT_ARROW_PADDING)
	theme.set_color(&"separator_color", &"BigButton", p.border)
	theme.set_color(&"progress_color", &"BigButton", p.accent)
	# The Changes | History | Shelves tabs: one recessed track, the shown tab
	# raised in the accent, a divider before Branch and Sync
	theme.set_constant(&"separation", &"ViewSwitch", 2)
	_variation(theme, &"ViewTabs", &"PanelContainer")
	theme.set_stylebox(&"panel", &"ViewTabs", _box(p.background, 6, Vector4(3, 3, 3, 3), p.border, 1))
	_variation(theme, &"ViewTab", &"Button")
	var tab: Vector4 = Vector4(12, 4, 12, 4)
	theme.set_stylebox(&"normal", &"ViewTab", _box(Color.TRANSPARENT, 4, tab))
	theme.set_stylebox(&"hover", &"ViewTab", _box(p.hover, 4, tab))
	theme.set_stylebox(&"pressed", &"ViewTab", _box(Color(p.accent, 0.35), 4, tab, p.accent, 1))
	theme.set_stylebox(&"hover_pressed", &"ViewTab", _box(Color(p.accent, 0.4), 4, tab, p.accent, 1))
	# A choice that cannot be made now (the merge dialog's strategies)
	theme.set_stylebox(&"disabled", &"ViewTab", _box(Color.TRANSPARENT, 4, tab))
	theme.set_color(&"font_color", &"ViewTab", p.text_muted)
	theme.set_color(&"icon_normal_color", &"ViewTab", Color(1, 1, 1, 0.6))
	_variation(theme, &"HeaderDivider", &"VSeparator")
	theme.set_constant(&"separation", &"HeaderDivider", 17)
	var divider: StyleBoxLine = StyleBoxLine.new()
	divider.color = p.border
	divider.vertical = true
	divider.grow_begin = -4.0
	divider.grow_end = -4.0
	theme.set_stylebox(&"separator", &"HeaderDivider", divider)
	_variation(theme, &"SegmentButton", &"Button")
	var segment: Vector4 = Vector4(10, 4, 10, 4)
	theme.set_stylebox(&"normal", &"SegmentButton", _box(p.raised, 4, segment))
	theme.set_stylebox(&"hover", &"SegmentButton", _box(p.hover, 4, segment))
	theme.set_stylebox(&"pressed", &"SegmentButton", _box(Color(p.accent, 0.35), 4, segment))
	theme.set_stylebox(&"hover_pressed", &"SegmentButton", _box(Color(p.accent, 0.4), 4, segment))
	# The number of changes on the Changes button, in a pill
	_variation(theme, &"CountBadge", &"Label")
	theme.set_stylebox(&"normal", &"CountBadge", _box(Color(p.text, 0.16), 8, Vector4(6, 0, 6, 1)))
	theme.set_color(&"font_color", &"CountBadge", p.text)
	theme.set_font_size(&"font_size", &"CountBadge", 11)
	theme.set_constant(&"gap", &"CountBadge", 6)
	# A count to click ("+5 lines")
	_variation(theme, &"CountBadgeButton", &"Button")
	for state: Array in [[&"normal", 0.16], [&"hover", 0.28], [&"pressed", 0.36], [&"hover_pressed", 0.36]]:
		theme.set_stylebox(state[0], &"CountBadgeButton", _box(Color(p.text, state[1]), 8, Vector4(6, 0, 6, 1)))
	theme.set_font_size(&"font_size", &"CountBadgeButton", 11)
	# Its colour a status (the worktree list's button)
	for entry: Array in [[&"CountBadgeChanges", p.modified], [&"CountBadgeConflict", p.error]]:
		var tint: Color = entry[1]
		_variation(theme, entry[0], &"CountBadge")
		theme.set_stylebox(&"normal", entry[0], _box(tint, 8, Vector4(6, 0, 6, 1)))
		theme.set_color(&"font_color", entry[0], readable_text([tint], p.text))
	# Commits to push and to pull in pills (an arrow and the count): outgoing
	# in the accent, incoming in amber, wherever ahead/behind shows
	theme.set_font(&"font", &"SyncCounts", bold_font())
	theme.set_font_size(&"font_size", &"SyncCounts", 11)
	theme.set_constant(&"padding", &"SyncCounts", 4)
	theme.set_constant(&"padding_vertical", &"SyncCounts", 1)
	theme.set_constant(&"icon_separation", &"SyncCounts", 2)
	theme.set_constant(&"separation", &"SyncCounts", 4)
	theme.set_constant(&"button_gap", &"SyncCounts", 8)
	for entry: Array in [[&"ahead", p.accent_text, p.accent], [&"behind", p.incoming, p.incoming]]:
		theme.set_color(StringName(String(entry[0]) + "_color"), &"SyncCounts", entry[1])
		theme.set_stylebox(entry[0], &"SyncCounts", _box(Color(entry[2], 0.2), 8))
	# Icon-only joined buttons (the diff layout): one outline, rounded
	# outside; IconToggle is one on its own (the diff's whole-file switch).
	_variation(theme, &"IconSwitch", &"HBoxContainer")
	theme.set_constant(&"separation", &"IconSwitch", 0)
	var icon_segment: Vector4 = Vector4(7, 4, 7, 4)
	for entry: Array in [[&"IconSegmentFirst", "first"], [&"IconSegmentMiddle", "middle"],
			[&"IconSegmentLast", "last"], [&"IconToggle", "alone"]]:
		_variation(theme, entry[0], &"SegmentButton")
		for state: Array in [[&"normal", p.raised], [&"hover", p.hover],
				[&"pressed", Color(p.accent, 0.35)], [&"hover_pressed", Color(p.accent, 0.4)]]:
			var box: StyleBoxFlat = _box(state[1], 4, icon_segment, p.border, 1)
			if entry[1] == "first":
				box.corner_radius_top_right = 0
				box.corner_radius_bottom_right = 0
			elif entry[1] in ["middle", "last"]:
				box.corner_radius_top_left = 0
				box.corner_radius_bottom_left = 0
				box.border_width_left = 0
				if entry[1] == "middle":
					box.corner_radius_top_right = 0
					box.corner_radius_bottom_right = 0
			theme.set_stylebox(state[0], entry[0], box)
	# The panel under a diff (`BottomPanel`): a strip with its tabs, then
	# the current one's body
	_variation(theme, &"BottomPanel", &"VBoxContainer")
	theme.set_constant(&"separation", &"BottomPanel", 0)
	theme.set_constant(&"default_height", &"BottomPanel", 260)
	theme.set_constant(&"default_list_width", &"BottomPanel", 360)
	theme.set_constant(&"min_list_width", &"BottomPanel", 180)
	# Its Definitions tab: two lines a row, the second one small.
	theme.set_constant(&"row_height", &"DefinitionsList", 42)
	theme.set_constant(&"line_gap", &"DefinitionsList", 1)
	theme.set_font_size(&"font_size", &"DefinitionsList", 12)
	_variation(theme, &"BottomPanelStrip", &"PanelContainer")
	var panel_strip: StyleBoxFlat = _box(p.background, 0, Vector4(0, 0, 10, 0))
	panel_strip.border_color = p.border
	panel_strip.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"BottomPanelStrip", panel_strip)
	_variation(theme, &"BottomPanelTabs", &"TabBar")
	for state: Array in [[&"tab_selected", p.surface, p.accent], [&"tab_hovered", Color(p.surface, 0.5), Color.TRANSPARENT],
			[&"tab_unselected", Color.TRANSPARENT, Color.TRANSPARENT]]:
		var panel_tab: StyleBoxFlat = _box(state[1], 0, Vector4(10, 4, 6, 4))
		panel_tab.border_color = state[2]
		panel_tab.border_width_top = 2
		theme.set_stylebox(state[0], &"BottomPanelTabs", panel_tab)
	# The Files view: its tree's marks, and the open files' tabs, which look
	# like the panel's, a preview tab's name in italics.
	theme.set_color(&"current_color", &"FilesTree", Color(p.text, 0.07))
	theme.set_color(&"changed_bg", &"FilesTree", Color(p.modified, 0.2))
	for state: Array in [[&"tab_selected", p.background, p.accent], [&"tab_hovered", Color(p.text, 0.06), Color.TRANSPARENT],
			[&"tab_unselected", Color.TRANSPARENT, Color.TRANSPARENT]]:
		var file_tab: StyleBoxFlat = _box(state[1], 0, Vector4(10, 4, 6, 4))
		file_tab.border_color = state[2]
		file_tab.border_width_top = 2
		theme.set_stylebox(state[0], &"FileTabs", file_tab)
	theme.set_font(&"preview_font", &"FileTabs", italic_font())
	theme.set_font_size(&"folder_font_size", &"FileTabs", 11)
	theme.set_color(&"font_color", &"FileTabs", p.text_muted)
	theme.set_color(&"current_font_color", &"FileTabs", p.text)
	theme.set_color(&"folder_color", &"FileTabs", Color(p.text_muted, 0.8))
	theme.set_color(&"line_color", &"FileTabs", p.border)
	theme.set_color(&"background_color", &"FileTabs", p.surface)
	theme.set_color(&"drop_color", &"FileTabs", p.accent)
	theme.set_color(&"close_hover_color", &"FileTabs", p.hover)
	theme.set_constant(&"height", &"FileTabs", 30)
	theme.set_constant(&"gap", &"FileTabs", 6)
	theme.set_constant(&"close_size", &"FileTabs", 16)
	theme.set_constant(&"max_tab_width", &"FileTabs", 260)
	_variation(theme, &"OpenFilesPopover", &"PopupPanel")
	theme.set_stylebox(&"panel", &"OpenFilesPopover", _box(p.surface, 6, Vector4(4, 4, 4, 4), p.border, 1))
	theme.set_constant(&"width", &"OpenFilesPopover", 300)
	theme.set_constant(&"max_rows", &"OpenFilesPopover", 16)
	theme.set_constant(&"padding", &"OpenFilesPopover", 8)
	_variation(theme, &"FolderPopover", &"PopupPanel")
	theme.set_stylebox(&"panel", &"FolderPopover", _box(p.surface, 6, Vector4(4, 4, 4, 4), p.border, 1))
	theme.set_constant(&"min_width", &"FolderPopover", 220)
	theme.set_constant(&"max_width", &"FolderPopover", 520)
	theme.set_constant(&"max_rows", &"FolderPopover", 16)
	# Panes: the left columns, a status line, details
	_variation(theme, &"PaneColumn", &"VBoxContainer")
	theme.set_constant(&"separation", &"PaneColumn", 0)
	_variation(theme, &"DetailsHeader", &"PanelContainer")
	var details: StyleBoxFlat = _box(p.background, 0, Vector4(14, 12, 14, 10))
	details.border_color = p.border
	details.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"DetailsHeader", details)
	theme.set_constant(&"min_left_width", &"Panes", 300)
	theme.set_constant(&"default_left_width", &"Panes", 440)
	# An operation in progress: the only red element (UX.md)
	_variation(theme, &"OperationBanner", &"PanelContainer")
	var banner: StyleBoxFlat = _box(p.background.blend(Color(p.error, 0.18)), 0, Vector4(12, 6, 8, 6))
	banner.border_color = p.error
	banner.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"OperationBanner", banner)
	theme.set_color(&"icon_color", &"OperationBanner", p.error)
	# The rebase step in the banner, "2 / 5"
	_variation(theme, &"StepPill", &"Label")
	theme.set_stylebox(&"normal", &"StepPill", _box(Color(p.text, 0.12), 9, Vector4(7, 0, 7, 1)))
	theme.set_font_size(&"font_size", &"StepPill", 12)
	# Once every conflict is resolved, it turns green: ready to commit
	_variation(theme, &"OperationBannerReady", &"PanelContainer")
	var ready_banner: StyleBoxFlat = _box(p.background.blend(Color(p.added, 0.16)), 0, Vector4(12, 6, 8, 6))
	ready_banner.border_color = p.added
	ready_banner.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"OperationBannerReady", ready_banner)
	theme.set_color(&"icon_color", &"OperationBannerReady", p.added)
	# An SSH repository whose host can't be reached: full width under the
	# worktree row, in the warning colour (docs/SSH.md).
	_variation(theme, &"DisconnectedBar", &"PanelContainer")
	var disconnected: StyleBoxFlat = _box(p.background.blend(Color(p.modified, 0.16)), 0, Vector4(12, 4, 8, 4))
	disconnected.border_color = p.modified
	disconnected.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"DisconnectedBar", disconnected)
	theme.set_color(&"icon_color", &"DisconnectedBar", p.modified)
	_add_stack_bar(theme, p)
	_add_profiles(theme, p)
	# The busy overlay dims one worktree's panes
	_variation(theme, &"BusyOverlay", &"Panel")
	theme.set_stylebox(&"panel", &"BusyOverlay", _box(Color(p.background, 0.7)))
	_variation(theme, &"BusyPanel", &"PanelContainer")
	theme.set_stylebox(&"panel", &"BusyPanel", _box(p.surface, 8, Vector4(24, 16, 24, 16), p.border, 1))
	# The branch list
	theme.set_constant(&"width", &"BranchPopover", 380)
	theme.set_constant(&"height", &"BranchPopover", 440)
	theme.set_color(&"section_color", &"BranchPopover", p.text_muted)
	theme.set_color(&"badge_color", &"BranchPopover", p.text_muted)
	# A branch name's prefix (`feature/`, `origin/`), muted before the name.
	theme.set_color(&"prefix_color", &"BranchPopover", p.text_muted)
	theme.set_color(&"head_color", &"BranchPopover", p.head)
	theme.set_color(&"icon_color", &"BranchPopover", Color(1, 1, 1, 0.6))
	# Remotes… and Tags…
	theme.set_constant(&"width", &"ManageDialog", 620)
	theme.set_constant(&"height", &"ManageDialog", 380)
	# Their rows (`ManageList`): icon, name, state chip, dim text, age, ⋯
	theme.set_constant(&"row_height", &"ManageList", 28)
	theme.set_constant(&"padding", &"ManageList", 8)
	theme.set_constant(&"gap", &"ManageList", 8)
	theme.set_constant(&"icon_size", &"ManageList", 16)
	theme.set_constant(&"more_size", &"ManageList", 16)
	theme.set_color(&"name_color", &"ManageList", p.text)
	theme.set_color(&"text_color", &"ManageList", p.text_muted)
	# A row only the remote has
	theme.set_color(&"muted_color", &"ManageList", Color(p.text_muted, 0.7))
	_add_cleanup(theme, p)
	# Repository → Ignore rules…
	theme.set_constant(&"width", &"IgnoreRulesDialog", 960)
	theme.set_constant(&"height", &"IgnoreRulesDialog", 560)
	theme.set_constant(&"lines_width", &"IgnoreRulesDialog", 480)
	theme.set_constant(&"recap_separation", &"IgnoreRulesDialog", 6)
	theme.set_color(&"comment_color", &"IgnoreRulesDialog", p.text_muted)
	theme.set_color(&"negation_color", &"IgnoreRulesDialog", p.added)
	theme.set_color(&"tracked_color", &"IgnoreRulesDialog", p.modified)
	theme.set_color(&"unused_color", &"IgnoreRulesDialog", Color(p.text_muted, 0.8))
	# Repository → Folded files…: group rows with pattern chips
	theme.set_constant(&"width", &"FoldedFilesDialog", 760)
	theme.set_constant(&"height", &"FoldedFilesDialog", 460)
	theme.set_constant(&"separation", &"FoldedFilesDialog", 8)
	theme.set_constant(&"row_separation", &"FoldedFilesDialog", 8)
	theme.set_constant(&"name_width", &"FoldedFilesDialog", 190)
	theme.set_constant(&"field_width", &"FoldedFilesDialog", 140)
	_variation(theme, &"FoldedFilesSection", &"Label")
	theme.set_font(&"font", &"FoldedFilesSection", bold_font())
	_variation(theme, &"FoldedFilesCount", &"Label")
	theme.set_color(&"font_color", &"FoldedFilesCount", p.text_muted)
	_variation(theme, &"FoldedFilesError", &"Label")
	theme.set_color(&"font_color", &"FoldedFilesError", p.error)
	_variation(theme, &"FoldedPatternChip", &"PanelContainer")
	theme.set_stylebox(&"panel", &"FoldedPatternChip", _box(p.hover, 4, Vector4(7, 1, 1, 1)))
	_variation(theme, &"FoldedPatternText", &"Label")
	theme.set_font(&"font", &"FoldedPatternText", mono_font())
	_variation(theme, &"FoldedPatternRemove", &"ToolbarButton")
	var chip_x: Vector4 = Vector4(2, 2, 2, 2)
	theme.set_stylebox(&"normal", &"FoldedPatternRemove", _box(Color.TRANSPARENT, 4, chip_x))
	theme.set_stylebox(&"hover", &"FoldedPatternRemove", _box(p.border, 4, chip_x))
	theme.set_stylebox(&"pressed", &"FoldedPatternRemove", _box(Color(p.accent, 0.25), 4, chip_x))
	theme.set_constant(&"icon_max_width", &"FoldedPatternRemove", 12)
	theme.set_color(&"icon_normal_color", &"FoldedPatternRemove", Color(1, 1, 1, 0.6))
	# The group's name, typed over in place, and its count in a pill under it
	_variation(theme, &"FoldedGroupName", &"LineEdit")
	theme.set_font(&"font", &"FoldedGroupName", bold_font())
	var name_box: Vector4 = Vector4(4, 1, 4, 1)
	theme.set_stylebox(&"normal", &"FoldedGroupName", _box(Color.TRANSPARENT, 4, name_box))
	theme.set_stylebox(&"focus", &"FoldedGroupName", _box(Color.TRANSPARENT, 4, name_box, p.accent, 1))
	# LineEdit's height counts its read-only box too
	theme.set_stylebox(&"read_only", &"FoldedGroupName", _box(Color.TRANSPARENT, 4, name_box))
	_variation(theme, &"FoldedGroupBadge", &"Label")
	theme.set_stylebox(&"normal", &"FoldedGroupBadge", _box(Color(p.text, 0.1), 8, Vector4(7, 0, 7, 1)))
	theme.set_color(&"font_color", &"FoldedGroupBadge", p.text_muted)
	theme.set_font_size(&"font_size", &"FoldedGroupBadge", 11)
	# + after the chips and the field it opens: no taller than a chip
	_variation(theme, &"FoldedPatternAdd", &"ToolbarButton")
	var add_box: Vector4 = Vector4(4, 1, 4, 1)
	theme.set_stylebox(&"normal", &"FoldedPatternAdd", _box(Color.TRANSPARENT, 4, add_box))
	theme.set_stylebox(&"hover", &"FoldedPatternAdd", _box(p.hover, 4, add_box))
	theme.set_stylebox(&"pressed", &"FoldedPatternAdd", _box(Color(p.accent, 0.25), 4, add_box))
	theme.set_stylebox(&"hover_pressed", &"FoldedPatternAdd", _box(Color(p.accent, 0.25), 4, add_box))
	theme.set_constant(&"icon_max_width", &"FoldedPatternAdd", 12)
	_variation(theme, &"FoldedPatternField", &"LineEdit")
	theme.set_font(&"font", &"FoldedPatternField", mono_font())
	var field_box: Vector4 = Vector4(7, 1, 7, 1)
	theme.set_stylebox(&"normal", &"FoldedPatternField", _box(p.hover, 4, field_box))
	theme.set_stylebox(&"focus", &"FoldedPatternField", _box(Color.TRANSPARENT, 4, field_box, p.accent, 1))
	theme.set_stylebox(&"read_only", &"FoldedPatternField", _box(p.hover, 4, field_box))
	theme.set_constant(&"bottom_margin", &"Toasts", 40)


## The Changes view: commit checkboxes, the list header, the
## commit panel and empty states with suggested actions.
static func _add_changes_p3(theme: Theme, p: Palette) -> void:
	theme.set_constant(&"size", &"PickBox", 14)
	theme.set_color(&"border_color", &"PickBox", p.text_muted)
	theme.set_color(&"fill_color", &"PickBox", p.accent)
	theme.set_color(&"mark_color", &"PickBox", readable_text([p.accent], DARK_TEXT))
	theme.set_constant(&"dim_percent", &"PickBox", 40)
	# With commit groups the boxes become number buttons: the group's number
	# on a chip badge's fill, a muted dash for ungrouped lines.
	theme.set_color(&"group_fill_color", &"PickBox", p.border)
	theme.set_color(&"group_hover_color", &"PickBox", p.border.lerp(p.text_muted, 0.35))
	theme.set_color(&"group_text_color", &"PickBox", p.text)
	theme.set_color(&"group_dash_color", &"PickBox", p.text_muted)
	theme.set_font_size(&"group_font_size", &"PickBox", 11)
	theme.set_font(&"group_font", &"PickBox", bold_font())
	# The line above every list (changed files, commits, a commit's files):
	# one height and one text style, with or without the check-all box. A
	# tinted band with a divider, so it stays apart from a selected first row.
	_variation(theme, &"ListHeader", &"PanelContainer")
	var header: StyleBoxFlat = _box(p.surface, 0, Vector4(8, 0, 10, 0))
	header.border_color = p.border
	header.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"ListHeader", header)
	theme.set_constant(&"height", &"ListHeader", 30)
	_variation(theme, &"ListHeaderRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"ListHeaderRow", 8)
	_variation(theme, &"ListHeaderLabel", &"Label")
	theme.set_color(&"font_color", &"ListHeaderLabel", p.text_muted)
	theme.set_font_size(&"font_size", &"ListHeaderLabel", 13)
	for entry: Array in [[&"ListHeaderAdded", &"StatAdded"], [&"ListHeaderRemoved", &"StatRemoved"]]:
		_variation(theme, entry[0], entry[1])
		theme.set_font_size(&"font_size", entry[0], 13)
	# A short status on the right of a list header ("1 of 2 resolved").
	_variation(theme, &"ListHeaderStatus", &"Label")
	theme.set_font_size(&"font_size", &"ListHeaderStatus", 13)
	theme.set_constant(&"icon_size", &"ListHeaderStatus", 14)
	# The filter over a list: one field filling the bar, with a search icon
	# (in line with the list's checkboxes), a flat text box, a divider and the
	# options button. A line under it, in the accent colour and thicker while
	# focused. Its own vertical padding sets the bar's height.
	_variation(theme, &"FilterBar", &"PanelContainer")
	theme.set_stylebox(&"panel", &"FilterBar", _box(p.background))
	# History's filters in a row under the field: chips with an icon, the key
	# muted, the value and a ×, then a +; at most two lines, then a scroll.
	_variation(theme, &"FilterColumn", &"VBoxContainer")
	theme.set_constant(&"separation", &"FilterColumn", 0)
	_variation(theme, &"FilterChipMargins", &"MarginContainer")
	for side: String in ["left", "right"]:
		theme.set_constant(StringName("margin_" + side), &"FilterChipMargins", 8)
	theme.set_constant(&"margin_top", &"FilterChipMargins", 4)
	theme.set_constant(&"margin_bottom", &"FilterChipMargins", 6)
	_variation(theme, &"FilterChipFlow", &"HFlowContainer")
	theme.set_constant(&"h_separation", &"FilterChipFlow", 4)
	theme.set_constant(&"v_separation", &"FilterChipFlow", 4)
	_variation(theme, &"FilterChip", &"PanelContainer")
	theme.set_stylebox(&"panel", &"FilterChip", _box(p.hover, 4, Vector4(6, 1, 1, 1)))
	theme.set_constant(&"icon_size", &"FilterChip", 12)
	_variation(theme, &"FilterChipRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"FilterChipRow", 4)
	_variation(theme, &"FilterChipKey", &"Label")
	theme.set_color(&"font_color", &"FilterChipKey", p.text_muted)
	theme.set_font_size(&"font_size", &"FilterChipKey", 12)
	_variation(theme, &"FilterChipValue", &"Label")
	theme.set_font_size(&"font_size", &"FilterChipValue", 12)
	var chip_x: Vector4 = Vector4(2, 2, 2, 2)
	for variation: StringName in [&"FilterChipRemove", &"FilterChipAdd"]:
		_variation(theme, variation, &"ToolbarButton")
		theme.set_stylebox(&"hover", variation, _box(p.border, 4, chip_x))
		theme.set_stylebox(&"pressed", variation, _box(Color(p.accent, 0.25), 4, chip_x))
		theme.set_constant(&"icon_max_width", variation, 12)
		theme.set_color(&"icon_normal_color", variation, p.text_muted)
		theme.set_color(&"icon_hover_color", variation, p.text)
	theme.set_stylebox(&"normal", &"FilterChipRemove", _box(Color.TRANSPARENT, 4, chip_x))
	theme.set_stylebox(&"normal", &"FilterChipAdd", _box(Color.TRANSPARENT, 4, Vector4(4, 3, 4, 3), p.border, 1))
	theme.set_stylebox(&"hover", &"FilterChipAdd", _box(p.hover, 4, Vector4(4, 3, 4, 3), p.border, 1))
	# Compare's bar: the sides and counts at the left, the mode and actions at
	# the right, a line under it.
	_variation(theme, &"CompareBar", &"PanelContainer")
	var compare_bar: StyleBoxFlat = _box(p.background, 0, Vector4(8, 6, 8, 6))
	compare_bar.border_color = p.border
	compare_bar.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"CompareBar", compare_bar)
	# Its buttons: raised with a 1 px border, like Branch's; a side's chip
	# leaves room for the ▾ that says it opens the picker.
	var side_arrow: int = ARROW_DOWN.get_width() + 2 * 4
	for entry: Array in [[&"CompareBarButton", Vector4(10, 4, 10, 4)], [&"CompareSide", Vector4(10, 4, 6 + side_arrow, 4)]]:
		_variation(theme, entry[0], &"Button")
		for state: Array in [[&"normal", p.raised, p.border], [&"hover", p.hover, p.border],
				[&"pressed", Color(p.accent, 0.35), p.accent], [&"hover_pressed", Color(p.accent, 0.35), p.accent],
				[&"disabled", Color(p.raised, 0.5), p.border]]:
			theme.set_stylebox(state[0], entry[0], _box(state[1], 4, entry[1], state[2], 1))
	theme.set_constant(&"arrow_width", &"CompareSide", side_arrow)
	# Compare's Versions mode: a pair's chip in the change's colour.
	theme.set_color(&"edited_color", &"CompareVersions", p.modified)
	theme.set_color(&"dropped_color", &"CompareVersions", p.removed)
	theme.set_color(&"added_color", &"CompareVersions", p.added)
	theme.set_font_size(&"chip_font_size", &"CompareVersions", 10)
	theme.set_constant(&"chip_radius", &"CompareVersions", 3)
	theme.set_constant(&"chip_padding", &"CompareVersions", 4)
	# File history: a row says what its commit did to the file, as a
	# chip in the change's colour and the lines added and removed; the bar's
	# "as of …" names a start other than the current branch.
	for entry: Array in [[&"added", p.added], [&"renamed", p.renamed], [&"deleted", p.removed]]:
		theme.set_color(StringName("%s_color" % entry[0]), &"FileHistory", entry[1])
	theme.set_color(&"stat_added_color", &"FileHistory", p.added)
	theme.set_color(&"stat_removed_color", &"FileHistory", p.removed)
	theme.set_font_size(&"chip_font_size", &"FileHistory", 10)
	theme.set_font_size(&"stat_font_size", &"FileHistory", 12)
	theme.set_constant(&"chip_radius", &"FileHistory", 3)
	theme.set_constant(&"chip_padding", &"FileHistory", 4)
	theme.set_constant(&"mark_gap", &"FileHistory", 6)
	# Blame: the gutter before the file's lines names each run's
	# commit; a bar in the commit's age, from faint (the file's oldest) to
	# the accent (its newest); the focused commit's lines tinted.
	theme.set_font_size(&"meta_font_size", &"BlameView", 12)
	theme.set_constant(&"gap", &"BlameView", 8)
	theme.set_constant(&"age_bar_width", &"BlameView", 3)
	theme.set_constant(&"avatar_size", &"BlameView", 16)
	theme.set_constant(&"author_width", &"BlameView", 116)
	theme.set_constant(&"date_width", &"BlameView", 78)
	theme.set_color(&"author_color", &"BlameView", p.text)
	theme.set_color(&"meta_color", &"BlameView", p.text_muted)
	theme.set_color(&"separator_color", &"BlameView", p.border)
	# A focused commit's lines look selected, as in the commit lists.
	theme.set_color(&"focus_bg", &"BlameView", Color(p.accent, p.selected_focus_alpha))
	theme.set_color(&"focus_line_bg", &"BlameView", Color(p.accent, p.selected_alpha))
	theme.set_color(&"minimap_focus_bg", &"BlameView", Color(p.accent, 0.4))
	theme.set_color(&"minimap_focus_mark", &"BlameView", p.accent)
	theme.set_color(&"hover_bg", &"BlameView", p.hover)
	theme.set_color(&"age_old_color", &"BlameView", Color(p.accent, 0.12))
	theme.set_color(&"age_new_color", &"BlameView", p.accent)
	theme.set_color(&"working_color", &"BlameView", p.modified)
	theme.set_color(&"working_text_color", &"BlameView", p.text_muted)
	# The row of the commit a blamed line was clicked on, in the versions
	theme.set_color(&"marked_color", &"FileHistory", p.accent)
	# A conflict without blocks shown as its changed side's diff: its card
	# shrunk to a strip over the diff, with the choices
	_variation(theme, &"ConflictSideBar", &"PanelContainer")
	var side_bar: StyleBoxFlat = _box(p.surface, 0, Vector4(10, 4, 6, 4))
	side_bar.border_color = p.border
	side_bar.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"ConflictSideBar", side_bar)
	# Over the diff of a file changed on disk under unsaved edits.
	_variation(theme, &"DiskChangedBar", &"PanelContainer")
	theme.set_stylebox(&"panel", &"DiskChangedBar", side_bar)
	theme.set_color(&"warning_color", &"DiskChangedBar", p.modified)
	# Its bar names the file: a line of text, padded like a list header.
	_variation(theme, &"FileBar", &"PanelContainer")
	var file_bar: StyleBoxFlat = _box(p.background, 0, Vector4(10, 8, 10, 8))
	file_bar.border_color = p.border
	file_bar.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"FileBar", file_bar)
	# Where File history reads from, a chip that opens the picker: muted while
	# it follows the current branch, in the accent once read from elsewhere.
	var start_margins: Vector4 = Vector4(6, 1, 4, 1)
	# The version a preview shows is a chip of the same accent.
	for chip: Array in [[&"FileHistoryStart", p.text_muted, p.text_muted, p.text],
			[&"FileHistoryStartFixed", p.accent, p.accent_text, p.accent_text],
			[&"VersionChip", p.accent, p.accent_text, p.accent_text]]:
		var type: StringName = chip[0]
		var tint: Color = chip[1]
		_variation(theme, type, &"Button")
		theme.set_stylebox(&"normal", type, _box(Color(tint, 0.16), 3, start_margins))
		for state: StringName in [&"hover", &"pressed", &"hover_pressed"]:
			theme.set_stylebox(state, type, _box(Color(tint, 0.28), 3, start_margins))
		theme.set_stylebox(&"focus", type, _box(Color.TRANSPARENT, 3, start_margins))
		theme.set_font_size(&"font_size", type, 12)
		theme.set_constant(&"h_separation", type, 2)
		theme.set_constant(&"icon_max_width", type, 12)
		for color: StringName in [&"font_color", &"font_focus_color", &"icon_normal_color", &"icon_focus_color"]:
			theme.set_color(color, type, chip[2])
		for color: StringName in [&"font_hover_color", &"font_pressed_color", &"font_hover_pressed_color",
				&"icon_hover_color", &"icon_pressed_color", &"icon_hover_pressed_color"]:
			theme.set_color(color, type, chip[3])
	var filter: StyleBoxFlat = _box(p.raised, 0, Vector4(8, 6, 4, 6))
	filter.border_color = p.border
	filter.border_width_bottom = 1
	_variation(theme, &"FilterField", &"PanelContainer")
	theme.set_stylebox(&"panel", &"FilterField", filter)
	var filter_focus: StyleBoxFlat = filter.duplicate() as StyleBoxFlat
	filter_focus.border_color = p.accent
	filter_focus.border_width_bottom = 2
	_variation(theme, &"FilterFieldFocus", &"FilterField")
	theme.set_stylebox(&"panel", &"FilterFieldFocus", filter_focus)
	# With a button at its left end (the version read), padded as at the right.
	for field: Array in [[&"FilterFieldLead", filter], [&"FilterFieldLeadFocus", filter_focus]]:
		var padded: StyleBoxFlat = (field[1] as StyleBoxFlat).duplicate() as StyleBoxFlat
		padded.content_margin_left = padded.content_margin_right
		_variation(theme, field[0], &"FilterField")
		theme.set_stylebox(&"panel", field[0], padded)
	theme.set_color(&"icon_color", &"FilterField", p.text_muted)
	theme.set_constant(&"icon_size", &"FilterField", 14)
	_variation(theme, &"FilterFieldRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"FilterFieldRow", 2)
	_variation(theme, &"FilterFieldText", &"LineEdit")
	var flat_text: StyleBoxFlat = _box(Color.TRANSPARENT, 0, Vector4(4, 5, 4, 5))
	for state: StringName in [&"normal", &"focus", &"read_only"]:
		theme.set_stylebox(state, &"FilterFieldText", flat_text)
	# The search's match count after the text ("3/41"), muted; "No matches" in red.
	_variation(theme, &"FilterFieldCount", &"Label")
	theme.set_color(&"font_color", &"FilterFieldCount", p.text_muted)
	theme.set_font_size(&"font_size", &"FilterFieldCount", 12)
	_variation(theme, &"FilterFieldCountError", &"FilterFieldCount")
	theme.set_color(&"font_color", &"FilterFieldCountError", p.error)
	# A find bar's regex error, on its own line under the field.
	_variation(theme, &"FindError", &"FilterFieldCountError")
	var error_pad: StyleBoxEmpty = StyleBoxEmpty.new()
	error_pad.content_margin_left = 8
	error_pad.content_margin_bottom = 2
	theme.set_stylebox(&"normal", &"FindError", error_pad)
	_variation(theme, &"FilterFieldDivider", &"VSeparator")
	theme.set_constant(&"separation", &"FilterFieldDivider", 5)
	var divider: StyleBoxLine = StyleBoxLine.new()
	divider.color = p.border
	divider.vertical = true
	divider.grow_begin = -5.0
	divider.grow_end = -5.0
	theme.set_stylebox(&"separator", &"FilterFieldDivider", divider)
	# The buttons inside a filter field: squares as tall as the field's row
	# (30 px: the text's height).
	_variation(theme, &"FilterFieldButton", &"ToolbarButton")
	var in_field: Vector4 = Vector4(7, 7, 7, 7)
	theme.set_stylebox(&"normal", &"FilterFieldButton", _box(Color.TRANSPARENT, 4, in_field))
	theme.set_stylebox(&"hover", &"FilterFieldButton", _box(p.hover, 4, in_field))
	theme.set_stylebox(&"pressed", &"FilterFieldButton", _box(Color(p.accent, 0.25), 4, in_field))
	theme.set_stylebox(&"hover_pressed", &"FilterFieldButton", _box(Color(p.accent, 0.35), 4, in_field))
	theme.set_stylebox(&"disabled", &"FilterFieldButton", _box(Color.TRANSPARENT, 4, in_field))
	# Previous / Next match: narrower sides, so the pair sits close together.
	_variation(theme, &"FilterFieldStep", &"FilterFieldButton")
	var step: Vector4 = Vector4(3, 7, 3, 7)
	theme.set_stylebox(&"normal", &"FilterFieldStep", _box(Color.TRANSPARENT, 4, step))
	theme.set_stylebox(&"hover", &"FilterFieldStep", _box(p.hover, 4, step))
	theme.set_stylebox(&"pressed", &"FilterFieldStep", _box(Color(p.accent, 0.25), 4, step))
	theme.set_stylebox(&"hover_pressed", &"FilterFieldStep", _box(Color(p.accent, 0.35), 4, step))
	theme.set_stylebox(&"disabled", &"FilterFieldStep", _box(Color.TRANSPARENT, 4, step))
	# The options button: on (accent icon, badge in the accent) while filters are.
	_variation(theme, &"FilterFieldOptions", &"FilterFieldButton")
	_variation(theme, &"CountBadgeAccent", &"CountBadge")
	theme.set_stylebox(&"normal", &"CountBadgeAccent", _box(p.accent, 8, Vector4(6, 0, 6, 1)))
	theme.set_color(&"font_color", &"CountBadgeAccent", readable_text([p.accent], p.text))
	# Small icon buttons outside filter fields (a tab's ×, the stack bar).
	_variation(theme, &"SmallIconButton", &"ToolbarButton")
	var tool_small: Vector4 = Vector4(5, 3, 5, 3)
	theme.set_stylebox(&"normal", &"SmallIconButton", _box(Color.TRANSPARENT, 3, tool_small))
	theme.set_stylebox(&"hover", &"SmallIconButton", _box(p.hover, 3, tool_small))
	theme.set_stylebox(&"pressed", &"SmallIconButton", _box(Color(p.accent, 0.25), 3, tool_small))
	theme.set_stylebox(&"hover_pressed", &"SmallIconButton", _box(Color(p.accent, 0.35), 3, tool_small))
	_variation(theme, &"CommitPanel", &"PanelContainer")
	var commit: StyleBoxFlat = _box(p.surface, 0, Vector4(8, 8, 8, 8))
	commit.border_color = p.border
	commit.border_width_top = 1
	theme.set_stylebox(&"panel", &"CommitPanel", commit)
	_variation(theme, &"EmptyStateBox", &"VBoxContainer")
	theme.set_constant(&"separation", &"EmptyStateBox", 10)
	_variation(theme, &"EmptyStateTitle", &"Label")
	theme.set_font_size(&"font_size", &"EmptyStateTitle", 22)
	_variation(theme, &"SuggestionList", &"VBoxContainer")
	theme.set_constant(&"separation", &"SuggestionList", 8)
	_variation(theme, &"SuggestionButton", &"Button")
	var margins: Vector4 = Vector4(14, 10, 14, 10)
	theme.set_stylebox(&"normal", &"SuggestionButton", _box(p.raised, 6, margins, p.border, 1))
	theme.set_stylebox(&"hover", &"SuggestionButton", _box(p.hover, 6, margins, p.border, 1))
	theme.set_stylebox(&"pressed", &"SuggestionButton", _box(Color(p.accent, 0.35), 6, margins, p.accent, 1))
	theme.set_stylebox(&"hover_pressed", &"SuggestionButton", _box(Color(p.accent, 0.35), 6, margins, p.accent, 1))
	theme.set_stylebox(&"disabled", &"SuggestionButton", _box(Color(p.raised, 0.5), 6, margins, p.border, 1))
	theme.set_stylebox(&"focus", &"SuggestionButton", _box(Color.TRANSPARENT, 6, Vector4.ZERO, p.accent, 1))
	theme.set_font_size(&"font_size", &"SuggestionButton", 15)
	theme.set_constant(&"h_separation", &"SuggestionButton", 10)
	theme.set_constant(&"button_width", &"EmptyState", 340)
	theme.set_constant(&"title_margin", &"EmptyState", 12)
	theme.set_constant(&"logo_size", &"EmptyState", 96)
	theme.set_constant(&"icon_size", &"EmptyState", 48)
	theme.set_constant(&"compact_icon_size", &"EmptyState", 36)
	theme.set_color(&"icon_tint", &"EmptyState", Color(1.0, 1.0, 1.0, 0.45))
	# The compact form: a muted icon over a short title, one small button.
	_variation(theme, &"EmptyStateCompactBox", &"VBoxContainer")
	theme.set_constant(&"separation", &"EmptyStateCompactBox", 8)
	_variation(theme, &"EmptyStateCompactTitle", &"Label")
	theme.set_font_size(&"font_size", &"EmptyStateCompactTitle", 15)
	theme.set_color(&"font_color", &"EmptyStateCompactTitle", p.text_muted)
	_variation(theme, &"EmptyStateButton", &"Button")
	var small: Vector4 = Vector4(10, 4, 10, 4)
	theme.set_stylebox(&"normal", &"EmptyStateButton", _box(p.raised, 4, small, p.border, 1))
	theme.set_stylebox(&"hover", &"EmptyStateButton", _box(p.hover, 4, small, p.border, 1))
	theme.set_stylebox(&"pressed", &"EmptyStateButton", _box(Color(p.accent, 0.35), 4, small, p.accent, 1))
	theme.set_stylebox(&"hover_pressed", &"EmptyStateButton", _box(Color(p.accent, 0.35), 4, small, p.accent, 1))
	theme.set_stylebox(&"focus", &"EmptyStateButton", _box(Color.TRANSPARENT, 4, Vector4.ZERO, p.accent, 1))
	_variation(theme, &"AboutRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"AboutRow", 18)
	theme.set_constant(&"logo_size", &"AboutDialog", 72)
	theme.set_constant(&"text_width", &"AboutDialog", 380)
	# The Shelved section and the offer to restore left changes
	_variation(theme, &"OfferBar", &"PanelContainer")
	var offer: StyleBoxFlat = _box(p.background.blend(Color(p.accent, 0.18)), 0, Vector4(10, 6, 8, 6))
	offer.border_color = p.accent
	offer.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"OfferBar", offer)
	_variation(theme, &"SectionHeaderButton", &"Button")
	var section: Vector4 = Vector4(8, 4, 8, 4)
	theme.set_stylebox(&"normal", &"SectionHeaderButton", _box(p.background, 0, section, p.border, 0))
	theme.set_stylebox(&"hover", &"SectionHeaderButton", _box(p.hover, 0, section))
	theme.set_stylebox(&"pressed", &"SectionHeaderButton", _box(p.hover, 0, section))
	theme.set_color(&"font_color", &"SectionHeaderButton", p.text_muted)
	theme.set_color(&"icon_normal_color", &"SectionHeaderButton", p.text_muted)
	# The Shelves band: a row per branch (its name in an aligned column, then
	# the shelves as chips in a scroll row), on the scroll rows' fade colour.
	_variation(theme, &"ShelfBand", &"PanelContainer")
	var band: StyleBoxFlat = _box(p.surface, 0, Vector4(8, 6, 4, 6))
	band.border_color = p.border
	band.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"ShelfBand", band)
	theme.set_constant(&"label_width", &"ShelfBand", 180)
	theme.set_constant(&"empty_margin_top", &"ShelfBand", 8)
	theme.set_constant(&"row_separation", &"ShelfBand", 2)
	theme.set_constant(&"chip_separation", &"ShelfBand", 4)
	# A row a dragged chip would move to, and how near the band's top or
	# bottom edge the drag scrolls it.
	theme.set_stylebox(&"drop", &"ShelfBand", _box(Color(p.accent, 0.14), 4, Vector4.ZERO, Color(p.accent, 0.6), 1))
	theme.set_constant(&"autoscroll_edge", &"ShelfBand", 24)
	# The Shelves filter bar: the field's fill and line under the actions at
	# its right end too (the field draws its own line over this one).
	_variation(theme, &"ShelfFilterBar", &"PanelContainer")
	var shelf_bar: StyleBoxFlat = _box(p.raised, 0, Vector4(0, 0, 4, 0))
	shelf_bar.border_color = p.border
	shelf_bar.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"ShelfFilterBar", shelf_bar)
	_variation(theme, &"ShelfFilterRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"ShelfFilterRow", 2)
	_variation(theme, &"ShelfBandRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"ShelfBandRow", 8)
	_variation(theme, &"ShelfRowLabel", &"HBoxContainer")
	theme.set_constant(&"separation", &"ShelfRowLabel", 6)
	for entry: Array in [[&"ShelfRowName", p.text], [&"ShelfRowNameCurrent", p.text],
			[&"ShelfRowNameMuted", p.text_muted]]:
		_variation(theme, entry[0], &"Label")
		theme.set_color(&"font_color", entry[0], entry[1])
	theme.set_font(&"font", &"ShelfRowNameCurrent", bold_font())
	# Shelf chips: a quiet fill, the selected one in the accent tint
	var shelf_chip: Vector4 = Vector4(8, 3, 8, 3)
	for entry: Array in [[&"ShelfChip", p.hover.lerp(p.surface, 0.5)], [&"ShelfChipHover", p.hover],
			[&"ShelfChipSelected", Color(p.accent, 0.25)]]:
		_variation(theme, entry[0], &"PanelContainer")
		theme.set_stylebox(&"panel", entry[0], _box(entry[1], 6, shelf_chip))
	theme.set_stylebox(&"focus", &"ShelfChip", _box(Color.TRANSPARENT, 6, Vector4.ZERO, p.accent, 2))
	theme.set_constant(&"max_width", &"ShelfChip", 220)
	theme.set_constant(&"separation", &"ShelfChip", 6)
	theme.set_constant(&"icon_size", &"ShelfChip", 12)
	theme.set_color(&"auto_color", &"ShelfChip", Color(1, 1, 1, 0.7))
	for entry: Array in [[&"ShelfChipName", p.text], [&"ShelfChipNameSelected", p.text]]:
		_variation(theme, entry[0], &"Label")
		theme.set_color(&"font_color", entry[0], entry[1])
	_variation(theme, &"ShelfChipAge", &"Label")
	theme.set_color(&"font_color", &"ShelfChipAge", p.text_muted)
	theme.set_font_size(&"font_size", &"ShelfChipAge", 12)
	_add_commit_group_chips(theme, p, shelf_chip)
	# Renaming in the chip: a field no taller than the name
	_variation(theme, &"ShelfChipNameEdit", &"LineEdit")
	var chip_field: Vector4 = Vector4(3, 0, 3, 0)
	theme.set_stylebox(&"normal", &"ShelfChipNameEdit", _box(p.background, 3, chip_field))
	theme.set_stylebox(&"focus", &"ShelfChipNameEdit", _box(Color.TRANSPARENT, 3, chip_field, p.accent, 1))
	theme.set_stylebox(&"read_only", &"ShelfChipNameEdit", _box(p.background, 3, chip_field))
	_variation(theme, &"ShelfDiscardButton", &"ToolbarButton")
	for color: StringName in [&"font_hover_color", &"font_pressed_color", &"font_hover_pressed_color"]:
		theme.set_color(color, &"ShelfDiscardButton", p.error)
	var icon_grey: Color = LIGHT_ICON_GREY if p.light else DARK_ICON_GREY
	var discard_icon: Color = p.error * DARK_ICON_GREY / icon_grey
	discard_icon.a = 1.0
	for color: StringName in [&"icon_hover_color", &"icon_pressed_color", &"icon_hover_pressed_color"]:
		theme.set_color(color, &"ShelfDiscardButton", discard_icon)
	# Match ToolbarButton's normal padding so hovering cannot clip the label.
	for state: StringName in [&"hover", &"pressed", &"hover_pressed"]:
		theme.set_stylebox(state, &"ShelfDiscardButton", _box(Color(p.error, 0.12), 4, Vector4(6, 4, 6, 4)))
	theme.set_constant(&"files_width", &"ShelfView", 240)
	# The first suggestion (Open repository…) in the accent colour
	_variation(theme, &"PrimarySuggestionButton", &"SuggestionButton")
	var accent_text: Color = readable_text([p.accent, p.accent.lightened(0.08), p.accent.darkened(0.1)], p.text)
	theme.set_stylebox(&"normal", &"PrimarySuggestionButton", _box(p.accent, 6, margins))
	theme.set_stylebox(&"hover", &"PrimarySuggestionButton", _box(p.accent.lightened(0.08), 6, margins))
	theme.set_stylebox(&"pressed", &"PrimarySuggestionButton", _box(p.accent.darkened(0.1), 6, margins))
	theme.set_stylebox(&"hover_pressed", &"PrimarySuggestionButton", _box(p.accent.darkened(0.1), 6, margins))
	for color: StringName in [&"font_color", &"font_hover_color", &"font_focus_color", &"font_pressed_color",
			&"font_hover_pressed_color", &"icon_normal_color", &"icon_hover_color", &"icon_focus_color",
			&"icon_pressed_color", &"icon_hover_pressed_color"]:
		theme.set_color(color, &"PrimarySuggestionButton", accent_text)



## Home (UX.md Home): the filter and Add on top, the Recent cards,
## and the repository rows, flat until hovered.
## The Keyboard page of Settings: rows of actions with their shortcuts as key
## caps, in chips that record a new shortcut when clicked.
## The Markdown preview (`MarkdownDiffView`): its text, code, quotes, rules
## and tables, and the mark of a changed block (added and removed come from
## `DiffView`, so they follow the chosen change colours).
static func _add_markdown(theme: Theme, p: Palette) -> void:
	var t: StringName = &"MarkdownDiff"
	theme.set_color(&"background", t, p.background)
	theme.set_color(&"text_color", t, p.text)
	theme.set_color(&"muted_color", t, p.text_muted)
	theme.set_color(&"link_color", t, p.accent_text)
	theme.set_color(&"code_bg", t, p.background.blend(Color(p.text, 0.06)))
	theme.set_color(&"quote_bar", t, p.border)
	theme.set_color(&"rule_color", t, p.border)
	theme.set_color(&"table_border", t, p.border)
	theme.set_color(&"table_header_bg", t, p.background.blend(Color(p.text, 0.04)))
	theme.set_color(&"changed_mark", t, p.modified)
	# Each changed block's tint behind its mark: softer than the text diff's
	# lines (a block is a whole paragraph), from the chosen change colours;
	# a removed block's content faded (and its text struck through).
	theme.set_color(&"added_block_bg", t, p.background.blend(Color(p.added, 0.1)))
	theme.set_color(&"removed_block_bg", t, p.background.blend(Color(p.removed, 0.1)))
	theme.set_color(&"changed_block_bg", t, p.background.blend(Color(p.modified, 0.07)))
	theme.set_color(&"removed_tint", t, Color(1.0, 1.0, 1.0, 0.6))
	# A gap row's buttons, like the text diff's expanders: flat (the view
	# sets their boxes: the text diff's hover background under the mouse).
	_variation(theme, &"MarkdownGapButton", &"Button")
	for entry: Array in [[&"font_color", p.text_muted], [&"font_hover_color", p.text],
			[&"font_pressed_color", p.text], [&"font_hover_pressed_color", p.text],
			[&"icon_normal_color", p.text_muted], [&"icon_hover_color", p.text],
			[&"icon_pressed_color", p.text], [&"icon_hover_pressed_color", p.text]]:
		theme.set_color(entry[0], &"MarkdownGapButton", entry[1])
	theme.set_constant(&"max_width", t, 880)
	theme.set_constant(&"margin", t, 16)
	theme.set_constant(&"gap", t, 8)
	theme.set_constant(&"indent", t, 24)
	theme.set_constant(&"quote_width", t, 14)
	theme.set_constant(&"mark_width", t, 3)
	theme.set_constant(&"code_padding", t, 8)
	var heading_sizes: PackedInt32Array = [24, 20, 17, 15, 14, 13]
	for level: int in heading_sizes.size():
		theme.set_font_size(StringName("h%d_font_size" % (level + 1)), t, heading_sizes[level])
	theme.set_font_size(&"code_font_size", t, 13)
	# The text of each block: bold, italic and code fonts of their own.
	_variation(theme, &"MarkdownText", &"RichTextLabel")
	var italic: FontVariation = italic_font()
	var bold_italic: FontVariation = italic.duplicate() as FontVariation
	bold_italic.variation_embolden = 0.6
	theme.set_font(&"bold_font", &"MarkdownText", bold_font())
	theme.set_font(&"italics_font", &"MarkdownText", italic)
	theme.set_font(&"bold_italics_font", &"MarkdownText", bold_italic)
	theme.set_font(&"mono_font", &"MarkdownText", mono_font())
	theme.set_color(&"default_color", &"MarkdownText", p.text)
	theme.set_constant(&"line_separation", &"MarkdownText", 3)
	theme.set_constant(&"table_h_separation", &"MarkdownText", 0)
	theme.set_constant(&"table_v_separation", &"MarkdownText", 0)


static func _add_shortcuts(theme: Theme, p: Palette) -> void:
	theme.set_constant(&"row_height", &"ShortcutsPage", 30)
	theme.set_constant(&"icon_size", &"ShortcutsPage", 16)
	theme.set_constant(&"slot_width", &"ShortcutsPage", 26)
	theme.set_constant(&"dot_size", &"ShortcutsPage", 6)
	theme.set_constant(&"chip_width", &"ShortcutsPage", 132)
	for entry: Array in [[&"ShortcutRow", Color.TRANSPARENT], [&"ShortcutRowHover", Color(p.hover, 0.55)]]:
		_variation(theme, entry[0], &"PanelContainer")
		theme.set_stylebox(&"panel", entry[0], _box(entry[1], 4, Vector4(6, 1, 4, 1)))
	_variation(theme, &"ShortcutRowLines", &"VBoxContainer")
	theme.set_constant(&"separation", &"ShortcutRowLines", 4)
	# Section headers fold their rows
	_variation(theme, &"ShortcutSection", &"Button")
	# Even above and below, as the count and the line beside it are centred.
	var section: Vector4 = Vector4(2, 4, 2, 4)
	for state: StringName in [&"normal", &"hover", &"pressed", &"hover_pressed", &"focus"]:
		var box: StyleBoxFlat = _box(Color.TRANSPARENT, 0, section)
		if state == &"focus":
			box.border_color = p.accent
			box.border_width_bottom = 1
		theme.set_stylebox(state, &"ShortcutSection", box)
	theme.set_color(&"font_color", &"ShortcutSection", p.text_muted)
	theme.set_color(&"font_focus_color", &"ShortcutSection", p.text_muted)
	theme.set_color(&"font_hover_color", &"ShortcutSection", p.text)
	theme.set_color(&"font_pressed_color", &"ShortcutSection", p.text_muted)
	theme.set_color(&"font_hover_pressed_color", &"ShortcutSection", p.text)
	theme.set_font(&"font", &"ShortcutSection", bold_font())
	theme.set_font_size(&"font_size", &"ShortcutSection", 13)
	theme.set_constant(&"h_separation", &"ShortcutSection", 6)
	_variation(theme, &"ShortcutSectionCount", &"Label")
	theme.set_color(&"font_color", &"ShortcutSectionCount", Color(p.text_muted, 0.75))
	theme.set_font_size(&"font_size", &"ShortcutSectionCount", 12)
	# The letters sit below the middle of their line: the count shares the
	# title's baseline, and the line runs through the middle of its letters.
	theme.set_stylebox(&"normal", &"ShortcutSectionCount", _box(Color.TRANSPARENT, 0, Vector4(0, 2, 0, 0)))
	_variation(theme, &"ShortcutSectionLine", &"HSeparator")
	var section_line: StyleBoxFlat = _box(p.border, 0, Vector4(0, 1, 0, 0))
	section_line.expand_margin_top = -1.0
	section_line.expand_margin_bottom = 1.0
	theme.set_stylebox(&"separator", &"ShortcutSectionLine", section_line)
	# Where the shortcut works, as a small tag
	_variation(theme, &"ShortcutContext", &"Label")
	theme.set_color(&"font_color", &"ShortcutContext", p.text_muted)
	theme.set_font_size(&"font_size", &"ShortcutContext", 11)
	theme.set_stylebox(&"normal", &"ShortcutContext", _box(Color(p.text_muted, 0.13), 3, Vector4(6, 0, 6, 1)))
	_variation(theme, &"ShortcutModified", &"Panel")
	theme.set_stylebox(&"panel", &"ShortcutModified", _box(p.accent, 3))
	# The chip around a shortcut's key caps
	var chip: Vector4 = Vector4(4, 3, 4, 3)
	for entry: Array in [[&"ShortcutChip", Color.TRANSPARENT, Color.TRANSPARENT],
			[&"ShortcutChipHover", p.hover, p.border],
			[&"ShortcutChipFocus", Color.TRANSPARENT, p.accent],
			[&"ShortcutChipRecording", Color(p.accent, 0.16), p.accent],
			[&"ShortcutChipConflict", Color(p.modified, 0.14), p.modified]]:
		_variation(theme, entry[0], &"PanelContainer")
		theme.set_stylebox(&"panel", entry[0], _box(entry[1], 5, chip, entry[2], 1))
	_variation(theme, &"ShortcutChipKeys", &"HBoxContainer")
	theme.set_constant(&"separation", &"ShortcutChipKeys", 3)
	_variation(theme, &"ShortcutChipText", &"Label")
	theme.set_color(&"font_color", &"ShortcutChipText", p.text_muted)
	theme.set_font_size(&"font_size", &"ShortcutChipText", 12)
	_variation(theme, &"ShortcutChipPrompt", &"Label")
	theme.set_color(&"font_color", &"ShortcutChipPrompt", p.accent_text)
	theme.set_font_size(&"font_size", &"ShortcutChipPrompt", 12)
	# One key cap: raised, with a deeper bottom edge
	_variation(theme, &"KeyCap", &"PanelContainer")
	var cap: StyleBoxFlat = _box(p.raised, 4, Vector4(6, 1, 6, 2), p.border, 1)
	cap.border_width_bottom = 2
	theme.set_stylebox(&"panel", &"KeyCap", cap)
	_variation(theme, &"KeyCapLabel", &"Label")
	theme.set_color(&"font_color", &"KeyCapLabel", p.text)
	theme.set_font_size(&"font_size", &"KeyCapLabel", 12)
	_variation(theme, &"KeyCapSeparator", &"Label")
	theme.set_color(&"font_color", &"KeyCapSeparator", p.text_muted)
	theme.set_font_size(&"font_size", &"KeyCapSeparator", 11)
	# A clash with another action, under the row
	_variation(theme, &"ShortcutConflict", &"PanelContainer")
	theme.set_stylebox(&"panel", &"ShortcutConflict", _box(p.background.blend(Color(p.modified, 0.12)), 4,
			Vector4(8, 4, 4, 4), Color(p.modified, 0.5), 1))
	_variation(theme, &"ShortcutsToolbar", &"HBoxContainer")
	theme.set_constant(&"separation", &"ShortcutsToolbar", 6)


static func _add_home(theme: Theme, p: Palette) -> void:
	_variation(theme, &"HomePage", &"PanelContainer")
	theme.set_stylebox(&"panel", &"HomePage", _box(p.background))
	_variation(theme, &"HomeMargins", &"MarginContainer")
	theme.set_constant(&"margin_top", &"HomeMargins", 20)
	theme.set_constant(&"margin_bottom", &"HomeMargins", 12)
	_variation(theme, &"HomeColumn", &"VBoxContainer")
	theme.set_constant(&"separation", &"HomeColumn", 12)
	_variation(theme, &"HomeList", &"VBoxContainer")
	theme.set_constant(&"separation", &"HomeList", 8)
	_variation(theme, &"HomeSection", &"Label")
	theme.set_color(&"font_color", &"HomeSection", p.text_muted)
	theme.set_font(&"font", &"HomeSection", bold_font())
	theme.set_font_size(&"font_size", &"HomeSection", 13)
	_variation(theme, &"HomeRowName", &"Label")
	theme.set_font(&"font", &"HomeRowName", bold_font())
	_variation(theme, &"HomeBranch", &"Label")
	theme.set_color(&"font_color", &"HomeBranch", p.text_muted)
	_variation(theme, &"HomeOpenChip", &"Label")
	theme.set_color(&"font_color", &"HomeOpenChip", p.accent_text)
	theme.set_stylebox(&"normal", &"HomeOpenChip", _box(Color(p.accent, 0.15), 4, Vector4(6, 1, 6, 1)))
	theme.set_font_size(&"font_size", &"HomeOpenChip", 12)
	# A repository on an SSH host: a server icon and the host's name, after
	# its name on Home, in Activity and on its tab (docs/SSH.md). Dimmed
	# while the host can't be reached.
	_variation(theme, &"HostChip", &"PanelContainer")
	theme.set_stylebox(&"panel", &"HostChip", _box(Color(p.text, 0.08), 4, Vector4(4, 1, 6, 1)))
	_variation(theme, &"HostChipBox", &"HBoxContainer")
	theme.set_constant(&"separation", &"HostChipBox", 3)
	_variation(theme, &"HostChipLabel", &"Label")
	theme.set_color(&"font_color", &"HostChipLabel", p.text_muted)
	theme.set_font_size(&"font_size", &"HostChipLabel", 12)
	theme.set_constant(&"icon_size", &"HostChip", 14)
	theme.set_constant(&"dimmed_percent", &"HostChip", 45)
	# Gap between a tab's title and its host chip, drawn by RepoTabBar.
	theme.set_constant(&"tab_gap", &"HostChip", 6)
	_variation(theme, &"HomeRow", &"Button")
	theme.set_stylebox(&"normal", &"HomeRow", _box(Color.TRANSPARENT, 4))
	theme.set_stylebox(&"hover", &"HomeRow", _box(p.hovered, 4))
	theme.set_stylebox(&"pressed", &"HomeRow", _box(p.selected, 4))
	theme.set_stylebox(&"hover_pressed", &"HomeRow", _box(p.selected, 4))
	theme.set_stylebox(&"focus", &"HomeRow", _box(Color.TRANSPARENT, 4, Vector4.ZERO, p.accent, 1))
	_variation(theme, &"HomeRowBox", &"MarginContainer")
	for side: String in ["left", "right"]:
		theme.set_constant(&"margin_" + side, &"HomeRowBox", 8)
	for side: String in ["top", "bottom"]:
		theme.set_constant(&"margin_" + side, &"HomeRowBox", 4)
	_variation(theme, &"HomeCard", &"ChoiceRow")
	# A clone's card is disabled (its buttons aren't) and looks the same.
	theme.set_stylebox(&"disabled", &"HomeCard", theme.get_stylebox(&"normal", &"ChoiceRow"))
	_variation(theme, &"HomeCardBox", &"ChoiceRowBox")
	for side: String in ["top", "bottom"]:
		theme.set_constant(&"margin_" + side, &"HomeCardBox", 8)
	_variation(theme, &"HomeCardLine", &"HBoxContainer")
	theme.set_constant(&"separation", &"HomeCardLine", 6)
	_variation(theme, &"HomeCardFoot", &"HBoxContainer")
	theme.set_constant(&"separation", &"HomeCardFoot", 16)
	# The buttons on a card's third line: their text lines up with the lines
	# above, the hover background reaches past it.
	_variation(theme, &"HomeCardButton", &"Button")
	for state: Array in [[&"normal", Color.TRANSPARENT], [&"hover", Color(p.text, 0.1)],
			[&"pressed", Color(p.accent, 0.25)], [&"hover_pressed", Color(p.accent, 0.35)]]:
		var card_button: StyleBoxFlat = _box(state[1], 4, Vector4(0, 2, 0, 2))
		card_button.expand_margin_left = 6.0
		card_button.expand_margin_right = 6.0
		theme.set_stylebox(state[0], &"HomeCardButton", card_button)
	for state: StringName in [&"font_color", &"font_hover_color", &"font_pressed_color", &"font_hover_pressed_color"]:
		theme.set_color(state, &"HomeCardButton", p.accent_text)
	_variation(theme, &"HomeCardIconButton", &"ToolbarButton")
	for state: Array in [[&"normal", Color.TRANSPARENT], [&"hover", Color(p.text, 0.1)],
			[&"pressed", Color(p.accent, 0.25)], [&"hover_pressed", Color(p.accent, 0.35)]]:
		theme.set_stylebox(state[0], &"HomeCardIconButton", _box(state[1], 4, Vector4(4, 4, 4, 4)))
	theme.set_constant(&"card_width", &"Home", 240)
	theme.set_constant(&"card_line", &"Home", 24)
	theme.set_constant(&"card_name_min", &"Home", 96)
	# A card's list of worktrees: scrolls past this height.
	theme.set_constant(&"worktrees_height", &"Home", 320)
	theme.set_constant(&"worktrees_width", &"Home", 200)
	theme.set_constant(&"scrollbar_gap", &"Home", 8)
	_variation(theme, &"HomeCards", &"GridContainer")
	theme.set_constant(&"h_separation", &"HomeCards", 8)
	theme.set_constant(&"v_separation", &"HomeCards", 8)
	theme.set_constant(&"max_width", &"Home", 1040)
	theme.set_constant(&"margin", &"Home", 24)
	theme.set_constant(&"icon_size", &"Home", 16)
	theme.set_constant(&"no_match_height", &"Home", 180)
	theme.set_constant(&"width", &"ScanDialog", 760)
	# Activity (docs/ACTIVITY.md) shares Home's page, rows and sections: its
	# top bar, a repository's heading within a day and the branch column.
	_variation(theme, &"HomeViewTitle", &"HBoxContainer")
	theme.set_constant(&"separation", &"HomeViewTitle", 8)
	_variation(theme, &"ActivityBar", &"HBoxContainer")
	theme.set_constant(&"separation", &"ActivityBar", 4)
	_variation(theme, &"ActivityRepo", &"Label")
	theme.set_font(&"font", &"ActivityRepo", bold_font())
	theme.set_font_size(&"font_size", &"ActivityRepo", 13)
	# A branch's subheading in the panel: its icon and name, muted.
	_variation(theme, &"ActivityBranchHeading", &"HBoxContainer")
	theme.set_constant(&"separation", &"ActivityBranchHeading", 6)
	_variation(theme, &"ActivityBranchName", &"Label")
	theme.set_color(&"font_color", &"ActivityBranchName", p.text_muted)
	theme.set_font_size(&"font_size", &"ActivityBranchName", 12)
	theme.set_constant(&"branch_heading_height", &"Activity", 26)
	theme.set_constant(&"branch_icon", &"Activity", 14)
	_variation(theme, &"ActivityRepoDivider", &"HSeparator")
	theme.set_constant(&"separation", &"ActivityRepoDivider", 14)
	# The week shown while another week is read: content kept, faded.
	theme.set_constant(&"held_alpha", &"Activity", 45)
	theme.set_constant(&"chip_icon", &"Activity", 14)
	theme.set_constant(&"heading_height", &"Activity", 34)
	_variation(theme, &"ActivityBarDivider", &"VSeparator")
	theme.set_constant(&"separation", &"ActivityBarDivider", 25)
	var bar_divider: StyleBoxLine = StyleBoxLine.new()
	bar_divider.color = p.border
	bar_divider.vertical = true
	bar_divider.grow_begin = -6.0
	bar_divider.grow_end = -6.0
	theme.set_stylebox(&"separator", &"ActivityBarDivider", bar_divider)
	_variation(theme, &"ActivityChips", &"HFlowContainer")
	theme.set_constant(&"h_separation", &"ActivityChips", 6)
	theme.set_constant(&"v_separation", &"ActivityChips", 6)
	_variation(theme, &"ActivityChip", &"PanelContainer")
	theme.set_stylebox(&"panel", &"ActivityChip", _box(Color(p.text, 0.07), 10, Vector4(8, 3, 10, 3)))
	_variation(theme, &"ActivityChipLine", &"HBoxContainer")
	theme.set_constant(&"separation", &"ActivityChipLine", 5)
	_variation(theme, &"ActivityChipLabel", &"Label")
	theme.set_color(&"font_color", &"ActivityChipLabel", p.text)
	_variation(theme, &"ActivityRowLine", &"HBoxContainer")
	theme.set_constant(&"separation", &"ActivityRowLine", 8)
	theme.set_constant(&"max_width", &"Activity", 1600)
	theme.set_constant(&"panel_width", &"Activity", 400)
	theme.set_constant(&"stack_width", &"Activity", 1180)
	_variation(theme, &"ActivitySplit", &"BoxContainer")
	theme.set_constant(&"separation", &"ActivitySplit", 16)
	_variation(theme, &"ActivityPanel", &"PanelContainer")
	theme.set_stylebox(&"panel", &"ActivityPanel", _box(p.surface, 10, Vector4(16, 14, 16, 14), p.border, 1))
	_variation(theme, &"ActivityPanelColumn", &"VBoxContainer")
	theme.set_constant(&"separation", &"ActivityPanelColumn", 2)
	# The grid (ActivityGrid): cells shaded in the accent colour by steps.
	theme.set_constant(&"cell_width", &"ActivityGrid", 72)
	theme.set_constant(&"cell_height", &"ActivityGrid", 40)
	theme.set_constant(&"gap", &"ActivityGrid", 6)
	theme.set_constant(&"header_height", &"ActivityGrid", 32)
	theme.set_constant(&"left_gap", &"ActivityGrid", 18)
	theme.set_constant(&"left_width", &"ActivityGrid", 48)
	theme.set_constant(&"band_margin", &"ActivityGrid", 6)
	theme.set_constant(&"name_padding", &"ActivityGrid", 24)
	theme.set_constant(&"name_max_width", &"ActivityGrid", 200)
	theme.set_constant(&"radius", &"ActivityGrid", 6)
	theme.set_font(&"name_font", &"ActivityGrid", bold_font())
	theme.set_color(&"font_color", &"ActivityGrid", p.text)
	theme.set_color(&"header_color", &"ActivityGrid", p.text_muted)
	theme.set_color(&"shade_0", &"ActivityGrid", Color(p.text, 0.06))
	for level: int in [1, 2, 3, 4]:
		theme.set_color(&"shade_%d" % level, &"ActivityGrid", Color(p.accent, float([0.3, 0.5, 0.75, 1.0][level - 1])))
	theme.set_color(&"future_border", &"ActivityGrid", p.border)
	theme.set_color(&"pending_color", &"ActivityGrid", Color(p.text, 0.03))
	theme.set_color(&"hover_border", &"ActivityGrid", Color(p.text, 0.6))
	theme.set_color(&"pick_color", &"ActivityGrid", p.text)
	theme.set_color(&"band_color", &"ActivityGrid", Color(p.accent, 0.14))
	theme.set_color(&"band_border", &"ActivityGrid", Color(p.accent, 0.45))
	theme.set_color(&"band_hover_color", &"ActivityGrid", Color(p.text, 0.05))
	theme.set_color(&"left_bg", &"ActivityGrid", Color(p.modified, 0.18))
	theme.set_color(&"left_color", &"ActivityGrid", p.modified)
	_add_loading(theme, p)


## `LoadingIndicator`: the caption, the spinner and the corner pill over
## content that is loading again.
static func _add_loading(theme: Theme, p: Palette) -> void:
	const T: StringName = &"LoadingIndicator"
	theme.set_color(&"caption_color", T, p.text_muted)
	theme.set_color(&"backdrop", T, p.background)
	theme.set_color(&"spinner_color", T, p.accent)
	theme.set_color(&"spinner_track", T, Color(p.accent, 0.18))
	theme.set_constant(&"spinner_size", T, 26)
	# LoadingSpinner's, beside text ("Checking…")
	theme.set_constant(&"inline_size", T, 13)
	theme.set_constant(&"gap", T, 12)
	theme.set_constant(&"line_height", T, LOADING_LINE)
	# Content under a loading line that starts with a rounded panel: the line
	# runs in its own strip above, never across the panel's rounding.
	_variation(theme, &"BelowLoadingLine", &"MarginContainer")
	theme.set_constant(&"margin_top", &"BelowLoadingLine", LOADING_LINE)


## Check boxes, radio buttons and switches everywhere: the commit
## pick box's look (`PickBox`), drawn as icons in the theme's colours so
## `CheckBox`, `CheckButton`, `PopupMenu` and `Tree` match. Filled with the
## accent and a readable tick when on, an outline in the muted text colour
## when off; disabled ones at 40%. The icons carry their colours, so the
## check colours that would tint them are white.
static func _add_checks(theme: Theme, p: Palette) -> void:
	var on: String = p.accent.to_html(false)
	var mark: String = readable_text([p.accent], DARK_TEXT).to_html(false)
	var off: String = p.text_muted.to_html(false)
	for disabled: bool in [false, true]:
		var suffix: String = "_disabled" if disabled else ""
		var alpha: float = 0.4 if disabled else 1.0
		var checked: DPITexture = _check_icon("check", on, mark, alpha)
		var unchecked: DPITexture = _check_icon("box", off, mark, alpha)
		var radio_checked: DPITexture = _check_icon("radio", on, mark, alpha)
		var radio_unchecked: DPITexture = _check_icon("circle", off, mark, alpha)
		for type: StringName in [&"CheckBox", &"PopupMenu"]:
			theme.set_icon(StringName("checked" + suffix), type, checked)
			theme.set_icon(StringName("unchecked" + suffix), type, unchecked)
			theme.set_icon(StringName("radio_checked" + suffix), type, radio_checked)
			theme.set_icon(StringName("radio_unchecked" + suffix), type, radio_unchecked)
		theme.set_icon(StringName("checked" + suffix), &"Tree", checked)
		theme.set_icon(StringName("unchecked" + suffix), &"Tree", unchecked)
		theme.set_icon(StringName("indeterminate" + suffix), &"Tree", _check_icon("partial", on, off, alpha))
		var switch_on: DPITexture = _check_icon("switch_on", on, mark, alpha)
		var switch_off: DPITexture = _check_icon("switch_off", off, mark, alpha)
		for mirrored: String in ["", "_mirrored"]:
			theme.set_icon(StringName("checked" + suffix + mirrored), &"CheckButton", switch_on)
			theme.set_icon(StringName("unchecked" + suffix + mirrored), &"CheckButton", switch_off)
	theme.set_color(&"checkbox_checked_color", &"CheckBox", Color.WHITE)
	theme.set_color(&"checkbox_unchecked_color", &"CheckBox", Color.WHITE)
	theme.set_color(&"button_checked_color", &"CheckButton", Color.WHITE)
	theme.set_color(&"button_unchecked_color", &"CheckButton", Color.WHITE)


## One check icon: `kind` is `check`, `box`, `partial`, `radio`, `circle`,
## `switch_on` or `switch_off`; `color` fills (on) or outlines (off), `mark`
## is the tick, dot or knob on a filled one and the outline around
## `partial`'s filled square. Cached by its SVG.
static func _check_icon(kind: String, color: String, mark: String, alpha: float) -> DPITexture:
	var width: int = 28 if kind.begins_with("switch") else 16
	var svg: String = '<svg xmlns="http://www.w3.org/2000/svg" width="%d" height="16" opacity="%.2f">' % [width, alpha]
	match kind:
		"check":
			svg += '<rect x="1" y="1" width="14" height="14" rx="3" fill="#%s"/>' % color
			svg += '<path d="M4.5 8.25l2.5 2.5 4.5-5" fill="none" stroke="#%s" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>' % mark
		"partial":
			svg += '<rect x="1.5" y="1.5" width="13" height="13" rx="2.5" fill="none" stroke="#%s"/>' % mark
			svg += '<rect x="4.5" y="4.5" width="7" height="7" rx="1.5" fill="#%s"/>' % color
		"box":
			svg += '<rect x="1.5" y="1.5" width="13" height="13" rx="2.5" fill="none" stroke="#%s"/>' % color
		"radio":
			svg += '<circle cx="8" cy="8" r="7" fill="#%s"/><circle cx="8" cy="8" r="2.75" fill="#%s"/>' % [color, mark]
		"circle":
			svg += '<circle cx="8" cy="8" r="6.5" fill="none" stroke="#%s"/>' % color
		"switch_on":
			svg += '<rect x="1" y="2" width="26" height="12" rx="6" fill="#%s"/><circle cx="21" cy="8" r="4" fill="#%s"/>' % [color, mark]
		"switch_off":
			svg += '<rect x="1.5" y="2.5" width="25" height="11" rx="5.5" fill="none" stroke="#%s"/><circle cx="7" cy="8" r="3.5" fill="#%s"/>' % [color, color]
	svg += "</svg>"
	if not _checks.has(svg):
		_checks[svg] = DPITexture.create_from_string(svg)
	return _checks[svg]


## The options popover of filter fields and panes (`OptionsPopover`): sections with a muted title and a Clear link, rows of
## a muted name and a control, segmented either/or choices filled with the
## accent where chosen, and toggle chips that fill when on.
static func _add_options(theme: Theme, p: Palette) -> void:
	var accent_text: Color = readable_text([p.accent, p.accent.lightened(0.08)], p.text)
	var focus: StyleBoxFlat = _box(Color.TRANSPARENT, 4, Vector4.ZERO, p.accent, 1)
	focus.expand_margin_left = 1
	focus.expand_margin_right = 1
	focus.expand_margin_top = 1
	focus.expand_margin_bottom = 1
	_variation(theme, &"OptionsPopover", &"PopupPanel")
	theme.set_stylebox(&"panel", &"OptionsPopover", _box(p.surface, 6, Vector4(12, 10, 12, 12), p.border, 1))
	# The view switch's ⋯ popover: rows of views, a line under the pinned ones.
	_variation(theme, &"ViewsPopover", &"PopupPanel")
	theme.set_stylebox(&"panel", &"ViewsPopover", _box(p.surface, 6, Vector4(4, 4, 4, 4), p.border, 1))
	theme.set_stylebox(&"hover", &"ViewsPopover", _box(p.hovered, 4))
	theme.set_stylebox(&"selected", &"ViewsPopover", _box(p.selected_focus, 4))
	theme.set_constant(&"width", &"ViewsPopover", 230)
	theme.set_constant(&"row_height", &"ViewsPopover", 28)
	theme.set_constant(&"line_gap", &"ViewsPopover", 9)
	theme.set_constant(&"padding", &"ViewsPopover", 8)
	theme.set_constant(&"h_separation", &"ViewsPopover", 8)
	theme.set_constant(&"icon_size", &"ViewsPopover", 16)
	theme.set_color(&"font_color", &"ViewsPopover", p.text)
	theme.set_color(&"grip_color", &"ViewsPopover", Color(1, 1, 1, 0.5))
	theme.set_color(&"eye_off_color", &"ViewsPopover", Color(1, 1, 1, 0.45))
	theme.set_color(&"line_color", &"ViewsPopover", p.border)
	theme.set_color(&"drop_color", &"ViewsPopover", p.accent)
	_variation(theme, &"OptionsSections", &"VBoxContainer")
	theme.set_constant(&"separation", &"OptionsSections", 10)
	# Sections are split by a full-width line, not boxed: no cards in the card.
	_variation(theme, &"OptionsDivider", &"HSeparator")
	var divider: StyleBoxLine = StyleBoxLine.new()
	divider.color = p.border
	divider.grow_begin = 11.0
	divider.grow_end = 11.0
	theme.set_stylebox(&"separator", &"OptionsDivider", divider)
	theme.set_constant(&"separation", &"OptionsDivider", 1)
	_variation(theme, &"OptionsSectionBox", &"VBoxContainer")
	theme.set_constant(&"separation", &"OptionsSectionBox", 8)
	_variation(theme, &"OptionsSectionHeader", &"HBoxContainer")
	theme.set_constant(&"separation", &"OptionsSectionHeader", 6)
	theme.set_constant(&"icon_size", &"OptionsSectionIcon", 14)
	theme.set_color(&"icon_color", &"OptionsSectionIcon", p.accent_text)
	_variation(theme, &"OptionsSectionTitle", &"Label")
	theme.set_color(&"font_color", &"OptionsSectionTitle", p.text)
	theme.set_font(&"font", &"OptionsSectionTitle", bold_font())
	theme.set_font_size(&"font_size", &"OptionsSectionTitle", 13)
	# Clear: a pill tinted with the accent, a cross and the word.
	_variation(theme, &"OptionsClear", &"Button")
	var clear: Vector4 = Vector4(6, 1, 9, 1)
	theme.set_stylebox(&"normal", &"OptionsClear", _box(Color(p.accent, 0.16), 10, clear))
	theme.set_stylebox(&"hover", &"OptionsClear", _box(Color(p.accent, 0.3), 10, clear))
	theme.set_stylebox(&"pressed", &"OptionsClear", _box(Color(p.accent, 0.4), 10, clear))
	theme.set_stylebox(&"hover_pressed", &"OptionsClear", _box(Color(p.accent, 0.4), 10, clear))
	var clear_focus: StyleBoxFlat = focus.duplicate() as StyleBoxFlat
	clear_focus.set_corner_radius_all(11)
	theme.set_stylebox(&"focus", &"OptionsClear", clear_focus)
	theme.set_font(&"font", &"OptionsClear", bold_font())
	theme.set_font_size(&"font_size", &"OptionsClear", 11)
	theme.set_constant(&"h_separation", &"OptionsClear", 3)
	theme.set_constant(&"icon_max_width", &"OptionsClear", 12)
	for color: StringName in [&"font_color", &"font_hover_color", &"font_focus_color", &"font_pressed_color",
			&"font_hover_pressed_color", &"icon_normal_color", &"icon_hover_color", &"icon_focus_color",
			&"icon_pressed_color", &"icon_hover_pressed_color"]:
		theme.set_color(color, &"OptionsClear", p.accent_text)
	_variation(theme, &"OptionsRows", &"GridContainer")
	theme.set_constant(&"h_separation", &"OptionsRows", 12)
	theme.set_constant(&"v_separation", &"OptionsRows", 8)
	_variation(theme, &"OptionsRowLabel", &"Label")
	theme.set_color(&"font_color", &"OptionsRowLabel", p.text_muted)
	theme.set_font_size(&"font_size", &"OptionsRowLabel", 13)
	theme.set_constant(&"max_width", &"OptionsPopover", 400)
	# A text row (Search's Files): the theme's field, its text a size down.
	_variation(theme, &"OptionsText", &"LineEdit")
	theme.set_font_size(&"font_size", &"OptionsText", 13)
	theme.set_constant(&"minimum_character_width", &"OptionsText", 18)
	# Toggle chips wrap in a flow row.
	_variation(theme, &"OptionsChips", &"HFlowContainer")
	theme.set_constant(&"h_separation", &"OptionsChips", 6)
	theme.set_constant(&"v_separation", &"OptionsChips", 6)
	# Check rows (a dynamic list such as the shelves' branches) scroll.
	_variation(theme, &"OptionsChecks", &"VBoxContainer")
	theme.set_constant(&"separation", &"OptionsChecks", 0)
	theme.set_constant(&"checks_max_height", &"OptionsPopover", 280)
	_variation(theme, &"OptionsCheck", &"CheckBox")
	theme.set_stylebox(&"normal", &"OptionsCheck", _box(Color.TRANSPARENT, 4, Vector4(6, 4, 8, 4)))
	theme.set_stylebox(&"pressed", &"OptionsCheck", _box(Color.TRANSPARENT, 4, Vector4(6, 4, 8, 4)))
	theme.set_stylebox(&"hover", &"OptionsCheck", _box(p.hover, 4, Vector4(6, 4, 8, 4)))
	theme.set_stylebox(&"hover_pressed", &"OptionsCheck", _box(p.hover, 4, Vector4(6, 4, 8, 4)))
	theme.set_stylebox(&"focus", &"OptionsCheck", focus)
	theme.set_constant(&"h_separation", &"OptionsCheck", 8)
	# A row's own icon (a branch) keeps its colour: the box shows it is on.
	for color: StringName in [&"icon_pressed_color", &"icon_hover_pressed_color"]:
		theme.set_color(color, &"OptionsCheck", Color.WHITE)
	# Segmented controls: joined buttons, the chosen one in the accent.
	_variation(theme, &"Segmented", &"HBoxContainer")
	theme.set_constant(&"separation", &"Segmented", 0)
	var segment: Vector4 = Vector4(9, 3, 10, 3)
	for part: StringName in [&"SegmentedButton", &"SegmentedButtonFirst", &"SegmentedButtonLast", &"SegmentedButtonOnly"]:
		_variation(theme, part, &"Button")
		var left: bool = part == &"SegmentedButtonFirst" or part == &"SegmentedButtonOnly"
		var right: bool = part == &"SegmentedButtonLast" or part == &"SegmentedButtonOnly"
		for state: Array in [[&"normal", p.raised, p.border], [&"hover", p.hover, p.border],
				[&"pressed", p.accent, p.accent], [&"hover_pressed", p.accent.lightened(0.08), p.accent.lightened(0.08)],
				[&"disabled", Color(p.raised, 0.5), p.border]]:
			var box: StyleBoxFlat = _box(state[1], 0, segment, state[2], 1)
			# Neighbours share one line: every segment but the first drops its left border.
			if not left:
				box.border_width_left = 0
			box.corner_radius_top_left = 4 if left else 0
			box.corner_radius_bottom_left = 4 if left else 0
			box.corner_radius_top_right = 4 if right else 0
			box.corner_radius_bottom_right = 4 if right else 0
			theme.set_stylebox(state[0], part, box)
		theme.set_stylebox(&"focus", part, focus)
		theme.set_font_size(&"font_size", part, 13)
		theme.set_constant(&"h_separation", part, 5)
		for color: StringName in [&"font_color", &"font_hover_color", &"font_focus_color"]:
			theme.set_color(color, part, p.text)
		for color: StringName in [&"icon_normal_color", &"icon_hover_color", &"icon_focus_color"]:
			theme.set_color(color, part, p.text_muted)
		for color: StringName in [&"font_pressed_color", &"font_hover_pressed_color", &"icon_pressed_color",
				&"icon_hover_pressed_color"]:
			theme.set_color(color, part, accent_text)
	# Quiet ones, in a toolbar (Compare's Changes | Versions): one outline,
	# the chosen one raised in the text colour, the others muted.
	_variation(theme, &"QuietSegmented", &"HBoxContainer")
	theme.set_constant(&"separation", &"QuietSegmented", 0)
	var quiet: Vector4 = Vector4(10, 4, 10, 4)
	for part: StringName in [&"QuietSegmentedButton", &"QuietSegmentedButtonFirst", &"QuietSegmentedButtonLast",
			&"QuietSegmentedButtonOnly"]:
		_variation(theme, part, &"Button")
		var left: bool = part == &"QuietSegmentedButtonFirst" or part == &"QuietSegmentedButtonOnly"
		var right: bool = part == &"QuietSegmentedButtonLast" or part == &"QuietSegmentedButtonOnly"
		for state: Array in [[&"normal", Color.TRANSPARENT], [&"hover", p.hover],
				[&"pressed", Color(p.text, 0.14)], [&"hover_pressed", Color(p.text, 0.18)],
				[&"disabled", Color.TRANSPARENT]]:
			var box: StyleBoxFlat = _box(state[1], 0, quiet, p.border, 1)
			if not left:
				box.border_width_left = 0
			box.corner_radius_top_left = 4 if left else 0
			box.corner_radius_bottom_left = 4 if left else 0
			box.corner_radius_top_right = 4 if right else 0
			box.corner_radius_bottom_right = 4 if right else 0
			theme.set_stylebox(state[0], part, box)
		theme.set_stylebox(&"focus", part, focus)
		for color: StringName in [&"font_color", &"font_hover_color", &"font_focus_color"]:
			theme.set_color(color, part, p.text_muted)
		for color: StringName in [&"font_pressed_color", &"font_hover_pressed_color"]:
			theme.set_color(color, part, p.text)
	# Toggle chips: an outlined pill, filled with the accent when on.
	_variation(theme, &"ToggleChip", &"Button")
	var chip: Vector4 = Vector4(8, 2, 10, 2)
	theme.set_stylebox(&"normal", &"ToggleChip", _box(Color.TRANSPARENT, 11, chip, p.border, 1))
	theme.set_stylebox(&"hover", &"ToggleChip", _box(p.hover, 11, chip, p.border, 1))
	theme.set_stylebox(&"pressed", &"ToggleChip", _box(p.accent, 11, chip, p.accent, 1))
	theme.set_stylebox(&"hover_pressed", &"ToggleChip", _box(p.accent.lightened(0.08), 11, chip, p.accent.lightened(0.08), 1))
	theme.set_stylebox(&"disabled", &"ToggleChip", _box(Color.TRANSPARENT, 11, chip, Color(p.border, 0.5), 1))
	# A greyed chip that is on (`OptionsPopover.set_disabled`): a faint fill.
	theme.set_stylebox(&"disabled_on", &"ToggleChip", _box(Color(p.accent, 0.22), 11, chip, Color(p.accent, 0.22), 1))
	var chip_focus: StyleBoxFlat = focus.duplicate() as StyleBoxFlat
	chip_focus.set_corner_radius_all(12)
	theme.set_stylebox(&"focus", &"ToggleChip", chip_focus)
	theme.set_font_size(&"font_size", &"ToggleChip", 13)
	theme.set_constant(&"h_separation", &"ToggleChip", 5)
	for color: StringName in [&"font_color", &"font_hover_color", &"font_focus_color"]:
		theme.set_color(color, &"ToggleChip", p.text)
	for color: StringName in [&"icon_normal_color", &"icon_hover_color", &"icon_focus_color"]:
		theme.set_color(color, &"ToggleChip", p.text_muted)
	for color: StringName in [&"font_pressed_color", &"font_hover_pressed_color", &"icon_pressed_color",
			&"icon_hover_pressed_color"]:
		theme.set_color(color, &"ToggleChip", accent_text)
	theme.set_color(&"font_disabled_color", &"ToggleChip", Color(p.text_muted, 0.6))
	theme.set_color(&"icon_disabled_color", &"ToggleChip", Color(p.text_muted, 0.4))


## Frame `frame` of the busy spinner, in the icon grey of the light or dark
## theme.
static func spinner(frame: int, light: bool) -> Texture2D:
	var key: Vector2i = Vector2i(frame % SPINNER_FRAMES, 1 if light else 0)
	if not _spinners.has(key):
		var grey: String = (LIGHT_ICON_GREY if light else DARK_ICON_GREY).to_html(false)
		var angle: float = 360.0 * float(key.x) / float(SPINNER_FRAMES)
		var svg: String = '<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" fill="none" stroke="#%s" stroke-width="2" stroke-linecap="round">' % grey
		svg += '<circle cx="8" cy="8" r="5.5" stroke-opacity=".25"/>'
		svg += '<path d="M8 2.5a5.5 5.5 0 0 1 5.5 5.5" transform="rotate(%.1f 8 8)"/></svg>' % angle
		_spinners[key] = DPITexture.create_from_string(svg)
	return _spinners[key]


## The cursor of middle-click autoscroll: a dot with a triangle on the side
## `pointing` names (-1, 0 or 1 an axis), or on each side `axes` can scroll to
## when it points nowhere. Black with a white outline, so it shows on both
## themes; its hotspot is its middle.
static func scroll_cursor(pointing: Vector2i, axes: Vector2i, scale: float) -> Image:
	var shapes: String = '<circle cx="16" cy="16" r="2.6"/>'
	if pointing != Vector2i.ZERO:
		shapes += _cursor_triangle(Vector2(pointing).angle() + PI / 2.0, "16 3 21 10 11 10")
	else:
		for side: Vector2i in [Vector2i.UP, Vector2i.RIGHT, Vector2i.DOWN, Vector2i.LEFT]:
			if axes[side.abs().max_axis_index()] == 1:
				shapes += _cursor_triangle(Vector2(side).angle() + PI / 2.0, "16 5 20 10 12 10")
	var svg: String = '<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32">'
	# The outline first, the shapes over it.
	svg += '<g fill="#fff" stroke="#fff" stroke-width="2.4" stroke-linejoin="round">%s</g>' % shapes
	svg += '<g fill="#111">%s</g></svg>' % shapes
	var key: String = "%.2f:%s" % [scale, svg]
	if not _cursors.has(key):
		var image: Image = Image.new()
		# Cursors are 256 px at most.
		image.load_svg_from_string(svg, clampf(scale, 1.0, 8.0))
		_cursors[key] = image
	return _cursors[key]


static func _cursor_triangle(angle: float, points: String) -> String:
	return '<polygon points="%s" transform="rotate(%d 16 16)"/>' % [points, roundi(rad_to_deg(angle))]


## A small dot of `color`, such as a repo tab's attention dot.
static func dot(color: Color) -> Texture2D:
	if not _dots.has(color):
		var svg: String = '<svg xmlns="http://www.w3.org/2000/svg" width="12" height="16">'
		svg += '<circle cx="6" cy="8" r="3.5" fill="#%s"/></svg>' % color.to_html(false)
		_dots[color] = DPITexture.create_from_string(svg)
	return _dots[color]


## The interface font, bolder: titles and names.
static func bold_font() -> Font:
	var font: FontVariation = FontVariation.new()
	font.base_font = ThemeDB.fallback_font
	font.variation_embolden = 0.6
	return font


## The interface font, slanted: names that are there for now. Godot reads the
## slant from the x axis (the y one would raise each letter's right side).
static func italic_font() -> FontVariation:
	var font: FontVariation = FontVariation.new()
	font.base_font = ThemeDB.fallback_font
	font.variation_transform = Transform2D(Vector2(1.0, 0.2), Vector2(0.0, 1.0), Vector2.ZERO)
	return font


static func mono_font() -> SystemFont:
	var font: SystemFont = SystemFont.new()
	font.font_names = MONO_FONTS
	return font


## The colours swapped in the icons: none in the dark theme.
static func icon_color_map(light: bool) -> Dictionary:
	var colors: Dictionary = {}
	if light:
		for from: String in LIGHT_ICON_COLORS:
			colors[Color(from)] = Color(LIGHT_ICON_COLORS[from])
	return colors


## Recolours every icon in place, so the controls that show one follow the
## theme. Each is drawn again from its SVG at the interface's scale. The
## exceptions are loaded too: an icon only drawn with `draw_texture_rect`
## (no node holds it) would otherwise be freed after each draw.
static func recolor_icons(light: bool) -> void:
	var colors: Dictionary = icon_color_map(light)
	for file: String in ResourceLoader.list_directory(ICON_DIR):
		if file.get_extension() != "svg":
			continue
		if not _icons.has(file):
			var loaded: DPITexture = load(ICON_DIR.path_join(file)) as DPITexture
			if loaded == null:
				push_warning("%s isn't imported as a DPITexture" % file)
				continue
			_icons[file] = loaded
		if StringName(file.get_basename()) in ICON_EXCEPTIONS:
			continue
		if _icons[file].color_map != colors:
			_icons[file].color_map = colors


## The gitbello logo, drawn from its SVG at the interface's scale.
static func logo() -> Texture2D:
	return load(LOGO) as Texture2D


## The icon `name` (an SVG in `ICON_DIR` without its extension).
static func icon(name: StringName) -> Texture2D:
	return load(ICON_DIR.path_join("%s.svg" % name)) as Texture2D


## The icon `name` drawn `side` pixels wide (empty states): the SVG
## rasterised at that size rather than the 16 px icon stretched, in the
## current theme's colours (call again after a theme change).
static func large_icon(name: StringName, side: int) -> Texture2D:
	var source: DPITexture = icon(name) as DPITexture
	if source == null or source.get_width() <= 0 or side <= 0:
		return icon(name)
	var key: String = "%s:%d:%s" % [name, side, str(source.color_map.hash())]
	if not _large.has(key):
		var copy: DPITexture = source.duplicate() as DPITexture
		copy.base_scale = source.base_scale * float(side) / float(source.get_width())
		_large[key] = copy
	return _large[key]


## The icon `name` in white, for a colour given by `modulate`: the shared
## icon is grey, darker in the light theme, which would darken the colour.
static func tintable_icon(name: StringName) -> Texture2D:
	if name in ICON_EXCEPTIONS:
		return icon(name)
	if not _tintable.has(name):
		var copy: DPITexture = (icon(name) as DPITexture).duplicate() as DPITexture
		copy.color_map = {DARK_ICON_GREY: Color.WHITE}
		_tintable[name] = copy
	return _tintable[name]


## Icon `name` drawn in `color`, for places that cannot tint a texture (a tab's
## icon, a menu row), `side` pixels wide when given (0: its own size).
static func tinted_icon(name: StringName, color: Color, side: int = 0) -> Texture2D:
	var key: String = "%s:%s:%d" % [name, color.to_html(), side]
	if not _tinted.has(key):
		var source: DPITexture = icon(name) as DPITexture
		var copy: DPITexture = source.duplicate() as DPITexture
		copy.color_map = {DARK_ICON_GREY: color}
		if side > 0 and source.get_width() > 0:
			copy.base_scale = source.base_scale * float(side) / float(source.get_width())
		_tinted[key] = copy
	return _tinted[key]


## A dot of `color` the size of an icon, such as an accent colour to pick.
## Its rim is a little darker, so it shows on a background of about its colour.
static func swatch(color: Color) -> Texture2D:
	if not _swatches.has(color):
		var svg: String = '<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16">'
		svg += '<circle cx="8" cy="8" r="6" fill="#%s" stroke="#%s"/></svg>' % [
				color.to_html(false), color.darkened(0.25).to_html(false)]
		_swatches[color] = DPITexture.create_from_string(svg)
	return _swatches[color]


static func _variation(theme: Theme, variation: StringName, base: StringName) -> void:
	theme.set_type_variation(variation, base)


## The stack bar over History and Changes (`StackBar`): compact chips, the
## current one outlined, an amber mark when out of date, a merged badge; the
## merged strip under it in amber, the paused note in grey.
static func _add_stack_bar(theme: Theme, p: Palette) -> void:
	_variation(theme, &"StackBar", &"PanelContainer")
	var bar: StyleBoxFlat = _box(p.surface, 0, Vector4(10, 3, 6, 3))
	bar.border_color = p.border
	bar.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"StackBar", bar)
	theme.set_constant(&"separation", &"StackBar", 6)
	theme.set_constant(&"icon_size", &"StackBar", 16)
	theme.set_color(&"icon_color", &"StackBar", p.text_muted)
	_variation(theme, &"StackBarRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"StackBarRow", 6)
	var chip: Vector4 = Vector4(7, 2, 7, 2)
	for entry: Array in [[&"StackChip", Color.TRANSPARENT, Color.TRANSPARENT],
			[&"StackChipHover", p.hover, Color.TRANSPARENT],
			[&"StackChipCurrent", Color(p.accent, 0.12), p.accent],
			[&"StackChipCurrentHover", Color(p.accent, 0.22), p.accent]]:
		_variation(theme, entry[0], &"PanelContainer")
		theme.set_stylebox(&"panel", entry[0], _box(entry[1], 5, chip, entry[2], 1))
		theme.set_stylebox(&"focus", entry[0], _box(Color.TRANSPARENT, 5, Vector4.ZERO, p.accent, 2))
	theme.set_constant(&"separation", &"StackChip", 5)
	theme.set_constant(&"max_width", &"StackChip", 220)
	theme.set_constant(&"mark_size", &"StackChip", 8)
	theme.set_color(&"out_of_date_color", &"StackChip", p.modified)
	for entry: Array in [[&"StackChipName", p.text_muted], [&"StackChipNameCurrent", p.text],
			[&"StackChipNameMerged", Color(p.text_muted, 0.7)], [&"StackSeparator", Color(p.text_muted, 0.6)]]:
		_variation(theme, entry[0], &"Label")
		theme.set_color(&"font_color", entry[0], entry[1])
	_variation(theme, &"StackMergedBadge", &"Label")
	theme.set_stylebox(&"normal", &"StackMergedBadge", _box(Color(p.added, 0.2), 8, Vector4(6, 0, 6, 1)))
	theme.set_color(&"font_color", &"StackMergedBadge", p.added)
	theme.set_font_size(&"font_size", &"StackMergedBadge", 11)
	theme.set_font(&"font", &"StackMergedBadge", bold_font())
	# The merged strip: amber like a pull, one row under the bar
	_variation(theme, &"StackStrip", &"PanelContainer")
	var strip: StyleBoxFlat = _box(p.background.blend(Color(p.modified, 0.14)), 0, Vector4(12, 3, 6, 3))
	strip.border_color = Color(p.modified, 0.5)
	strip.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"StackStrip", strip)
	theme.set_color(&"icon_color", &"StackStrip", p.modified)
	# The paused note: quiet grey, it only tells where the Restack waits
	_variation(theme, &"StackNote", &"PanelContainer")
	var note: StyleBoxFlat = _box(p.background.blend(Color(p.text, 0.06)), 0, Vector4(12, 3, 6, 3))
	note.border_color = p.border
	note.border_width_bottom = 1
	theme.set_stylebox(&"panel", &"StackNote", note)
	theme.set_color(&"icon_color", &"StackNote", p.text_muted)


## Commit profiles…: a column of profile rows beside the picked one's form.
static func _add_profiles(theme: Theme, p: Palette) -> void:
	theme.set_constant(&"width", &"CommitProfilesDialog", 820)
	theme.set_constant(&"height", &"CommitProfilesDialog", 520)
	theme.set_constant(&"min_width", &"CommitProfilesDialog", 620)
	theme.set_constant(&"min_height", &"CommitProfilesDialog", 400)
	theme.set_constant(&"list_width", &"CommitProfilesDialog", 250)
	theme.set_constant(&"column_separation", &"CommitProfilesDialog", 10)
	theme.set_constant(&"form_separation", &"CommitProfilesDialog", 10)
	theme.set_constant(&"label_separation", &"CommitProfilesDialog", 12)
	theme.set_constant(&"row_separation", &"CommitProfilesDialog", 8)
	theme.set_constant(&"avatar_size", &"CommitProfilesDialog", 28)
	theme.set_constant(&"badge_icon", &"CommitProfilesDialog", 12)
	theme.set_constant(&"chip_max_width", &"CommitProfilesDialog", 300)
	theme.set_color(&"badge_color", &"CommitProfilesDialog", p.text_muted)
	theme.set_color(&"warning_color", &"CommitProfilesDialog", p.modified)
	_variation(theme, &"ProfileRow", &"Button")
	var row: Vector4 = Vector4(8, 6, 8, 6)
	theme.set_stylebox(&"normal", &"ProfileRow", _box(Color.TRANSPARENT, 5, row))
	theme.set_stylebox(&"hover", &"ProfileRow", _box(p.hover, 5, row))
	theme.set_stylebox(&"pressed", &"ProfileRow", _box(p.hover, 5, row))
	theme.set_stylebox(&"hover_pressed", &"ProfileRow", _box(p.hover, 5, row))
	theme.set_stylebox(&"focus", &"ProfileRow", _box(Color.TRANSPARENT, 5, Vector4.ZERO, p.accent, 1))
	_variation(theme, &"ProfileRowSelected", &"ProfileRow")
	for state: StringName in [&"normal", &"hover", &"pressed", &"hover_pressed"]:
		theme.set_stylebox(state, &"ProfileRowSelected", _box(Color(p.accent, 0.22), 5, row))
	_variation(theme, &"ProfileRowLine", &"HBoxContainer")
	theme.set_constant(&"separation", &"ProfileRowLine", 8)
	_variation(theme, &"ProfileRowTexts", &"VBoxContainer")
	theme.set_constant(&"separation", &"ProfileRowTexts", 0)
	_variation(theme, &"ProfileRowTitle", &"Label")
	theme.set_font(&"font", &"ProfileRowTitle", bold_font())
	_variation(theme, &"ProfileRowEmail", &"Label")
	theme.set_color(&"font_color", &"ProfileRowEmail", p.text_muted)
	_variation(theme, &"ProfileBadges", &"HBoxContainer")
	theme.set_constant(&"separation", &"ProfileBadges", 4)
	_variation(theme, &"ProfileBadge", &"HBoxContainer")
	theme.set_constant(&"separation", &"ProfileBadge", 3)
	_variation(theme, &"ProfileBadgeText", &"Label")
	theme.set_color(&"font_color", &"ProfileBadgeText", p.text_muted)
	theme.set_font_size(&"font_size", &"ProfileBadgeText", 11)
	_variation(theme, &"ProfileInUse", &"Label")
	theme.set_color(&"font_color", &"ProfileInUse", p.text_muted)
	theme.set_font_size(&"font_size", &"ProfileInUse", 11)
	theme.set_stylebox(&"normal", &"ProfileInUse", _box(p.hover, 4, Vector4(5, 0, 5, 0)))
	_variation(theme, &"ProfileFolderChip", &"PanelContainer")
	theme.set_stylebox(&"panel", &"ProfileFolderChip", _box(p.hover, 4, Vector4(7, 1, 1, 1)))


## A box drawn inside `outer`, against its edges: a progress bar's fill in its
## track, a row or a strip inside a rounded panel. Each corner takes the outer
## corner's radius less `inset` (how far in the inner box starts) and the outer
## border, so no square corner shows past the outer rounding; its side margins
## keep it at least as wide as its two corners, so a narrow one (a fill at a
## few percent) stays round instead of squaring. `Color.TRANSPARENT` gives a
## box that draws nothing and lets the parent paint.
static func inner_box(outer: StyleBoxFlat, color: Color, inset: int = 0) -> StyleBoxFlat:
	var box: StyleBoxFlat = StyleBoxFlat.new()
	box.bg_color = color
	box.draw_center = color.a > 0.0
	var border: int = maxi(outer.border_width_left, outer.border_width_top)
	box.corner_radius_top_left = maxi(outer.corner_radius_top_left - inset - border, 0)
	box.corner_radius_top_right = maxi(outer.corner_radius_top_right - inset - border, 0)
	box.corner_radius_bottom_right = maxi(outer.corner_radius_bottom_right - inset - border, 0)
	box.corner_radius_bottom_left = maxi(outer.corner_radius_bottom_left - inset - border, 0)
	box.content_margin_left = maxi(box.corner_radius_top_left, box.corner_radius_bottom_left)
	box.content_margin_right = maxi(box.corner_radius_top_right, box.corner_radius_bottom_right)
	box.anti_aliasing = outer.anti_aliasing
	return box


## Commit group chips over the Changes list (`CommitGroupChips`): shelf
## chips' fills, a round number badge (accent-filled on the selected chip),
## the muted Ungrouped chip outlined, the failed group's warning icon.
static func _add_commit_group_chips(theme: Theme, p: Palette, margins: Vector4) -> void:
	_variation(theme, &"CommitGroupChips", &"PanelContainer")
	theme.set_stylebox(&"panel", &"CommitGroupChips", _box(Color.TRANSPARENT, 0, Vector4(6, 6, 6, 2)))
	theme.set_constant(&"max_lines", &"CommitGroupChips", 2)
	theme.set_color(&"drop_color", &"CommitGroupChips", p.accent)
	for entry: Array in [[&"CommitGroupChip", p.hover.lerp(p.surface, 0.5)], [&"CommitGroupChipHover", p.hover],
			[&"CommitGroupChipSelected", Color(p.accent, 0.25)]]:
		_variation(theme, entry[0], &"PanelContainer")
		theme.set_stylebox(&"panel", entry[0], _box(entry[1], 6, margins))
	var outline: Vector4 = margins - Vector4.ONE
	_variation(theme, &"CommitGroupChipUngrouped", &"PanelContainer")
	theme.set_stylebox(&"panel", &"CommitGroupChipUngrouped", _box(Color.TRANSPARENT, 6, outline, p.border, 1))
	_variation(theme, &"CommitGroupChipUngroupedHover", &"PanelContainer")
	theme.set_stylebox(&"panel", &"CommitGroupChipUngroupedHover", _box(p.hover, 6, outline, p.border, 1))
	_variation(theme, &"CommitGroupChipUngroupedSelected", &"PanelContainer")
	theme.set_stylebox(&"panel", &"CommitGroupChipUngroupedSelected",
			_box(Color(p.accent, 0.25), 6, outline, Color(p.accent, 0.5), 1))
	theme.set_stylebox(&"focus", &"CommitGroupChip", _box(Color.TRANSPARENT, 6, Vector4.ZERO, p.accent, 2))
	theme.set_constant(&"max_width", &"CommitGroupChip", 220)
	theme.set_constant(&"separation", &"CommitGroupChip", 6)
	theme.set_constant(&"icon_size", &"CommitGroupChip", 14)
	theme.set_color(&"warning_color", &"CommitGroupChip", p.modified)
	for entry: Array in [[&"CommitGroupChipName", p.text], [&"CommitGroupChipNameMuted", p.text_muted]]:
		_variation(theme, entry[0], &"Label")
		theme.set_color(&"font_color", entry[0], entry[1])
	var badge: Vector4 = Vector4(5, 0, 5, 0)
	for entry: Array in [[&"CommitGroupBadge", p.border], [&"CommitGroupBadgeSelected", p.accent]]:
		_variation(theme, entry[0], &"PanelContainer")
		theme.set_stylebox(&"panel", entry[0], _box(entry[1], 8, badge))
	for entry: Array in [[&"CommitGroupBadgeLabel", p.text], [&"CommitGroupBadgeLabelSelected", p.selected_text]]:
		_variation(theme, entry[0], &"Label")
		theme.set_color(&"font_color", entry[0], entry[1])
		theme.set_font_size(&"font_size", entry[0], 11)
		theme.set_font(&"font", entry[0], bold_font())


## Repository → Clean up… (`CleanupDialog`): sections of rows whose parts are
## chips, filled while they go and dashed while they stay.
static func _add_cleanup(theme: Theme, p: Palette) -> void:
	theme.set_constant(&"width", &"CleanupDialog", 860)
	theme.set_constant(&"height", &"CleanupDialog", 560)
	_variation(theme, &"CleanupList", &"VBoxContainer")
	theme.set_constant(&"separation", &"CleanupList", 0)
	var ring: StyleBoxFlat = _box(Color.TRANSPARENT, 4, Vector4.ZERO, p.accent, 1)
	_variation(theme, &"CleanupLine", &"PanelContainer")
	theme.set_stylebox(&"panel", &"CleanupLine", _box(Color.TRANSPARENT, 0, Vector4(6, 4, 8, 4)))
	theme.set_stylebox(&"focus", &"CleanupLine", ring)
	theme.set_constant(&"line_height", &"CleanupLine", 24)
	_variation(theme, &"CleanupLineRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"CleanupLineRow", 10)
	_variation(theme, &"CleanupChipFlow", &"HFlowContainer")
	theme.set_constant(&"h_separation", &"CleanupChipFlow", 6)
	theme.set_constant(&"v_separation", &"CleanupChipFlow", 6)
	var margins: Vector4 = Vector4(7, 2, 8, 2)
	_variation(theme, &"CleanupChipOn", &"PanelContainer")
	theme.set_stylebox(&"panel", &"CleanupChipOn", _box(Color(p.accent, 0.22), 4, margins, Color(p.accent, 0.55), 1))
	_variation(theme, &"CleanupChipOnHover", &"PanelContainer")
	theme.set_stylebox(&"panel", &"CleanupChipOnHover", _box(Color(p.accent, 0.32), 4, margins, p.accent, 1))
	_variation(theme, &"CleanupChipOff", &"PanelContainer")
	theme.set_stylebox(&"panel", &"CleanupChipOff", _box(Color.TRANSPARENT, 4, margins))
	_variation(theme, &"CleanupChipOffHover", &"PanelContainer")
	theme.set_stylebox(&"panel", &"CleanupChipOffHover", _box(p.hovered, 4, margins))
	theme.set_stylebox(&"focus", &"CleanupChip", ring)
	theme.set_color(&"outline_color", &"CleanupChip", Color(p.text_muted, 0.6))
	theme.set_constant(&"icon_size", &"CleanupChip", 16)
	theme.set_constant(&"off_percent", &"CleanupChip", 65)
	theme.set_constant(&"dash", &"CleanupChip", 3)
	_variation(theme, &"CleanupChipRow", &"HBoxContainer")
	theme.set_constant(&"separation", &"CleanupChipRow", 6)
	for entry: Array in [[&"CleanupChipName", p.text], [&"CleanupChipNote", p.text_muted],
			[&"CleanupChipWarning", p.modified], [&"CleanupReason", p.text_muted],
			[&"CleanupReasonDone", p.added], [&"CleanupSection", p.text]]:
		_variation(theme, entry[0], &"Label")
		theme.set_color(&"font_color", entry[0], entry[1])
	theme.set_font(&"font", &"CleanupSection", bold_font())


static func _box(color: Color, radius: int = 0, margins: Vector4 = Vector4.ZERO,
		border_color: Color = Color.TRANSPARENT, border: int = 0) -> StyleBoxFlat:
	var box: StyleBoxFlat = StyleBoxFlat.new()
	box.bg_color = color
	box.set_corner_radius_all(radius)
	box.content_margin_left = margins.x
	box.content_margin_top = margins.y
	box.content_margin_right = margins.z
	box.content_margin_bottom = margins.w
	if border > 0:
		box.border_color = border_color
		box.set_border_width_all(border)
	return box
