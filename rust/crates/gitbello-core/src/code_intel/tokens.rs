//! A file as the rules read it: its words and punctuation without comments,
//! with each bracket's partner.

use super::rules::Rules;
use crate::highlight::{line_text, LineState, Syntax, TokenKind};

/// Lines read for the hints a language derives from a file.
const HINT_LINES: usize = 64;
/// Lines of comments and attributes shown above a definition, at most.
const MAX_LEAD: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Text {
    Word(String),
    Punct(char),
    /// A string, a number or a regex.
    Literal,
}

#[derive(Debug, Clone)]
pub(super) struct Tok {
    pub text: Text,
    /// Line index, from 0.
    pub line: usize,
    pub col: usize,
    /// The line it ends on (a string may go over several).
    pub end: usize,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Line {
    pub indent: usize,
    /// It has something other than blanks and comments.
    pub code: bool,
    /// Only comments or attributes.
    pub lead: bool,
    /// Its first token.
    pub first: usize,
}

#[derive(Debug, Default)]
pub(super) struct Stream {
    pub toks: Vec<Tok>,
    pub lines: Vec<Line>,
    /// Each bracket's partner.
    pub mate: Vec<Option<usize>>,
    /// Macros of `#define` lines: name, first and last line.
    pub macros: Vec<(String, usize, usize)>,
}

impl Stream {
    pub fn word(&self, i: usize) -> Option<&str> {
        match self.toks.get(i).map(|t| &t.text) {
            Some(Text::Word(w)) => Some(w),
            _ => None,
        }
    }

    pub fn is(&self, i: usize, c: char) -> bool {
        matches!(self.toks.get(i), Some(Tok { text: Text::Punct(p), .. }) if *p == c)
    }

    pub fn punct(&self, i: usize) -> Option<char> {
        match self.toks.get(i).map(|t| &t.text) {
            Some(Text::Punct(p)) => Some(*p),
            _ => None,
        }
    }

    pub fn one_of(&self, i: usize, set: &str) -> bool {
        self.punct(i).is_some_and(|p| set.contains(p))
    }

    pub fn line(&self, i: usize) -> usize {
        self.toks
            .get(i)
            .or(self.toks.last())
            .map_or(0, |tok| tok.line)
    }

    /// The line token `i` ends on.
    pub fn end_line(&self, i: usize) -> usize {
        self.toks
            .get(i)
            .or(self.toks.last())
            .map_or(0, |tok| tok.end)
    }

    /// Token `i` starts a line.
    pub fn new_line(&self, i: usize) -> bool {
        i == 0 || self.line(i) != self.end_line(i - 1)
    }

    /// The token after `i`, past its partner when it opens a bracket.
    pub fn hop(&self, i: usize) -> usize {
        match self.mate.get(i).copied().flatten() {
            Some(mate) if mate > i => mate + 1,
            _ => i + 1,
        }
    }

    /// Past a `<…>` that starts at `i`, or `i`.
    pub fn past_angles(&self, i: usize) -> usize {
        if !self.is(i, '<') {
            return i;
        }
        let mut depth = 0usize;
        let mut j = i;
        while j < self.toks.len() && j < i + 200 {
            match self.punct(j) {
                Some('<') => depth += 1,
                Some('>') if j > 0 && self.one_of(j - 1, "-=") => {}
                Some('>') => {
                    depth -= 1;
                    if depth == 0 {
                        return j + 1;
                    }
                }
                Some(';' | '{') => return i,
                _ => {}
            }
            j = self.hop(j);
        }
        i
    }

    /// The first line to show of what starts on `line`: the comments and
    /// attributes right above it.
    pub fn lead(&self, line: usize) -> usize {
        let mut first = line;
        while first > 0 && line - first < MAX_LEAD && self.lines[first - 1].lead {
            first -= 1;
        }
        first
    }
}

/// How a token of the highlighter is read.
fn skipped(kind: TokenKind) -> Option<bool> {
    use TokenKind::*;
    match kind {
        Comment | CommentDoc | Annotation | Attribute => Some(false),
        String | StringEscape | StringInterpolation | Regex | Number => Some(true),
        _ => None,
    }
}

/// Reads `text`'s tokens, each line lexed from the state the one above left.
pub(super) fn read(syntax: &Syntax, text: &[u8], rules: &Rules) -> Stream {
    let mut out = Stream::default();
    // `#if` branches: where each one's tokens start, to match brackets as if
    // only one branch were there.
    let mut directives: Vec<(usize, Branch)> = Vec::new();
    let mut state = LineState::default();
    let mut continued = false;
    for raw in text.split(|&b| b == b'\n') {
        let line = line_text(raw);
        let (tokens, next) = syntax.highlight_from(&line, state);
        state = next;
        let chars: Vec<char> = line.chars().collect();
        let at = out.lines.len();
        let indent = indent_of(&chars);
        let mut info = Line {
            indent,
            first: out.toks.len(),
            ..Line::default()
        };
        let blank = chars.iter().all(|c| c.is_whitespace());
        if rules.directives && (continued || chars.get(first_char(&chars)) == Some(&'#')) {
            if continued {
                if let Some(last) = out.macros.last_mut() {
                    last.2 = at;
                }
            } else {
                directive(&line, at, &mut out, &mut directives);
            }
            continued = line.trim_end().ends_with('\\');
            info.code = !blank;
            out.lines.push(info);
            continue;
        }
        let mut i = 0;
        let mut spans = tokens.iter().peekable();
        while i < chars.len() {
            while spans.peek().is_some_and(|t| t.end <= i) {
                spans.next();
            }
            if let Some(span) = spans.peek() {
                if span.start <= i {
                    if let Some(literal) = skipped(span.kind) {
                        if literal {
                            info.code = true;
                            // The parts of one string are one token.
                            match out.toks.last_mut() {
                                Some(last) if last.text == Text::Literal => last.end = at,
                                _ => out.push(Text::Literal, at, i),
                            }
                        }
                        i = span.end.max(i + 1);
                        continue;
                    }
                }
            }
            let c = chars[i];
            if c.is_whitespace() {
                i += 1;
                continue;
            }
            info.code = true;
            if c.is_alphanumeric() || c == '_' {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_alphanumeric()
                        || chars[i] == '_'
                        || (rules.dashes
                            && chars[i] == '-'
                            && chars.get(i + 1).is_some_and(|n| n.is_alphabetic())))
                {
                    i += 1;
                }
                out.push(Text::Word(chars[start..i].iter().collect()), at, start);
            } else {
                out.push(Text::Punct(c), at, i);
                i += 1;
            }
        }
        let shebang = at == 0 && line.starts_with("#!");
        info.lead = !blank && !shebang && out.toks.len() == info.first && !info.code;
        out.lines.push(info);
    }
    out.mate = mates(&out.toks, &directives);
    mark_attribute_lines(&mut out);
    out
}

