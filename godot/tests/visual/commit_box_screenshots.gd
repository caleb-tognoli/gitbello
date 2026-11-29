extends Node
## The commit box in numbered shots per theme, each with a 2x crop of the
## box: the summary's character count (under 50 characters: no count, 59:
## muted, 88: warning, and unfocused), then the box filled from
## `commit.template` and a pre-commit hook's rejection with Commit anyway.
## Pass --repo=<CLI fixture repo-1> --out=<directory> and set GITBELLO_CONFIG
## to a scratch config before launching windowed. It sets `commit.template`
## and adds a rejecting pre-commit hook for the run, then removes both;
## nothing is committed (throwaway fixtures only).

const MAIN: PackedScene = preload("res://app/main/main.tscn")
const WAIT_MS: int = 30_000
const TEMPLATE: String = "# Summary: TICKET-<n> what changed\nTICKET-\n\n# Why it changed\nWhy:\n\nRefs:\n"
const SUMMARIES: Array[Array] = [
	["under-50", "Fix the stash order after a rename"],
	["59-muted", "Keep the stash order when a branch is renamed in a worktree"],
	["88-warning", "Keep the stash order when a branch is renamed in another worktree of the same repository"],
]

var _out: String = ""
var _step: int = 1


func _ready() -> void:
	DisplayServer.window_set_position(Vector2i(-10000, -10000))
	var repo: String = ""
	for arg: String in OS.get_cmdline_user_args():
		if arg.begins_with("--repo="):
			repo = arg.trim_prefix("--repo=")
		elif arg.begins_with("--out="):
			_out = arg.trim_prefix("--out=")
	if repo.is_empty() or _out.is_empty():
		printerr("commit_box_screenshots: pass --repo=<fixture> --out=<directory>")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	var main: Main = MAIN.instantiate() as Main
	add_child(main)
	await get_tree().process_frame
	var page: RepoTab = main.open_repo(repo)
	var session: RepoSession = page.session
	if not await _wait(func() -> bool: return session.is_ready() and session.change_count() >= 1):
		return
	page.show_view(WorktreeView.View.CHANGES)
	var box: CommitBox = page.changes().commit_box()
	var template_path: String = OS.get_cache_dir().path_join("gitbello-shot-template.txt")
	var file: FileAccess = FileAccess.open(template_path, FileAccess.WRITE)
	file.store_string(TEMPLATE)
	file.close()
	_git(repo, ["config", "commit.template", template_path])
	var hook_path: String = repo.path_join(".git/hooks/pre-commit")
	for theme: String in ["dark", "light"]:
		Actions.run_action(StringName("view.theme_" + theme))
		for entry: Array in SUMMARIES:
			box.set_message(String(entry[1]), "")
			box.focus_summary()
			await _shot("%s-%s" % [entry[0], theme], box)
		get_viewport().gui_release_focus()
		await _shot("88-warning-unfocused-" + theme, box)
		box.set_message("", "")
		session.load_commit_template()
		if not await _wait(func() -> bool: return box.summary() == "TICKET-"):
			return
		print("TEMPLATE summary=%s body=%s reason=%s" % [box.summary(), box.body().c_escape(), box.block_reason()])
		await _shot("template-" + theme, box)
		file = FileAccess.open(hook_path, FileAccess.WRITE)
		file.store_string("#!/bin/sh\necho 'lint: src/login.rs:12: unused variable `token`' >&2\nexit 1\n")
		file.close()
		box.set_message("TICKET-12 Fix login", "Why: the session expired")
		box.commit()
		if not await _wait(func() -> bool: return not box.is_busy() and box.can_commit_anyway()):
			return
		print("HOOK output=%s anyway=%s" % [box.output_text(), box.can_commit_anyway()])
		await _shot("hook-rejected-" + theme, box)
		DirAccess.remove_absolute(hook_path)
	_git(repo, ["config", "--unset", "commit.template"])
	DirAccess.remove_absolute(template_path)
	box.set_message("", "")
	box.save_draft()
	while main.tab_count() > 0:
		main.close_tab(0)
	get_tree().quit(0)


static func _git(repo: String, args: PackedStringArray) -> void:
	OS.execute("git", PackedStringArray(["-C", repo]) + args)


func _wait(predicate: Callable) -> bool:
	var deadline: int = Time.get_ticks_msec() + WAIT_MS
	while not bool(predicate.call()):
		if Time.get_ticks_msec() >= deadline:
			printerr("commit_box_screenshots: timed out")
			get_tree().quit(1)
			return false
		await get_tree().process_frame
	return true


## The window, then a 2x crop of the commit box.
func _shot(file_name: String, box: CommitBox) -> void:
	for frame: int in 30:
		await get_tree().process_frame
	var image: Image = get_viewport().get_texture().get_image()
	var stem: String = "%02d-%s" % [_step, file_name]
	_step += 1
	image.save_png(_out.path_join(stem + ".png"))
	var scale: Vector2 = get_viewport().get_screen_transform().get_scale()
	var area: Rect2 = box.get_global_rect().grow(6)
	var rect: Rect2i = Rect2i(Rect2(area.position * scale, area.size * scale))
	rect = rect.intersection(Rect2i(Vector2i.ZERO, image.get_size()))
	var crop: Image = image.get_region(rect)
	crop.resize(crop.get_width() * 2, crop.get_height() * 2, Image.INTERPOLATE_NEAREST)
	crop.save_png(_out.path_join(stem + "-box.png"))
	print("SHOT ", _out.path_join(stem + ".png"))
