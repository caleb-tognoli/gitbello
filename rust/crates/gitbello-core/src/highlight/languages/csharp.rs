use super::super::generic::{
    matching, Escape, Interp, Spec, SpecLexer, Str, BACKSLASH, HOOK_STATE,
};
use super::super::kind::TokenKind;
use super::super::lexer::Cx;
use super::super::scan::{ident_end, is_ident, scan_while, string_end};
use super::{no_hints, LanguageDef};

static INTERP: &[Interp] = &[Interp {
    open: "{",
    close: '}',
    language: "csharp",
}];

static STRINGS: &[Str] = &[
    Str {
        interps: INTERP,
        doubled_braces: true,
        ..Str::lines("$@\"", "\"", Escape::Doubled)
    },
    Str {
        interps: INTERP,
        doubled_braces: true,
        ..Str::lines("@$\"", "\"", Escape::Doubled)
    },
    Str {
        interps: INTERP,
        doubled_braces: true,
        ..Str::new("$\"", "\"", BACKSLASH)
    },
    Str::lines("@\"", "\"", Escape::Doubled),
    Str::new("\"", "\"", BACKSLASH),
];

static SPEC: Spec = Spec {
    line_comments: &["//"],
    doc_comments: &["///"],
    block_comment: Some(("/*", "*/")),
    doc_blocks: true,
    strings: STRINGS,
    char_literals: true,
    keywords: &[
        "abstract",
        "as",
        "async",
        "await",
        "base",
        "checked",
        "class",
        "const",
        "delegate",
        "enum",
        "event",
        "explicit",
        "extern",
        "file",
        "fixed",
        "get",
        "global",
        "implicit",
        "in",
        "init",
        "interface",
        "internal",
        "is",
        "lock",
        "nameof",
        "namespace",
        "new",
        "operator",
        "out",
        "override",
        "params",
        "partial",
        "private",
        "protected",
        "public",
        "readonly",
        "record",
        "ref",
        "required",
        "scoped",
        "sealed",
        "set",
        "sizeof",
        "stackalloc",
        "static",
        "struct",
        "this",
        "typeof",
        "unchecked",
        "unsafe",
        "using",
        "value",
        "virtual",
        "volatile",
        "where",
        "with",
    ],
    control_keywords: &[
        "break", "case", "catch", "continue", "default", "do", "else", "finally", "for", "foreach",
        "goto", "if", "return", "switch", "throw", "try", "when", "while", "yield",
    ],
    types: &[
        "bool", "byte", "char", "decimal", "double", "dynamic", "float", "int", "long", "nint",
        "nuint", "object", "sbyte", "short", "string", "uint", "ulong", "ushort", "var", "void",
    ],
    constants: &["true", "false", "null"],
    capitalized_types: true,
    capitalized: Some(capitalized),
    calls: true,
    definitions: &[
        ("class", TokenKind::Type),
        ("new", TokenKind::Type),
        ("struct", TokenKind::Type),
        ("interface", TokenKind::Type),
        ("enum", TokenKind::Type),
        ("record", TokenKind::Type),
    ],
    hash_words: true,
    hook: Some(hook),
    resume: Some(resume_raw),
    ..Spec::EMPTY
};

/// C#'s own rules: raw strings, attributes, using directives and namespace
/// declarations.
fn hook(_spec: &'static Spec, cx: &mut Cx<'_>, i: usize) -> Option<usize> {
    match cx.chars()[i] {
        '$' | '"' => raw_string(cx, i),
        '[' => attributes(cx, i),
        'n' | 'u' => directive(cx, i),
        _ => None,
    }
}

