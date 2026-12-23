//! Definitions of the languages whose blocks are brackets.

use std::collections::{HashMap, HashSet};

use super::rules::{Params, Rule, Rules, Shape};
use super::tokens::Stream;
use super::{DefKind, Definition};

/// Tokens read ahead for a function's or a type's body.
const MAX_HEADER: usize = 600;

/// Words that are never a name defined by its shape.
const RESERVED: &[&str] = &[
    "if",
    "while",
    "for",
    "foreach",
    "switch",
    "catch",
    "return",
    "sizeof",
    "new",
    "delete",
    "throw",
    "else",
    "do",
    "case",
    "default",
    "goto",
    "try",
    "finally",
    "using",
    "lock",
    "fixed",
    "await",
    "yield",
    "in",
    "is",
    "as",
    "where",
    "when",
    "get",
    "set",
    "init",
    "operator",
    "this",
    "super",
    "base",
    "true",
    "false",
    "null",
    "nullptr",
    "instanceof",
    "assert",
    "extends",
    "implements",
    "throws",
    "import",
    "package",
    "public",
    "private",
    "protected",
    "internal",
    "static",
    "final",
    "const",
    "virtual",
    "override",
    "abstract",
    "async",
    "sealed",
    "readonly",
    "volatile",
    "extern",
    "inline",
    "required",
    "late",
    "unsigned",
    "signed",
    "int",
    "void",
    "bool",
    "char",
    "float",
    "double",
    "long",
    "short",
    "auto",
    "var",
    "typename",
    "template",
    "class",
    "struct",
    "enum",
    "interface",
    "union",
    "function",
    "typeof",
    "with",
    "on",
    "export",
    "noexcept",
    "constexpr",
    "partial",
    "let",
];

/// Words that are never the type before a name.
const NOT_TYPES: &[&str] = &[
    "return",
    "new",
    "delete",
    "throw",
    "else",
    "case",
    "goto",
    "await",
    "yield",
    "in",
    "is",
    "as",
    "import",
    "package",
    "using",
    "typedef",
    "not",
    "and",
    "or",
    "when",
    "where",
    "extends",
    "implements",
    "throws",
    "instanceof",
    "assert",
    "class",
    "struct",
    "enum",
    "interface",
    "record",
    "namespace",
    "mixin",
    "extension",
    "union",
    "do",
    "operator",
    "export",
    "library",
    "part",
    "show",
    "hide",
    "with",
    "on",
    "shader_type",
    "render_mode",
];

/// Words before a member of a JavaScript or TypeScript class.
const MEMBER_WORDS: &[&str] = &[
    "static",
    "async",
    "get",
    "set",
    "public",
    "private",
    "protected",
    "readonly",
    "override",
    "abstract",
    "declare",
    "accessor",
];

/// Words before a parameter's name.
const PARAM_WORDS: &[&str] = &[
    "mut",
    "ref",
    "vararg",
    "inout",
    "val",
    "var",
    "public",
    "private",
    "protected",
    "readonly",
    "override",
    "noinline",
    "crossinline",
    "comptime",
    "noalias",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Type,
    Enum,
    Module,
    Function,
    Block,
    Paren,
    /// Go's `const (…)`: a definition per line.
    Group(Rule),
}

#[derive(Debug)]
struct Frame {
    kind: Kind,
    name: Option<String>,
    close: usize,
    /// The statement it is in.
    outer: usize,
}

/// How a header ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    /// Its `{`.
    Block(usize),
    /// An expression, to this token.
    Value(usize),
    /// None; the header's last token.
    None(usize),
}

struct Walk<'a> {
    s: &'a Stream,
    r: &'a Rules,
    out: Vec<Definition>,
    frames: Vec<Frame>,
    /// What an opening bracket ahead will hold.
    bodies: HashMap<usize, (Kind, Option<String>)>,
    /// Tokens already read as a name.
    taken: HashSet<usize>,
    stmt: usize,
    /// `namespace X;`: the scope of the rest of the file.
    file_scope: Option<String>,
}

pub(super) fn outline(s: &Stream, r: &Rules) -> Vec<Definition> {
    let mut walk = Walk {
        s,
        r,
        out: Vec::new(),
        frames: Vec::new(),
        bodies: HashMap::new(),
        taken: HashSet::new(),
        stmt: 0,
        file_scope: None,
    };
    for (name, first, last) in &s.macros {
        walk.out.push(Definition {
            name: name.clone(),
            kind: DefKind::Macro,
            line: line_no(*first),
            first_line: line_no(s.lead(*first)),
            last_line: line_no(*last),
            scope: None,
            declaration: false,
            until: 0,
        });
    }
    walk.run();
    walk.out.sort_by_key(|d| d.line);
    walk.out
}

fn line_no(line: usize) -> u32 {
    u32::try_from(line + 1).unwrap_or(u32::MAX)
}

/// `ALL_CAPS`, as constants are written.
fn is_caps(word: &str) -> bool {
    word.len() > 1
        && word.chars().any(|c| c.is_ascii_uppercase())
        && !word.chars().any(|c| c.is_lowercase())
}

