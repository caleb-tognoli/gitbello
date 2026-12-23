//! Each language's rules: the words that announce a definition, how its
//! parameters are written and where a statement ends.

use crate::highlight::Language;

/// What the name after a keyword is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    Function,
    Type,
    Enum,
    Module,
    /// Holds members but defines nothing (`impl`, `extension`).
    Scope,
    /// `type X = …`.
    Alias,
    /// `typedef … X;`.
    Typedef,
    Constant,
    Variable,
    /// `for x in …`.
    For,
    /// Enum cases (`case a, b`).
    Case,
    Macro,
}

/// How a parameter list names its parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Params {
    /// `name: Type`.
    NameFirst,
    /// `Type name`.
    TypeFirst,
    /// `name Type`.
    Go,
    /// `$name`.
    Dollar,
}

/// Definitions without a keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    None,
    /// `Type name(…) {`, `Type name = …`.
    TypeFirst,
    /// Methods and fields in a class body (`name(…) {`, `name = …`).
    Members,
    /// Fields only (`name: Type,`).
    Fields,
    /// `name Type` fields, one per line, and `name := …`.
    Go,
    /// `name() {` and `name=…`.
    Shell,
    /// `$name = …`.
    Dollar,
}

#[derive(Debug)]
pub(super) struct Rules {
    pub id: &'static str,
    pub words: &'static [(&'static str, Rule)],
    pub params: Params,
    pub shape: Shape,
    /// A line's end can end a statement.
    pub newlines: bool,
    /// Blocks are indented lines, not brackets.
    pub indents: bool,
    /// Has `#if` and `#define` lines.
    pub directives: bool,
    /// Names have dashes in them (`Get-Item`).
    pub dashes: bool,
}

const BASE: Rules = Rules {
    id: "",
    words: &[],
    params: Params::NameFirst,
    shape: Shape::None,
    newlines: false,
    indents: false,
    directives: false,
    dashes: false,
};

use Rule::*;

const C_WORDS: &[(&str, Rule)] = &[
    ("struct", Type),
    ("union", Type),
    ("enum", Enum),
    ("typedef", Typedef),
];

const JS_WORDS: &[(&str, Rule)] = &[
    ("function", Function),
    ("class", Type),
    ("const", Constant),
    ("let", Variable),
    ("var", Variable),
];

