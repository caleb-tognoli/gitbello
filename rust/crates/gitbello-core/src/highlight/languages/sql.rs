use super::super::generic::{Escape, Spec, SpecLexer, Str, BACKSLASH};
use super::super::kind::TokenKind;
use super::super::lexer::Cx;
use super::super::scan::{ident_end, scan_while, string_end};
use super::{no_hints, Comments, LanguageDef};

/// Parameters (`@p`, `@@identity`, `:p`, `$1`) as variables, quoted
/// identifiers (`"order"`, `` `order` ``, `[order]`) left plain so the
/// words inside are not keywords, and names by what comes before them
/// ([`sql_name`]).
fn sql_words(spec: &'static Spec, cx: &mut Cx<'_>, i: usize) -> Option<usize> {
    let chars = cx.chars();
    match chars[i] {
        c if (c.is_alphabetic() || c == '_') && (i == 0 || !is_word(chars[i - 1])) => {
            sql_name(spec, cx, i)
        }
        '"' | '`' => Some(string_end(chars, i, chars[i])),
        '[' if chars
            .get(i + 1)
            .is_some_and(|c| c.is_alphabetic() || *c == '_') =>
        {
            let close = (i + 1..chars.len()).find(|&j| chars[j] == ']')?;
            chars[i + 1..close]
                .iter()
                .all(|c| c.is_alphanumeric() || " _".contains(*c))
                .then_some(close + 1)
        }
        '@' => {
            let name = scan_while(chars, i, |c| c == '@');
            let end = ident_end(chars, name);
            (end > name).then(|| {
                cx.push(i, end, TokenKind::Variable);
                end
            })
        }
        ':' if i == 0 || chars[i - 1] != ':' => {
            let end = ident_end(chars, i + 1);
            let named = chars.get(i + 1).is_some_and(|c| c.is_alphabetic());
            (named && cx.at(end) != Some(':')).then(|| {
                cx.push(i, end, TokenKind::Variable);
                end
            })
        }
        '$' if chars.get(i + 1).is_some_and(char::is_ascii_digit) => {
            let end = scan_while(chars, i + 1, |c| c.is_ascii_digit());
            cx.push(i, end, TokenKind::Variable);
            Some(end)
        }
        // Postgres dollar quotes (`$$`, `$body$`): the quotes as strings and
        // what they hold as SQL, since it is mostly a function's body.
        '$' => {
            let tag = if chars
                .get(i + 1)
                .is_some_and(|c| c.is_alphabetic() || *c == '_')
            {
                ident_end(chars, i + 1)
            } else {
                i + 1
            };
            (chars.get(tag) == Some(&'$')).then(|| {
                cx.push(i, tag + 1, TokenKind::String);
                tag + 1
            })
        }
        _ => None,
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// An unlisted name at `i`, by the word before it: after `function` or
/// `procedure` it is the name being defined (its last part when qualified,
/// `public.upsert_user`); after `as` it is an alias, plain even with columns
/// after it (`as u(tag, n)`), not a call. `None` leaves it to the others.
fn sql_name(spec: &'static Spec, cx: &mut Cx<'_>, i: usize) -> Option<usize> {
    let chars = cx.chars();
    let end = ident_end(chars, i);
    let before_end = (0..i).rev().find(|&j| !chars[j].is_whitespace())? + 1;
    let before_start = (0..before_end)
        .rev()
        .find(|&j| !is_word(chars[j]))
        .map_or(0, |j| j + 1);
    let is = |word: &str| {
        before_end - before_start == word.len()
            && chars[before_start..before_end]
                .iter()
                .zip(word.chars())
                .all(|(a, b)| a.eq_ignore_ascii_case(&b))
    };
    let defines = is("function") || is("procedure");
    if !defines && !(is("as") && chars.get(end) == Some(&'(')) {
        return None;
    }
    // A listed word keeps its colour (`drop function if exists`,
    // `as numeric(10, 2)`).
    let word: String = chars[i..end]
        .iter()
        .flat_map(|c| c.to_lowercase())
        .collect();
    let listed = [
        spec.keywords,
        spec.control_keywords,
        spec.types,
        spec.constants,
        spec.variables,
        spec.functions,
    ]
    .iter()
    .any(|list| list.contains(&word.as_str()));
    if listed {
        return None;
    }
    if !defines {
        return Some(end);
    }
    let mut last = (i, end);
    while chars.get(last.1) == Some(&'.')
        && chars
            .get(last.1 + 1)
            .is_some_and(|c| c.is_alphabetic() || *c == '_')
    {
        last = (last.1 + 1, ident_end(chars, last.1 + 1));
    }
    cx.push(last.0, last.1, TokenKind::Function);
    Some(last.1)
}

static SPEC: Spec = Spec {
    line_comments: &["--"],
    block_comment: Some(("/*", "*/")),
    strings: &[
        Str::lines("E'", "'", BACKSLASH),
        Str::lines("e'", "'", BACKSLASH),
        Str::lines("N'", "'", Escape::Doubled),
        Str::lines("n'", "'", Escape::Doubled),
        Str::lines("'", "'", Escape::Doubled),
    ],
    keywords: &[
        "add",
        "after",
        "all",
        "alter",
        "always",
        "analyze",
        "and",
        "any",
        "array",
        "as",
        "asc",
        "at",
        "before",
        "begin",
        "between",
        "by",
        "called",
        "cascade",
        "cast",
        "check",
        "collate",
        "column",
        "commit",
        "concurrently",
        "conflict",
        "constraint",
        "copy",
        "cost",
        "create",
        "cross",
        "database",
        "declare",
        "default",
        "deferrable",
        "deferred",
        "definer",
        "delete",
        "desc",
        "diagnostics",
        "disable",
        "distinct",
        "do",
        "domain",
        "drop",
        "each",
        "enable",
        "enum",
        "errcode",
        "except",
        "exec",
        "execute",
        "exists",
        "explain",
        "extension",
        "fetch",
        "filter",
        "following",
        "for",
        "force",
        "foreign",
        "from",
        "full",
        "function",
        "generated",
        "get",
        "grant",
        "group",
        "having",
        "identity",
        "ilike",
        "immutable",
        "in",
        "include",
        "index",
        "initially",
        "inner",
        "inout",
        "insert",
        "instead",
        "intersect",
        "into",
        "invoker",
        "is",
        "join",
        "key",
        "language",
        "lateral",
        "left",
        "like",
        "limit",
        "listen",
        "lock",
        "locked",
        "materialized",
        "natural",
        "not",
        "nothing",
        "notice",
        "notify",
        "nowait",
        "nulls",
        "of",
        "offset",
        "on",
        "only",
        "or",
        "order",
        "ordinality",
        "out",
        "outer",
        "over",
        "owned",
        "parallel",
        "partition",
        "perform",
        "policy",
        "preceding",
        "primary",
        "privileges",
        "procedure",
        "recursive",
        "references",
        "refresh",
        "reindex",
        "rename",
        "replace",
        "restart",
        "restrict",
        "returning",
        "returns",
        "revoke",
        "right",
        "rollback",
        "savepoint",
        "schema",
        "security",
        "select",
        "sequence",
        "set",
        "setof",
        "share",
        "similar",
        "skip",
        "stable",
        "statement",
        "stdin",
        "stdout",
        "stored",
        "strict",
        "table",
        "temp",
        "temporary",
        "to",
        "transaction",
        "trigger",
        "truncate",
        "unbounded",
        "union",
        "unique",
        "unlogged",
        "update",
        "using",
        "vacuum",
        "values",
        "variadic",
        "view",
        "volatile",
        "warning",
        "where",
        "window",
        "with",
        "within",
        "without",
        "zone",
    ],
    control_keywords: &[
        "case",
        "continue",
        "else",
        "elseif",
        "elsif",
        "end",
        "exception",
        "exit",
        "foreach",
        "if",
        "loop",
        "next",
        "raise",
        "return",
        "then",
        "when",
        "while",
    ],
    types: &[
        "anyarray",
        "anyelement",
        "bigint",
        "bigserial",
        "binary",
        "bit",
        "blob",
        "bool",
        "boolean",
        "bytea",
        "char",
        "character",
        "cidr",
        "citext",
        "date",
        "daterange",
        "datetime",
        "datetime2",
        "decimal",
        "double",
        "float",
        "float4",
        "float8",
        "hstore",
        "inet",
        "int",
        "int2",
        "int4",
        "int4range",
        "int8",
        "int8range",
        "integer",
        "interval",
        "json",
        "jsonb",
        "jsonpath",
        "macaddr",
        "macaddr8",
        "money",
        "nchar",
        "numeric",
        "numrange",
        "nvarchar",
        "oid",
        "precision",
        "real",
        "record",
        "regclass",
        "regproc",
        "regtype",
        "serial",
        "smallint",
        "smallserial",
        "text",
        "time",
        "timestamp",
        "timestamptz",
        "timetz",
        "tinyint",
        "tsquery",
        "tsrange",
        "tstzrange",
        "tsvector",
        "uuid",
        "varbinary",
        "varbit",
        "varchar",
        "varying",
        "void",
        "xml",
    ],
    constants: &[
        "null",
        "true",
        "false",
        "current_date",
        "current_role",
        "current_schema",
        "current_time",
        "current_timestamp",
        "current_user",
        "localtime",
        "localtimestamp",
        "session_user",
    ],
    variables: &[
        "excluded",
        "found",
        "new",
        "old",
        "row_count",
        "sqlerrm",
        "sqlstate",
        "tg_argv",
        "tg_level",
        "tg_name",
        "tg_nargs",
        "tg_op",
        "tg_table_name",
        "tg_table_schema",
        "tg_when",
    ],
    functions: &[
        "array_agg",
        "array_append",
        "array_length",
        "cardinality",
        "coalesce",
        "concat_ws",
        "currval",
        "date_part",
        "date_trunc",
        "dense_rank",
        "first_value",
        "gen_random_uuid",
        "generate_series",
        "greatest",
        "json_agg",
        "json_build_object",
        "jsonb_agg",
        "jsonb_array_elements",
        "jsonb_array_elements_text",
        "jsonb_build_object",
        "jsonb_each",
        "jsonb_extract_path",
        "jsonb_object_agg",
        "jsonb_set",
        "jsonb_strip_nulls",
        "jsonb_typeof",
        "lag",
        "last_value",
        "lead",
        "least",
        "nextval",
        "now",
        "nullif",
        "pg_notify",
        "pg_sleep",
        "regexp_matches",
        "regexp_replace",
        "row_number",
        "row_to_json",
        "setval",
        "split_part",
        "string_agg",
        "to_char",
        "to_date",
        "to_json",
        "to_jsonb",
        "to_timestamp",
        "unnest",
        "uuid_generate_v4",
    ],
    case_insensitive: true,
    calls: true,
    hook: Some(sql_words),
    ..Spec::EMPTY
};

static LEXER: SpecLexer = SpecLexer::new(&SPEC);

pub static SQL: LanguageDef = LanguageDef {
    id: "sql",
    name: "SQL",
    extensions: &["sql", "ddl"],
    file_names: &[],
    shebangs: &[],
    comments: Comments::Line("--"),
    lexer: &LEXER,
    hints: no_hints,
};
