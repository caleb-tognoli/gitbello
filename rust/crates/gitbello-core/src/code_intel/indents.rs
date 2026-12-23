//! Definitions of the languages whose blocks are indented lines (Python,
//! GDScript), and Ruby, whose `end` closes a block at its own indent.

use super::rules::{Rule, Rules};
use super::tokens::Stream;
use super::{DefKind, Definition};

#[derive(Debug)]
struct Block {
    kind: DefKind,
    name: Option<String>,
    /// Its last line.
    end: usize,
}

struct Walk<'a> {
    s: &'a Stream,
    r: &'a Rules,
    out: Vec<Definition>,
    blocks: Vec<Block>,
    /// GDScript's `class_name`: the scope of the file.
    file_scope: Option<String>,
    /// Lines that start a statement (not inside brackets).
    starts: Vec<bool>,
}

pub(super) fn outline(s: &Stream, r: &Rules) -> Vec<Definition> {
    let mut starts = vec![false; s.lines.len()];
    let mut i = 0;
    let mut continued = None;
    while i < s.toks.len() {
        let line = s.line(i);
        if s.lines[line].first == i && continued != Some(line) {
            starts[line] = true;
        }
        if s.is(i, '\\') {
            continued = Some(line + 1);
        }
        i = s.hop(i);
    }
    let mut walk = Walk {
        s,
        r,
        out: Vec::new(),
        blocks: Vec::new(),
        file_scope: None,
        starts,
    };
    for i in 0..s.toks.len() {
        let line = s.line(i);
        while walk.blocks.last().is_some_and(|b| b.end < line) {
            walk.blocks.pop();
        }
        walk.token(i);
    }
    walk.out.sort_by_key(|d| d.line);
    walk.out
}

/// The line the last token of `line` ends on.
fn s_last(s: &Stream, line: usize) -> usize {
    let next = s.lines.get(line + 1).map_or(s.toks.len(), |l| l.first);
    next.checked_sub(1).map_or(line, |i| s.end_line(i))
}

fn line_no(line: usize) -> u32 {
    u32::try_from(line + 1).unwrap_or(u32::MAX)
}