/// A using directive (`using A.B;`, `using static A.B;`, `using X = A.B;`)
/// or a namespace declaration (`namespace A.B.C`): its keywords coloured and
/// its names plain all the way through, since they name namespaces as often
/// as types. Using declarations (`using Stream s = …`, `using var`) and
/// statements (`using (…)`) are left to the usual rules. Razor's `@using`
/// and `@namespace` directives come here too.
fn directive(cx: &mut Cx<'_>, i: usize) -> Option<usize> {
    let chars = cx.chars();
    if i > 0 && (is_ident(chars[i - 1]) || chars[i - 1] == '.') {
        return None;
    }
    let end = ident_end(chars, i);
    let word: String = chars[i..end].iter().collect();
    let using = match word.as_str() {
        "using" => true,
        "namespace" => false,
        _ => return None,
    };
    let mut keywords = vec![(i, end)];
    let mut at = skip_space(chars, end);
    if using {
        let next = ident_end(chars, at);
        if chars[at..next].iter().copied().eq("static".chars()) {
            keywords.push((at, next));
            at = skip_space(chars, next);
        }
    }
    let name = name_end(chars, at);
    if name == at {
        return None;
    }
    let after = skip_space(chars, name);
    let comment = chars.get(after) == Some(&'/') && matches!(chars.get(after + 1), Some('/' | '*'));
    let end = match chars.get(after) {
        None => name,
        _ if comment => name,
        Some(';') => name,
        Some('{') if !using => name,
        // An alias: its name plain, and a dotted target plain too; any
        // other target (`List<int>`, a tuple) is lexed as code.
        Some('=') if using && chars.get(after + 1) != Some(&'=') => {
            let target = skip_space(chars, after + 1);
            let target_end = name_end(chars, target);
            let rest = skip_space(chars, target_end);
            if target_end > target && matches!(chars.get(rest), None | Some(';')) {
                target_end
            } else {
                target
            }
        }
        _ => return None,
    };
    for (from, to) in keywords {
        cx.push(from, to, TokenKind::Keyword);
    }
    Some(end)
}

/// Where a raw string's `$` count sits in its line state (its quote count
/// is the low byte).
const RAW_DOLLARS: u16 = 8;

/// A raw string (`"""…"""`): three or more quotes, closed by as many, without
/// escapes. After `$`s it is interpolated: as many `{` as there are `$`s open
/// an interpolation, fewer are text (`$$"""{x} {{y}}"""`).
fn raw_string(cx: &mut Cx<'_>, i: usize) -> Option<usize> {
    let chars = cx.chars();
    let dollars = scan_while(chars, i, |c| c == '$') - i;
    let open = i + dollars;
    let quotes = scan_while(chars, open, |c| c == '"') - open;
    if quotes < 3 {
        return None;
    }
    let (end, closed) = lex_raw(cx, i, open + quotes, dollars, quotes);
    if !closed {
        let dollars = u16::try_from(dollars.min(7)).unwrap_or_default();
        let quotes = u16::try_from(quotes.min(0xFF)).unwrap_or_default();
        cx.set_state(HOOK_STATE | dollars << RAW_DOLLARS | quotes);
    }
    Some(end)
}

/// A raw string that goes on from the line above (`state`: see
/// [`raw_string`]).
fn resume_raw(_spec: &'static Spec, cx: &mut Cx<'_>, state: u16) -> usize {
    let quotes = usize::from(state & 0xFF);
    let dollars = usize::from((state >> RAW_DOLLARS) & 7);
    let (end, closed) = lex_raw(cx, 0, 0, dollars, quotes);
    if !closed {
        cx.set_state(state);
    }
    end
}

/// Lexes a raw string opened at `start` from `body` to its closing `quotes`
/// or the line end, embedding its interpolations; tells whether it closed.
fn lex_raw(
    cx: &mut Cx<'_>,
    start: usize,
    body: usize,
    dollars: usize,
    quotes: usize,
) -> (usize, bool) {
    let chars = cx.chars();
    let len = chars.len();
    let mut seg = start;
    let mut j = body;
    while j < len {
        match chars[j] {
            '"' => {
                let run = scan_while(chars, j, |c| c == '"') - j;
                if run >= quotes {
                    cx.push(seg, j + run, TokenKind::String);
                    return (j + run, true);
                }
                j += run;
            }
            '{' if dollars > 0 => {
                let run = scan_while(chars, j, |c| c == '{') - j;
                if run < dollars {
                    j += run;
                    continue;
                }
                let inner = j + run;
                let open = inner - dollars;
                cx.push(seg, open, TokenKind::String);
                cx.push(open, inner, TokenKind::StringInterpolation);
                let close = matching(chars, inner, '}');
                cx.embed_with(&LEXER, inner, close.unwrap_or(len));
                let Some(close) = close else {
                    return (len, false);
                };
                let after = scan_while(chars, close, |c| c == '}').min(close + dollars);
                cx.push(close, after, TokenKind::StringInterpolation);
                j = after;
                seg = after;
            }
            _ => j += 1,
        }
    }
    cx.push(seg, len, TokenKind::String);
    (len, false)
}

