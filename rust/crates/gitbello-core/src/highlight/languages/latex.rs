use super::super::kind::TokenKind;
use super::super::lexer::{language_tag, Cx, Lexer};
use super::super::scan::scan_while;
use super::{fence_language, no_hints, Comments, Language, LanguageDef};

/// Commands as macros (structural ones as keywords), environment names
/// after `\begin`/`\end` as types, `%` comments, escaped characters, `&`
/// and `\\` as punctuation, `#1` parameters as variables. Section titles
/// are headings and `\textbf{}`-style arguments emphasis, both going on
/// across lines until their `}` or a blank line; `\label`/`\ref`/`\cite`
/// keys are constants, package names types and URLs links.
///
/// Math (`$…$`, `\(…\)`, `$$…$$`, `\[…\]` and the equation environments)
/// is tinted as code with its commands still macros, `\text{}` arguments
/// plain; `$` and `\(` math ends at a blank line as in TeX, the others at
/// their closer. Verbatim environments (and `\verb|…|`) are code, a
/// `comment` environment a comment, and `minted{lang}` and
/// `lstlisting[language=…]` bodies are lexed in that language when it is
/// known (the Markdown fence lookup).
struct LatexLexer;

/// What the line is in, kept in [`Cx::wide_state`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct State {
    mode: u32,
    /// The math or verbatim environment, an index into its table.
    env: u32,
    /// A verbatim environment's language: registry index + 1 (0: none).
    language: u32,
    /// An open heading or emphasis argument and its brace depth.
    arg: u32,
    depth: u32,
    /// Brace depth of a `\text{}` argument inside math.
    text: u32,
}

mod mode {
    pub const NORMAL: u32 = 0;
    /// `$…$`
    pub const DOLLAR: u32 = 1;
    /// `\(…\)`
    pub const PAREN: u32 = 2;
    /// `$$…$$`
    pub const DOUBLE: u32 = 3;
    /// `\[…\]`
    pub const BRACKET: u32 = 4;
    /// A math environment.
    pub const ENV: u32 = 5;
    /// A verbatim environment.
    pub const VERBATIM: u32 = 6;
}

const HEADING: u32 = 1;
const EMPHASIS: u32 = 2;
const MAX_DEPTH: u32 = 0xF;
const MAX_TEXT: u32 = 0x7;
const MAX_LANGUAGE: u32 = 0xFF;

impl State {
    fn unpack(s: u32) -> Self {
        Self {
            mode: s & 0x7,
            env: s >> 3 & 0xF,
            language: s >> 7 & MAX_LANGUAGE,
            arg: s >> 16 & 0x3,
            depth: s >> 18 & MAX_DEPTH,
            text: s >> 22 & MAX_TEXT,
        }
    }

    fn pack(self) -> u32 {
        self.mode
            | self.env << 3
            | self.language << 7
            | self.arg << 16
            | self.depth << 18
            | self.text << 22
    }

    fn in_math(self) -> bool {
        matches!(
            self.mode,
            mode::DOLLAR | mode::PAREN | mode::DOUBLE | mode::BRACKET | mode::ENV
        )
    }

    /// The colour of plain text here.
    fn text_kind(self) -> Option<TokenKind> {
        if self.in_math() {
            return (self.text == 0).then_some(TokenKind::MarkupCode);
        }
        match self.arg {
            HEADING => Some(TokenKind::MarkupHeading),
            EMPHASIS => Some(TokenKind::MarkupEmphasis),
            _ => None,
        }
    }
}

const MATH_ENVS: [&str; 16] = [
    "equation",
    "equation*",
    "align",
    "align*",
    "gather",
    "gather*",
    "multline",
    "multline*",
    "flalign",
    "flalign*",
    "alignat",
    "alignat*",
    "eqnarray",
    "eqnarray*",
    "math",
    "displaymath",
];

const VERBATIM_ENVS: [&str; 8] = [
    "verbatim",
    "verbatim*",
    "Verbatim",
    "Verbatim*",
    "BVerbatim",
    "lstlisting",
    "minted",
    "comment",
];

