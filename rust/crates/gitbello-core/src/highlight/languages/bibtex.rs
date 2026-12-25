use super::super::kind::TokenKind;
use super::super::lexer::{Cx, Lexer};
use super::super::scan::scan_while;
use super::{no_hints, Comments, LanguageDef};

/// Entries: `@article` as a keyword, the citation key as a constant, field
/// names as keys, `=` and `#` as operators, braces and quotes as
/// punctuation. Values stay plain (a data file), braced ones across lines;
/// bare numbers are numbers and bare words (`@string` macros, `jan`) are
/// variables, as is the name an `@string` defines. `@comment{…}` and `%`
/// lines are comments; text between entries is plain.
struct BibtexLexer;

/// Where the line is, kept in [`Cx::state`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct State {
    phase: u16,
    kind: u16,
    /// The entry is delimited by `( )`, not `{ }`.
    paren: bool,
    /// Inside a `"…"` value.
    quote: bool,
    /// Brace depth inside a value or an `@comment`.
    depth: u16,
}

mod phase {
    /// Between entries.
    pub const OUT: u16 = 0;
    /// After `@type`, before its `{`.
    pub const OPEN: u16 = 1;
    /// Before the citation key.
    pub const KEY: u16 = 2;
    /// Before a field name (or the entry's end).
    pub const FIELD: u16 = 3;
    /// After a field name, before its `=`.
    pub const EQUALS: u16 = 4;
    /// In a value.
    pub const VALUE: u16 = 5;
    /// In an `@comment{…}`.
    pub const COMMENT: u16 = 6;
}

mod entry {
    pub const REGULAR: u16 = 0;
    pub const STRING: u16 = 1;
    pub const PREAMBLE: u16 = 2;
    pub const COMMENT: u16 = 3;
}

const MAX_DEPTH: u16 = 0x3F;

impl State {
    fn unpack(s: u16) -> Self {
        Self {
            phase: s & 0x7,
            kind: s >> 3 & 0x3,
            paren: s & 0x20 != 0,
            quote: s & 0x40 != 0,
            depth: s >> 7 & MAX_DEPTH,
        }
    }

    fn pack(self) -> u16 {
        self.phase
            | self.kind << 3
            | u16::from(self.paren) << 5
            | u16::from(self.quote) << 6
            | self.depth << 7
    }

    fn closer(self) -> char {
        if self.paren {
            ')'
        } else {
            '}'
        }
    }
}

/// A character of a citation key, field name or macro name.
fn is_name(c: char) -> bool {
    !c.is_whitespace() && !"{}(),=#\"%".contains(c)
}

impl Lexer for BibtexLexer {
    fn lex(&self, cx: &mut Cx<'_>) {
        let chars = cx.chars();
        let len = chars.len();
        let mut s = State::unpack(cx.state());
        let mut i = cx.pos;
        while i < len {
            let c = chars[i];
            if s.phase == phase::COMMENT {
                i = comment(cx, &mut s, i);
                continue;
            }
            if s.phase == phase::VALUE && (s.depth > 0 || s.quote) {
                i = inside_value(cx, &mut s, i);
                continue;
            }
            if c.is_whitespace() {
                i += 1;
                continue;
            }
            if c == '%' && s.phase != phase::VALUE {
                cx.push(i, len, TokenKind::Comment);
                break;
            }
            i = match s.phase {
                phase::OUT => out(cx, &mut s, i),
                phase::OPEN => open(cx, &mut s, i),
                phase::KEY => key(cx, &mut s, i),
                phase::FIELD => field(cx, &mut s, i),
                phase::EQUALS => {
                    if c == '=' {
                        cx.push(i, i + 1, TokenKind::Operator);
                        s.phase = phase::VALUE;
                        i + 1
                    } else {
                        s.phase = phase::FIELD;
                        i
                    }
                }
                _ => value(cx, &mut s, i),
            };
        }
        cx.pos = len;
        cx.set_state(s.pack());
    }
}

