class_name PromptDialog
extends FormDialog
## gitbello's own sign-in, passphrase and new-host dialog (docs/ASKPASS.md):
## one prompt from git or ssh, laid out by its kind. A username prompt asks
## for the password too (`Core.answer_sign_in`), so a sign-in is one dialog.
## The prompt's text is untrusted: every piece of it goes into plain Labels,
## chips and lines, never rich text. `Prompts` opens it and answers the core.

## The user answered: `values` holds `user`, `secret` and `remember` as the
## kind has them (Trust gives `{}`).
signal answered(id: int, values: Dictionary)
## Cancel, Escape or the window's close button.
signal cancelled(id: int)

## Hosts where an HTTPS password can't work, only a token.
const TOKEN_HOSTS: PackedStringArray = ["github.com", "gitlab.com"]
## Words for the jobs that may ask (`runtime::PROMPTING_LABELS`); others show
## their label capitalized.
const ACTIONS: Dictionary[String, String] = {
	"fetch": "Fetch",
	"pull": "Pull",
	"push": "Push",
	"push tag": "Push tag",
	"push tags": "Push tags",
	"fetch tag": "Fetch tag",
	"push branches": "Push branches",
	"push stack": "Push stack",
	"add remote": "Add remote",
	"clone": "Clone",
	"commit": "Commit",
	"merge": "Merge",
	"cherry-pick": "Cherry-pick",
	"revert": "Revert",
	"rebase": "Rebase",
	"create tag": "Create tag",
	"delete branch": "Delete branch",
	"delete tag": "Delete tag",
	"restack": "Restack",
	"apply patch": "Apply patch",
}

## The prompt shown (`Core.prompt_asked`'s dictionary).
var prompt: Dictionary = {}
## Whether the user answered or cancelled (a close after that is not a cancel).
var _done: bool = false


func _ready() -> void:
	super._ready()
	hide_on_submit = true
	canceled.connect(_on_cancel)
	close_requested.connect(_on_cancel)


## Lays the dialog out for `p` and shows it.
func show_prompt(p: Dictionary) -> void:
	prompt = p
	_done = false
	var kind: String = String(p["kind"])
	var host: String = String(p["host"])
	var user: String = String(p["user"])
	match kind:
		"username":
			begin("Sign in", "Sign in", _submit_values)
			_subject(&"Lock", host)
			_retry()
			add_line("user", "Username")
			add_secret("secret", _secret_label(host))
			_remember()
			validator = func(form: Dictionary) -> String:
				return "Enter a username" if String(form["user"]).is_empty() else ""
		"password":
			begin("Sign in", "Sign in", _submit_values)
			_subject(&"Lock", "%s@%s" % [user, host] if not user.is_empty() else host)
			_retry()
			add_secret("secret", _secret_label(host))
			_remember()
		"passphrase":
			begin("Unlock SSH key", "Unlock", _submit_values)
			var key: String = String(p["key"])
			_subject(&"Unlock", key if not key.is_empty() else tr("SSH key"))
			_retry()
			add_secret("secret", "Passphrase")
			# Only a passphrase that names its key file can be kept.
			if not key.is_empty():
				_remember()
		"ssh_password":
			begin("Sign in", "Sign in", _submit_values)
			_subject(&"Lock", "%s@%s" % [user, host])
			_retry()
			add_secret("secret", "Password")
			_remember()
		"code":
			begin("Verification code", "Sign in", _submit_values)
			_subject(&"Lock", "%s@%s" % [user, host])
			_retry()
			add_secret("secret", "Code")
		"host_key":
			begin("Trust new host", "Trust", _submit_values)
			_subject(&"Globe", host, [{"text": String(p["key_type"])}])
			var fingerprint: Label = add_note(String(p["fingerprint"]))
			fingerprint.name = "Fingerprint"
			fingerprint.theme_type_variation = &"FingerprintLabel"
		_:
			begin("git asks", "OK", _submit_values)
			_plain_prompt(String(p["text"]))
			_retry()
			add_secret("secret", "Answer")
	open()


## The question's own words, untrusted: a plain label that wraps, cut to a
## few lines.
func _plain_prompt(text: String) -> void:
	var row: HBoxContainer = add_subject(&"Terminal", "")
	# The subject's chip would hold the name: the prompt replaces it.
	var chip: Control = row.get_child(1) as Control
	chip.hide()
	var label: Label = Label.new()
	label.name = "PromptText"
	label.text = text.strip_edges()
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.max_lines_visible = 6
	label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	label.custom_minimum_size.x = float(get_theme_constant(&"note_width", THEME_TYPE))
	row.add_child(label)
	row.move_child(label, 2)


## The kind's icon, what it is about in a chip, then the action and the
## repository it runs in, dim.
func _subject(icon: StringName, name_text: String, facts: Array = []) -> void:
	var row: HBoxContainer = add_subject(icon, name_text, facts)
	var context: PackedStringArray = PackedStringArray()
	var label: String = String(prompt.get("job_label", ""))
	if not label.is_empty():
		context.append(tr(ACTIONS[label]) if ACTIONS.has(label) else label.capitalize())
	var repo: String = String(prompt.get("repo", ""))
	if not repo.is_empty():
		context.append(repo.get_file())
	if context.is_empty():
		return
	var dim: Label = Label.new()
	dim.name = "Context"
	dim.text = " · ".join(context)
	dim.theme_type_variation = &"DimLabel"
	row.add_child(dim)
	row.move_child(dim, 2)


func _retry() -> void:
	if not bool(prompt.get("retry", false)):
		return
	var row: HBoxContainer = HBoxContainer.new()
	row.name = "Retry"
	row.theme_type_variation = &"WarningRow"
	var icon: TextureRect = _icon(&"StatusWarning", &"WarningLabel")
	row.add_child(icon)
	var label: Label = Label.new()
	label.text = tr("Didn't work. Try again.")
	label.theme_type_variation = &"WarningLabel"
	row.add_child(label)
	add_control("retry", "", row)


func _remember() -> void:
	add_check("remember", "Remember", true).tooltip_text = tr("Until gitbello quits; also in your credential helper or ssh-agent")


func _secret_label(host: String) -> String:
	return "Token" if host.to_lower() in TOKEN_HOSTS else "Password"


## The secret typed (spaces kept), the username and Remember.
func answer_values() -> Dictionary:
	var out: Dictionary = values()
	out.erase("retry")
	return out


func _submit_values(_values: Dictionary) -> void:
	_done = true
	var out: Dictionary = answer_values()
	_clear_secrets()
	answered.emit(int(prompt["id"]), out)


func _on_cancel() -> void:
	if _done:
		return
	_done = true
	_clear_secrets()
	hide()
	cancelled.emit(int(prompt["id"]))


## Closes the dialog without answering (the prompt closed elsewhere).
func dismiss() -> void:
	_done = true
	_clear_secrets()
	hide()


## Typed secrets leave the fields as soon as they are sent.
func _clear_secrets() -> void:
	var secret: LineEdit = field("secret") as LineEdit
	if secret != null:
		secret.clear()
