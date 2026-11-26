class_name ShortHash
extends RefCounted
## The short forms of a commit: its hash, the same length everywhere it is
## shown, and its subject as questions, toasts and strips name it.
## Keep `LENGTH` equal to `SHORT_HASH_LEN` in `gitbello-core/src/graph/index.rs`.

const LENGTH: int = 7
## Longer subjects are cut with "…" where a commit is named in a line.
const SUBJECT_LENGTH: int = 50


## `oid` cut to `LENGTH` characters (unchanged when it is shorter).
static func of(oid: String) -> String:
	return oid.left(LENGTH)


## `subject` in quotes, cut to `length` characters with "…":
## “Fix the login timeout”. An empty subject names the commit by `oid`.
static func subject(text: String, oid: String = "", length: int = SUBJECT_LENGTH) -> String:
	var line: String = text.strip_edges().get_slice("\n", 0)
	if line.is_empty():
		return of(oid)
	if line.length() > length:
		line = line.left(length - 1).strip_edges() + "…"
	return "“%s”" % line