/// Between entries: an `@type` starts one, anything else is plain.
fn out(cx: &mut Cx<'_>, s: &mut State, i: usize) -> usize {
    let chars = cx.chars();
    if chars[i] != '@' {
        return scan_while(chars, i + 1, |c| c != '@' && c != '%');
    }
    let end = scan_while(chars, i + 1, |c| c.is_ascii_alphanumeric() || c == '_');
    if end == i + 1 {
        return end;
    }
    let name: String = chars[i + 1..end].iter().collect::<String>().to_lowercase();
    s.kind = match name.as_str() {
        "string" => entry::STRING,
        "preamble" => entry::PREAMBLE,
        "comment" => entry::COMMENT,
        _ => entry::REGULAR,
    };
    let kind = if s.kind == entry::COMMENT {
        TokenKind::Comment
    } else {
        TokenKind::Keyword
    };
    cx.push(i, end, kind);
    s.phase = phase::OPEN;
    end
}

/// The entry's `{` or `(`.
fn open(cx: &mut Cx<'_>, s: &mut State, i: usize) -> usize {
    let c = cx.chars()[i];
    if c != '{' && c != '(' {
        *s = State::default();
        return i;
    }
    s.paren = c == '(';
    if s.kind == entry::COMMENT {
        cx.push(i, i + 1, TokenKind::Comment);
        s.phase = phase::COMMENT;
        s.depth = 1;
        return i + 1;
    }
    cx.push(i, i + 1, TokenKind::Punctuation);
    s.phase = match s.kind {
        entry::STRING => phase::FIELD,
        entry::PREAMBLE => phase::VALUE,
        _ => phase::KEY,
    };
    i + 1
}

/// The citation key.
fn key(cx: &mut Cx<'_>, s: &mut State, i: usize) -> usize {
    let chars = cx.chars();
    if chars[i] == ',' {
        cx.push(i, i + 1, TokenKind::Punctuation);
        s.phase = phase::FIELD;
        return i + 1;
    }
    if chars[i] == s.closer() {
        cx.push(i, i + 1, TokenKind::Punctuation);
        *s = State::default();
        return i + 1;
    }
    let end = scan_while(chars, i, is_name);
    if end == i {
        return i + 1;
    }
    cx.push(i, end, TokenKind::Constant);
    end
}

/// A field name, a `,` or the entry's end.
fn field(cx: &mut Cx<'_>, s: &mut State, i: usize) -> usize {
    let chars = cx.chars();
    let c = chars[i];
    if c == s.closer() {
        cx.push(i, i + 1, TokenKind::Punctuation);
        *s = State::default();
        return i + 1;
    }
    if c == ',' {
        cx.push(i, i + 1, TokenKind::Punctuation);
        return i + 1;
    }
    let end = scan_while(chars, i, is_name);
    if end == i {
        return i + 1;
    }
    let kind = if s.kind == entry::STRING {
        TokenKind::Variable
    } else {
        TokenKind::Key
    };
    cx.push(i, end, kind);
    s.phase = phase::EQUALS;
    end
}

/// A value's parts between its pieces: `{` and `"` open text, numbers,
/// macro names, `#`, then `,` or the entry's end.
fn value(cx: &mut Cx<'_>, s: &mut State, i: usize) -> usize {
    let chars = cx.chars();
    let c = chars[i];
    match c {
        '{' => {
            cx.push(i, i + 1, TokenKind::Punctuation);
            s.depth = 1;
            i + 1
        }
        '"' => {
            cx.push(i, i + 1, TokenKind::Punctuation);
            s.quote = true;
            i + 1
        }
        '#' => {
            cx.push(i, i + 1, TokenKind::Operator);
            i + 1
        }
        ',' => {
            cx.push(i, i + 1, TokenKind::Punctuation);
            s.phase = phase::FIELD;
            i + 1
        }
        c if c == s.closer() => {
            cx.push(i, i + 1, TokenKind::Punctuation);
            *s = State::default();
            i + 1
        }
        _ => {
            let end = scan_while(chars, i, is_name);
            if end == i {
                return i + 1;
            }
            let kind = if chars[i..end].iter().all(char::is_ascii_digit) {
                TokenKind::Number
            } else {
                TokenKind::Variable
            };
            cx.push(i, end, kind);
            end
        }
    }
}