/// What an attribute may apply to (`[return: NotNull]`).
const TARGETS: &[&str] = &[
    "assembly", "event", "field", "method", "module", "param", "property", "return", "type",
    "typevar",
];

/// Attribute sections (`[Serializable]`, `[HttpGet("{id}")]`, `[A, B(1)]`)
/// at the line start or on a parameter, with those right after them: the
/// brackets, targets and names as `annotation`, the arguments as code.
/// Indexers, list patterns and collection expressions are left alone: an
/// attribute's name is capitalised and something it applies to follows it.
fn attributes(cx: &mut Cx<'_>, i: usize) -> Option<usize> {
    let chars = cx.chars();
    let before = chars[..i].iter().rposition(|c| !c.is_whitespace());
    let line_start = before.is_none();
    if !line_start && !before.is_some_and(|b| matches!(chars[b], '(' | ',')) {
        return None;
    }
    let mut sections = vec![(i, section_end(chars, i)?)];
    let mut next = skip_space(chars, sections[0].1 + 1);
    while chars.get(next) == Some(&'[') {
        let Some(close) = section_end(chars, next) else {
            break;
        };
        sections.push((next, close));
        next = skip_space(chars, close + 1);
    }
    let applies = match chars.get(next) {
        None => line_start,
        Some('/') => line_start && matches!(chars.get(next + 1), Some('/' | '*')),
        Some(&c) => c.is_alphabetic() || c == '_' || c == '@',
    };
    if !applies {
        return None;
    }
    for &(open, close) in &sections {
        section(cx, open, close);
    }
    sections.last().map(|&(_, close)| close + 1)
}

/// The `]` of the attribute section opening at `open`, when it starts with
/// a target or a capitalised name followed by `(`, `,` or `]`.
fn section_end(chars: &[char], open: usize) -> Option<usize> {
    let close = matching(chars, open + 1, ']')?;
    let at = target_end(chars, skip_space(chars, open + 1));
    if !chars.get(at).is_some_and(|c| c.is_uppercase()) {
        return None;
    }
    let after = skip_space(chars, name_end(chars, at));
    matches!(chars.get(after), Some('(' | ',' | ']')).then_some(close)
}

/// Lexes the attribute section `[open, close]`.
fn section(cx: &mut Cx<'_>, open: usize, close: usize) {
    let chars = cx.chars();
    // Where the annotation not pushed yet starts; after arguments, at the
    // next name (the comma stays plain).
    let mut run = Some(open);
    let mut j = open + 1;
    while j < close {
        let entry = skip_space(chars, j);
        let at = target_end(chars, entry);
        let end = name_end(chars, at);
        if end == at {
            cx.push(run.unwrap_or(entry), at, TokenKind::Annotation);
            cx.embed_with(&LEXER, at, close);
            run = None;
            break;
        }
        j = skip_space(chars, end);
        if chars.get(j) == Some(&'(') {
            let paren = matching(chars, j + 1, ')').map_or(close, |p| p.min(close));
            cx.push(run.unwrap_or(entry), end, TokenKind::Annotation);
            arguments(cx, j + 1, paren);
            run = None;
            j = skip_space(chars, paren + 1);
        } else {
            run = run.or(Some(entry));
        }
        if chars.get(j) != Some(&',') {
            break;
        }
        j += 1;
    }
    cx.push(run.unwrap_or(close), close + 1, TokenKind::Annotation);
}

/// Lexes an attribute's arguments `[from, to)` as code; the names of named
/// arguments (`Name = …`, `name: …`) stay plain.
fn arguments(cx: &mut Cx<'_>, from: usize, to: usize) {
    let chars = cx.chars();
    let mut start = from;
    let mut depth = 0usize;
    let mut j = from;
    while j <= to {
        match chars.get(j).copied().filter(|_| j < to) {
            Some(quote @ ('"' | '\'')) => {
                j = string_end(chars, j, quote).min(to);
                continue;
            }
            Some('(' | '[' | '{') => depth += 1,
            Some(')' | ']' | '}') => depth = depth.saturating_sub(1),
            Some(',') if depth > 0 => {}
            Some(',') | None => {
                let at = skip_space(chars, start);
                let name = ident_end(chars, at);
                let sign = skip_space(chars, name);
                let named = name > at
                    && match chars.get(sign) {
                        Some('=') => chars.get(sign + 1) != Some(&'='),
                        Some(':') => chars.get(sign + 1) != Some(&':'),
                        _ => false,
                    };
                cx.embed_with(&LEXER, if named { sign } else { at }, j);
                start = j + 1;
            }
            Some(_) => {}
        }
        j += 1;
    }
}