const STRUCTURAL: &[&str] = &[
    "begin",
    "end",
    "documentclass",
    "usepackage",
    "RequirePackage",
    "LoadClass",
    "ProvidesPackage",
    "ProvidesClass",
    "NeedsTeXFormat",
    "part",
    "chapter",
    "section",
    "subsection",
    "subsubsection",
    "paragraph",
    "subparagraph",
    "newcommand",
    "renewcommand",
    "providecommand",
    "DeclareRobustCommand",
    "NewDocumentCommand",
    "newenvironment",
    "renewenvironment",
    "def",
    "edef",
    "gdef",
    "xdef",
    "let",
    "input",
    "include",
    "includeonly",
    "item",
    "makeatletter",
    "makeatother",
    "newif",
    "fi",
    "else",
    "or",
];

const HEADINGS: &[&str] = &[
    "part",
    "chapter",
    "section",
    "subsection",
    "subsubsection",
    "paragraph",
    "subparagraph",
];

const EMPHASES: &[&str] = &["textbf", "textit", "emph", "textsl", "textsc", "underline"];

/// Arguments that are prose again inside math.
const TEXTS: &[&str] = &[
    "text",
    "mbox",
    "textrm",
    "textnormal",
    "intertext",
    "shortintertext",
];

const KEYS: &[&str] = &[
    "label",
    "ref",
    "eqref",
    "pageref",
    "autoref",
    "nameref",
    "cref",
    "Cref",
    "cite",
    "citep",
    "citet",
    "citealp",
    "citeauthor",
    "citeyear",
    "parencite",
    "textcite",
    "autocite",
    "footcite",
    "nocite",
];

const PACKAGES: &[&str] = &["usepackage", "RequirePackage", "documentclass", "LoadClass"];

fn is_name(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '@'
}

fn is_structural(name: &str) -> bool {
    STRUCTURAL.contains(&name) || (name.starts_with("if") && name != "iff")
}

impl Lexer for LatexLexer {
    fn lex(&self, cx: &mut Cx<'_>) {
        let chars = cx.chars();
        let len = chars.len();
        let mut s = State::unpack(cx.wide_state());
        if s.mode != mode::VERBATIM && chars[cx.pos..].iter().all(|c| c.is_whitespace()) {
            // A paragraph break ends inline math and open arguments.
            if matches!(s.mode, mode::DOLLAR | mode::PAREN | mode::DOUBLE) {
                s.mode = mode::NORMAL;
            }
            s.arg = 0;
            s.depth = 0;
            s.text = 0;
        }
        let mut i = cx.pos;
        let mut resume = true;
        while i < len {
            if s.mode == mode::VERBATIM {
                i = verbatim(cx, &mut s, i, resume);
            } else {
                i = text(cx, &mut s, i);
                // A body opened on this line starts afresh.
                resume = false;
            }
        }
        cx.pos = len;
        cx.set_wide_state(s.pack());
    }
}

/// Pushes `[from, to)` as plain text in `s`.
fn flush(cx: &mut Cx<'_>, s: State, from: usize, to: usize) {
    if let Some(kind) = s.text_kind() {
        cx.push(from, to, kind);
    }
}