impl Walk<'_> {
    /// The last line of the block that `line` starts.
    fn block_end(&self, line: usize) -> usize {
        let indent = self.s.lines[line].indent;
        let mut last = line;
        for at in line + 1..self.s.lines.len() {
            let info = &self.s.lines[at];
            if !info.code {
                continue;
            }
            if self.starts[at] && info.indent <= indent {
                let word = self.s.word(info.first).unwrap_or_default();
                if self.r.id == "ruby" && info.indent == indent {
                    if word == "end" {
                        return at;
                    }
                    if ["rescue", "ensure", "else"].contains(&word) {
                        last = at;
                        continue;
                    }
                }
                return last;
            }
            last = at;
        }
        last
    }

    /// The last line of the statement that has token `i`.
    fn statement_end(&self, i: usize) -> usize {
        let mut at = self.s.line(i);
        while at + 1 < self.s.lines.len() {
            let next = &self.s.lines[at + 1];
            if self.starts[at + 1] || !next.code {
                break;
            }
            at += 1;
        }
        // A string that goes on.
        let last = s_last(self.s, at);
        at.max(last)
    }

    fn in_function(&self) -> bool {
        self.blocks.iter().any(|b| b.kind == DefKind::Function)
    }

    /// The last line of the function around, or of the file.
    fn function_end(&self) -> usize {
        self.blocks
            .iter()
            .rev()
            .find(|b| b.kind == DefKind::Function)
            .map_or(self.s.lines.len().saturating_sub(1), |b| b.end)
    }

    fn scope(&self) -> Option<String> {
        self.blocks
            .iter()
            .rev()
            .find_map(|b| b.name.clone())
            .or_else(|| self.file_scope.clone())
    }

    fn add(&mut self, i: usize, kind: DefKind, last: usize) {
        let Some(name) = self.s.word(i).map(str::to_owned) else {
            return;
        };
        if name.chars().next().is_none_or(char::is_numeric) || name == "_" {
            return;
        }
        let line = self.s.line(i);
        let until = if kind.is_local() {
            line_no(self.function_end())
        } else {
            0
        };
        self.out.push(Definition {
            name,
            kind,
            line: line_no(line),
            first_line: line_no(if kind.is_local() {
                line
            } else {
                self.s.lead(line)
            }),
            last_line: line_no(last.max(line)),
            scope: self.scope(),
            declaration: false,
            until,
        });
    }

    /// Adds a variable its first assignment makes, unless it is known.
    fn assigned(&mut self, i: usize) {
        let line = line_no(self.s.line(i));
        let local = self.in_function();
        let scope = self.scope();
        let known = self.out.iter().any(|d| {
            Some(d.name.as_str()) == self.s.word(i)
                && if local {
                    d.kind.is_local() && d.line <= line && line <= d.until
                } else {
                    !d.kind.is_local() && d.scope == scope
                }
        });
        if known {
            return;
        }
        let caps = self.s.word(i).is_some_and(|w| {
            w.len() > 1
                && w.chars().any(|c| c.is_uppercase())
                && !w.chars().any(|c| c.is_lowercase())
        });
        let kind = if local {
            DefKind::Local
        } else if caps || (self.r.id == "ruby" && self.upper(i)) {
            DefKind::Constant
        } else {
            DefKind::Variable
        };
        self.add(i, kind, self.statement_end(i));
    }

    fn upper(&self, i: usize) -> bool {
        self.s
            .word(i)
            .and_then(|w| w.chars().next())
            .is_some_and(char::is_uppercase)
    }

    /// `self.x = …` or `@x = …`: a member of the type around.
    fn member(&mut self, i: usize) {
        let owner = self
            .blocks
            .iter()
            .rev()
            .find(|b| b.kind == DefKind::Type)
            .and_then(|b| b.name.clone());
        let known = self.out.iter().any(|d| {
            Some(d.name.as_str()) == self.s.word(i) && !d.kind.is_local() && d.scope == owner
        });
        if known {
            return;
        }
        let count = self.out.len();
        self.add(i, DefKind::Variable, self.statement_end(i));
        if self.out.len() > count {
            self.out[count].scope = owner;
        }
    }

    fn assigns(&self, i: usize) -> bool {
        self.s.is(i, '=') && !self.s.one_of(i + 1, "=~>")
    }

    fn token(&mut self, i: usize) {
        let s = self.s;
        if self.r.id == "ruby" && s.is(i, '|') {
            self.block_params(i);
            return;
        }
        let Some(word) = s.word(i) else { return };
        if i > 0 && s.one_of(i - 1, ".$") {
            return;
        }
        if let Some(rule) = self.r.rule(word) {
            self.keyword(i, rule);
            return;
        }
        let first = (self.starts[s.line(i)] && s.lines[s.line(i)].first == i)
            || (i > 0 && s.is(i - 1, ';'));
        match self.r.id {
            "python" => {
                if first {
                    self.python_statement(i);
                } else if word == "as" && s.word(i + 1).is_some() {
                    let start = s.word(s.lines[s.line(i)].first);
                    if !start.is_some_and(|w| ["import", "from"].contains(&w)) {
                        self.assigned(i + 1);
                    }
                }
            }
            // `attr_reader :a, :b`.
            "ruby" if first && word.starts_with("attr_") => {
                let line = s.line(i);
                let names = (i + 2..s.toks.len()).take_while(|j| s.line(*j) == line);
                for name in names.filter(|j| s.is(j - 1, ':')) {
                    self.add(name, DefKind::Variable, line);
                }
            }
            "ruby" if first && self.assigns(i + 1) => self.assigned(i),
            "ruby" if i > 0 && s.is(i - 1, '@') && self.assigns(i + 1) => self.member(i),
            // `rescue Error => e`.
            "ruby"
                if i > 1
                    && s.is(i - 1, '>')
                    && s.is(i - 2, '=')
                    && s.word(s.lines[s.line(i)].first) == Some("rescue") =>
            {
                self.assigned(i);
            }
            // A property's `set(value):`.
            "gdscript" if first && word == "set" && s.is(i + 1, '(') => {
                let end = self.block_end(s.line(i));
                self.blocks.push(Block {
                    kind: DefKind::Function,
                    name: None,
                    end,
                });
                self.params(i + 1);
            }
            _ => {}
        }
    }

    /// `a, b = …`, `a: int = …`, `self.a = …`.
    fn python_statement(&mut self, i: usize) {
        let s = self.s;
        if s.word(i) == Some("self") && s.is(i + 1, '.') && s.word(i + 2).is_some() {
            if self.assigns(i + 3) || (s.is(i + 3, ':') && s.word(i + 4).is_some()) {
                self.member(i + 2);
            }
            return;
        }
        let mut names = vec![i];
        let mut j = i + 1;
        while s.is(j, ',') && s.word(j + 1).is_some() {
            names.push(j + 1);
            j += 2;
        }
        let typed = names.len() == 1
            && s.is(j, ':')
            && s.word(j + 1).is_some()
            && !["else", "try", "finally", "lambda"].contains(&s.word(i).unwrap_or_default());
        if self.assigns(j) || typed {
            for name in names {
                self.assigned(name);
            }
        }
    }

    fn keyword(&mut self, i: usize, rule: Rule) {
        let s = self.s;
        let line = s.line(i);
        match rule {
            Rule::Function => {
                let mut name = i + 1;
                // Ruby's `def self.name`.
                while s.is(name + 1, '.') && s.word(name + 2).is_some() {
                    name += 2;
                }
                let signal = s.word(i) == Some("signal");
                let end = if signal { line } else { self.block_end(line) };
                let mut paren = name + 1;
                if self.r.id == "ruby" && s.one_of(paren, "?!=") && !s.is(paren, '(') {
                    paren += 1;
                }
                let named = s.word(name).is_some();
                if named {
                    self.add(name, DefKind::Function, end);
                }
                if signal {
                    return;
                }
                self.blocks.push(Block {
                    kind: DefKind::Function,
                    name: s.word(name).map(str::to_owned),
                    end,
                });
                let open = if named { paren } else { i + 1 };
                if s.is(open, '(') {
                    self.params(open);
                } else if self.r.id == "ruby" {
                    // `def name a, b`.
                    let mut j = open;
                    while j < s.toks.len() && s.line(j) == line {
                        if s.word(j).is_some() && (j == open || s.is(j - 1, ',')) {
                            self.add(j, DefKind::Parameter, line);
                        }
                        j = s.hop(j);
                    }
                }
            }
            Rule::Type | Rule::Module => {
                if s.word(i) == Some("class_name") {
                    // Its class is the file.
                    let end = s.lines.iter().rposition(|l| l.code).unwrap_or(line);
                    self.add(i + 1, DefKind::Type, end);
                    self.file_scope = s.word(i + 1).map(str::to_owned);
                    return;
                }
                let first = s.lines[line].first == i;
                if !first {
                    return;
                }
                let mut name = i + 1;
                while s.is(name + 1, ':') && s.is(name + 2, ':') && s.word(name + 3).is_some() {
                    name += 3;
                }
                let end = self.block_end(line);
                if s.word(name).is_some() {
                    let kind = if rule == Rule::Module {
                        DefKind::Module
                    } else {
                        DefKind::Type
                    };
                    self.add(name, kind, end);
                }
                self.blocks.push(Block {
                    kind: DefKind::Type,
                    name: s.word(name).map(str::to_owned),
                    end,
                });
            }
            Rule::Enum => {
                let named = s.word(i + 1).is_some();
                let open = if named { i + 2 } else { i + 1 };
                let Some(close) = s.mate.get(open).copied().flatten() else {
                    return;
                };
                if named {
                    self.add(i + 1, DefKind::Type, s.line(close));
                }
                let mut j = open + 1;
                while j < close {
                    if s.word(j).is_some() && s.one_of(j - 1, "{,") {
                        self.add(j, DefKind::Constant, s.line(j));
                        if let (true, Some(added)) = (named, self.out.last_mut()) {
                            added.scope = s.word(i + 1).map(str::to_owned);
                        }
                    }
                    j = s.hop(j);
                }
            }
            Rule::Constant | Rule::Variable => {
                let kind = match (rule, self.in_function()) {
                    (_, true) => DefKind::Local,
                    (Rule::Constant, false) => DefKind::Constant,
                    _ => DefKind::Variable,
                };
                self.add(i + 1, kind, self.variable_end(i, kind));
            }
            Rule::For => {
                let mut j = i + 1;
                while j < i + 40 && s.word(j) != Some("in") {
                    if s.word(j).is_some() && (j == i + 1 || s.one_of(j - 1, ",(")) {
                        let kind = if self.in_function() {
                            DefKind::Local
                        } else {
                            DefKind::Variable
                        };
                        // A comprehension's name at file level is no member.
                        if kind == DefKind::Local {
                            self.add(j, kind, line);
                        }
                    }
                    j += 1;
                }
            }
            _ => {}
        }
    }

    /// A property's `set` and `get` blocks belong to it.
    fn variable_end(&self, i: usize, kind: DefKind) -> usize {
        let line = self.s.line(i);
        if kind == DefKind::Variable {
            self.block_end(line).max(self.statement_end(i))
        } else {
            self.statement_end(i)
        }
    }

    fn params(&mut self, open: usize) {
        let s = self.s;
        let Some(close) = s.mate[open] else { return };
        let mut j = open + 1;
        while j < close {
            let mut before = j - 1;
            while before > open && s.one_of(before, "*&") {
                before -= 1;
            }
            let starts = s.one_of(before, "(,");
            if s.word(j).is_some()
                && starts
                && (s.one_of(j + 1, ":,=)"))
                && !["self", "cls"].contains(&s.word(j).unwrap_or_default())
            {
                self.add(j, DefKind::Parameter, s.line(j));
            }
            j = s.hop(j);
        }
    }

    /// Ruby's `do |a, b|`.
    fn block_params(&mut self, i: usize) {
        let s = self.s;
        let starts = i > 0 && (s.is(i - 1, '{') || s.word(i - 1) == Some("do"));
        if !starts || !self.in_function() {
            return;
        }
        let mut j = i + 1;
        while j < s.toks.len() && j < i + 40 && !s.is(j, '|') {
            if s.word(j).is_some() && s.one_of(j - 1, "|,(*&") {
                self.add(j, DefKind::Parameter, s.line(j));
            }
            j += 1;
        }
    }
}