/// The syntax of `text` in `language`, with the hints its first lines give.
pub(super) fn syntax_of(language: crate::highlight::Language, text: &[u8]) -> Syntax {
    let lines: Vec<String> = text
        .split(|&b| b == b'\n')
        .take(HINT_LINES)
        .map(line_text)
        .collect();
    Syntax::new(Some(language), &lines)
}

impl Stream {
    fn push(&mut self, text: Text, line: usize, col: usize) {
        self.toks.push(Tok {
            text,
            line,
            col,
            end: line,
        });
    }
}

fn first_char(chars: &[char]) -> usize {
    chars.iter().take_while(|c| c.is_whitespace()).count()
}

fn indent_of(chars: &[char]) -> usize {
    chars
        .iter()
        .take_while(|c| c.is_whitespace())
        .fold(0, |at, c| if *c == '\t' { at / 4 * 4 + 4 } else { at + 1 })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Branch {
    If,
    Else,
    End,
}

/// A preprocessor line: a macro, or a branch of the code around it.
fn directive(line: &str, at: usize, out: &mut Stream, branches: &mut Vec<(usize, Branch)>) {
    let rest = line.trim_start().trim_start_matches('#').trim_start();
    let word: String = rest.chars().take_while(|c| c.is_alphabetic()).collect();
    let here = out.toks.len();
    match word.as_str() {
        "if" | "ifdef" | "ifndef" => branches.push((here, Branch::If)),
        "else" | "elif" => branches.push((here, Branch::Else)),
        "endif" => branches.push((here, Branch::End)),
        "define" => {
            let name: String = rest["define".len()..]
                .trim_start()
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                out.macros.push((name, at, at));
            }
        }
        _ => {}
    }
}

/// Each bracket's partner. A closing bracket that fits nothing open is left
/// alone (a shell `case`'s `)`), and each `#else` branch starts from what was
/// open at its `#if`.
fn mates(toks: &[Tok], branches: &[(usize, Branch)]) -> Vec<Option<usize>> {
    let mut mate = vec![None; toks.len()];
    let mut open: Vec<(usize, char)> = Vec::new();
    let mut saved: Vec<Vec<(usize, char)>> = Vec::new();
    let mut branches = branches.iter().peekable();
    for (i, tok) in toks.iter().enumerate() {
        while let Some((_, branch)) = branches.next_if(|(at, _)| *at <= i) {
            match branch {
                Branch::If => saved.push(open.clone()),
                Branch::Else => {
                    if let Some(start) = saved.last() {
                        open.clone_from(start);
                    }
                }
                Branch::End => {
                    saved.pop();
                }
            }
        }
        let Text::Punct(c) = tok.text else { continue };
        let opener = match c {
            '(' | '[' | '{' => {
                open.push((i, c));
                continue;
            }
            ')' => '(',
            ']' => '[',
            '}' => '{',
            _ => continue,
        };
        let found = if opener == '{' {
            open.iter().rposition(|(_, o)| *o == '{')
        } else {
            open.len()
                .checked_sub(1)
                .filter(|last| open[*last].1 == opener)
        };
        if let Some(at) = found {
            let from = open[at].0;
            open.truncate(at);
            // The first branch's partner stays.
            if mate[from].is_none() {
                mate[from] = Some(i);
            }
            mate[i] = Some(from);
        }
    }
    mate
}

/// Marks the lines that hold only an attribute with arguments (`@Foo(1)`,
/// `#[derive(…)]`, `[Serializable]`): every token inside brackets.
fn mark_attribute_lines(out: &mut Stream) {
    for at in 0..out.lines.len() {
        let first = out.lines[at].first;
        let end = out.lines.get(at + 1).map_or(out.toks.len(), |l| l.first);
        if first >= end || !out.one_of(first, "([#@") {
            continue;
        }
        let mut i = first;
        while i < end && out.one_of(i, "([#@!") {
            i = out.hop(i);
        }
        if i == end {
            out.lines[at].lead = true;
        }
    }
}