/// Text and math from `from` until the line ends or a verbatim
/// environment opens; returns where it stopped.
fn text(cx: &mut Cx<'_>, s: &mut State, from: usize) -> usize {
    let chars = cx.chars();
    let len = chars.len();
    let mut run = from;
    let mut i = from;
    while i < len {
        match chars[i] {
            '%' => {
                flush(cx, *s, run, i);
                cx.push(i, len, TokenKind::Comment);
                return len;
            }
            '\\' => {
                flush(cx, *s, run, i);
                let step = control(cx, s, i);
                i = step.next;
                run = step.run;
                if s.mode == mode::VERBATIM {
                    return i;
                }
            }
            '$' if s.text == 0 => match s.mode {
                mode::NORMAL => {
                    flush(cx, *s, run, i);
                    let double = cx.at(i + 1) == Some('$');
                    let n = if double { 2 } else { 1 };
                    s.mode = if double { mode::DOUBLE } else { mode::DOLLAR };
                    cx.push(i, i + n, TokenKind::MarkupCode);
                    i += n;
                    run = i;
                }
                mode::DOLLAR => {
                    flush(cx, *s, run, i + 1);
                    s.mode = mode::NORMAL;
                    i += 1;
                    run = i;
                }
                mode::DOUBLE if cx.at(i + 1) == Some('$') => {
                    flush(cx, *s, run, i + 2);
                    s.mode = mode::NORMAL;
                    i += 2;
                    run = i;
                }
                _ => i += 1,
            },
            '&' => {
                flush(cx, *s, run, i);
                cx.push(i, i + 1, TokenKind::Punctuation);
                i += 1;
                run = i;
            }
            '#' => {
                let hashes = scan_while(chars, i, |c| c == '#');
                if chars.get(hashes).is_some_and(char::is_ascii_digit) {
                    flush(cx, *s, run, i);
                    cx.push(i, hashes + 1, TokenKind::Variable);
                    run = hashes + 1;
                    i = hashes + 1;
                } else {
                    i = hashes;
                }
            }
            '{' => {
                if s.in_math() {
                    if s.text > 0 {
                        s.text = (s.text + 1).min(MAX_TEXT);
                    }
                } else if s.arg > 0 {
                    s.depth = (s.depth + 1).min(MAX_DEPTH);
                }
                i += 1;
            }
            '}' => {
                if s.in_math() {
                    if s.text == 1 {
                        flush(cx, *s, run, i + 1);
                        run = i + 1;
                    }
                    s.text = s.text.saturating_sub(1);
                } else if s.arg > 0 {
                    if s.depth <= 1 {
                        flush(cx, *s, run, i + 1);
                        run = i + 1;
                        s.arg = 0;
                    }
                    s.depth = s.depth.saturating_sub(1);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    flush(cx, *s, run, len);
    len
}

/// Where lexing goes on after a control sequence, and where plain text
/// starts again.
struct Step {
    next: usize,
    run: usize,
}

impl Step {
    fn at(next: usize) -> Self {
        Self { next, run: next }
    }
}

/// The control sequence at `i` (a `\`).
fn control(cx: &mut Cx<'_>, s: &mut State, i: usize) -> Step {
    let Some(c) = cx.at(i + 1) else {
        return Step::at(i + 1);
    };
    let delimiter = |cx: &mut Cx<'_>| cx.push(i, i + 2, TokenKind::MarkupCode);
    match c {
        '\\' => cx.push(i, i + 2, TokenKind::Punctuation),
        '%' | '$' | '&' | '#' | '_' | '{' | '}' => cx.push(i, i + 2, TokenKind::StringEscape),
        '(' if s.mode == mode::NORMAL => {
            s.mode = mode::PAREN;
            delimiter(cx);
        }
        ')' if s.mode == mode::PAREN => {
            delimiter(cx);
            s.mode = mode::NORMAL;
        }
        '[' if s.mode == mode::NORMAL => {
            s.mode = mode::BRACKET;
            delimiter(cx);
        }
        ']' if s.mode == mode::BRACKET => {
            delimiter(cx);
            s.mode = mode::NORMAL;
        }
        c if is_name(c) => return command(cx, s, i),
        _ => cx.push(i, i + 2, TokenKind::Macro),
    }
    Step::at(i + 2)
}

/// The first index from `from` past spaces and tabs.
fn skip_spaces(chars: &[char], from: usize) -> usize {
    scan_while(chars, from, |c| c == ' ' || c == '\t')
}

/// Past an optional `[…]` at `from` (spaces before it skipped), nested
/// brackets counted; `from` when there is none, the line end when it is
/// not closed.
fn skip_optional(chars: &[char], from: usize) -> usize {
    let at = skip_spaces(chars, from);
    if chars.get(at) != Some(&'[') {
        return from;
    }
    let mut depth = 0;
    for (j, &c) in chars.iter().enumerate().skip(at) {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
    }
    chars.len()
}

/// The `{…}` group at `from` (spaces before it skipped): the index of the
/// `{` and of its `}` (the line end when it is not closed), no nesting.
fn group(chars: &[char], from: usize) -> Option<(usize, usize)> {
    let open = skip_spaces(chars, from);
    if chars.get(open) != Some(&'{') {
        return None;
    }
    let close = (open + 1..chars.len())
        .find(|&j| chars[j] == '}')
        .unwrap_or(chars.len());
    Some((open, close))
}

/// Pushes each comma-separated name in `[from, to)` as `kind`.
fn push_names(cx: &mut Cx<'_>, from: usize, to: usize, kind: TokenKind) {
    let chars = cx.chars();
    let mut j = from;
    while j < to {
        let start = scan_while(&chars[..to], j, |c| c == ',' || c.is_whitespace());
        let end = scan_while(&chars[..to], start, |c| c != ',' && !c.is_whitespace());
        cx.push(start, end, kind);
        j = end.max(start + 1);
    }
}

/// The command at `i` (`\name`) and the argument it colours.
fn command(cx: &mut Cx<'_>, s: &mut State, i: usize) -> Step {
    let chars = cx.chars();
    let len = chars.len();
    let name_end = scan_while(chars, i + 1, is_name);
    let name: String = chars[i + 1..name_end].iter().collect();
    let name = name.as_str();
    let end = if chars.get(name_end) == Some(&'*') && name != "verb" {
        name_end + 1
    } else {
        name_end
    };
    let kind = if is_structural(name) {
        TokenKind::Keyword
    } else {
        TokenKind::Macro
    };
    match name {
        "begin" | "end" => {
            cx.push(i, name_end, TokenKind::Keyword);
            let Some((open, close)) = group(chars, name_end) else {
                return Step::at(name_end);
            };
            cx.push(open + 1, close, TokenKind::Type);
            let env: String = chars[open + 1..close].iter().collect();
            let after = (close + 1).min(len);
            if name == "begin" && s.mode == mode::NORMAL {
                if let Some(k) = MATH_ENVS.iter().position(|e| *e == env) {
                    s.mode = mode::ENV;
                    s.env = u32::try_from(k).unwrap_or_default();
                } else if let Some(k) = VERBATIM_ENVS.iter().position(|e| *e == env) {
                    return Step::at(open_verbatim(cx, s, k, after));
                }
            } else if name == "end"
                && s.mode == mode::ENV
                && MATH_ENVS.get(s.env as usize) == Some(&env.as_str())
            {
                s.mode = mode::NORMAL;
            }
            Step::at(after)
        }
        "verb" => {
            let open = if chars.get(name_end) == Some(&'*') {
                name_end + 1
            } else {
                name_end
            };
            cx.push(i, open, TokenKind::Macro);
            Step::at(inline_code(cx, open))
        }
        "lstinline" => {
            cx.push(i, name_end, TokenKind::Macro);
            Step::at(inline_code(cx, skip_optional(chars, name_end)))
        }
        _ if s.in_math() && (TEXTS.contains(&name) || EMPHASES.contains(&name)) => {
            cx.push(i, end, kind);
            match group(chars, end) {
                Some((open, _)) => {
                    s.text = (s.text + 1).min(MAX_TEXT);
                    Step::at(open + 1)
                }
                None => Step::at(end),
            }
        }
        _ if !s.in_math() && (HEADINGS.contains(&name) || EMPHASES.contains(&name)) => {
            cx.push(i, end, kind);
            let Some((open, _)) = group(chars, skip_optional(chars, end)) else {
                return Step::at(end);
            };
            if s.arg == 0 {
                s.arg = if HEADINGS.contains(&name) {
                    HEADING
                } else {
                    EMPHASIS
                };
                s.depth = 1;
            } else {
                s.depth = (s.depth + 1).min(MAX_DEPTH);
            }
            Step {
                next: open + 1,
                run: open,
            }
        }
        _ if KEYS.contains(&name) || PACKAGES.contains(&name) => {
            cx.push(i, end, kind);
            let from = skip_optional(chars, skip_optional(chars, end));
            let Some((open, close)) = group(chars, from) else {
                return Step::at(end);
            };
            let names = if KEYS.contains(&name) {
                TokenKind::Constant
            } else {
                TokenKind::Type
            };
            push_names(cx, open + 1, close, names);
            Step::at((close + 1).min(len))
        }
        "url" | "href" => {
            cx.push(i, end, kind);
            let Some((open, close)) = group(chars, end) else {
                return Step::at(end);
            };
            cx.push(open + 1, close, TokenKind::MarkupLink);
            Step::at((close + 1).min(len))
        }
        _ => {
            cx.push(i, end, kind);
            Step::at(end)
        }
    }
}

/// `\verb|…|`'s or `\lstinline{…}`'s code from its opening delimiter at
/// `open`; returns its end.
fn inline_code(cx: &mut Cx<'_>, open: usize) -> usize {
    let chars = cx.chars();
    let Some(&delimiter) = chars.get(open) else {
        return open;
    };
    let close = if delimiter == '{' { '}' } else { delimiter };
    let end = (open + 1..chars.len())
        .find(|&j| chars[j] == close)
        .map_or(chars.len(), |j| j + 1);
    cx.push(open, end, TokenKind::MarkupCode);
    end
}

/// Opens verbatim environment `k` whose `\begin{…}` ends at `from`: reads
/// minted's `{lang}` and lstlisting's `[language=…]`; returns where its
/// body starts.
fn open_verbatim(cx: &mut Cx<'_>, s: &mut State, k: usize, from: usize) -> usize {
    let chars = cx.chars();
    let mut body = from;
    let mut language = None;
    match VERBATIM_ENVS[k] {
        "minted" => {
            if let Some((open, close)) = group(chars, skip_optional(chars, from)) {
                cx.push(open + 1, close, TokenKind::Type);
                let name: String = chars[open + 1..close].iter().collect();
                language = fence_language(name.trim());
                body = (close + 1).min(chars.len());
            }
        }
        "lstlisting" => {
            let end = skip_optional(chars, from);
            if let Some((start, stop)) = listing_language(chars, from, end) {
                cx.push(start, stop, TokenKind::Type);
                let name: String = chars[start..stop].iter().collect();
                language = fence_language(&name);
            }
            body = end;
        }
        _ => {}
    }
    *s = State {
        mode: mode::VERBATIM,
        env: u32::try_from(k).unwrap_or_default(),
        language: language
            .and_then(|l| u32::try_from(l.index() + 1).ok())
            .filter(|&n| n <= MAX_LANGUAGE)
            .unwrap_or_default(),
        ..State::default()
    };
    body
}

/// The language name `language=…` gives in lstlisting's options
/// `[from, to)`, without braces or a `[dialect]`.
fn listing_language(chars: &[char], from: usize, to: usize) -> Option<(usize, usize)> {
    let key: Vec<char> = "language".chars().collect();
    let at = (from..to).find(|&j| chars[j..to].starts_with(&key))?;
    let eq = skip_spaces(chars, at + key.len());
    if chars.get(eq) != Some(&'=') {
        return None;
    }
    let mut start = skip_spaces(chars, eq + 1);
    let mut stop = scan_while(&chars[..to], start, |c| c != ',' && c != ']');
    if chars.get(start) == Some(&'{') {
        start += 1;
        stop = scan_while(&chars[..to], start, |c| c != '}');
    }
    if chars.get(start) == Some(&'[') {
        start = scan_while(&chars[..stop], start, |c| c != ']') + 1;
    }
    while stop > start && chars[stop - 1].is_whitespace() {
        stop -= 1;
    }
    (stop > start).then_some((start, stop))
}

/// A verbatim environment's body from `from`, until its `\end{…}`;
/// `resume` goes on with embedded code from the line above.
fn verbatim(cx: &mut Cx<'_>, s: &mut State, from: usize, resume: bool) -> usize {
    let chars = cx.chars();
    let len = chars.len();
    let env = VERBATIM_ENVS
        .get(s.env as usize)
        .copied()
        .unwrap_or("verbatim");
    let closer: Vec<char> = format!("\\end{{{env}}}").chars().collect();
    let close = (from..len).find(|&j| chars[j..].starts_with(&closer));
    let body_end = close.unwrap_or(len);
    let language = (s.language as usize)
        .checked_sub(1)
        .and_then(Language::by_index);
    if env == "comment" {
        cx.push(from, body_end, TokenKind::Comment);
    } else if let Some(language) = language {
        if body_end > from {
            cx.embed_open(
                language_tag(language),
                language.lexer(),
                from,
                body_end,
                resume,
            );
        }
    } else {
        cx.push(from, body_end, TokenKind::MarkupCode);
    }
    let Some(close) = close else {
        return len;
    };
    cx.push(close, close + 4, TokenKind::Keyword);
    cx.push(close + 5, close + closer.len() - 1, TokenKind::Type);
    *s = State::default();
    cx.set_nested(None);
    close + closer.len()
}

pub static LATEX: LanguageDef = LanguageDef {
    id: "latex",
    name: "LaTeX",
    extensions: &["tex", "sty", "cls", "ltx", "dtx"],
    file_names: &[],
    shebangs: &[],
    comments: Comments::Line("%"),
    lexer: &LatexLexer,
    hints: no_hints,
};

#[cfg(test)]
mod tests {
    use super::super::super::{LineState, Syntax};
    use super::*;

    /// The coloured pieces of each line, lexed from the first.
    fn coloured(text: &str) -> Vec<Vec<(String, TokenKind)>> {
        let language = Language::by_id("latex").unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let owned: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
        let syntax = Syntax::new(Some(language), &owned);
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

    fn has(line: &[(String, TokenKind)], text: &str, kind: TokenKind) -> bool {
        line.iter().any(|(t, k)| t == text && *k == kind)
    }

    #[test]
    fn markdown_fences_name_latex_and_bibtex() {
        for (tag, id) in [
            ("latex", "latex"),
            ("tex", "latex"),
            ("bibtex", "bibtex"),
            ("bib", "bibtex"),
        ] {
            assert_eq!(fence_language(tag).map(Language::id), Some(id), "{tag}");
        }
    }

    #[test]
    fn state_round_trips() {
        let s = State {
            mode: mode::VERBATIM,
            env: 7,
            language: 255,
            arg: EMPHASIS,
            depth: MAX_DEPTH,
            text: MAX_TEXT,
        };
        assert_eq!(State::unpack(s.pack()), s);
    }

    #[test]
    fn minted_python_is_python() {
        use TokenKind::*;
        let got = coloured(
            "\\begin{minted}{python}\ndef area(r):\n    return 3.14 * r  # pi\n\\end{minted} after",
        );
        assert!(has(&got[0], "python", Type));
        assert!(has(&got[1], "def", Keyword));
        assert!(has(&got[2], "return", KeywordControl) || has(&got[2], "return", Keyword));
        assert!(has(&got[2], "# pi", Comment));
        assert!(has(&got[3], "\\end", Keyword));
        assert!(has(&got[3], "minted", Type));
        assert_eq!(got[3].len(), 2, "{:?}", got[3]);
    }

    #[test]
    fn a_listing_without_a_known_language_is_code() {
        use TokenKind::*;
        let got = coloured(
            "\\begin{lstlisting}[language={[Sharp]Nope}, frame=single]\nx % y\n\\end{lstlisting}",
        );
        assert!(has(&got[0], "Nope", Type));
        assert_eq!(got[1], [("x % y".to_owned(), MarkupCode)]);
    }

    #[test]
    fn a_blank_line_ends_inline_math_and_arguments() {
        use TokenKind::*;
        let got = coloured("a $x +\ny$ b \\emph{one\ntwo} c $open\n\nplain");
        assert!(has(&got[1], "y$", MarkupCode));
        assert!(has(&got[1], "{one", MarkupEmphasis));
        assert!(has(&got[2], "two}", MarkupEmphasis));
        assert!(got[4].is_empty(), "{:?}", got[4]);
    }

    #[test]
    fn display_math_and_text_inside_it() {
        use TokenKind::*;
        let got = coloured("\\begin{align}\n  f(x) &= \\text{if } x \\\\\n\\end{align} done");
        assert!(has(&got[0], "align", Type));
        assert!(has(&got[1], "  f(x) ", MarkupCode));
        assert!(has(&got[1], "&", Punctuation));
        assert!(has(&got[1], "\\text", Macro));
        assert!(!got[1].iter().any(|(t, _)| t.contains("if")));
        assert!(has(&got[1], " x ", MarkupCode));
        assert!(has(&got[2], "\\end", Keyword));
        assert_eq!(got[2].len(), 2);
    }

    #[test]
    fn verbatim_ends_mid_line_and_verb_hides_comments() {
        use TokenKind::*;
        let got = coloured("\\verb|50%| \\% x\n\\begin{verbatim}\n$ % \\end{verbatim} \\emph{y}");
        assert!(has(&got[0], "|50%|", MarkupCode));
        assert!(has(&got[0], "\\%", StringEscape));
        assert!(has(&got[2], "$ % ", MarkupCode));
        assert!(has(&got[2], "{y}", MarkupEmphasis));
    }
}