/// Past an attribute target and its `:` at `at` (`return:`), if one is there.
fn target_end(chars: &[char], at: usize) -> usize {
    let end = ident_end(chars, at);
    let word: String = chars[at..end].iter().collect();
    let colon = skip_space(chars, end);
    let target = TARGETS.contains(&word.as_str())
        && chars.get(colon) == Some(&':')
        && chars.get(colon + 1) != Some(&':');
    if target {
        skip_space(chars, colon + 1)
    } else {
        at
    }
}

/// The end of a dotted name at `at` (`System.Obsolete`).
fn name_end(chars: &[char], at: usize) -> usize {
    let mut end = ident_end(chars, at);
    while end > at
        && chars.get(end) == Some(&'.')
        && chars.get(end + 1).is_some_and(|&c| is_ident(c))
    {
        end = ident_end(chars, end + 1);
    }
    end
}

fn skip_space(chars: &[char], from: usize) -> usize {
    scan_while(chars, from, char::is_whitespace)
}

/// How far the type-position checks look along a line, so a long line
/// stays linear.
const REACH: usize = 256;

/// Words after a value that a type is never followed by (`Count is 0`).
const AFTER_VALUE: &[&str] = &[
    "and",
    "as",
    "ascending",
    "by",
    "descending",
    "equals",
    "in",
    "into",
    "is",
    "not",
    "on",
    "or",
    "switch",
    "when",
    "with",
];

/// Words a type follows (`is Foo`, `out Foo x`, `where T :`), with Razor's
/// directives (`@model IndexModel`).
const BEFORE_TYPE: &[&str] = &[
    "as",
    "implements",
    "inherits",
    "is",
    "layout",
    "model",
    "out",
    "params",
    "ref",
    "stackalloc",
    "using",
    "where",
];

/// Words whose `(` a type follows (`typeof(Foo)`, `catch (Foo)`).
const BEFORE_TYPE_PAREN: &[&str] = &["catch", "default", "sizeof", "typeof"];

/// Keywords whose `:` starts a list of types (`class A : Base`, `where T : I`).
const BASE_LIST: &[&str] = &["class", "enum", "interface", "record", "struct", "where"];

/// What a capitalized word `[start, end)` is. C# names properties, constants
/// and enum members in PascalCase too, so a word is a type only where a type
/// stands (before a name, `<…>`, `[]`, `?`, `*` or `.`; inside `<…>`; after
/// `is`, `as`, `typeof(` or a base list's `:`; a cast) and plain elsewhere.
/// A generic method's name (`Get<T>(`) is a function.
fn capitalized(chars: &[char], start: usize, end: usize) -> Option<TokenKind> {
    let after = skip_space(chars, end);
    let attached = after == end;
    let typed = match chars.get(after).copied() {
        Some(c) if c.is_alphabetic() || c == '_' || c == '@' => {
            let word: String = chars[after..ident_end(chars, after)].iter().collect();
            !AFTER_VALUE.contains(&word.as_str())
        }
        Some('<') => match generic_end(chars, after) {
            Some(close) if chars.get(skip_space(chars, close + 1)) == Some(&'(') => {
                return Some(TokenKind::Function);
            }
            close => close.is_some(),
        },
        Some('[') => {
            let inner = scan_while(chars, after + 1, |c| c == ',' || c.is_whitespace());
            chars.get(inner) == Some(&']')
        }
        Some('?') => attached && !matches!(chars.get(after + 1), Some('?' | '.' | '[' | '=')),
        Some('*') => attached && chars.get(after + 1) != Some(&'='),
        Some('.') => chars.get(after + 1).is_some_and(|&c| is_ident(c)),
        Some(')') => cast(chars, start, after),
        _ => false,
    };
    let typed = typed
        || in_generic(chars, start)
        || after_type_word(chars, start)
        || in_base_list(chars, start);
    typed.then_some(TokenKind::Type)
}