/// Text inside a braced or quoted value, plain, to its closing `}` or `"`.
fn inside_value(cx: &mut Cx<'_>, s: &mut State, from: usize) -> usize {
    let chars = cx.chars();
    for (j, &c) in chars.iter().enumerate().skip(from) {
        match c {
            '{' => s.depth = (s.depth + 1).min(MAX_DEPTH),
            '}' if s.depth > 0 => {
                s.depth -= 1;
                if s.depth == 0 && !s.quote {
                    cx.push(j, j + 1, TokenKind::Punctuation);
                    return j + 1;
                }
            }
            '"' if s.quote && s.depth == 0 => {
                cx.push(j, j + 1, TokenKind::Punctuation);
                s.quote = false;
                return j + 1;
            }
            _ => {}
        }
    }
    chars.len()
}

/// An `@comment{…}`'s text to its closing brace.
fn comment(cx: &mut Cx<'_>, s: &mut State, from: usize) -> usize {
    let chars = cx.chars();
    let closer = s.closer();
    let mut end = chars.len();
    let mut closed = false;
    for (j, &c) in chars.iter().enumerate().skip(from) {
        if c == '{' && !s.paren {
            s.depth = (s.depth + 1).min(MAX_DEPTH);
        } else if c == closer {
            s.depth = s.depth.saturating_sub(1);
            if s.depth == 0 || s.paren {
                end = j + 1;
                closed = true;
                break;
            }
        }
    }
    cx.push(from, end, TokenKind::Comment);
    if closed {
        *s = State::default();
    }
    end
}

pub static BIBTEX: LanguageDef = LanguageDef {
    id: "bibtex",
    name: "BibTeX",
    extensions: &["bib"],
    file_names: &[],
    shebangs: &[],
    comments: Comments::Line("%"),
    lexer: &BibtexLexer,
    hints: no_hints,
};

#[cfg(test)]
mod tests {
    use super::super::super::{LineState, Syntax};
    use super::super::Language;
    use super::*;

    fn coloured(text: &str) -> Vec<Vec<(String, TokenKind)>> {
        let language = Language::by_id("bibtex").unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let syntax = Syntax::new(Some(language), &[]);
        let mut state = LineState::default();
        lines
            .iter()
            .map(|line| {
                let chars: Vec<char> = line.chars().collect();
                let (tokens, next) = syntax.highlight_line_next(line.as_bytes(), state);
                state = next;
                tokens
                    .iter()
                    .map(|t| (chars[t.start..t.end].iter().collect(), t.kind))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn state_round_trips() {
        let s = State {
            phase: phase::COMMENT,
            kind: entry::COMMENT,
            paren: true,
            quote: true,
            depth: MAX_DEPTH,
        };
        assert_eq!(State::unpack(s.pack()), s);
    }

    #[test]
    fn an_entry_with_a_value_across_lines() {
        use TokenKind::*;
        let got = coloured(
            "@Article{knuth:84,\n  title = {Literate {P}rogramming\n    and more},\n  year = 1984, month = jan # \" 1\"}\nafter",
        );
        assert_eq!(
            got[0],
            [
                ("@Article".to_owned(), Keyword),
                ("{".to_owned(), Punctuation),
                ("knuth:84".to_owned(), Constant),
                (",".to_owned(), Punctuation),
            ]
        );
        assert_eq!(got[1][0], ("title".to_owned(), Key));
        assert_eq!(
            got[2],
            [("}".to_owned(), Punctuation), (",".to_owned(), Punctuation)]
        );
        assert!(got[3].contains(&("1984".to_owned(), Number)));
        assert!(got[3].contains(&("jan".to_owned(), Variable)));
        assert!(got[3].contains(&("#".to_owned(), Operator)));
        assert!(got[4].is_empty());
    }

    #[test]
    fn comments_and_string_macros() {
        use TokenKind::*;
        let got = coloured("@comment{a {b}\nc} x\n@string(jacs = \"J. Am.\")\n% note");
        assert!(got[0].iter().all(|(_, k)| *k == Comment), "{:?}", got[0]);
        assert_eq!(got[0].last().map(|t| t.1), Some(Comment));
        assert_eq!(got[1], [("c}".to_owned(), Comment)]);
        assert!(got[2].contains(&("jacs".to_owned(), Variable)));
        assert_eq!(got[3], [("% note".to_owned(), Comment)]);
    }
}
