//! Code intelligence: where a name is defined. A file's definitions are read
//! from the highlighter's tokens with a few rules per language ([`outline`]);
//! a name's are looked up when asked for, at any version of the repository
//! ([`lookup`]): `git grep` finds the files that have the word, and the rules
//! read those. Nothing is indexed or kept.
//!
//! The rules are heuristics: they know no types and no imports, so a name
//! defined twice gives both. [`CodeIntel`] is the interface a better source
//! (a language server) can answer instead.

mod braces;
mod indents;
pub mod lookup;
mod rules;
mod tokens;

use crate::highlight::Syntax;

pub use lookup::{
    is_name, CodeIntel, Found, Heuristics, Lookup, LookupRequest, Origin, TreeVersion,
    MAX_DEFINITIONS,
};
pub use rules::{same_family, supports};

/// What a definition is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DefKind {
    Function,
    Type,
    Module,
    Constant,
    /// A variable of a file or a member of a type (field, property).
    Variable,
    Macro,
    Parameter,
    /// A variable inside a function.
    Local,
}

impl DefKind {
    /// Stable id for the UI.
    pub fn id(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Type => "type",
            Self::Module => "module",
            Self::Constant => "constant",
            Self::Variable => "variable",
            Self::Macro => "macro",
            Self::Parameter => "parameter",
            Self::Local => "local",
        }
    }

    /// Seen only inside the function that has it.
    pub fn is_local(self) -> bool {
        matches!(self, Self::Parameter | Self::Local)
    }
}

/// A name defined in a file. Lines count from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub name: String,
    pub kind: DefKind,
    /// The name's line.
    pub line: u32,
    /// Where it starts to be shown: its comment and attributes, or `line`.
    pub first_line: u32,
    pub last_line: u32,
    /// The type, module or function it is in.
    pub scope: Option<String>,
    /// Declared without a body (a prototype, an abstract method).
    pub declaration: bool,
    /// The last line a local or a parameter is seen on; 0 for the others.
    pub until: u32,
}

/// The definitions of `text`, in the order they start, locals and parameters
/// included; none for a language without rules ([`supports`]).
pub fn outline(syntax: &Syntax, text: &[u8]) -> Vec<Definition> {
    let Some(rules) = syntax.language.and_then(rules::of) else {
        return Vec::new();
    };
    let stream = tokens::read(syntax, text, rules);
    if rules.indents {
        indents::outline(&stream, rules)
    } else {
        braces::outline(&stream, rules)
    }
}

/// The local or parameter `name` means on `line`: the last one declared
/// before it whose block or function is still open there.
pub fn local_at<'a>(outline: &'a [Definition], name: &str, line: u32) -> Option<&'a Definition> {
    outline
        .iter()
        .filter(|d| d.kind.is_local() && d.name == name && d.line <= line && line <= d.until)
        .max_by_key(|d| d.line)
}

#[cfg(test)]
mod tests;