/// The `>` closing the type arguments opened at `open`, when only types sit
/// between them.
fn generic_end(chars: &[char], open: usize) -> Option<usize> {
    let first = skip_space(chars, open + 1);
    if !chars
        .get(first)
        .is_some_and(|&c| c.is_alphabetic() || c == '_')
    {
        return None;
    }
    let mut depth = 0usize;
    for (j, &c) in chars.iter().enumerate().skip(open).take(REACH) {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
            }
            c if type_char(c) || matches!(c, '(' | ')') => {}
            _ => return None,
        }
    }
    None
}

/// What a type's text may hold besides `<>` (`Dictionary<string, Item[]?>`).
fn type_char(c: char) -> bool {
    is_ident(c) || matches!(c, ',' | '.' | '?' | '[' | ']' | ' ' | '\t')
}

/// True when `start` sits inside type arguments (`List<Foo>`, `<A, Foo>`).
fn in_generic(chars: &[char], start: usize) -> bool {
    let mut depth = 0usize;
    for j in (start.saturating_sub(REACH)..start).rev() {
        match chars[j] {
            '>' => depth += 1,
            '<' if depth > 0 => depth -= 1,
            '<' => return j > 0 && is_ident(chars[j - 1]) && generic_end(chars, j).is_some(),
            c if type_char(c) => {}
            _ => return false,
        }
    }
    false
}

/// The word ending just before `at` (spaces skipped), with where it starts.
fn word_before(chars: &[char], at: usize) -> Option<(usize, String)> {
    let end = chars[..at].iter().rposition(|c| !c.is_whitespace())? + 1;
    let from = chars[..end]
        .iter()
        .rposition(|&c| !is_ident(c))
        .map_or(0, |p| p + 1);
    (from < end).then(|| (from, chars[from..end].iter().collect()))
}

/// After `is`, `as`, `out`… or `typeof(`, `catch (`…
fn after_type_word(chars: &[char], start: usize) -> bool {
    if let Some((_, word)) = word_before(chars, start) {
        return BEFORE_TYPE.contains(&word.as_str());
    }
    let Some(paren) = chars[..start].iter().rposition(|c| !c.is_whitespace()) else {
        return false;
    };
    chars[paren] == '('
        && word_before(chars, paren).is_some_and(|(_, w)| BEFORE_TYPE_PAREN.contains(&w.as_str()))
}

/// In a base list or constraint (`class A : Base, IFoo`, `where T : IBar`).
fn in_base_list(chars: &[char], start: usize) -> bool {
    for j in (start.saturating_sub(REACH)..start).rev() {
        match chars[j] {
            ':' => {
                if (j > 0 && chars[j - 1] == ':') || chars.get(j + 1) == Some(&':') {
                    return false;
                }
                let mut at = j;
                while let Some((from, word)) = word_before(chars, at) {
                    if BASE_LIST.contains(&word.as_str()) {
                        return true;
                    }
                    if from + REACH < j {
                        break;
                    }
                    at = from;
                }
                return false;
            }
            c if type_char(c) || matches!(c, '<' | '>') => {}
            _ => return false,
        }
    }
    false
}

/// `(Foo)x`: a parenthesised name, not a call's or a keyword's, followed by
/// an operand.
fn cast(chars: &[char], start: usize, close: usize) -> bool {
    let Some(open) = chars[..start].iter().rposition(|c| !c.is_whitespace()) else {
        return false;
    };
    if chars[open] != '(' {
        return false;
    }
    let before = chars[..open].iter().rposition(|c| !c.is_whitespace());
    let arrow = |b: usize| chars[b] == '>' && b > 0 && chars[b - 1] == '=';
    if before.is_some_and(|b| {
        is_ident(chars[b]) || matches!(chars[b], ')' | ']') || (chars[b] == '>' && !arrow(b))
    }) {
        return false;
    }
    chars
        .get(skip_space(chars, close + 1))
        .is_some_and(|&c| c.is_alphanumeric() || matches!(c, '_' | '@' | '(' | '"' | '$'))
}

static LEXER: SpecLexer = SpecLexer::new(&SPEC);

pub static CSHARP: LanguageDef = LanguageDef {
    id: "csharp",
    name: "C#",
    extensions: &["cs", "csx"],
    file_names: &[],
    shebangs: &[],
    lexer: &LEXER,
    hints: no_hints,
};