impl Walk<'_> {
    fn run(&mut self) {
        let mut i = 0;
        if self.r.id == "php" && self.s.is(0, '<') && self.s.is(1, '?') {
            // `<?php` is no part of the first statement.
            i = 3;
            self.stmt = i;
        }
        while i < self.s.toks.len() {
            if self.frames.last().is_some_and(|f| f.close == i) {
                if let Some(frame) = self.frames.pop() {
                    self.stmt = if frame.kind == Kind::Paren {
                        frame.outer
                    } else {
                        i + 1
                    };
                }
                i += 1;
                continue;
            }
            if self.r.newlines && i > 0 && self.s.new_line(i) && !self.continues(i - 1, i) {
                self.stmt = i;
            }
            self.token(i);
            if self.s.one_of(i, "([{") {
                if let Some(close) = self.s.mate[i] {
                    let (kind, name) = self.bodies.remove(&i).unwrap_or((
                        if self.s.is(i, '{') {
                            Kind::Block
                        } else {
                            Kind::Paren
                        },
                        None,
                    ));
                    self.frames.push(Frame {
                        kind,
                        name,
                        close,
                        outer: self.stmt,
                    });
                    self.stmt = i + 1;
                }
            }
            i += 1;
        }
    }

    fn token(&mut self, i: usize) {
        let s = self.s;
        match s.punct(i) {
            Some(';') => {
                self.stmt = i + 1;
                // Java's constants end here; the members follow.
                if self.r.id != "powershell" {
                    if let Some(top) = self.frames.last_mut().filter(|f| f.kind == Kind::Enum) {
                        top.kind = Kind::Type;
                    }
                }
                return;
            }
            Some(',') if matches!(self.top(), Some(Kind::Type | Kind::Enum)) => {
                self.stmt = i + 1;
                return;
            }
            Some(':') => {
                if self.r.shape == Shape::Go && s.is(i + 1, '=') {
                    self.short_go(i);
                } else if !s.is(i + 1, ':')
                    && !(i > 0 && s.is(i - 1, ':'))
                    && s.word(self.stmt).is_some_and(|w| {
                        ["case", "default", "public", "private", "protected"].contains(&w)
                    })
                    && self.r.shape == Shape::TypeFirst
                {
                    self.stmt = i + 1;
                }
                return;
            }
            Some('=') if s.is(i + 1, '>') && !["php", "zig"].contains(&self.r.id) => {
                self.arrow(i);
                return;
            }
            Some('-') if s.is(i + 1, '>') && ["java", "kotlin"].contains(&self.r.id) => {
                self.arrow(i);
                return;
            }
            Some('|') if ["rust", "zig"].contains(&self.r.id) => {
                self.closure(i);
                return;
            }
            Some('{')
                if self.r.id == "cpp"
                    && i > 1
                    && s.toks[i - 1].text == super::tokens::Text::Literal
                    && s.word(i - 2) == Some("extern") =>
            {
                self.bodies.insert(i, (Kind::Module, None));
                return;
            }
            _ => {}
        }
        let Some(word) = s.word(i) else { return };
        if self.taken.contains(&i) {
            return;
        }
        let member = i > 0
            && (s.is(i - 1, '.')
                || (i > 1 && s.is(i - 1, ':') && s.is(i - 2, ':'))
                || (i > 1 && s.is(i - 1, '>') && s.is(i - 2, '-') && self.r.id == "php"));
        if let Some(Kind::Group(rule)) = self.top() {
            if self.first_on_line(i) {
                self.named(i, i, rule);
            }
            return;
        }
        if !member && !(i > 0 && s.one_of(i - 1, "$'")) {
            if let Some(rule) = self.r.rule(word) {
                self.keyword(i, rule);
                return;
            }
            if word == "catch" && s.is(i + 1, '(') {
                self.catch(i + 1);
                return;
            }
            if self.r.id == "php" && word == "fn" && s.is(i + 1, '(') {
                let until = s.end_line(self.value_end(i, true));
                self.params(i + 1, until);
                return;
            }
            if self.r.id == "powershell" && word.eq_ignore_ascii_case("param") && s.is(i + 1, '(') {
                let until = self.function_end();
                self.params(i + 1, until);
                return;
            }
        }
        if self.top() == Some(Kind::Enum) {
            let starts = i > 0
                && (s.one_of(i - 1, "{,])")
                    || i == self.stmt
                    || (self.r.newlines && self.first_on_line(i)));
            if starts && !member {
                let last = self.value_end(i, true);
                self.add(i, DefKind::Constant, i, last, false);
            }
            return;
        }
        match self.r.shape {
            Shape::None => {}
            Shape::TypeFirst => self.type_first(i),
            Shape::Members => self.class_member(i),
            Shape::Fields => self.field(i),
            Shape::Go => self.go_member(i),
            Shape::Shell => self.shell(i),
            Shape::Dollar => self.dollar(i),
        }
    }

    // --- Where we are ---

    fn top(&self) -> Option<Kind> {
        self.frames.last().map(|f| f.kind)
    }

    /// Where a definition is seen from outside: the file, a module or a type.
    fn at_member_level(&self) -> bool {
        matches!(self.top(), None | Some(Kind::Module | Kind::Type))
    }

    fn scope(&self) -> Option<String> {
        self.frames
            .iter()
            .rev()
            .find_map(|f| f.name.clone())
            .or_else(|| self.file_scope.clone())
    }

    fn type_name(&self) -> Option<&str> {
        self.frames
            .iter()
            .rev()
            .find(|f| matches!(f.kind, Kind::Type | Kind::Enum))
            .and_then(|f| f.name.as_deref())
    }

    fn first_on_line(&self, i: usize) -> bool {
        self.s.new_line(i)
    }

    /// The last line what is declared here is seen on: its block's, or, in a
    /// `for (…)`, that of the loop's body.
    fn block_end(&self) -> usize {
        match self.frames.last() {
            None => self.s.lines.len().saturating_sub(1),
            Some(f) if f.kind == Kind::Paren => {
                let after = f.close + 1;
                if self.s.is(after, '{') {
                    self.s.line(self.s.hop(after) - 1)
                } else {
                    self.s.line(self.value_end(after, false))
                }
            }
            Some(f) => self.s.line(f.close),
        }
    }

    fn function_end(&self) -> usize {
        self.frames
            .iter()
            .rev()
            .find(|f| f.kind == Kind::Function)
            .map_or(self.s.lines.len().saturating_sub(1), |f| {
                self.s.line(f.close)
            })
    }

    // --- Reading ahead ---

    /// The statement goes on from token `a` to `b` on the next line.
    fn continues(&self, a: usize, b: usize) -> bool {
        let s = self.s;
        let ends_open = match s.punct(a) {
            Some('>') => a > 0 && s.one_of(a - 1, "=-"),
            Some(c) => "=+-*/%&|^<,.([{:~".contains(c),
            None => false,
        };
        let starts_on = match s.punct(b) {
            Some('?') | Some(')' | ']' | '}') => true,
            Some(c) => ".:|&+*/=,<".contains(c),
            None => s
                .word(b)
                .is_some_and(|w| ["where", "throws", "else", "extends", "implements"].contains(&w)),
        };
        ends_open || starts_on
    }

    /// The last token of the statement that has token `i`; `comma` ends it
    /// too.
    fn value_end(&self, i: usize, comma: bool) -> usize {
        let s = self.s;
        let mut j = i;
        while j < s.toks.len() {
            if j > i && self.r.newlines && s.new_line(j) && !self.continues(j - 1, j) {
                return j - 1;
            }
            match s.punct(j) {
                Some(';') => return j,
                Some(')' | ']' | '}') => return j.saturating_sub(1).max(i),
                Some(',') if comma => return j.saturating_sub(1).max(i),
                _ => {}
            }
            j = s.hop(j);
        }
        s.toks.len().saturating_sub(1)
    }

    /// What follows a function's parameters or a type's name.
    fn body_after(&self, from: usize) -> Body {
        let s = self.s;
        let script = self.r.shape == Shape::Members;
        let mut colon = false;
        let mut j = from;
        while j < s.toks.len() && j < from + MAX_HEADER {
            if j > 0
                && self.r.newlines
                && s.new_line(j)
                && !s.is(j, '{')
                && !self.continues(j - 1, j)
            {
                return Body::None(j - 1);
            }
            match s.punct(j) {
                Some('{') => {
                    let type_brace = script && j > 0 && s.one_of(j - 1, ":|&<,");
                    let after = s.hop(j);
                    let initializer = self.r.id == "cpp"
                        && colon
                        && s.word(j - 1).is_some()
                        && s.one_of(after, ",{");
                    if !type_brace && !initializer {
                        return if s.mate[j].is_some() {
                            Body::Block(j)
                        } else {
                            Body::None(j)
                        };
                    }
                    j = after;
                    continue;
                }
                Some(';') => return Body::None(j),
                Some(')' | ']' | '}') => return Body::None(j.saturating_sub(1)),
                Some(':') => colon = true,
                Some('=') if s.is(j + 1, '>') && !script => {
                    return Body::Value(self.value_end(j + 2, false));
                }
                Some('=') if self.r.id == "kotlin" => {
                    return Body::Value(self.value_end(j + 1, false));
                }
                Some('=') if self.r.shape == Shape::TypeFirst => {
                    return Body::None(self.value_end(j, false));
                }
                Some('<') => {
                    j = s.past_angles(j).max(j + 1);
                    continue;
                }
                _ => {}
            }
            j = s.hop(j);
        }
        Body::None(j.min(s.toks.len()).saturating_sub(1).min(from))
    }

    /// The `=` of the statement from `from` to `end`.
    fn assignment(&self, from: usize, end: usize) -> Option<usize> {
        let s = self.s;
        let mut j = from;
        while j <= end {
            if s.is(j, '=') && !s.is(j + 1, '>') {
                return Some(j);
            }
            j = s.hop(j);
        }
        None
    }

    // --- Adding ---

    /// Adds the name at `name`, shown from the statement of `from` to `last`.
    fn add(&mut self, name: usize, kind: DefKind, from: usize, last: usize, declaration: bool) {
        let Some(word) = self.s.word(name).map(str::to_owned) else {
            return;
        };
        if word.chars().next().is_none_or(char::is_numeric) || word == "_" {
            return;
        }
        self.taken.insert(name);
        let line = self.s.line(name);
        let mut first = self.s.line(from).min(line);
        let stmt = self.s.line(self.stmt);
        if self.stmt <= from && stmt + 5 >= first {
            first = first.min(stmt);
        }
        let until = if kind.is_local() {
            line_no(self.block_end())
        } else {
            0
        };
        self.out.push(Definition {
            name: word,
            kind,
            line: line_no(line),
            first_line: line_no(if kind.is_local() {
                first
            } else {
                self.s.lead(first)
            }),
            last_line: line_no(self.s.end_line(last).max(line)),
            scope: self.scope(),
            declaration,
            until,
        });
    }

    fn add_local(&mut self, name: usize, kind: DefKind, until: usize) {
        self.add(name, kind, name, name, false);
        if let Some(added) = self.out.last_mut().filter(|_| self.taken.contains(&name)) {
            added.until = line_no(until).max(added.line);
        }
    }

    fn function(&mut self, name: usize, from: usize, paren: Option<usize>, scope: Option<String>) {
        let after = paren.map_or(name + 1, |p| self.s.hop(p));
        let body = self.body_after(after);
        let last = match body {
            Body::Block(open) => {
                let own = self.s.word(name).map(str::to_owned);
                self.bodies.insert(open, (Kind::Function, own));
                self.s.hop(open) - 1
            }
            Body::Value(last) | Body::None(last) => last,
        };
        let declaration = matches!(body, Body::None(_)) && self.r.id != "shell";
        self.add(name, DefKind::Function, from, last, declaration);
        if let (Some(scope), Some(added)) = (scope, self.out.last_mut()) {
            added.scope = Some(scope);
        }
        if let Some(paren) = paren.filter(|_| !matches!(body, Body::None(_))) {
            let until = self.s.line(last);
            self.params_of(name, paren, until);
        }
    }

    /// The parameters of the function named at `name`.
    fn params_of(&mut self, name: usize, open: usize, until: usize) {
        let from = self.out.len();
        self.params(open, until);
        let own = self.s.word(name).map(str::to_owned);
        for added in &mut self.out[from..] {
            if added.kind == DefKind::Parameter {
                added.scope.clone_from(&own);
            }
        }
    }

    /// The parameters in the brackets that open at `open`.
    fn params(&mut self, open: usize, until: usize) {
        let Some(close) = self.s.mate.get(open).copied().flatten() else {
            return;
        };
        for i in self.param_names(open, close) {
            if self.s.word(i).is_some_and(|w| w == "self" || w == "this") {
                continue;
            }
            // `constructor(private name: string)` makes a member too.
            let member = (open + 1..i)
                .rev()
                .take_while(|j| !self.s.is(*j, ','))
                .filter_map(|j| self.s.word(j))
                .any(|w| ["public", "private", "protected", "readonly"].contains(&w));
            if member && matches!(self.r.shape, Shape::Members | Shape::Dollar) {
                self.add(i, DefKind::Variable, i, i, false);
            }
            self.add_local(i, DefKind::Parameter, until);
        }
    }

    fn param_names(&self, open: usize, close: usize) -> Vec<usize> {
        let s = self.s;
        let mut found = Vec::new();
        let mut j = open + 1;
        while j < close {
            if s.is(j, '<') {
                j = s.past_angles(j).max(j + 1);
                continue;
            }
            if s.one_of(j, "([{") {
                // Destructured (`{ a, b }`) or optional (Dart's `{int a}`).
                let inner = s.mate[j].filter(|end| {
                    self.r.shape == Shape::Members && s.one_of(j - 1, "(,{[:")
                        || self.r.id == "dart"
                        // Rust's `(a, b): …` and `State(state): …`.
                        || (self.r.id == "rust" && s.is(end + 1, ':'))
                });
                if let Some(end) = inner {
                    found.extend(self.param_names(j, end));
                }
                j = s.hop(j);
                continue;
            }
            if s.word(j).is_some() && self.is_param(j) {
                found.push(j);
            }
            j += 1;
        }
        found
    }

    fn is_param(&self, j: usize) -> bool {
        let s = self.s;
        let prev = j - 1;
        let ends = s.one_of(j + 1, ",)=}]");
        match self.r.params {
            Params::NameFirst => {
                // `&x`, `*args`, not the type in `x: &Path`.
                let mut before = prev;
                while before > 0 && s.one_of(before, "&*") {
                    before -= 1;
                }
                let starts = s.one_of(before, "(,.{[")
                    || s.word(prev)
                        .is_some_and(|w| self.r.id == "swift" || PARAM_WORDS.contains(&w));
                starts && (ends || s.one_of(j + 1, ":?"))
            }
            Params::TypeFirst => {
                let typed = s.one_of(prev, "*&>]?")
                    || (s.is(prev, '.') && prev > 0 && s.is(prev - 1, '.'))
                    || s.word(prev)
                        .is_some_and(|w| !["this", "super"].contains(&w));
                typed && (ends || s.one_of(j + 1, "[:"))
            }
            Params::Go => {
                s.one_of(prev, "(,")
                    && !(s.is(j + 1, '.') && !s.is(j + 2, '.'))
                    && !(s.is(j + 1, ')') && s.is(prev, '('))
            }
            Params::Dollar => s.is(prev, '$'),
        }
    }

    // --- Keywords ---

    fn keyword(&mut self, i: usize, rule: Rule) {
        let s = self.s;
        match rule {
            Rule::Function => self.function_word(i),
            Rule::Type | Rule::Enum => {
                if s.is(i + 1, '(') && self.r.shape == Shape::Go {
                    self.bodies.insert(i + 1, (Kind::Group(rule), None));
                } else {
                    self.type_word(i, rule);
                }
            }
            Rule::Module => self.module(i),
            Rule::Scope => self.scope_word(i),
            Rule::Alias => {
                let name = i + 1;
                let after = s.past_angles(name + 1);
                if s.word(name).is_none() {
                    return;
                }
                if s.is(after, '=') {
                    let last = self.value_end(name, false);
                    self.add(name, DefKind::Type, i, last, false);
                } else if self.r.id == "rust" && s.one_of(after, ";:") {
                    let last = self.value_end(name, false);
                    self.add(name, DefKind::Type, i, last, true);
                }
            }
            Rule::Typedef => self.typedef(i),
            Rule::Constant | Rule::Variable => {
                if s.is(i + 1, '(') && self.r.shape == Shape::Go {
                    self.bodies.insert(i + 1, (Kind::Group(rule), None));
                } else {
                    self.binding(i, rule);
                }
            }
            Rule::For => self.for_word(i),
            Rule::Case => {
                if self.top() != Some(Kind::Type) {
                    return;
                }
                let last = self.value_end(i, false);
                let mut j = i + 1;
                while j <= last {
                    if s.word(j).is_some() && (j == i + 1 || s.is(j - 1, ',')) {
                        self.add(j, DefKind::Constant, i, last, false);
                    }
                    j = s.hop(j);
                }
            }
            Rule::Macro => {
                if s.is(i + 1, '!') && s.word(i + 2).is_some() {
                    let last = s.hop(i + 3).saturating_sub(1);
                    self.add(i + 2, DefKind::Macro, i, last, false);
                }
            }
        }
    }

    fn function_word(&mut self, i: usize) {
        let s = self.s;
        let mut name = i + 1;
        let mut scope = None;
        while s.one_of(name, "*&") {
            name += 1;
        }
        name = s.past_angles(name);
        let mut receiver = None;
        if self.r.shape == Shape::Go && s.is(name, '(') {
            // `func (r *Type[T]) name(`.
            let close = s.hop(name) - 1;
            let mut j = name + 1;
            while j < close {
                if s.word(j).is_some() {
                    scope = s.word(j).map(str::to_owned);
                }
                j = s.hop(j);
            }
            receiver = Some(name);
            name = close + 1;
        }
        if s.word(name).is_none() {
            return;
        }
        if self.r.id == "kotlin" {
            // `fun <T> Type<T>?.name(`.
            loop {
                let mut dot = s.past_angles(name + 1);
                if s.is(dot, '?') {
                    dot += 1;
                }
                if !(s.is(dot, '.') && s.word(dot + 1).is_some()) {
                    break;
                }
                scope = s.word(name).map(str::to_owned);
                name = dot + 1;
            }
        }
        let after = match self.r.shape {
            Shape::Go if s.is(name + 1, '[') => s.hop(name + 1),
            _ => s.past_angles(name + 1),
        };
        let paren = Some(after).filter(|p| s.is(*p, '('));
        if paren.is_none() && !["shell", "powershell"].contains(&self.r.id) {
            return;
        }
        self.function(name, i, paren, scope);
        if self.r.shape == Shape::Go {
            let until = self
                .out
                .iter()
                .rev()
                .find(|d| d.kind == DefKind::Function)
                .map_or(0, |d| d.last_line.saturating_sub(1) as usize);
            if let Some(open) = receiver {
                self.params_of(name, open, until);
            }
            // `(n int, err error)`, not `(int, error)`.
            let results = s.hop(after);
            let named = s.is(results, '(')
                && s.mate[results].is_some_and(|close| {
                    (results + 1..close).any(|j| {
                        s.one_of(j - 1, "(,")
                            && s.word(j).is_some()
                            && (s.word(j + 1).is_some() || s.is(j + 1, '*'))
                    })
                });
            if named {
                self.params_of(name, results, until);
            }
        }
    }

    fn type_word(&mut self, i: usize, rule: Rule) {
        let s = self.s;
        let mut name = i + 1;
        let c_like = self.r.directives && self.r.id != "csharp";
        if c_like {
            // `class API Name final : Base {`.
            while s.word(name + 1).is_some_and(|w| w != "final")
                || (s.is(name + 1, '(') && s.word(s.hop(name + 1)).is_some())
            {
                name = if s.is(name + 1, '(') {
                    s.hop(name + 1)
                } else {
                    name + 1
                };
            }
            if let Some(Kind::Type | Kind::Enum) = self.bodies.get(&(i + 1)).map(|b| b.0) {
                return;
            }
        }
        if c_like && i > 0 && s.word(i - 1) == Some("enum") {
            // `enum class X`, read at `enum`.
            return;
        }
        let kind = if rule == Rule::Enum || (i > 0 && s.word(i - 1) == Some("enum")) {
            Kind::Enum
        } else {
            Kind::Type
        };
        let word = s.word(name);
        if word.is_none_or(|w| ["extends", "implements"].contains(&w)) {
            // Without a name; `where T : class {` is not one.
            if !(i > 0 && s.one_of(i - 1, ":,")) {
                if let Body::Block(open) = self.body_after(i + 1) {
                    self.bodies.entry(open).or_insert((kind, None));
                }
            }
            return;
        }
        if word.is_some_and(|w| self.r.rule(w).is_some()) {
            return;
        }
        let own = word.map(str::to_owned);
        if c_like {
            let colon = s.is(name + 1, ':') && !s.is(name + 2, ':');
            if !(s.is(name + 1, '{') || colon || s.word(name + 1) == Some("final")) {
                return;
            }
        }
        if c_like && name > i + 1 && s.word(name) == Some("final") {
            return;
        }
        let after = s.past_angles(name + 1);
        let header = Some(after).filter(|p| s.is(*p, '('));
        let body = self.body_after(header.map_or(after, |p| s.hop(p)));
        let last = match body {
            Body::Block(open) => {
                self.bodies.insert(open, (kind, own.clone()));
                s.hop(open) - 1
            }
            Body::Value(last) | Body::None(last) => {
                if c_like {
                    return;
                }
                last
            }
        };
        self.add(name, DefKind::Type, i, last, false);
        let Some(open) = header else { return };
        if self.r.params == Params::TypeFirst {
            // A record's members are in its header.
            if let Some(close) = s.mate[open] {
                for param in self.param_names(open, close) {
                    self.add(param, DefKind::Variable, param, param, false);
                    if let Some(added) = self.out.last_mut() {
                        added.scope.clone_from(&own);
                        added.first_line = added.line;
                    }
                }
            }
        } else {
            self.bodies.insert(open, (Kind::Type, own));
        }
    }

    fn module(&mut self, i: usize) {
        let s = self.s;
        if i > 0 && s.word(i - 1) == Some("using") {
            return;
        }
        let mut name = i + 1;
        if s.word(name).is_none() {
            let open = if s.is(name, '{') { name } else { name + 1 };
            if s.is(open, '{') {
                self.bodies.insert(open, (Kind::Module, None));
            }
            return;
        }
        loop {
            let mut next = name + 1;
            while s.one_of(next, ".:\\") {
                next += 1;
            }
            if next == name + 1 || s.word(next).is_none() {
                break;
            }
            name = next;
        }
        let own = s.word(name).map(str::to_owned);
        match self.body_after(name + 1) {
            Body::Block(open) => {
                self.bodies.insert(open, (Kind::Module, own));
                self.add(name, DefKind::Module, i, s.hop(open) - 1, false);
            }
            Body::Value(last) | Body::None(last) => {
                let whole_file = ["csharp", "php"].contains(&self.r.id);
                if self.r.shape == Shape::Members {
                    // `module` and `namespace` are names too in JavaScript.
                    return;
                }
                self.add(name, DefKind::Module, i, last, !whole_file);
                if whole_file {
                    self.file_scope = own;
                }
            }
        }
    }

    /// `impl<T> Trait for Type<T> {`, `extension Type {`.
    fn scope_word(&mut self, i: usize) {
        let s = self.s;
        let mut name = None;
        let mut j = s.past_angles(i + 1);
        while j < s.toks.len() && j < i + MAX_HEADER {
            if s.is(j, '{') {
                self.bodies.insert(j, (Kind::Type, name));
                return;
            }
            if s.one_of(j, ";)}=") {
                return;
            }
            match s.word(j) {
                Some("for") => name = None,
                Some("where") => {
                    while j < s.toks.len() && !s.one_of(j, "{;") {
                        j += 1;
                    }
                    continue;
                }
                Some(word) if !(s.is(j - 1, ':') && !s.is(j.saturating_sub(2), ':')) => {
                    name = Some(word.to_owned());
                }
                _ => {}
            }
            j = if s.is(j, '<') {
                s.past_angles(j).max(j + 1)
            } else {
                s.hop(j)
            };
        }
    }

    fn typedef(&mut self, i: usize) {
        let s = self.s;
        let last = self.value_end(i, false);
        if s.word(i + 1).is_some() && s.one_of(i + 2, "=<") && self.r.id == "dart" {
            self.add(i + 1, DefKind::Type, i, last, false);
            return;
        }
        let mut name = None;
        let mut brace = None;
        let mut pointer = false;
        let mut j = i + 1;
        while j <= last {
            if s.is(j, '{') {
                brace = Some(j);
                name = None;
            } else if s.is(j, '(') && s.is(j + 1, '*') && s.word(j + 2).is_some() {
                name = Some(j + 2);
                pointer = true;
            } else if s.word(j).is_some() && !pointer {
                name = Some(j);
            }
            j = s.hop(j);
        }
        let Some(name) = name else { return };
        if let Some(brace) = brace {
            let kind = if s.word(i + 1) == Some("enum") {
                Kind::Enum
            } else {
                Kind::Type
            };
            // An untagged `struct {` takes the typedef's name.
            if brace == i + 2 {
                self.bodies
                    .insert(brace, (kind, s.word(name).map(str::to_owned)));
            }
        }
        self.add(name, DefKind::Type, i, last, false);
        if let Some(added) = self.out.last_mut() {
            added.first_line = line_no(s.lead(s.line(i)));
        }
    }

    /// `const X = …`, `let (a, b) = …`.
    fn binding(&mut self, i: usize, rule: Rule) {
        let s = self.s;
        // `*const T`, `[]const u8`: part of a type.
        if i > 0 && ["rust", "zig"].contains(&self.r.id) && s.one_of(i - 1, "*]") {
            return;
        }
        let mut name = i + 1;
        while s
            .word(name)
            .is_some_and(|w| ["mut", "ref", "comptime"].contains(&w))
        {
            name += 1;
        }
        if s.word(name)
            .is_some_and(|w| self.r.rule(w).is_some() || ["unsafe", "async", "extern"].contains(&w))
        {
            return;
        }
        let rust = self.r.id == "rust";
        let pattern = s.one_of(name, "([{&")
            || (rust
                && rule == Rule::Variable
                && (s.one_of(name + 1, "({@|") || (s.is(name + 1, ':') && s.is(name + 2, ':'))));
        if pattern {
            let until = self.block_end();
            self.pattern(name, until);
            return;
        }
        self.named(name, i, rule);
    }

    /// The binding named at `name`, whose statement starts at `from`.
    fn named(&mut self, mut name: usize, from: usize, rule: Rule) {
        let s = self.s;
        if s.word(name).is_none() {
            return;
        }
        if rule == Rule::Type || rule == Rule::Enum {
            // A line of Go's `type (…)`.
            self.type_word(name - 1, rule);
            return;
        }
        if self.r.id == "kotlin" {
            while s.is(name + 1, '.') && s.word(name + 2).is_some() {
                name += 2;
            }
        }
        let last = self.value_end(name, self.top() == Some(Kind::Paren));
        let grouped = matches!(self.top(), Some(Kind::Group(_)));
        let outside = grouped || self.at_member_level();
        let mut kind = match (rule, outside) {
            (Rule::Constant, _) if self.r.id == "rust" => DefKind::Constant,
            (_, false) => DefKind::Local,
            (Rule::Constant, true) => DefKind::Constant,
            _ if from > 0 && s.word(from - 1) == Some("const") => DefKind::Constant,
            _ => DefKind::Variable,
        };
        if grouped && self.frames.len() > 1 {
            kind = DefKind::Local;
        }
        if let Some(value) = self.assignment(name + 1, last).map(|at| at + 1) {
            if let Some(found) = self.value_kind(name, value) {
                if kind != DefKind::Local {
                    kind = found;
                }
            }
        }
        self.add(name, kind, from, last, false);
        self.more_names(name, last, kind);
    }

    /// The other names of `a = 1, b = 2`.
    fn more_names(&mut self, name: usize, last: usize, kind: DefKind) {
        let s = self.s;
        let mut j = name + 1;
        while j < last {
            if s.is(j, '<') {
                j = s.past_angles(j).max(j + 1);
                continue;
            }
            let typed = self.r.shape == Shape::Go && s.word(j + 2).is_some();
            if s.is(j, ',')
                && s.word(j + 1).is_some()
                && (typed || s.one_of(j + 2, "=,;:[") || j + 1 == last)
                && !s.is(j + 3, '=')
            {
                self.add(j + 1, kind, j + 1, last, false);
            }
            j = s.hop(j);
        }
    }

    /// A function (`(a) => …`) or a type (Zig's `struct {…}`) as a value.
    fn value_kind(&mut self, name: usize, value: usize) -> Option<DefKind> {
        let s = self.s;
        let own = s.word(name).map(str::to_owned);
        if self.r.id == "zig" {
            let mut j = value;
            while s.word(j).is_some_and(|w| ["extern", "packed"].contains(&w)) {
                j = s.hop(j);
            }
            let kind = match s.word(j)? {
                "struct" | "opaque" => Kind::Type,
                "enum" | "union" => Kind::Enum,
                _ => return None,
            };
            let mut open = j + 1;
            if s.is(open, '(') {
                open = s.hop(open);
            }
            if !s.is(open, '{') {
                return None;
            }
            // A union's members are written as a struct's fields.
            let kind = if s.word(j) == Some("union") {
                Kind::Type
            } else {
                kind
            };
            self.bodies.insert(open, (kind, own));
            return Some(DefKind::Type);
        }
        if self.r.shape != Shape::Members {
            return None;
        }
        let mut j = value;
        if s.word(j) == Some("async") {
            j += 1;
        }
        match s.word(j) {
            Some("function") => {
                let mut paren = j + 1;
                while paren < s.toks.len() && !s.one_of(paren, "({;") {
                    paren += 1;
                }
                if let Body::Block(open) = self.body_after(s.hop(paren)) {
                    self.bodies.insert(open, (Kind::Function, own));
                    let until = s.line(s.hop(open) - 1);
                    self.params(paren, until);
                }
                return Some(DefKind::Function);
            }
            Some("class") => return Some(DefKind::Type),
            Some(_) if s.is(j + 1, '=') && s.is(j + 2, '>') => {}
            Some(_) => return None,
            None => {
                j = s.past_angles(j);
                if !s.is(j, '(') {
                    return None;
                }
                let after = s.hop(j);
                let typed = s.is(after, ':');
                if !(typed || (s.is(after, '=') && s.is(after + 1, '>'))) {
                    return None;
                }
                j = after.saturating_sub(1);
            }
        }
        let mut arrow = j + 1;
        while arrow < s.toks.len() && !(s.is(arrow, '=') && s.is(arrow + 1, '>')) {
            if s.is(arrow, ';') || arrow > j + 100 {
                return None;
            }
            arrow = s.hop(arrow);
        }
        if s.is(arrow + 2, '{') {
            self.bodies.insert(arrow + 2, (Kind::Function, own));
        }
        Some(DefKind::Function)
    }

    /// The names a pattern binds, from `from` to its `=`, `:` or `in`.
    fn pattern(&mut self, from: usize, until: usize) {
        let s = self.s;
        let mut depth = 0usize;
        let mut j = from;
        while j < s.toks.len() && j < from + 200 {
            match s.punct(j) {
                Some('(' | '[' | '{') => depth += 1,
                Some(')' | ']' | '}') => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                Some('=' | ';') if depth == 0 => break,
                Some(':') if depth == 0 && !s.is(j + 1, ':') && !(j > 0 && s.is(j - 1, ':')) => {
                    break
                }
                _ => {}
            }
            if s.word(j).is_some_and(|w| w == "in" || w == "of") {
                break;
            }
            self.bind(j, until);
            j += 1;
        }
    }

    /// Adds the word at `j` when, in a pattern, it is a new name.
    fn bind(&mut self, j: usize, until: usize) {
        let s = self.s;
        let Some(word) = s.word(j) else { return };
        let lower = word
            .chars()
            .next()
            .is_some_and(|c| c.is_lowercase() || c == '_');
        let path = s.is(j + 1, ':') || (j > 1 && s.is(j - 1, ':') && s.is(j - 2, ':'));
        if lower
            && word != "_"
            && !path
            && !s.one_of(j + 1, "({!.")
            && !(j > 0 && s.is(j - 1, '.') && !(j > 1 && s.is(j - 2, '.')))
            && !["mut", "ref", "box", "if", "true", "false", "in", "self"].contains(&word)
        {
            self.add_local(j, DefKind::Local, until);
        }
    }

    fn for_word(&mut self, i: usize) {
        let s = self.s;
        let paren = s.is(i + 1, '(') && self.r.id == "kotlin";
        let from = if paren { i + 2 } else { i + 1 };
        let mut at = from;
        loop {
            if at > from + 40 || at >= s.toks.len() || s.one_of(at, ";") {
                return;
            }
            if s.is(at, '{') && self.r.id != "rust" {
                return;
            }
            if s.word(at) == Some("in") {
                break;
            }
            // `impl Trait for Type {` has no `in` before its body.
            if s.is(at, '{')
                && s.word(at.saturating_sub(1))
                    .is_none_or(|w| !starts_upper(w))
            {
                return;
            }
            at += 1;
        }
        let after = if paren { s.hop(i + 1) } else { at + 1 };
        let until = match self.body_after(after) {
            Body::Block(open) => s.line(s.hop(open) - 1),
            Body::Value(last) | Body::None(last) => s.line(last),
        };
        self.pattern(from, until);
    }

    fn catch(&mut self, open: usize) {
        let s = self.s;
        let Some(close) = s.mate[open] else { return };
        let name = if self.r.params == Params::NameFirst {
            open + 1
        } else {
            close - 1
        };
        if name <= open || (self.r.params == Params::TypeFirst && name == open + 1) {
            return;
        }
        let until = s.line(s.hop(close + 1).saturating_sub(1));
        self.add_local(name, DefKind::Local, until);
    }

    // --- Values that bind ---

    /// `(a, b) => …`, `x -> …`, or a Rust match arm.
    fn arrow(&mut self, i: usize) {
        let s = self.s;
        if i == 0 {
            return;
        }
        let after = i + 2;
        let until = if s.is(after, '{') {
            s.line(s.hop(after) - 1)
        } else {
            s.line(self.value_end(after, true))
        };
        if self.r.id == "rust" {
            // Back to the arm's start.
            let open = self.frames.last().map_or(0, |_| self.stmt);
            let mut j = i;
            while j > open && !s.is(j - 1, ',') && !s.is(j - 1, ';') {
                j = match s.mate[j - 1].filter(|m| *m < j - 1) {
                    // The arm above ended with its block.
                    Some(_) if s.is(j - 1, '}') && s.line(j - 1) != s.line(j) => break,
                    Some(mate) => mate,
                    None => j - 1,
                };
            }
            if self.top() == Some(Kind::Block) {
                for at in j..i {
                    if s.word(at) == Some("if") {
                        break;
                    }
                    self.bind(at, until);
                }
            }
            return;
        }
        let (open, close) = match s.punct(i - 1) {
            Some(')') => match s.mate[i - 1] {
                Some(open) => (open, i - 1),
                None => return,
            },
            None if s.word(i - 1).is_some() => {
                let kotlin = self.r.id == "kotlin";
                let first = self
                    .frames
                    .last()
                    .map_or(0, |f| s.mate[f.close].unwrap_or(0) + 1);
                let mut names = i - 1;
                if kotlin {
                    let when = first > 1
                        && (s.word(first - 2) == Some("when")
                            || (s.is(first - 2, ')')
                                && s.mate[first - 2]
                                    .and_then(|open| s.word(open.checked_sub(1)?))
                                    == Some("when")));
                    if when || self.top() != Some(Kind::Block) {
                        return;
                    }
                    while names > first && (s.word(names - 1).is_some() || s.is(names - 1, ',')) {
                        names -= 1;
                    }
                    if names != first {
                        return;
                    }
                } else if ["dart", "csharp", "java"].contains(&self.r.id)
                    && i > 1
                    && (s.word(i - 2).is_some() || self.taken.contains(&(i - 1)))
                {
                    // A getter, or a `case` label.
                    return;
                }
                for at in names..i {
                    if s.word(at).is_some() {
                        self.add_local(at, DefKind::Parameter, until);
                    }
                }
                return;
            }
            _ => return,
        };
        // A method's own `=>`.
        if open > 0
            && s.word(open - 1).is_some_and(|w| w != "async")
            && self.r.id != "javascript"
            && self.r.id != "typescript"
        {
            return;
        }
        let mut names = self.param_names(open, close);
        if self.r.params == Params::TypeFirst {
            names.extend((open + 1..close).filter(|j| {
                s.word(*j).is_some() && s.one_of(j - 1, "(,") && s.one_of(j + 1, ",)")
            }));
        }
        let own = self.bodies.get(&after).and_then(|(_, name)| name.clone());
        for at in names {
            if !self.taken.contains(&at) {
                self.add_local(at, DefKind::Parameter, until);
                if let (Some(own), Some(added)) = (&own, self.out.last_mut()) {
                    added.scope = Some(own.clone());
                }
            }
        }
    }

    /// `|a, b| …`.
    fn closure(&mut self, i: usize) {
        let s = self.s;
        let starts = i > 0
            && (s.one_of(i - 1, "(,={[>;:&)")
                || s.word(i - 1)
                    .is_some_and(|w| ["move", "return"].contains(&w)));
        if !starts || s.is(i + 1, '|') || (i > 0 && s.is(i - 1, ')') && self.r.id != "zig") {
            return;
        }
        let mut close = i + 1;
        while close < s.toks.len() && !s.is(close, '|') {
            if close > i + 60 || s.one_of(close, ";{") {
                return;
            }
            close = s.hop(close);
        }
        if close >= s.toks.len() {
            return;
        }
        let mut after = close + 1;
        while after < s.toks.len() && !s.one_of(after, "{,;)") && after < close + 20 {
            after = s.hop(after);
        }
        let until = if s.is(after, '{') {
            s.line(s.hop(after) - 1)
        } else {
            s.line(self.value_end(close + 1, true))
        };
        for at in i + 1..close {
            let typed = s.is(at + 1, ':') && !s.is(at + 2, ':');
            if s.word(at).is_some()
                && !(s.is(at - 1, ':'))
                && (typed || s.one_of(at + 1, ",|)]"))
                && s.word(at).is_some_and(|w| w != "_" && !starts_upper(w))
            {
                self.add_local(at, DefKind::Parameter, until);
            }
        }
    }

    /// Go's `a, err := …`.
    fn short_go(&mut self, colon: usize) {
        let s = self.s;
        let mut names = Vec::new();
        let mut j = colon;
        while j > 0 && s.word(j - 1).is_some() {
            names.push(j - 1);
            if j < 2 || !s.is(j - 2, ',') {
                break;
            }
            j -= 2;
        }
        let until = self.block_end();
        for name in names.into_iter().rev() {
            if s.word(name) != Some("_") {
                self.add_local(name, DefKind::Local, until);
            }
        }
    }

    // --- Shapes ---

    /// The tokens before `i` in its statement read as a type.
    fn typed(&self, i: usize) -> bool {
        let s = self.s;
        let mut j = self.stmt;
        if self.r.id == "csharp" {
            while s.word(j).is_some_and(|w| ["using", "await"].contains(&w)) {
                j += 1;
            }
        }
        // Attributes come first, and GLSL's `layout(…) in`.
        while j < i {
            if s.one_of(j, "[(") {
                j = s.hop(j);
            } else if s.is(j + 1, '(') {
                j = s.hop(j + 1);
            } else if s.punct(j).is_some()
                || (self.r.id == "glsl" && s.word(j).is_some_and(|w| w == "in"))
            {
                j += 1;
            } else {
                break;
            }
        }
        // C's `struct node *next`.
        if self.r.directives
            && s.word(j + 1).is_some()
            && s.word(j)
                .is_some_and(|w| ["struct", "union", "enum"].contains(&w))
        {
            j += 1;
        }
        if s.word(j).is_none() || j >= i {
            return false;
        }
        while j < i {
            match s.punct(j) {
                Some(c) if !"*&<>,.:[?".contains(c) => return false,
                Some(_) => {}
                None => {
                    if s.word(j).is_none_or(|w| NOT_TYPES.contains(&w)) {
                        return false;
                    }
                }
            }
            j = s.hop(j);
        }
        true
    }

    fn type_first(&mut self, i: usize) {
        let s = self.s;
        let Some(word) = s.word(i) else { return };
        if RESERVED.contains(&word) || i == 0 {
            return;
        }
        let before = i - 1;
        let typed_before =
            s.word(before).is_some_and(|w| !NOT_TYPES.contains(&w)) || s.one_of(before, "*&>]?");
        let next = s.past_angles(i + 1);
        let paren = s.is(next, '(') && s.mate[next].is_some();
        if paren && self.top() != Some(Kind::Paren) {
            // A destructor is not what the type's name means.
            if s.is(before, '~') {
                return;
            }
            let mut scope = None;
            let qualified = before > 0 && s.is(before, ':') && s.is(before - 1, ':');
            if qualified {
                // `Type<T>::name`.
                let mut owner = before.checked_sub(2);
                let mut depth = 0usize;
                while let Some(o) =
                    owner.filter(|o| (depth > 0 || s.word(*o).is_none()) && !s.one_of(*o, ";{}"))
                {
                    match s.punct(o) {
                        Some('>') => depth += 1,
                        Some('<') => depth = depth.saturating_sub(1),
                        _ => {}
                    }
                    owner = o.checked_sub(1);
                }
                scope = owner.and_then(|o| s.word(o)).map(str::to_owned);
            }
            let constructor = self.at_member_level()
                && (scope.as_deref() == Some(word)
                    || (self.top() == Some(Kind::Type) && self.type_name() == Some(word))
                    || (self.r.id == "dart"
                        && s.is(before, '.')
                        && before > 0
                        && s.word(before - 1).is_some()
                        && s.word(before - 1) == self.type_name()));
            let named = typed_before && s.word(self.stmt).is_some()
                || (self.at_member_level() && typed_before);
            let own_type = qualified && self.stmt + 3 < i;
            if !(constructor || named || own_type) {
                return;
            }
            let after = s.hop(next);
            if !self.at_member_level()
                && !(s.word(before).is_some()
                    && (s.is(after, '{') || (s.is(after, '=') && s.is(after + 1, '>'))))
            {
                return;
            }
            if self.at_member_level() && self.assignment(self.stmt, i).is_some() {
                return;
            }
            self.function(i, i, Some(next), scope);
            return;
        }
        if !typed_before {
            return;
        }
        let in_paren = self.top() == Some(Kind::Paren);
        let outside = self.at_member_level();
        let equals = s.is(i + 1, '=') && !s.is(i + 2, '=');
        let property = self.top() == Some(Kind::Type)
            && (s.is(i + 1, '{') || (equals && s.is(i + 2, '>')))
            && self.r.id != "java";
        let ends = if in_paren {
            !s.is(before, '?')
                && (equals || s.is(i + 1, ':') || s.word(i + 1).is_some_and(|w| w == "in"))
        } else {
            equals || s.one_of(i + 1, ";,[") || (outside && s.is(i + 1, ':') && !s.is(i + 2, ':'))
        };
        if !(property || ends) || !self.typed(i) {
            return;
        }
        let mut last = self.value_end(i, in_paren);
        if property && s.is(i + 1, '{') {
            // `{ get; set; } = value;`.
            let after = s.hop(i + 1);
            last = if s.is(after, '=') {
                self.value_end(after, false)
            } else {
                after - 1
            };
        }
        // `const char *name` can point elsewhere.
        let fixed = !s.is(before, '*')
            && (self.stmt..i).any(|j| {
                s.word(j)
                    .is_some_and(|w| ["const", "constexpr"].contains(&w))
            });
        let kind = if !outside {
            DefKind::Local
        } else if fixed || is_caps(word) {
            DefKind::Constant
        } else {
            DefKind::Variable
        };
        self.add(i, kind, i, last, false);
        if !in_paren && !property {
            self.more_names(i, last, kind);
        }
    }

    /// A method or a field in a class body.
    fn class_member(&mut self, i: usize) {
        let s = self.s;
        if self.top() != Some(Kind::Type) {
            return;
        }
        let starts = i == self.stmt
            || s.word(i - 1).is_some_and(|w| MEMBER_WORDS.contains(&w))
            || s.one_of(i - 1, "#*");
        if !starts {
            return;
        }
        let modifier = s.word(i).is_some_and(|w| MEMBER_WORDS.contains(&w))
            && (s.word(i + 1).is_some() || s.one_of(i + 1, "#*["));
        if modifier {
            return;
        }
        let mut next = i + 1;
        if s.one_of(next, "?!") {
            next += 1;
        }
        next = s.past_angles(next);
        if s.is(next, '(') {
            self.function(i, i, Some(next), None);
            return;
        }
        let last = self.value_end(i, true);
        let mut kind = DefKind::Variable;
        if let Some(value) = self.assignment(i + 1, last).map(|at| at + 1) {
            kind = self.value_kind(i, value).unwrap_or(kind);
        }
        self.add(i, kind, i, last, false);
    }

    /// `name: Type` in a struct.
    fn field(&mut self, i: usize) {
        let s = self.s;
        if self.top() != Some(Kind::Type) || !s.is(i + 1, ':') || s.is(i + 2, ':') || i == 0 {
            return;
        }
        let starts = i == self.stmt
            || s.one_of(i - 1, "{,)]}")
            || s.word(i - 1)
                .is_some_and(|w| ["pub", "comptime"].contains(&w));
        if starts {
            let last = self.value_end(i, true);
            self.add(i, DefKind::Variable, i, last, false);
        }
    }

    fn go_member(&mut self, i: usize) {
        let s = self.s;
        if self.top() != Some(Kind::Type) || !self.first_on_line(i) {
            return;
        }
        if s.is(i + 1, '(') {
            self.function(i, i, Some(i + 1), None);
        } else if !s.is(i + 1, '.') && i + 1 < s.toks.len() && s.line(i + 1) == s.line(i) {
            let last = self.value_end(i, false);
            self.add(i, DefKind::Variable, i, last, false);
            self.more_names(i, last, DefKind::Variable);
        }
    }

    fn shell(&mut self, i: usize) {
        let s = self.s;
        let Some(word) = s.word(i) else { return };
        if i == self.stmt && s.is(i + 1, '(') && s.is(i + 2, ')') {
            self.function(i, i, Some(i + 1), None);
            return;
        }
        if i > 0 && i - 1 == self.stmt && ["for", "select"].contains(&s.word(i - 1).unwrap_or("")) {
            self.assigned(i, i, i);
            return;
        }
        let width = word.chars().count();
        let assigned = s.is(i + 1, '=')
            && s.toks[i + 1].col == s.toks[i].col + width
            && s.line(i + 1) == s.line(i);
        let declared = i > 0
            && s.word(i - 1)
                .is_some_and(|w| ["local", "export", "readonly", "declare"].contains(&w));
        if assigned && (i == self.stmt || declared) {
            let last = self.value_end(i, false);
            self.assigned(i, i, last);
            return;
        }
        // `local a b="$1" c`.
        let local = s
            .word(self.stmt)
            .is_some_and(|w| ["local", "declare", "typeset"].contains(&w));
        let apart = i > self.stmt
            && match s.word(i - 1) {
                Some(w) => s.toks[i - 1].col + w.chars().count() < s.toks[i].col,
                None => s.punct(i - 1).is_none(),
            };
        if local && (apart || assigned) {
            self.assigned(i, i, i);
        }
    }

    /// `$name = …`, or a property.
    fn dollar(&mut self, i: usize) {
        let s = self.s;
        if self.r.id == "powershell"
            && self.top() == Some(Kind::Type)
            && s.is(i + 1, '(')
            && (i == self.stmt || s.is(i - 1, ']') || s.word(i - 1).is_some())
        {
            self.function(i, i, Some(i + 1), None);
            return;
        }
        if i == 0 || !s.is(i - 1, '$') || s.word(i) == Some("this") {
            return;
        }
        if self.top() == Some(Kind::Type) {
            let last = self.value_end(i, false);
            self.add(i, DefKind::Variable, i, last, false);
            return;
        }
        let equals = s.is(i + 1, '=') && !s.one_of(i + 2, "=>");
        let looped = (i > 1 && s.word(i - 2) == Some("as"))
            || (i > 2 && s.is(i - 2, '>') && s.is(i - 3, '=') && s.is(i + 1, ')'))
            || s.word(i + 1) == Some("in");
        if equals || looped {
            let last = if equals { self.value_end(i, false) } else { i };
            self.assigned(i, i, last);
        }
    }

    /// A variable that its first assignment makes: seen to the end of the
    /// function, or in the whole file.
    fn assigned(&mut self, name: usize, from: usize, last: usize) {
        let s = self.s;
        let in_function = self.frames.iter().any(|f| f.kind == Kind::Function);
        let line = line_no(s.line(name));
        let known = self.out.iter().any(|d| {
            Some(d.name.as_str()) == s.word(name)
                && if in_function {
                    d.kind.is_local() && d.line <= line && line <= d.until
                } else {
                    d.kind == DefKind::Variable && d.scope.is_none()
                }
        });
        if known {
            return;
        }
        let kind = if in_function {
            DefKind::Local
        } else {
            DefKind::Variable
        };
        self.add(name, kind, from, last, false);
        let until = self.function_end();
        if let Some(added) = self.out.last_mut().filter(|d| d.kind.is_local()) {
            added.until = line_no(until);
        }
    }
}

fn starts_upper(word: &str) -> bool {
    word.chars().next().is_some_and(char::is_uppercase)
}
