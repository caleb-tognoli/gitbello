class_name StackActions
extends RefCounted
## The Stack actions (docs/STACKS.md): Restack…, Push stack,
## Stack on… and Remove from stack, on the menu's local branch, else the
## checked-out one. A branch outside any stack only offers Stack on…; the base,
## remote branches and tags offer none. In Stack ▸ (branch menus, the
## Worktree menu), the stack bar's ⋯ and the palette; no default shortcuts.


static func register(main: Main) -> void:
	var is_ready: Callable = func() -> bool:
		var page: RepoTab = main.current_page()
		return page != null and page.session != null and page.session.is_ready()
	var session: Callable = func() -> RepoSession: return main.current_page().session
	var ops: Callable = func() -> RepoOps: return main.current_page().ops()
	# The menu's local branch, else the checked-out one ("" for a remote
	# branch or tag).
	var branch: Callable = func() -> String:
		if not is_ready.call():
			return ""
		var target: Dictionary = main.current_page().ref_target()
		if not target.is_empty():
			return String(target["short"]) if String(target.get("type", "")) == "branch" else ""
		return main.current_page().session.current_branch()
	var member: Callable = func() -> bool:
		var name: String = branch.call()
		return not name.is_empty() and not session.call().stack_info(name).is_empty()
	var not_member: Callable = func() -> String:
		return tr_of("No branch checked out") if String(branch.call()).is_empty() else tr_of("Not in a stack")

	Actions.register(&"stack.restack", "Restack…", "Branches",
			func() -> void: ops.call().restack(branch.call()), PackedStringArray(),
			func() -> bool: return member.call() and String(ops.call().restack_block(branch.call())).is_empty(),
			func() -> String:
				return ops.call().restack_block(branch.call()) if member.call() else not_member.call())
	Actions.register(&"stack.push", "Push stack", "Branches",
			func() -> void: ops.call().push_stack(branch.call()), PackedStringArray(),
			func() -> bool: return member.call() and String(_push_block(session.call(), branch.call())).is_empty(),
			func() -> String:
				return _push_block(session.call(), branch.call()) if member.call() else not_member.call())
	Actions.register(&"stack.set_parent", "Stack on…", "Branches",
			func() -> void: main.current_view().open_stack_picker(branch.call()), PackedStringArray(),
			func() -> bool:
				var name: String = branch.call()
				return not name.is_empty() and not session.call().is_stack_base(name),
			func() -> String:
				return tr_of("No branch checked out") if String(branch.call()).is_empty() \
						else tr_of("%s is a base for stacks") % String(branch.call()))
	Actions.register(&"stack.remove", "Remove from stack", "Branches",
			func() -> void: ops.call().remove_from_stack(branch.call()), PackedStringArray(), member, not_member)
	# Branch menus: a member gets all four; another local branch only Stack
	# on…; a base, a remote branch or a tag none.
	for id: StringName in [&"stack.restack", &"stack.push", &"stack.remove"]:
		Actions.set_visible(id, func() -> bool: return not _in_ref_menu(main) or member.call())
	Actions.set_visible(&"stack.set_parent", func() -> bool:
		if not _in_ref_menu(main):
			return true
		var name: String = branch.call()
		return not name.is_empty() and not session.call().is_stack_base(name))


## Whether a branch, remote branch or tag's menu is open (or its submenu).
static func _in_ref_menu(main: Main) -> bool:
	var page: RepoTab = main.current_page()
	return page != null and page.session != null and page.session.is_ready() and not page.ref_target().is_empty()


## Why Push stack has nothing to do for `branch`'s stack, or "".
static func _push_block(session: RepoSession, branch: String) -> String:
	if session.default_remote().is_empty():
		return tr_of("No remote (Repository → Remotes…)")
	var members: PackedStringArray = session.stack_info(branch).get("members", PackedStringArray())
	for ref: Dictionary in session.branch_refs():
		if String(ref["kind"]) == "branch" and members.has(String(ref["short_name"])) \
				and (String(ref["upstream"]).is_empty() or bool(ref["gone"]) or int(ref["ahead"]) > 0):
			return ""
	return tr_of("Nothing to push")


static func tr_of(text: String) -> String:
	return String(TranslationServer.translate(text))
