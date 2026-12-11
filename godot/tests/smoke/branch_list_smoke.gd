extends SmokeTest
## The branch list's sections (`BranchPopover.sections`) on made-up refs:
## Recent holds the current branch and the ones last checked out, and they are
## not listed again; small lists have no Recent; Remote lists only the remote
## branches no local branch tracks (merging: the current branch's upstream
## first). The default branch leads: row one of Recent or of the one list,
## above the current branch, its remote branch first in Remote, and first in
## New worktree's From list and branch rows. Also `BranchNameLayer.split`.
## No repository.


func run() -> void:
	expect_eq(BranchNameLayer.split("feature/team/login"), PackedStringArray(["feature/team/", "login"]),
			"the prefix ends at the last slash")
	expect_eq(BranchNameLayer.split("main"), PackedStringArray(["", "main"]), "a name without a slash has no prefix")

	# Seven local branches, five checked out at some point.
	var refs: Array[Dictionary] = [
		_ref("main", true, "origin/main", 100),
		_ref("chore/deps", false, "", 0),
		_ref("Feature/b", false, "origin/feature/b", 600),
		_ref("feature/a", false, "", 500),
		_ref("fix/crash", false, "", 400),
		_ref("login", false, "", 300),
		_ref("old", false, "", 200),
		_ref("zeta", false, "", 0),
		_remote("origin/main"),
		_remote("origin/feature/b"),
		# Not tracked: a local `login` no longer hides it (only tracking does).
		_remote("origin/feature/login"),
		_remote("origin/Release"),
		_remote("upstream/main"),
	]
	var sections: Array = BranchPopover.sections(refs, false)
	expect_eq(_titles(sections), PackedStringArray(["Recent", "Local", "Remote"]), "a long list has Recent")
	expect_eq(_names(sections[0]), PackedStringArray(["main", "Feature/b", "feature/a", "fix/crash", "login"]),
			"Recent: the current branch, then the last checked out, five rows")
	expect_eq(_names(sections[1]), PackedStringArray(["chore/deps", "old", "zeta"]),
			"Local: the rest A–Z, without Recent's branches")
	expect_eq(_names(sections[2]), PackedStringArray(["origin/feature/login", "origin/Release", "upstream/main"]),
			"Remote: untracked remote branches A–Z")

	var merging: Array = BranchPopover.sections(refs, true)
	expect_eq(_names(merging[0]), PackedStringArray(["Feature/b", "feature/a", "fix/crash", "login", "old"]),
			"merging: Recent leaves out the current branch and holds five others")
	expect_eq(_names(merging[1]), PackedStringArray(["chore/deps", "zeta"]), "merging: the rest")
	expect_eq(_names(merging[2]),
			PackedStringArray(["origin/main", "origin/feature/login", "origin/Release", "upstream/main"]),
			"merging: the current branch's upstream comes first in Remote")

	# Nothing checked out but the current branch: no one-row Recent.
	var fresh: Array[Dictionary] = []
	for ref: Dictionary in refs:
		var copy: Dictionary = ref.duplicate()
		if not bool(copy["is_head"]):
			copy["checked_out_at"] = 0
		fresh.append(copy)
	var plain: Array = BranchPopover.sections(fresh, false)
	expect_eq(_titles(plain), PackedStringArray(["", "Remote"]), "no Recent without other checkouts")
	expect_eq(_names(plain[0]),
			PackedStringArray(["main", "chore/deps", "feature/a", "Feature/b", "fix/crash", "login", "old", "zeta"]),
			"the current branch first, then A–Z")

	# Five local branches or fewer: one list, current first.
	var small: Array[Dictionary] = [_ref("zeta", false, "", 50), _ref("main", true, "", 10), _ref("alpha", false, "", 40)]
	var short: Array = BranchPopover.sections(small, false)
	expect_eq(_titles(short), PackedStringArray(["", "Remote"]), "a short list has no Recent")
	expect_eq(_names(short[0]), PackedStringArray(["main", "alpha", "zeta"]), "a short list: current, then A–Z")

	# On a feature branch, the default branch leads, then the current one.
	var on_login: Array[Dictionary] = []
	for ref: Dictionary in refs:
		var copy: Dictionary = ref.duplicate()
		copy["is_head"] = String(copy["short_name"]) == "login"
		on_login.append(copy)
	var pinned: Array = BranchPopover.sections(on_login, false, "main", "origin/main")
	expect_eq(_names(pinned[0]), PackedStringArray(["main", "login", "Feature/b", "feature/a", "fix/crash"]),
			"Recent: the default branch, the current one, then the last checked out")
	expect_eq(_names(pinned[1]), PackedStringArray(["chore/deps", "old", "zeta"]), "Local: the rest A–Z")
	var pinned_merge: Array = BranchPopover.sections(on_login, true, "main", "origin/main")
	expect_eq(_names(pinned_merge[0]), PackedStringArray(["main", "Feature/b", "feature/a", "fix/crash", "old"]),
			"merging: the default branch first, the current one left out")
	var lone: Array = BranchPopover.sections(small, false, "zeta")
	expect_eq(_names(lone[0]), PackedStringArray(["zeta", "main", "alpha"]),
			"a short list: the default branch, then the current one, then A–Z")
	# A default remote branch no local branch tracks leads Remote.
	var untracked: Array[Dictionary] = [_ref("main", true, "", 10), _remote("origin/alpha"), _remote("origin/trunk")]
	expect_eq(_names(BranchPopover.sections(untracked, false, "trunk", "origin/trunk")[1]),
			PackedStringArray(["origin/trunk", "origin/alpha"]), "the default remote branch leads Remote")
	var from_refs: Array[Dictionary] = [_ref("alpha", false, "", 0), _ref("main", false, "", 0),
		_remote("origin/alpha"), _remote("origin/main")]
	var no_tags: Array[Dictionary] = []
	var from_list: Array = BasePopover.sections(from_refs, no_tags, "", PackedStringArray(["main", "origin/main"]))
	expect_eq(_rows(from_list[0]), PackedStringArray(["main", "alpha"]), "From: the default branch leads Local")
	expect_eq(_rows(from_list[1]), PackedStringArray(["origin/main", "origin/alpha"]), "and Remote")
	var wt_refs: Array[Dictionary] = [_ref("alpha", false, "", 0), _ref("main", false, "", 0),
		_remote("origin/beta"), _remote("origin/trunk")]
	var wt_rows: Array[Dictionary] = WorktreeBranchList.rows(wt_refs, PackedStringArray(["origin"]), "",
		PackedStringArray(["main", "origin/trunk"]))
	var labels: PackedStringArray = PackedStringArray()
	for row: Dictionary in wt_rows:
		labels.append(String(row["label"]))
	expect_eq(labels, PackedStringArray(["main", "alpha", "origin/trunk", "origin/beta"]),
			"New worktree's branch rows: the default branch leads each kind")


func _ref(branch: String, head: bool, upstream: String, checked_out_at: int) -> Dictionary:
	return {"kind": "branch", "short_name": branch, "is_head": head, "upstream": upstream,
			"checked_out_at": checked_out_at, "worktree": ""}


func _remote(branch: String) -> Dictionary:
	return {"kind": "remote", "short_name": branch, "is_head": false, "upstream": "", "checked_out_at": 0}


func _rows(section: Array) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for row: Dictionary in section[1]:
		out.append(String(row["name"]))
	return out


func _titles(sections: Array) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for section: Array in sections:
		out.append(String(section[0]))
	return out


func _names(section: Array) -> PackedStringArray:
	var out: PackedStringArray = PackedStringArray()
	for ref: Dictionary in section[1]:
		out.append(String(ref["short_name"]))
	return out