static RULES: &[Rules] = &[
    Rules {
        id: "rust",
        words: &[
            ("fn", Function),
            ("struct", Type),
            ("union", Type),
            ("trait", Type),
            ("enum", Enum),
            ("type", Alias),
            ("mod", Module),
            ("impl", Scope),
            ("const", Constant),
            ("static", Constant),
            ("let", Variable),
            ("for", For),
            ("macro_rules", Macro),
        ],
        shape: Shape::Fields,
        ..BASE
    },
    Rules {
        id: "zig",
        words: &[("fn", Function), ("const", Constant), ("var", Variable)],
        shape: Shape::Fields,
        ..BASE
    },
    Rules {
        id: "gdscript",
        words: &[
            ("func", Function),
            ("signal", Function),
            ("class_name", Type),
            ("class", Type),
            ("enum", Enum),
            ("const", Constant),
            ("var", Variable),
            ("for", For),
        ],
        indents: true,
        ..BASE
    },
    Rules {
        id: "python",
        words: &[("def", Function), ("class", Type), ("for", For)],
        indents: true,
        ..BASE
    },
    Rules {
        id: "ruby",
        words: &[
            ("def", Function),
            ("class", Type),
            ("module", Module),
            ("for", For),
        ],
        indents: true,
        ..BASE
    },
    Rules {
        id: "javascript",
        words: JS_WORDS,
        shape: Shape::Members,
        newlines: true,
        ..BASE
    },
    Rules {
        id: "typescript",
        words: &[
            ("function", Function),
            ("class", Type),
            ("interface", Type),
            ("enum", Enum),
            ("namespace", Module),
            ("module", Module),
            ("type", Alias),
            ("const", Constant),
            ("let", Variable),
            ("var", Variable),
        ],
        shape: Shape::Members,
        newlines: true,
        ..BASE
    },
    Rules {
        id: "c",
        words: C_WORDS,
        params: Params::TypeFirst,
        shape: Shape::TypeFirst,
        directives: true,
        ..BASE
    },
    Rules {
        id: "cpp",
        words: &[
            ("struct", Type),
            ("class", Type),
            ("union", Type),
            ("enum", Enum),
            ("namespace", Module),
            ("concept", Alias),
            ("using", Alias),
            ("typedef", Typedef),
        ],
        params: Params::TypeFirst,
        shape: Shape::TypeFirst,
        directives: true,
        ..BASE
    },
    Rules {
        id: "glsl",
        words: C_WORDS,
        params: Params::TypeFirst,
        shape: Shape::TypeFirst,
        directives: true,
        ..BASE
    },
    Rules {
        id: "godot_shader",
        words: C_WORDS,
        params: Params::TypeFirst,
        shape: Shape::TypeFirst,
        directives: true,
        ..BASE
    },
    Rules {
        id: "csharp",
        words: &[
            ("class", Type),
            ("struct", Type),
            ("interface", Type),
            ("record", Type),
            ("enum", Enum),
            ("namespace", Module),
            ("using", Alias),
        ],
        params: Params::TypeFirst,
        shape: Shape::TypeFirst,
        directives: true,
        ..BASE
    },
    Rules {
        id: "java",
        words: &[
            ("class", Type),
            ("interface", Type),
            ("record", Type),
            ("enum", Enum),
        ],
        params: Params::TypeFirst,
        shape: Shape::TypeFirst,
        ..BASE
    },
    Rules {
        id: "dart",
        words: &[
            ("class", Type),
            ("mixin", Type),
            ("extension", Type),
            ("enum", Enum),
            ("typedef", Typedef),
        ],
        params: Params::TypeFirst,
        shape: Shape::TypeFirst,
        ..BASE
    },
    Rules {
        id: "kotlin",
        words: &[
            ("fun", Function),
            ("class", Type),
            ("interface", Type),
            ("object", Type),
            ("typealias", Alias),
            ("val", Variable),
            ("var", Variable),
            ("for", For),
        ],
        newlines: true,
        ..BASE
    },
    Rules {
        id: "swift",
        words: &[
            ("func", Function),
            ("class", Type),
            ("struct", Type),
            ("enum", Type),
            ("protocol", Type),
            ("actor", Type),
            ("extension", Scope),
            ("typealias", Alias),
            ("let", Variable),
            ("var", Variable),
            ("case", Case),
            ("for", For),
        ],
        newlines: true,
        ..BASE
    },
    Rules {
        id: "go",
        words: &[
            ("func", Function),
            ("type", Type),
            ("const", Constant),
            ("var", Variable),
        ],
        params: Params::Go,
        shape: Shape::Go,
        newlines: true,
        ..BASE
    },
    Rules {
        id: "php",
        words: &[
            ("function", Function),
            ("class", Type),
            ("interface", Type),
            ("trait", Type),
            ("enum", Type),
            ("namespace", Module),
            ("const", Constant),
            ("case", Case),
        ],
        params: Params::Dollar,
        shape: Shape::Dollar,
        ..BASE
    },
    Rules {
        id: "powershell",
        words: &[
            ("function", Function),
            ("filter", Function),
            ("class", Type),
            ("enum", Enum),
        ],
        params: Params::Dollar,
        shape: Shape::Dollar,
        newlines: true,
        dashes: true,
        ..BASE
    },
    Rules {
        id: "shell",
        words: &[("function", Function)],
        shape: Shape::Shell,
        newlines: true,
        ..BASE
    },
];

impl Rules {
    /// The rule of the keyword `word`.
    pub fn rule(&self, word: &str) -> Option<Rule> {
        self.words
            .iter()
            .find(|(w, _)| *w == word || (self.id == "powershell" && w.eq_ignore_ascii_case(word)))
            .map(|(_, rule)| *rule)
    }
}

pub(super) fn of(language: Language) -> Option<&'static Rules> {
    RULES.iter().find(|r| r.id == language.id())
}

/// Definitions of `language` can be found.
pub fn supports(language: Language) -> bool {
    of(language).is_some()
}

/// The languages whose files use each other's definitions directly.
const FAMILIES: &[&[&str]] = &[
    &["c", "cpp"],
    &["javascript", "typescript"],
    &["glsl", "godot_shader"],
];

/// `a` and `b` are one language, or call each other's code as if they were
/// (C and C++, JavaScript and TypeScript).
pub fn same_family(a: Language, b: Language) -> bool {
    a == b
        || FAMILIES
            .iter()
            .any(|f| f.contains(&a.id()) && f.contains(&b.id()))
}
