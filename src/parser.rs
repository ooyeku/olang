//! Source text to syntax tree. The grammar is `grammar.pest` at the
//! repository root; this module walks pest's parse into the [`crate::ast`]
//! types and turns parse failures into errors with suggestions.

use crate::ast::{
    Argument, BinaryOp, BitwiseOp, EnumVariant, ErrorTypeDecl, Expr, FieldValue, FunctionDecl,
    LetDecl, MapEntry, MatchArm, Parameter, Pattern, Program, ShareDecl, Statement, StructField,
    StructLiteral, TemplatePart, TestDecl, TypeAnnotation, TypeDecl, TypeDefinition, UnaryOp,
    UseDecl,
};
use pest::{Parser as PestParser, iterators::Pair, iterators::Pairs};
use pest_derive::Parser;
use std::sync::Arc as Rc;
use std::sync::Arc;
use thiserror::Error;

#[derive(Parser)]
#[grammar = "grammar.pest"]
pub struct OlangParser;

#[derive(Debug, Clone)]
pub struct PositionInfo {
    pub line: usize,
    pub column: usize,
    pub offset: usize,
    pub input_snippet: String,
}

impl PositionInfo {
    /// Create PositionInfo from a pest Pair. Uses the original input via pest::Position to build a snippet.
    /// Note: pest's line/column are 1-based; we keep this convention for display and caret alignment.
    pub fn from_pair(pair: &Pair<Rule>) -> Self {
        let pos = pair.as_span().start_pos();
        let (line, column) = pos.line_col();
        let offset = pos.pos();

        // Build a sanitized, single-line snippet with a caret under the column
        let error_line = sanitize_snippet(pos.line_of());
        let mut snippet = String::new();
        snippet.push_str(&format!("{:4} | {}\n", line, error_line));
        snippet.push_str(&format!(
            "{:4} | {}^",
            "",
            " ".repeat(column.saturating_sub(1))
        ));

        Self {
            line,
            column,
            offset,
            input_snippet: snippet,
        }
    }

    /// Create PositionInfo directly from a pest::Position
    pub fn from_position(pos: pest::Position) -> Self {
        let (line, column) = pos.line_col();
        let offset = pos.pos();
        let error_line = sanitize_snippet(pos.line_of());
        let mut snippet = String::new();
        snippet.push_str(&format!("{:4} | {}\n", line, error_line));
        snippet.push_str(&format!(
            "{:4} | {}^",
            "",
            " ".repeat(column.saturating_sub(1))
        ));

        Self {
            line,
            column,
            offset,
            input_snippet: snippet,
        }
    }
}

/// The two-line snippet a positioned error shows: `line`'s text with a
/// caret under `column`.
pub(crate) fn snippet_at(line: usize, text: &str, column: usize) -> String {
    format!(
        "{:4} | {}\n{:4} | {}^",
        line,
        sanitize_snippet(text.trim_end_matches('\r')),
        "",
        " ".repeat(column.saturating_sub(1))
    )
}

/// Very basic snippet sanitizer to avoid leaking sensitive content in logs.
/// - Truncates long lines
/// - Replaces control characters with spaces
fn sanitize_snippet(s: &str) -> String {
    let max_len = 200usize;
    let mut line = s
        .chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                ' '
            } else {
                c
            }
        })
        .take(max_len)
        .collect::<String>();
    if s.chars().count() > max_len {
        line.push_str(" …");
    }
    line
}

#[derive(Error, Debug)]
pub enum ParseError {
    #[error("Pest parsing error: {0}")]
    Pest(#[from] pest::error::Error<Rule>),
    #[error("Invalid syntax at line {line}, column {column}: {message}\n{snippet}")]
    InvalidSyntaxWithPosition {
        message: String,
        line: usize,
        column: usize,
        snippet: Arc<str>,
    },
    #[error("Unexpected token at line {line}, column {column}: {token}\n{snippet}")]
    UnexpectedTokenWithPosition {
        token: String,
        line: usize,
        column: usize,
        snippet: Arc<str>,
    },
    #[error("Invalid syntax: {message}")]
    InvalidSyntax { message: String },
    #[error("Unexpected token: {token}")]
    UnexpectedToken { token: String },
}

/// Map a grammar rule to the phrase a person would use for it. The pest
/// error's "expected" list is written in grammar-internal vocabulary
/// (`mul_op`, `base_pattern`, `EOI`) that means nothing to someone whose
/// program just failed to parse; every rule a user can plausibly hit is
/// translated here, and the fallback prettifies rather than leaks.
fn humanize_rule(rule: Rule) -> &'static str {
    match rule {
        Rule::EOI => "the end of the file",
        Rule::statement => "a statement",
        Rule::expr | Rule::primary => "an expression",
        Rule::identifier => "a name",
        Rule::add_op
        | Rule::mul_op
        | Rule::matmul_op
        | Rule::bitwise_op
        | Rule::or_op
        | Rule::and_op
        | Rule::comp_op
        | Rule::range_op
        | Rule::pipe_op
        | Rule::coalesce_op
        | Rule::postfix_op => "an operator",
        Rule::function_call => "a function call",
        Rule::block => "a block",
        Rule::string => "a string",
        Rule::number => "a number",
        _ => "",
    }
}

/// The builtin a literal with spreads is built by (`Parser::spread_literal`):
/// `__spread(base, parts...)` copies `base` (an empty literal of the
/// literal's kind) and lays each part's entries over it in order.
pub const SPREAD_BUILTIN: &str = "__spread";

/// The builtin `xs[i] = v` is built by: `xs = __index_set(xs, i, v)`,
/// the list with element `i` replaced (in place when nothing else holds
/// the list, as `col.set`'s assignment is). Never written.
pub const INDEX_SET_BUILTIN: &str = "__index_set";

/// The builtin `a @ b` is built by: `__matmul(a, b)`, the product, offered
/// to the operands' native module (`native::matmul`). A call, so every
/// tier runs it the one way a builtin runs. Never written.
pub const MATMUL_BUILTIN: &str = "__matmul";

/// The builtin `m.k[i] = v` is built by: `m = __index_set_in(m, "k", i,
/// v)`, the record with its list at `k` written as `xs[i] = v` writes.
pub const INDEX_SET_IN_BUILTIN: &str = "__index_set_in";

/// The name `xs[f()] += e` binds its index to, so `f()` runs once:
/// `{ let __compound_index = f(); xs[__compound_index] = … }`. Never written.
pub const COMPOUND_INDEX_NAME: &str = "__compound_index";

/// The builtin `xs[a..b]` is built by: `__slice(xs, a, b, inclusive)`,
/// a bound left out passed as `()`. The elements of a list, the
/// characters of a string or the bytes of a Bytes from `a` up to `b`, by
/// the slices' one rule (`col.slice`). Never written.
pub const SLICE_BUILTIN: &str = "__slice";

/// The builtins the parser builds forms with, which no program names.
pub fn is_hidden_builtin(name: &str) -> bool {
    name == SPREAD_BUILTIN
        || name == INDEX_SET_BUILTIN
        || name == INDEX_SET_IN_BUILTIN
        || name == MATMUL_BUILTIN
        || name == SLICE_BUILTIN
}

/// One item of a `#{ }` or `{ }` literal: a written entry, or `...e`.
enum Spread<T> {
    Entry(T),
    Of(Expr),
}

/// Sources at least this large are parsed in chunks.
const CHUNKED_FROM: usize = 16 * 1024;
/// The least a chunk holds. A large source uses a sixteenth of itself:
/// every chunk re-reads the blanked text before it (9 ms a megabyte), and
/// sixteen chunks bound that at eight passes over the file.
const CHUNK_BYTES: usize = 8 * 1024;

/// The byte offsets at which a top-level statement of `input` may be
/// taken to start: the first byte of a line, outside every bracket,
/// string, template and comment, that begins the way only a statement
/// does — and only when what came before it is finished.
///
/// Deliberately narrow. The grammar lets an expression continue on a line
/// that starts with an operator, `else`, or `=>`, lets a declaration's
/// body start on the line after its `=`, and keeps a decorator with the
/// declaration under it, so a start must open with a letter, digit, `_`,
/// `@`, `#`, a quote, or a comment; must not be `else`; must follow code
/// that ended in a name, a literal, or a closing bracket; and must not
/// follow a decorator line. A boundary that is missed costs nothing (the
/// chunk is longer); one that is wrong leaves a chunk that does not
/// parse, and the source is then parsed whole.
fn top_level_starts(input: &str) -> Vec<usize> {
    item_starts(input, false)
}

/// Whether `rest` (a line's text) opens with a declaration keyword: what
/// a file mid-edit is resynchronized at.
fn opens_declaration(rest: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "fn", "let", "type", "use", "share", "test", "trait", "impl", "error", "meta",
    ];
    KEYWORDS.iter().any(|k| {
        rest.strip_prefix(k)
            .is_some_and(|after| after.starts_with([' ', '\t']))
    }) || (rest.starts_with('@') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()))
}

/// The byte offsets where the top-level items of `input` start, as
/// `top_level_starts` finds them. With `resync`, a line that opens with a
/// declaration keyword at its first column starts an item whatever came
/// before it, and the bracket count starts over there: in a file mid-edit
/// (`fn g( = 3`) the unclosed bracket would otherwise hide every item
/// after it. That can split a valid file wrongly (a body's `let` written
/// at column 1), so it is for a source that does not parse whole.
pub fn item_starts(input: &str, resync: bool) -> Vec<usize> {
    #[derive(PartialEq)]
    enum In {
        Code,
        Text,
        RawText,
        Template,
        Comment,
    }
    let bytes = input.as_bytes();
    let mut starts = Vec::new();
    let mut state = In::Code;
    let mut depth = 0usize;
    // The last byte of code seen, and the first byte of the code line it
    // was on (a decorator line opens with `@`).
    let mut last_code = 0u8;
    let mut last_line_opener = 0u8;
    let mut line_opener = 0u8;
    let mut i = 0usize;
    let mut at_line_start = true;
    while i < bytes.len() {
        let b = bytes[i];
        if at_line_start && state == In::Code {
            at_line_start = false;
            let opens = b.is_ascii_alphanumeric()
                || matches!(b, b'_' | b'@' | b'#' | b'"' | b'`')
                || (b == b'/' && bytes.get(i + 1) == Some(&b'/'));
            let is_else = input[i..].starts_with("else")
                && !bytes
                    .get(i + 4)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_');
            let finished = last_code == 0
                || last_code.is_ascii_alphanumeric()
                || matches!(last_code, b'_' | b')' | b']' | b'}' | b'"' | b'`' | b'?');
            if depth == 0 && opens && !is_else && finished && last_line_opener != b'@' {
                starts.push(i);
            } else if resync && last_line_opener != b'@' && opens_declaration(&input[i..]) {
                starts.push(i);
                depth = 0;
                last_code = 0;
            }
        }
        match state {
            In::Code => match b {
                b'\n' => {
                    at_line_start = true;
                    if line_opener != 0 {
                        last_line_opener = line_opener;
                        line_opener = 0;
                    }
                }
                b'/' if bytes.get(i + 1) == Some(&b'/') => state = In::Comment,
                b'"' => {
                    state = In::Text;
                    last_code = b;
                }
                b'r' if bytes.get(i + 1) == Some(&b'"')
                    && !(i > 0
                        && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')) =>
                {
                    state = In::RawText;
                    last_code = b'"';
                    i += 1;
                }
                b'`' => {
                    state = In::Template;
                    last_code = b;
                }
                b'(' | b'[' | b'{' => {
                    depth += 1;
                    last_code = b;
                }
                b')' | b']' | b'}' => {
                    depth = depth.saturating_sub(1);
                    last_code = b;
                }
                b' ' | b'\t' | b'\r' => {}
                _ => last_code = b,
            },
            In::Text => match b {
                b'\\' => i += 1,
                b'"' => state = In::Code,
                _ => {}
            },
            In::RawText => match b {
                b'\\' if bytes.get(i + 1) == Some(&b'"') => i += 1,
                b'"' => state = In::Code,
                _ => {}
            },
            In::Template => match b {
                b'\\' => i += 1,
                b'`' => state = In::Code,
                _ => {}
            },
            In::Comment => {
                if b == b'\n' {
                    state = In::Code;
                    at_line_start = true;
                    if line_opener != 0 {
                        last_line_opener = line_opener;
                        line_opener = 0;
                    }
                }
            }
        }
        if state == In::Code && line_opener == 0 && !matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            line_opener = b;
        }
        i += 1;
    }
    starts
}

/// The deepest brackets a source may nest. The grammar and the tree's
/// builder recurse once (and more) a level, on the thread's stack: a
/// file of 100,000 `(` overflowed even the interpreter's 256 MiB and
/// aborted the process — `olang check`, the language server and a
/// notebook's kernel on a file opened. No written program comes near.
pub const MAX_NESTING: usize = 1000;

/// The deepest one expression may sit inside others, brackets or none
/// (`if a => if a => …`, a lambda returning a lambda …): the builder
/// recurses once a level, as the bracket count above explains. Room for
/// every bracket [`MAX_NESTING`] allows and the expressions between.
pub const MAX_EXPR_DEPTH: usize = 4 * MAX_NESTING;

/// Where `input` first nests too deep for the grammar to recurse safely
/// (a byte offset), and whether it was arrows: brackets deeper than
/// [`MAX_NESTING`], or more than twice [`MAX_EXPR_DEPTH`] `=>` in one
/// run at one bracket depth (an `if` and its `else` are two). The tree's
/// builder bounds an expression's depth, but only after the grammar has
/// recursed through all of it: 100,000
/// `if a =>` on a line overflowed a debug build's 256 MiB in the grammar
/// itself. A run of arrows ends at `,` or `;`, at a bracket that closes,
/// and at a line break unless the line ended in `=>` (an `if` or a lambda
/// whose body is on the next line). `(`, `[`, `{` and `=>` are counted in
/// code and inside a template's `${…}`; strings, raw strings, a
/// template's text and `//` comments are skipped.
fn nesting_too_deep(input: &str) -> Option<(usize, bool)> {
    #[derive(PartialEq, Clone, Copy)]
    enum In {
        Code,
        Text,
        RawText,
        Template,
        Comment,
    }
    let bytes = input.as_bytes();
    let mut state = In::Code;
    // a string's or comment's way back: code, or a template's `${…}`
    let mut back = In::Code;
    let mut depth = 0usize;
    // the depth each open `${` began at (templates do not nest, so one)
    let mut interp: Option<usize> = None;
    // `=>` in the current run, one count a bracket depth open
    let mut arrows: Vec<usize> = vec![0];
    let mut after_arrow = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if state == In::Code && !matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            after_arrow = false;
        }
        match state {
            In::Code => match b {
                b'=' if bytes.get(i + 1) == Some(&b'>') => {
                    let run = arrows.last_mut().expect("one run a depth");
                    *run += 1;
                    if *run > 2 * MAX_EXPR_DEPTH {
                        return Some((i, true));
                    }
                    after_arrow = true;
                    i += 1;
                }
                b',' | b';' => *arrows.last_mut().expect("one run a depth") = 0,
                b'\n' if !after_arrow => *arrows.last_mut().expect("one run a depth") = 0,
                b'/' if bytes.get(i + 1) == Some(&b'/') => {
                    back = In::Code;
                    state = In::Comment;
                }
                b'"' => {
                    back = In::Code;
                    state = In::Text;
                }
                b'r' if bytes.get(i + 1) == Some(&b'"')
                    && !(i > 0
                        && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')) =>
                {
                    back = In::Code;
                    state = In::RawText;
                    i += 1;
                }
                // a backtick in code opens a template; in a `${…}` it ends
                // the template it is in
                b'`' => {
                    if interp.is_some() {
                        depth = interp.take().unwrap_or(0);
                        arrows.truncate(depth + 1);
                    } else {
                        state = In::Template;
                    }
                }
                // a char literal: '(' is no bracket
                b'\'' if bytes.get(i + 2) == Some(&b'\'') => i += 2,
                b'\'' if bytes.get(i + 1) == Some(&b'\\') && bytes.get(i + 3) == Some(&b'\'') => {
                    i += 3
                }
                b'(' | b'[' | b'{' => {
                    depth += 1;
                    if depth > MAX_NESTING {
                        return Some((i, false));
                    }
                    arrows.push(0);
                }
                b'}' if interp == Some(depth.saturating_sub(1)) => {
                    depth = depth.saturating_sub(1);
                    arrows.truncate(depth + 1);
                    interp = None;
                    state = In::Template;
                }
                b')' | b']' | b'}' => {
                    depth = depth.saturating_sub(1);
                    arrows.truncate(depth + 1);
                }
                _ => {}
            },
            In::Text => match b {
                b'\\' => i += 1,
                b'"' => state = back,
                _ => {}
            },
            In::RawText => match b {
                b'\\' if bytes.get(i + 1) == Some(&b'"') => i += 1,
                b'"' => state = back,
                _ => {}
            },
            In::Template => match b {
                b'\\' => i += 1,
                b'`' => state = In::Code,
                b'$' if bytes.get(i + 1) == Some(&b'{') => {
                    interp = Some(depth);
                    depth += 1;
                    if depth > MAX_NESTING {
                        return Some((i, false));
                    }
                    arrows.push(0);
                    state = In::Code;
                    i += 1;
                }
                _ => {}
            },
            In::Comment => {
                if b == b'\n' {
                    state = back;
                }
            }
        }
        i += 1;
    }
    None
}

/// The `#{` innermost open at `line`:`column`, if the innermost open
/// delimiter there is a map literal's: its line and column. Strings,
/// templates and `//` comments are skipped.
fn open_map_literal_at(input: &str, line: usize, column: usize) -> Option<(usize, usize)> {
    let mut stack: Vec<(char, bool, usize, usize)> = Vec::new();
    let (mut l, mut c) = (1usize, 1usize);
    let mut chars = input.chars().peekable();
    let mut prev = '\0';
    while let Some(ch) = chars.next() {
        if l > line || (l == line && c >= column) {
            break;
        }
        match ch {
            '\n' => {
                l += 1;
                c = 1;
                prev = ch;
                continue;
            }
            '"' | '`' => {
                let close = ch;
                c += 1;
                while let Some(s) = chars.next() {
                    c += 1;
                    match s {
                        '\\' => {
                            if chars.next() == Some('\n') {
                                l += 1;
                                c = 1;
                            } else {
                                c += 1;
                            }
                        }
                        '\n' => {
                            l += 1;
                            c = 1;
                        }
                        s if s == close => break,
                        _ => {}
                    }
                }
                prev = close;
                continue;
            }
            '/' if chars.peek() == Some(&'/') => {
                for s in chars.by_ref() {
                    if s == '\n' {
                        l += 1;
                        c = 1;
                        break;
                    }
                }
                prev = '\n';
                continue;
            }
            '(' | '[' | '{' => stack.push((ch, ch == '{' && prev == '#', l, c)),
            ')' | ']' | '}' => {
                stack.pop();
            }
            _ => {}
        }
        prev = ch;
        c += 1;
    }
    match stack.last() {
        Some(&('{', true, ol, oc)) => Some((ol, oc - 1)),
        _ => None,
    }
}

/// Turn a raw pest error into the same rich, located ParseError the
/// hand-written sub-parsers produce: plain-English message, line/column,
/// and a caret snippet — instead of leaking the parser crate's name and
/// grammar-rule identifiers to the user.
/// Words reserved at 1.0 for forms the language may add; refused as a
/// name (a member after `.` and a key are not names).
pub const RESERVED_WORDS: &[&str] = &["await", "yield", "async", "defer", "const", "pub"];

fn humanize_pest_error(e: pest::error::Error<Rule>, input: &str) -> ParseError {
    use pest::error::{ErrorVariant, LineColLocation};

    let (line, column) = match e.line_col {
        LineColLocation::Pos((l, c)) => (l, c),
        LineColLocation::Span((l, c), _) => (l, c),
    };

    let error_line = sanitize_snippet(input.lines().nth(line.saturating_sub(1)).unwrap_or(""));
    let mut snippet = String::new();
    snippet.push_str(&format!("{:4} | {}\n", line, error_line));
    snippet.push_str(&format!(
        "{:4} | {}^",
        "",
        " ".repeat(column.saturating_sub(1))
    ));

    let message = match &e.variant {
        ErrorVariant::ParsingError { positives, .. } => {
            // Collapse the rule list into deduplicated human phrases,
            // preserving first-seen order; unknown rules are prettified
            // (underscores to spaces) rather than shown raw.
            let mut phrases: Vec<String> = Vec::new();
            let mut prettied: Vec<String> = Vec::new();
            for r in positives {
                let h = humanize_rule(*r);
                if h.is_empty() {
                    let p = format!("{:?}", r).replace('_', " ");
                    if !prettied.contains(&p) {
                        prettied.push(p);
                    }
                } else if !phrases.iter().any(|x| x == h) {
                    phrases.push(h.to_string());
                }
            }
            phrases.extend(prettied);
            phrases.truncate(4);
            match phrases.len() {
                0 => "unexpected input here".to_string(),
                1 => format!("expected {}", phrases[0]),
                _ => {
                    let last = phrases.pop().unwrap();
                    format!("expected {} or {}", phrases.join(", "), last)
                }
            }
        }
        ErrorVariant::CustomError { message } => message.clone(),
    };

    // A spread where the grammar has none: name the form instead of what
    // the parser wanted next (which read as a missing `}`).
    let raw_line = input.lines().nth(line.saturating_sub(1)).unwrap_or("");
    let at: String = raw_line
        .chars()
        .skip(column.saturating_sub(1))
        .take(3)
        .collect();
    // A word reserved for a future form, where a name was written.
    let word_at: String = raw_line
        .chars()
        .skip(column.saturating_sub(1))
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    // A name with a letter outside ASCII (`ñ`, `café`): names are ASCII
    // (OL-389); say so rather than what the parser wanted next.
    let non_ascii_name = raw_line
        .chars()
        .nth(column.saturating_sub(1))
        .is_some_and(|c| !c.is_ascii() && c.is_alphanumeric());
    let message = if non_ascii_name {
        let before: String = {
            let mut b: Vec<char> = raw_line
                .chars()
                .take(column.saturating_sub(1))
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            b.reverse();
            b.into_iter().collect()
        };
        format!(
            "`{}{}` is not a name: a name is ASCII letters, digits and `_` (a string \
             can hold any text, and a map key is a string: `#{{ \"{}{}\": 1 }}`)",
            before, word_at, before, word_at
        )
    } else if RESERVED_WORDS.contains(&word_at.as_str()) {
        format!(
            "`{}` is a reserved word (kept for a future form of the language) and cannot \
             be a name; choose another",
            word_at
        )
    } else if at == "..." {
        "a spread `...` is not supported here: it spreads a map or an object into a \
         `#{ ... }` or `{ ... }` literal only — a list (`xs + ys`), a call's arguments and \
         a declared struct's literal (`map_merge(p, #{ ... })`) have none"
            .to_string()
    } else if message.starts_with("expected")
        && raw_line
            .chars()
            .take(column.saturating_sub(1))
            .all(char::is_whitespace)
        && let Some((oline, ocol)) = open_map_literal_at(input, line, column)
    {
        // A statement starting inside a `#{` the line before did not
        // close: the missing `}` (or `,`) is the literal's, not this line's.
        format!(
            "the map literal `#{{` opened at line {}, column {} is still open here: \
             a `}}` is missing after its last entry, or a `,` between two entries",
            oline, ocol
        )
    } else {
        message
    };

    // The nested-template mistake — a backtick inside `${...}` — ends the
    // template at the inner backtick, so the raw error lands "at an
    // unexpected position" with no mention of the cause. When the error
    // line up to the caret closes a template whose `${` never closed,
    // name the real problem.
    let message = if template_nesting_suspected(raw_line, column) {
        format!(
            "{} — a backtick inside `${{...}}` ends the template (templates \
             do not nest); bind the inner template to a name first",
            message
        )
    } else {
        message
    };

    ParseError::InvalidSyntaxWithPosition {
        message,
        line,
        column,
        snippet: snippet.into(),
    }
}

/// Does `line` up to `column` (1-based) contain a completed backtick
/// template whose `${` interpolation never closed? That shape means a
/// backtick inside the interpolation terminated the template early — the
/// classic nesting mistake. Double-quoted strings, char literals, and
/// `//` comments on the line are skipped so their backticks don't
/// confuse the pairing; the scan is line-local, so a template spanning
/// lines simply produces no hint.
fn template_nesting_suspected(line: &str, column: usize) -> bool {
    let prefix: String = line.chars().take(column.saturating_sub(1)).collect();
    let mut chars = prefix.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                let mut esc = false;
                for c in chars.by_ref() {
                    if esc {
                        esc = false;
                    } else if c == '\\' {
                        esc = true;
                    } else if c == '"' {
                        break;
                    }
                }
            }
            '\'' => {
                for c in chars.by_ref() {
                    if c == '\'' {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => return false,
            '`' => {
                // Collect this template's raw content up to its closing
                // backtick (backslash escapes the next character, as in
                // the grammar). Unterminated on this line → no verdict.
                let mut content = String::new();
                let mut closed = false;
                while let Some(c) = chars.next() {
                    if c == '\\' {
                        content.push(c);
                        if let Some(n) = chars.next() {
                            content.push(n);
                        }
                    } else if c == '`' {
                        closed = true;
                        break;
                    } else {
                        content.push(c);
                    }
                }
                if closed && template_has_unclosed_interpolation(&content) {
                    return true;
                }
                if !closed {
                    return false;
                }
            }
            _ => {}
        }
    }
    false
}

/// Does template raw content contain a `${` whose brace never closes
/// before the content ends? Mirrors `parse_template_content`'s brace and
/// string tracking.
fn template_has_unclosed_interpolation(content: &str) -> bool {
    let mut chars = content.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            chars.next();
            continue;
        }
        if ch == '$' && chars.peek() == Some(&'{') {
            chars.next();
            let mut depth = 1;
            let mut in_string = false;
            let mut esc = false;
            for c in chars.by_ref() {
                if in_string {
                    if esc {
                        esc = false;
                    } else if c == '\\' {
                        esc = true;
                    } else if c == '"' {
                        in_string = false;
                    }
                    continue;
                }
                match c {
                    '"' => in_string = true,
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if depth > 0 {
                return true;
            }
        }
    }
    false
}

impl ParseError {
    /// The 1-based line and column the error is at, when it says.
    pub fn line_column(&self) -> Option<(usize, usize)> {
        match self {
            ParseError::Pest(e) => Some(match e.line_col {
                pest::error::LineColLocation::Pos(p) => p,
                pest::error::LineColLocation::Span(p, _) => p,
            }),
            ParseError::InvalidSyntaxWithPosition { line, column, .. }
            | ParseError::UnexpectedTokenWithPosition { line, column, .. } => {
                Some((*line, *column))
            }
            _ => None,
        }
    }

    pub fn invalid_syntax_at(message: String, position: PositionInfo) -> Self {
        Self::InvalidSyntaxWithPosition {
            message,
            line: position.line,
            column: position.column,
            snippet: position.input_snippet.into(),
        }
    }

    pub fn unexpected_token_at(token: String, position: PositionInfo) -> Self {
        Self::UnexpectedTokenWithPosition {
            token,
            line: position.line,
            column: position.column,
            snippet: position.input_snippet.into(),
        }
    }
}

pub struct Parser {
    suggestion_engine: ErrorSuggestionEngine,
    /// Which macro constructs the last `parse_raw` built. Recorded as the
    /// tree is built so `parse` can decide about expansion in O(1) —
    /// the AST-wide search it replaces serialized the whole program to
    /// JSON to look for three keys, a real cost in the browser on a
    /// large bundle whose text merely contains an `@` in a string.
    saw_macro_call: std::cell::Cell<bool>,
    saw_meta_fn: std::cell::Cell<bool>,
    saw_decorated: std::cell::Cell<bool>,
    /// Line starts of the input being parsed, so a span's line and
    /// column come from a binary search instead of pest's `line_col`,
    /// which rescans the text from the start on every call — quadratic
    /// over a program, and the whole of a large bundle's parse time
    /// (393 KB: 6 s of which 5.9 were this).
    line_starts: std::cell::RefCell<Vec<usize>>,
    /// The input being parsed, for the column and snippet math above.
    source: std::cell::RefCell<String>,
    /// How many `meta fn` declarations the tree holds, at any depth — the
    /// declarations-only shortcut applies only when all of them are top
    /// level (a nested one is a placement error the expander reports).
    meta_fn_count: std::cell::Cell<usize>,
    /// How deep inside other expressions the one being built is.
    expr_depth: std::cell::Cell<usize>,
    /// A spans parse (`parse_with_spans`): each expression is wrapped in
    /// `Expr::At` with its byte range, and each statement's range goes in
    /// `stmt_spans`, keyed by the line and column its `Located` carries.
    spans: std::cell::Cell<bool>,
    stmt_spans: std::cell::RefCell<rustc_hash::FxHashMap<(u32, u32), (u32, u32)>>,
    /// Where the text being parsed starts in the file: a template's
    /// interpolation is parsed on its own, and its spans are the file's.
    span_base: std::cell::Cell<usize>,
}

/// A program parsed with spans (`Parser::parse_with_spans`): its
/// expressions are wrapped in `Expr::At`, and each statement's byte range
/// is here, keyed by the 1-based line and column of its `Located`.
#[derive(Debug, Clone)]
pub struct SpannedProgram {
    pub program: Program,
    pub statement_spans: rustc_hash::FxHashMap<(u32, u32), (u32, u32)>,
    /// Bytes the parse dropped before the text (a UTF-8 byte order mark):
    /// add them to every span for offsets into the text as given.
    pub offset: u32,
}

/// Line starts of `input`: byte offsets, the first always 0.
fn line_starts_of(input: &str) -> Vec<usize> {
    let mut starts = Vec::with_capacity(input.len() / 32 + 1);
    starts.push(0);
    for (i, b) in input.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

/// A position's 1-based line and column (the column counts characters,
/// pest's convention) from a line-start index, in O(log lines). Falls
/// back to pest's own scan when the index is empty.
fn line_col_indexed(input: &str, starts: &[usize], offset: usize) -> (usize, usize) {
    let line_idx = match starts.binary_search(&offset) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };
    let line_start = starts[line_idx];
    let column = input
        .get(line_start..offset.min(input.len()))
        .map(|prefix| prefix.chars().count())
        .unwrap_or(offset.saturating_sub(line_start));
    (line_idx + 1, column + 1)
}

impl Default for Parser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser {
    pub fn new() -> Self {
        Self {
            suggestion_engine: ErrorSuggestionEngine::new(),
            saw_macro_call: std::cell::Cell::new(false),
            saw_meta_fn: std::cell::Cell::new(false),
            saw_decorated: std::cell::Cell::new(false),
            meta_fn_count: std::cell::Cell::new(0),
            expr_depth: std::cell::Cell::new(0),
            spans: std::cell::Cell::new(false),
            stmt_spans: std::cell::RefCell::new(Default::default()),
            span_base: std::cell::Cell::new(0),
            line_starts: std::cell::RefCell::new(Vec::new()),
            source: std::cell::RefCell::new(String::new()),
        }
    }

    /// A statement's position and snippet from the index — what pest's
    /// `Position::line_col` and `line_of` compute by scanning the whole
    /// input each time (quadratic over a program; a 400 KB bundle parsed
    /// in 6 s, 5.9 of them here).
    fn position_info(&self, pair: &Pair<Rule>) -> PositionInfo {
        let starts = self.line_starts.borrow();
        let source = self.source.borrow();
        if starts.is_empty() {
            return PositionInfo::from_pair(pair);
        }
        let offset = pair.as_span().start();
        let (line, column) = line_col_indexed(&source, &starts, offset);
        let line_start = starts[line - 1];
        let line_end = starts.get(line).map(|e| e - 1).unwrap_or(source.len());
        let text = source
            .get(line_start..line_end.max(line_start))
            .unwrap_or("")
            .trim_end_matches('\r');
        let error_line = sanitize_snippet(text);
        let mut snippet = String::new();
        snippet.push_str(&format!("{:4} | {}\n", line, error_line));
        snippet.push_str(&format!(
            "{:4} | {}^",
            "",
            " ".repeat(column.saturating_sub(1))
        ));
        PositionInfo {
            line,
            column,
            offset,
            input_snippet: snippet,
        }
    }

    /// The 1-based line a pair starts on, from the index when there is one.
    fn pair_line(&self, pair: &Pair<Rule>) -> u32 {
        let starts = self.line_starts.borrow();
        let offset = pair.as_span().start();
        if starts.is_empty() {
            return pair.as_span().start_pos().line_col().0 as u32;
        }
        starts.partition_point(|s| *s <= offset) as u32
    }

    /// Index the input's line starts for `line_col`.
    fn index_lines(&self, input: &str) {
        *self.line_starts.borrow_mut() = line_starts_of(input);
        *self.source.borrow_mut() = input.to_string();
    }

    /// A position's 1-based line and column, pest's convention (the
    /// column counts characters), in O(log lines) from the index built
    /// by `index_lines`. Falls back to pest's own scan when no index is
    /// in place.
    fn line_col(&self, pos: pest::Position) -> (usize, usize) {
        let starts = self.line_starts.borrow();
        if starts.is_empty() {
            return pos.line_col();
        }
        line_col_indexed(&self.source.borrow(), &starts, pos.pos())
    }

    /// Parse with enhanced error reporting
    pub fn parse_with_suggestions(
        &self,
        input: &str,
    ) -> Result<Program, (ParseError, Vec<ErrorSuggestion>)> {
        match self.parse(input) {
            Ok(program) => Ok(program),
            Err(error) => {
                let suggestions = self
                    .suggestion_engine
                    .suggest_for_parse_error(&error, input);
                Err((error, suggestions))
            }
        }
    }

    /// Get suggestions for a parse error
    pub fn get_suggestions(&self, error: &ParseError, input: &str) -> Vec<ErrorSuggestion> {
        self.suggestion_engine.suggest_for_parse_error(error, input)
    }

    /// Convenience: returns suggestions for the given input without altering the error API.
    /// If parsing succeeds, returns an empty Vec.
    pub fn suggestions_for(&self, input: &str) -> Vec<ErrorSuggestion> {
        match self.parse(input) {
            Ok(_) => Vec::new(),
            Err(err) => self.suggestion_engine.suggest_for_parse_error(&err, input),
        }
    }

    /// Parse a program, expanding macros (docs/macros.md). This is the
    /// entry every execution path uses — files, the REPL, doc tests,
    /// `olang build` — so a program with `meta fn`/`@` in it behaves the
    /// same everywhere. Macro-free source (the overwhelmingly common
    /// case) pays a substring scan and nothing else.
    pub fn parse(&self, input: &str) -> Result<Program, ParseError> {
        self.parse_with_dir(input, None)
    }

    /// `parse`, resolving the `use` imports macro expansion follows
    /// relative to `base_dir` — the directory of the file being parsed —
    /// before the working directory and the package root. The module
    /// loader knows the file's directory; a module inside a package that
    /// imports a sibling's macro resolves it from here whatever the
    /// working directory is.
    pub fn parse_with_dir(
        &self,
        input: &str,
        base_dir: Option<&std::path::Path>,
    ) -> Result<Program, ParseError> {
        self.parse_module(input, base_dir)
            .map(|(program, _)| program)
    }

    /// `parse_with_dir`, saying whether the text held no macro construct
    /// at all — a tree then made from the text alone, which nothing else
    /// it reads can change (what the parse cache may keep). An `@` in a
    /// string or a comment is not a macro.
    pub fn parse_module(
        &self,
        input: &str,
        base_dir: Option<&std::path::Path>,
    ) -> Result<(Program, bool), ParseError> {
        let program = self.parse_raw(input)?;
        // The tree-build recorded which macro constructs exist; no `@`
        // site, no decorator, no `meta fn` means nothing to expand.
        let (calls, metas, decorated) = (
            self.saw_macro_call.get(),
            self.saw_meta_fn.get(),
            self.saw_decorated.get(),
        );
        if !(calls || metas || decorated) {
            return Ok((program, true));
        }
        self.expand_module(program, input, base_dir, calls, metas, decorated)
            .map(|program| (program, false))
    }

    fn expand_module(
        &self,
        program: Program,
        input: &str,
        base_dir: Option<&std::path::Path>,
        calls: bool,
        metas: bool,
        decorated: bool,
    ) -> Result<Program, ParseError> {
        // Declarations only — a library that ships macros, parsed as a
        // program that never invokes them (the bundled SDK modules in a
        // browser client): drop the declarations and skip the text
        // round trip, which would re-parse the whole program.
        if metas && !calls && !decorated {
            let top_level = program
                .statements
                .iter()
                .filter(|st| matches!(st.unwrapped(), Statement::MetaFnDecl { .. }))
                .count();
            if top_level == self.meta_fn_count.get() {
                let statements = program
                    .statements
                    .into_iter()
                    .filter(|st| !matches!(st.unwrapped(), Statement::MetaFnDecl { .. }))
                    .collect();
                return Ok(Program { statements });
            }
        }
        let expanded = crate::expand::expand_source_mapped_with_dir(input, base_dir)
            .map(|e| e.text)
            .map_err(|message| ParseError::InvalidSyntax { message })?;
        let program = self.parse_raw(&expanded)?;
        if self.saw_macro_call.get() || self.saw_meta_fn.get() || self.saw_decorated.get() {
            return Err(ParseError::InvalidSyntax {
                message: "macro expansion left unexpanded macro constructs (internal error)"
                    .to_string(),
            });
        }
        Ok(program)
    }

    /// Parse without macro expansion — the raw program as written. This
    /// is what `meta.parse` exposes (the Open AST shows source as the
    /// author wrote it, `@` sites and all) and what the expander itself
    /// uses between rounds.
    /// Whether the last `parse_raw` met a macro construct — an `@` call,
    /// a `meta fn`, a decorator — as the tree-build recorded it: what
    /// `expand::program_uses_macros` answers, without serializing the
    /// whole tree to look.
    pub fn saw_macros(&self) -> bool {
        self.saw_macro_call.get() || self.saw_meta_fn.get() || self.saw_decorated.get()
    }

    /// `parse_raw` that also records where everything is: each expression
    /// wrapped in `Expr::At` with its byte range, each statement's range in
    /// the answer's table. For `meta.parse` and tools; never run such a
    /// tree (no tier knows `Expr::At`).
    pub fn parse_with_spans(&self, input: &str) -> Result<SpannedProgram, ParseError> {
        self.spans.set(true);
        self.span_base.set(0);
        self.stmt_spans.borrow_mut().clear();
        let parsed = self.parse_raw(input);
        self.spans.set(false);
        let statement_spans = std::mem::take(&mut *self.stmt_spans.borrow_mut());
        let offset = if input.starts_with('\u{feff}') { 3 } else { 0 };
        parsed.map(|program| SpannedProgram {
            program,
            statement_spans,
            offset,
        })
    }

    /// `e` wrapped with its byte range, in a spans parse; `e` itself
    /// otherwise. A wrapper of the same range is not wrapped again.
    fn at(&self, e: Expr, start: usize, end: usize) -> Expr {
        let (start, end) = (start + self.span_base.get(), end + self.span_base.get());
        if !self.spans.get() || e.span() == Some((start as u32, end as u32)) {
            return e;
        }
        Expr::At {
            start: start as u32,
            end: end as u32,
            expr: Box::new(e),
        }
    }

    /// Record a statement's byte range under its `Located` line and column.
    fn note_statement(&self, line: usize, column: usize, span: pest::Span) {
        if self.spans.get() {
            let base = self.span_base.get();
            // A statement inside an interpolation is keyed in its own
            // text's lines: it is not one of the file's.
            if base == 0 {
                self.stmt_spans.borrow_mut().insert(
                    (line as u32, column as u32),
                    ((span.start() + base) as u32, (span.end() + base) as u32),
                );
            }
        }
    }

    pub fn parse_raw(&self, input: &str) -> Result<Program, ParseError> {
        self.saw_macro_call.set(false);
        self.saw_meta_fn.set(false);
        self.saw_decorated.set(false);
        self.meta_fn_count.set(0);
        // A UTF-8 BOM (files from Windows editors) is invisible in every
        // editor but fails the grammar at 1:1 with a baffling caret at
        // nothing. Strip it before parsing.
        let input = input.strip_prefix('\u{feff}').unwrap_or(input);
        // A shebang line (#!/usr/bin/env olang) makes a script directly
        // executable; it is host metadata, not syntax. Mask it with the
        // same number of space BYTES rather than removing it, so every
        // span, line number, and byte offset downstream still matches
        // the file on disk exactly.
        let masked;
        let input = if input.starts_with("#!") {
            let line_end = input.find('\n').unwrap_or(input.len());
            masked = format!("{}{}", " ".repeat(line_end), &input[line_end..]);
            masked.as_str()
        } else {
            input
        };
        self.index_lines(input);
        if let Some((at, arrows)) = nesting_too_deep(input) {
            let line = input[..at].matches('\n').count() + 1;
            let line_start = input[..at].rfind('\n').map(|n| n + 1).unwrap_or(0);
            let line_end = input[at..]
                .find('\n')
                .map(|n| at + n)
                .unwrap_or(input.len());
            let text: String = input[line_start..line_end].chars().take(120).collect();
            return Err(ParseError::InvalidSyntaxWithPosition {
                message: if arrows {
                    format!(
                        "an expression nested more than {} deep: bind the inner parts to names",
                        MAX_EXPR_DEPTH
                    )
                } else {
                    format!(
                        "brackets nested more than {} deep: bind the inner parts to names",
                        MAX_NESTING
                    )
                },
                line,
                column: input[line_start..at].chars().count() + 1,
                snippet: text.into(),
            });
        }
        // A large source is parsed in chunks of whole top-level statements
        // (see `parse_in_chunks`); anything that does not come out clean
        // that way is parsed whole, which also owns every error message.
        let chunked = if input.len() >= CHUNKED_FROM {
            self.parse_in_chunks(input, (input.len() / 16).max(CHUNK_BYTES))
        } else {
            None
        };
        let statements = match chunked {
            Some(statements) => statements,
            None => self.parse_statements(input, input)?,
        };
        self.check_inherent_impl(&statements, input)?;
        self.check_bare_share(&statements, input)?;
        Ok(Program { statements })
    }

    /// Parse a large source as a sequence of chunks, each a run of whole
    /// top-level statements, and answer the statements in order — or
    /// `None` when the source cannot be split or any chunk fails to
    /// parse, and the caller parses it whole.
    ///
    /// The grammar's token queue costs about a hundred bytes per byte of
    /// source — every identifier opens and closes a dozen precedence
    /// rules — and lives until the tree is built: 10 MB for a 90 KB file,
    /// freed at once but kept resident by the allocator, so a process
    /// carried its largest file's parse for life. A chunk bounds it.
    ///
    /// Each chunk is parsed inside a copy of the source in which
    /// everything else is blanked (newlines kept), the way a shebang line
    /// is masked: every line, column and byte offset the tree records is
    /// the file's own, with nothing to shift afterwards.
    fn parse_in_chunks(&self, input: &str, chunk_bytes: usize) -> Option<Vec<Statement>> {
        let starts = top_level_starts(input);
        if starts.len() < 2 {
            return None;
        }
        let blank = |b: u8| if b == b'\n' || b == b'\r' { b } else { b' ' };
        let mut masked: Vec<u8> = input.bytes().map(blank).collect();
        let mut statements = Vec::new();
        let mut from = 0usize;
        let mut index = 0usize;
        while from < input.len() {
            // The first boundary at least a chunk away, or the end.
            while index < starts.len() && starts[index] < from + chunk_bytes {
                index += 1;
            }
            let to = starts.get(index).copied().unwrap_or(input.len());
            masked[from..to].copy_from_slice(&input.as_bytes()[from..to]);
            let parsed = {
                let text = std::str::from_utf8(&masked).ok()?;
                self.parse_statements(text, input).ok()?
            };
            statements.extend(parsed);
            for b in &mut masked[from..to] {
                *b = blank(*b);
            }
            from = to;
        }
        Some(statements)
    }

    /// The statements of `input`, which is `original` or a masked copy of
    /// it (errors are rendered against `original`).
    fn parse_statements(&self, input: &str, original: &str) -> Result<Vec<Statement>, ParseError> {
        let parsed = <OlangParser as PestParser<Rule>>::parse(Rule::program, input)
            .map_err(|e| humanize_pest_error(e, original))?;

        let mut statements = Vec::new();
        for pair in parsed {
            if pair.as_rule() == Rule::program {
                for inner_pair in pair.into_inner() {
                    if inner_pair.as_rule() == Rule::statement {
                        let position_info = self.position_info(&inner_pair);
                        self.note_statement(
                            position_info.line,
                            position_info.column,
                            inner_pair.as_span(),
                        );
                        let stmt_inner = inner_pair.into_inner().next().ok_or_else(|| {
                            ParseError::invalid_syntax_at(
                                "Empty statement".to_string(),
                                position_info.clone(),
                            )
                        })?;
                        statements.push(Self::locate(
                            self.build_statement(stmt_inner)?,
                            position_info.line,
                            position_info.column,
                        ));
                    }
                }
            }
        }
        Ok(statements)
    }

    fn check_inherent_impl(&self, statements: &[Statement], input: &str) -> Result<(), ParseError> {
        // A bare `impl Type { ... }` is no declaration (methods come only
        // from `impl Trait for Type`), and since `impl` is not reserved it
        // parsed as three statements, the name `impl`, the name `Type` and
        // a block, and failed at run time as "Undefined variable: impl".
        // A statement `impl` followed on its line by a name is that form
        // (checked before a bare `share`, so `share impl Type {` says this).
        for pair in statements.windows(2) {
            if let [
                Statement::Located { stmt, line, column },
                Statement::Located {
                    stmt: next,
                    line: next_line,
                    ..
                },
            ] = pair
                && let Statement::Expression(e) = stmt.as_ref()
                && let Expr::Identifier(name) = e.bare()
                && name == "impl"
                && let Statement::Expression(e) = next.as_ref()
                && let Expr::Identifier(ty) = e.bare()
                && next_line == line
            {
                let source_line = input
                    .lines()
                    .nth((*line as usize).saturating_sub(1))
                    .unwrap_or("");
                return Err(ParseError::InvalidSyntaxWithPosition {
                    message: format!(
                        "olang has no inherent impl blocks: methods come from a trait, so \
                         declare one (`trait Name {{ fn method(self) }}`) and write \
                         `impl Name for {ty} {{ ... }}`"
                    ),
                    line: *line as usize,
                    column: *column as usize,
                    snippet: format!(
                        "{:4} | {}\n{:4} | {}^",
                        line,
                        sanitize_snippet(source_line),
                        "",
                        " ".repeat((*column as usize).saturating_sub(1))
                    )
                    .into(),
                });
            }
        }
        Ok(())
    }

    fn check_bare_share(&self, statements: &[Statement], input: &str) -> Result<(), ParseError> {
        // A bare `share` is never a statement: the grammar accepts only
        // `share` followed by a declaration, so a lone `share` here means
        // the thing after it was not one — `share meta fn` is the case
        // that reaches users, since a meta fn is exported by being
        // declared in the module and travels with `use`. Without this
        // the identifier `share` survived to run time and failed there
        // as "Undefined variable: share", attributed to the importer's
        // `use` line.
        for statement in statements {
            if let Statement::Located { stmt, line, column } = statement
                && let Statement::Expression(e) = stmt.as_ref()
                && let Expr::Identifier(name) = e.bare()
                && name == "share"
            {
                let source_line = input
                    .lines()
                    .nth((*line as usize).saturating_sub(1))
                    .unwrap_or("");
                let hint = if source_line.contains("meta") {
                    " A meta fn cannot be shared: declare it in the module without `share`; \
                     it is exported to every `use` of the module by being declared there."
                } else {
                    ""
                };
                return Err(ParseError::InvalidSyntaxWithPosition {
                    message: format!(
                        "`share` must be followed by a declaration: `share fn`, `share let`, \
                         `share type`, `share trait`, `share impl`, or `share use`.{hint}"
                    ),
                    line: *line as usize,
                    column: *column as usize,
                    snippet: format!(
                        "{:4} | {}\n{:4} | {}^",
                        line,
                        sanitize_snippet(source_line),
                        "",
                        " ".repeat((*column as usize).saturating_sub(1))
                    )
                    .into(),
                });
            }
        }
        Ok(())
    }

    /// `parse_raw`, split at every top-level statement `chunk_bytes` or
    /// more apart whatever the source's size — for the test that holds the
    /// chunked parse to the whole one. `None` when it declines.
    #[doc(hidden)]
    pub fn parse_raw_chunked(&self, input: &str, chunk_bytes: usize) -> Option<Program> {
        self.index_lines(input);
        let statements = self.parse_in_chunks(input, chunk_bytes)?;
        Some(Program { statements })
    }

    /// Wrap a statement with the source position of the pair it was built
    /// from, so runtime errors can be attributed to lines. Every statement
    /// the parser produces goes through this.
    fn locate(stmt: Statement, line: usize, column: usize) -> Statement {
        Statement::Located {
            line: line as u32,
            column: column as u32,
            stmt: Box::new(stmt),
        }
    }

    fn build_statement(&self, pair: Pair<Rule>) -> Result<Statement, ParseError> {
        match pair.as_rule() {
            Rule::let_decl => Ok(Statement::LetDecl(self.build_let_decl(pair.into_inner())?)),
            // Macros: both carry byte spans so the expander
            // can splice over exactly the text this parse saw.
            Rule::meta_fn_decl => {
                self.saw_meta_fn.set(true);
                self.meta_fn_count.set(self.meta_fn_count.get() + 1);
                let span = (pair.as_span().start(), pair.as_span().end());
                let inner = pair
                    .into_inner()
                    .find(|p| p.as_rule() == Rule::function_decl)
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "meta fn: missing function declaration".to_string(),
                    })?;
                Ok(Statement::MetaFnDecl {
                    decl: self.build_function_decl(inner.into_inner())?,
                    span,
                })
            }
            Rule::decorated_decl => {
                self.saw_decorated.set(true);
                let span = (pair.as_span().start(), pair.as_span().end());
                let line = self.line_col(pair.as_span().start_pos()).0 as u32;
                let mut decorators = Vec::new();
                let mut decl_src = String::new();
                for part in pair.into_inner() {
                    match part.as_rule() {
                        Rule::decorator => {
                            let dline = self.line_col(part.as_span().start_pos()).0 as u32;
                            let name = part
                                .into_inner()
                                .next()
                                .map(|p| p.as_str().to_string())
                                .unwrap_or_default();
                            // Decorators are bare names (see the grammar);
                            // args_src stays for a future arguments design.
                            decorators.push(crate::ast::Decorator {
                                name,
                                args_src: Vec::new(),
                                line: dline,
                            });
                        }
                        // `@name` above `share let`/`share fn`/`share type`:
                        // the declaration reaches the macro with its
                        // `share`, so what the macro emits is exported as
                        // the author wrote it.
                        Rule::share_kw => decl_src = "share ".to_string(),
                        Rule::type_decl | Rule::function_decl | Rule::let_decl => {
                            decl_src.push_str(part.as_str())
                        }
                        _ => {}
                    }
                }
                Ok(Statement::DecoratedDecl {
                    decorators,
                    decl_src,
                    span,
                    line,
                })
            }
            Rule::function_decl => Ok(Statement::FunctionDecl(
                self.build_function_decl(pair.into_inner())?,
            )),
            Rule::type_decl => Ok(Statement::TypeDecl(
                self.build_type_decl(pair.into_inner())?,
            )),
            Rule::error_type_decl => Ok(Statement::ErrorTypeDecl(
                self.build_error_type_decl(pair.into_inner())?,
            )),
            Rule::share_decl => Ok(Statement::ShareDecl(
                self.build_share_decl(pair.into_inner())?,
            )),
            Rule::use_decl => Ok(Statement::UseDecl(self.build_use_decl(pair.into_inner())?)),
            Rule::test_decl => Ok(Statement::TestDecl(
                self.build_test_decl(pair.into_inner())?,
            )),
            Rule::trait_decl => Ok(Statement::TraitDecl(
                self.build_trait_decl(pair.into_inner())?,
            )),
            Rule::impl_decl => Ok(Statement::ImplDecl(
                self.build_impl_decl(pair.into_inner())?,
            )),
            // An assertion is a statement form, so it reaches here from any
            // block — a loop body, an `if`, a function — not only from the
            // top level of a test block.
            Rule::assertion => Ok(Statement::Expression({
                let (a, b) = (pair.as_span().start(), pair.as_span().end());
                let e = self.build_assertion(pair.into_inner())?;
                self.at(e, a, b)
            })),
            Rule::expr => Ok(Statement::Expression(self.build_expr(pair.into_inner())?)),
            // `test_statement` wraps a plain `statement`, so unwrap one level
            // rather than rejecting (this blocked `let` inside test blocks)
            Rule::statement => {
                let inner = pair
                    .into_inner()
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Empty statement".to_string(),
                    })?;
                self.build_statement(inner)
            }
            _ => Err(ParseError::invalid_syntax_at(
                format!("Invalid statement: {:?}", pair.as_rule()),
                PositionInfo::from_pair(&pair),
            )),
        }
    }

    fn build_error_type_decl(&self, pairs: Pairs<Rule>) -> Result<ErrorTypeDecl, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let name = pairs
            .next()
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing error type name".to_string(),
            })?
            .as_str()
            .to_string();

        let variants = if let Some(pair) = pairs.next() {
            match pair.as_rule() {
                Rule::error_variant_list => self.build_error_variant_list(pair.into_inner())?,
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };

        Ok(ErrorTypeDecl { name, variants })
    }

    fn build_error_variant_list(
        &self,
        pairs: Pairs<Rule>,
    ) -> Result<Vec<crate::ast::ErrorVariant>, ParseError> {
        let mut variants = Vec::new();
        for pair in pairs {
            if pair.as_rule() == Rule::error_variant {
                variants.push(self.build_error_variant(pair.into_inner())?);
            }
        }
        Ok(variants)
    }

    fn build_error_variant(
        &self,
        mut pairs: Pairs<Rule>,
    ) -> Result<crate::ast::ErrorVariant, ParseError> {
        let name = pairs
            .next()
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing error variant name".to_string(),
            })?
            .as_str()
            .to_string();

        // An optional payload after the colon: `()` (unit) keeps the variant
        // bare; `{ field: Type, ... }` records the payload fields, which
        // become the constructor's positional parameters in order.
        let fields = match pairs.next() {
            Some(type_pair) if type_pair.as_rule() == Rule::struct_field_list => {
                self.build_struct_field_list(type_pair.into_inner())?
            }
            _ => Vec::new(),
        };

        Ok(crate::ast::ErrorVariant { name, fields })
    }

    /// The guarded keyword atomics (`break_kw`, `let_kw`, ...) exist so
    /// `breaker` and `returns` lex as identifiers, but as named rules
    /// they emit pairs the older bare literals never did. Builders for
    /// the rules that consume keywords filter them out at entry; `mut`
    /// is deliberately absent — its pair is semantic (it marks the
    /// binding assignable) and is handled explicitly.
    fn is_kw_pair(rule: Rule) -> bool {
        matches!(
            rule,
            Rule::fn_kw
                | Rule::let_kw
                | Rule::if_kw
                | Rule::else_kw
                | Rule::match_kw
                | Rule::for_kw
                | Rule::in_kw
                | Rule::while_kw
                | Rule::loop_kw
                | Rule::break_kw
                | Rule::continue_kw
                | Rule::return_kw
                | Rule::struct_kw
                | Rule::enum_kw
                | Rule::share_kw
                | Rule::use_kw
                | Rule::type_kw
                | Rule::test_kw
                | Rule::trait_kw
                | Rule::impl_kw
                | Rule::error_kw
                | Rule::par_kw
        )
    }

    fn build_let_decl(&self, pairs: Pairs<Rule>) -> Result<LetDecl, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let mut pattern_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing pattern in let declaration".to_string(),
        })?;

        // `let mut x = ...`: `mut` marks the binding assignable. Without it
        // the binding is immutable and assigning to it is an error (a fresh
        // `let` still shadows).
        let mut mutable = false;
        if pattern_pair.as_rule() == Rule::mut_kw {
            mutable = true;
            pattern_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing pattern after `mut` in let declaration".to_string(),
            })?;
        }

        let (span_line, span_col) = self.line_col(pattern_pair.as_span().start_pos());
        let name_span = Some((span_line as u32, span_col as u32));
        let pattern = self.build_pattern(pattern_pair.into_inner())?;

        let mut type_annotation = None;
        let mut value = None;

        for pair in pairs {
            match pair.as_rule() {
                Rule::type_annotation => {
                    type_annotation = Some(self.build_type_annotation(pair.into_inner())?);
                }
                Rule::expr => {
                    value = Some(self.build_expr(pair.into_inner())?);
                }
                _ => {}
            }
        }

        Ok(LetDecl {
            pattern,
            type_annotation,
            value,
            name_span,
            mutable,
        })
    }

    /// An expression, at most [`MAX_EXPR_DEPTH`] inside others: what
    /// nests without brackets (`if a => if a => …`, `(x) => (x) => …`)
    /// escapes the bracket count, and the tree's builder recursed into
    /// it until the stack overflowed and the process aborted.
    fn build_expr(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let depth = self.expr_depth.get() + 1;
        if depth > MAX_EXPR_DEPTH {
            let message = format!(
                "an expression nested more than {} deep: bind the inner parts to names",
                MAX_EXPR_DEPTH
            );
            return Err(match pairs.peek() {
                Some(pair) => {
                    ParseError::invalid_syntax_at(message, PositionInfo::from_pair(&pair))
                }
                None => ParseError::InvalidSyntax { message },
            });
        }
        self.expr_depth.set(depth);
        let range = if self.spans.get() {
            Self::pairs_range(&pairs)
        } else {
            None
        };
        let built = self.build_expr_at(pairs);
        self.expr_depth.set(depth - 1);
        match (built, range) {
            (Ok(e), Some((a, b))) => Ok(self.at(e, a, b)),
            (built, _) => built,
        }
    }

    /// The byte range a run of sibling pairs covers.
    fn pairs_range(pairs: &Pairs<Rule>) -> Option<(usize, usize)> {
        let mut it = pairs.clone();
        let first = it.next()?;
        let end = it
            .next_back()
            .map_or(first.as_span().end(), |p| p.as_span().end());
        Some((first.as_span().start(), end))
    }

    fn build_expr_at(&self, mut pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        if let Some(pair) = pairs.next() {
            match pair.as_rule() {
                Rule::binary_expr => self.build_binary_expr(pair.into_inner()),
                Rule::match_expr => self.build_match_expr(pair.into_inner()),
                Rule::call_expr => self.build_call_expr(pair.into_inner()),
                Rule::primary => self.build_primary(pair.into_inner()),
                Rule::for_loop => self.build_for_loop(pair.into_inner(), false),
                Rule::par_for_loop => self.build_for_loop(pair.into_inner(), true),
                Rule::while_loop => self.build_while_loop(pair.into_inner()),
                Rule::loop_expr => self.build_loop_expr(pair.into_inner()),
                Rule::break_expr => {
                    let value = match pair.into_inner().find(|p| !Self::is_kw_pair(p.as_rule())) {
                        Some(inner) => Some(Box::new(self.build_expr(inner.into_inner())?)),
                        None => None,
                    };
                    Ok(Expr::Break(value))
                }
                Rule::continue_expr => Ok(Expr::Continue),
                Rule::return_expr => {
                    let value = match pair.into_inner().find(|p| !Self::is_kw_pair(p.as_rule())) {
                        Some(inner) => Some(Box::new(self.build_expr(inner.into_inner())?)),
                        None => None,
                    };
                    Ok(Expr::Return(value))
                }
                Rule::assignment_expr => self.build_assignment(pair.into_inner()),
                _ => Err(ParseError::invalid_syntax_at(
                    format!("Unexpected expression rule: {:?}", pair.as_rule()),
                    PositionInfo::from_pair(&pair),
                )),
            }
        } else {
            Err(ParseError::InvalidSyntax {
                message: "Empty expression".to_string(),
            })
        }
    }

    /// A binary expression: the grammar hands over operands and the
    /// operators between them, flat, and the tree is built here by
    /// precedence climbing — to the tree the grammar's old ladder of one
    /// rule per level built, at a fraction of the parser's queue (see
    /// the ladder's note in grammar.pest).
    fn build_binary_expr(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let children: Vec<Pair<Rule>> = pairs.collect();
        let links = children
            .iter()
            .filter(|p| !matches!(p.as_rule(), Rule::unary_expr | Rule::cmp_rhs))
            .count();
        let mut operands: Vec<Expr> = Vec::new();
        let mut operators: Vec<(Rule, String)> = Vec::new();
        let outer = self.chain_deeper(links, children.first())?;
        let collected = self.collect_binary(children, &mut operands, &mut operators);
        self.expr_depth.set(outer);
        collected?;
        Self::finish_binary(operands, operators)
    }

    /// Room for a flat chain of `links` operators (`1 + 1 + …`, or
    /// `- - … 1`) below the expression being built: its tree is as deep
    /// as the chain is long, and every later pass (the checker, the
    /// compiler, evaluation, even dropping the tree) recurses down it. A
    /// generated 40,000-term sum overflowed the stack and aborted the
    /// process (OL-357). Counts the chain into the expression depth
    /// [`MAX_EXPR_DEPTH`] bounds and answers the depth to restore after.
    fn chain_deeper(&self, links: usize, at: Option<&Pair<Rule>>) -> Result<usize, ParseError> {
        let outer = self.expr_depth.get();
        if links == 0 {
            return Ok(outer);
        }
        if outer + links > MAX_EXPR_DEPTH {
            let message = format!(
                "an expression nested more than {} deep (a chain of {} operators): \
                 bind parts of it to names",
                MAX_EXPR_DEPTH, links
            );
            return Err(match at {
                Some(pair) => ParseError::invalid_syntax_at(message, PositionInfo::from_pair(pair)),
                None => ParseError::InvalidSyntax { message },
            });
        }
        self.expr_depth.set(outer + links);
        Ok(outer)
    }

    fn finish_binary(
        operands: Vec<Expr>,
        operators: Vec<(Rule, String)>,
    ) -> Result<Expr, ParseError> {
        if operands.len() != operators.len() + 1 {
            return Err(ParseError::InvalidSyntax {
                message: "Missing operand in binary expression".to_string(),
            });
        }
        let mut operands = operands.into_iter();
        let mut operators = operators.into_iter().peekable();
        let first = operands.next().expect("at least one operand");
        Self::climb(first, &mut operands, &mut operators, 1)
    }

    /// A flat binary expression's operands and operators, in order. An
    /// unparenthesized lambda right after `|>` is a *stage*: it ends at
    /// the next `|>`, however deeply its body nests (the grammar's lambda
    /// takes a whole expression as its body, so the parse tree has the
    /// rest of the pipeline inside the lambda — moved back out here, to
    /// the pipeline it belongs to).
    fn collect_binary(
        &self,
        children: Vec<Pair<Rule>>,
        operands: &mut Vec<Expr>,
        operators: &mut Vec<(Rule, String)>,
    ) -> Result<(), ParseError> {
        let mut after_pipe = false;
        for pair in children {
            match pair.as_rule() {
                Rule::unary_expr => {
                    match Self::bare_primary(&pair, Rule::lambda) {
                        Some(lambda) if after_pipe => {
                            let line = self.pair_line(&lambda);
                            let (stage, spill_ops, spill_operands) =
                                self.build_lambda_stage(lambda.into_inner(), line)?;
                            operands.push(stage);
                            operators.extend(spill_ops);
                            operands.extend(spill_operands);
                        }
                        _ => {
                            let (a, b) = (pair.as_span().start(), pair.as_span().end());
                            let e = self.build_unary_expr(pair.into_inner())?;
                            operands.push(self.at(e, a, b));
                        }
                    }
                    after_pipe = false;
                }
                Rule::cmp_rhs => {
                    let inner =
                        pair.into_inner()
                            .next()
                            .ok_or_else(|| ParseError::InvalidSyntax {
                                message: "Missing right operand in comparison".to_string(),
                            })?;
                    operands.push(match inner.as_rule() {
                        Rule::unit => Expr::Tuple(std::sync::Arc::new(Vec::new())),
                        Rule::cmp_group => self.build_paren_expr(
                            inner
                                .into_inner()
                                .next()
                                .expect("a parenthesized group")
                                .into_inner(),
                        )?,
                        _ => self.build_unary_expr(inner.into_inner())?,
                    });
                    after_pipe = false;
                }
                rule => {
                    after_pipe = rule == Rule::pipe_op;
                    operators.push((rule, pair.as_str().to_string()));
                }
            }
        }
        Ok(())
    }

    /// The `rule` pair a unary expression is, with nothing around it: no
    /// sign, no call, no field, no `?`.
    fn bare_primary<'i>(unary: &Pair<'i, Rule>, rule: Rule) -> Option<Pair<'i, Rule>> {
        let mut inner = unary.clone().into_inner();
        let call = inner.next().filter(|p| p.as_rule() == Rule::call_expr)?;
        if inner.next().is_some() {
            return None;
        }
        let mut parts = call.into_inner();
        let primary = parts.next().filter(|p| p.as_rule() == Rule::primary)?;
        if parts.next().is_some() {
            return None;
        }
        primary.into_inner().next().filter(|p| p.as_rule() == rule)
    }

    /// A lambda written as a pipeline stage, its body cut at the first
    /// `|>` on its tail (see `collect_binary`); the operators and
    /// operands from that `|>` on are handed back to the pipeline.
    #[allow(clippy::type_complexity)]
    fn build_lambda_stage(
        &self,
        pairs: Pairs<Rule>,
        line: u32,
    ) -> Result<(Expr, Vec<(Rule, String)>, Vec<Expr>), ParseError> {
        let mut parameters = Vec::new();
        let mut lets = Vec::new();
        let mut return_type = None;
        let mut body = None;
        let mut spill = (Vec::new(), Vec::new());
        for pair in pairs {
            match pair.as_rule() {
                Rule::param_list => {
                    (parameters, lets) = self.build_param_list(pair.into_inner())?
                }
                Rule::type_annotation => {
                    return_type = Some(self.build_type_annotation(pair.into_inner())?)
                }
                Rule::block => body = Some(self.build_block(pair.into_inner())?),
                Rule::expr => {
                    let (expr, ops, operands) = self.build_expr_stage(pair)?;
                    body = Some(expr);
                    spill = (ops, operands);
                }
                _ => {}
            }
        }
        let body = body.ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing lambda body".to_string(),
        })?;
        Ok((
            Expr::Lambda {
                parameters,
                return_type,
                body: Box::new(Self::destructure_params(lets, body)),
                line: crate::ast::SrcLine(line),
            },
            spill.0,
            spill.1,
        ))
    }

    /// An expression ending a pipeline stage: built up to the first `|>`
    /// on its tail — its own operators, or the last branch of an `if` (or
    /// the body of a lambda) it ends with — and what follows that `|>`
    /// handed back.
    #[allow(clippy::type_complexity)]
    fn build_expr_stage(
        &self,
        expr: Pair<Rule>,
    ) -> Result<(Expr, Vec<(Rule, String)>, Vec<Expr>), ParseError> {
        let Some(binary) = expr
            .clone()
            .into_inner()
            .next()
            .filter(|p| p.as_rule() == Rule::binary_expr)
        else {
            return Ok((self.build_expr(expr.into_inner())?, Vec::new(), Vec::new()));
        };
        let mut children: Vec<Pair<Rule>> = binary.into_inner().collect();
        let mut operands = Vec::new();
        let mut operators = Vec::new();
        let mut spill_operands = Vec::new();
        let mut spill_ops = Vec::new();
        if let Some(at) = children.iter().position(|c| c.as_rule() == Rule::pipe_op) {
            let rest = children.split_off(at);
            self.collect_binary(children, &mut operands, &mut operators)?;
            self.collect_binary(rest, &mut spill_operands, &mut spill_ops)?;
            return Ok((
                Self::finish_binary(operands, operators)?,
                spill_ops,
                spill_operands,
            ));
        }
        let last = children.pop().expect("an operand");
        self.collect_binary(children, &mut operands, &mut operators)?;
        let tail = match last.as_rule() {
            Rule::unary_expr => Some(last.clone()),
            Rule::cmp_rhs => last
                .clone()
                .into_inner()
                .next()
                .filter(|p| p.as_rule() == Rule::unary_expr),
            _ => None,
        };
        let staged = match tail {
            Some(unary) => {
                if let Some(if_pair) = Self::bare_primary(&unary, Rule::if_expr) {
                    Some(self.build_if_stage(if_pair.into_inner())?)
                } else if let Some(lambda) = Self::bare_primary(&unary, Rule::lambda) {
                    let line = self.pair_line(&lambda);
                    Some(self.build_lambda_stage(lambda.into_inner(), line)?)
                } else {
                    None
                }
            }
            None => None,
        };
        match staged {
            Some((tail, ops, rest)) => {
                operands.push(tail);
                spill_ops = ops;
                spill_operands = rest;
            }
            None => self.collect_binary(vec![last], &mut operands, &mut operators)?,
        }
        Ok((
            Self::finish_binary(operands, operators)?,
            spill_ops,
            spill_operands,
        ))
    }

    /// `build_if_expr` for an `if` ending a pipeline stage: its last
    /// branch is built with `build_expr_stage`.
    #[allow(clippy::type_complexity)]
    fn build_if_stage(
        &self,
        pairs: Pairs<Rule>,
    ) -> Result<(Expr, Vec<(Rule, String)>, Vec<Expr>), ParseError> {
        let parts: Vec<Pair<Rule>> = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).collect();
        if parts.len() < 2 {
            let pairs_text: String = parts.iter().map(|p| p.as_str()).collect();
            return Err(ParseError::InvalidSyntax {
                message: format!("Incomplete if expression: {pairs_text}"),
            });
        }
        let mut parts = parts.into_iter();
        let condition = self.build_expr(parts.next().expect("condition").into_inner())?;
        let then_pair = parts.next().expect("then branch");
        let else_pair = parts.next();
        let mut spill = (Vec::new(), Vec::new());
        let then_branch = match (then_pair.as_rule(), &else_pair) {
            (Rule::expr, None) => {
                let (e, ops, operands) = self.build_expr_stage(then_pair)?;
                spill = (ops, operands);
                e
            }
            (Rule::expr, Some(_)) => self.build_expr(then_pair.into_inner())?,
            _ => self.build_block(then_pair.into_inner())?,
        };
        let else_branch = match else_pair {
            None => None,
            Some(pair) => Some(Box::new(match pair.as_rule() {
                Rule::if_expr => {
                    let (e, ops, operands) = self.build_if_stage(pair.into_inner())?;
                    spill = (ops, operands);
                    e
                }
                Rule::expr => {
                    let (e, ops, operands) = self.build_expr_stage(pair)?;
                    spill = (ops, operands);
                    e
                }
                _ => self.build_block(pair.into_inner())?,
            })),
        };
        Ok((
            Expr::If {
                condition: Box::new(condition),
                then_branch: Box::new(then_branch),
                else_branch,
            },
            spill.0,
            spill.1,
        ))
    }

    /// An operator's level on the ladder, loosest first. The bitwise
    /// operators take Rust's order: `|` < `^` < `&` < shifts < `+ -`, all
    /// above the comparisons (and above `??`, `|>` and the ranges, as
    /// Rust puts them above `..`).
    fn precedence(rule: Rule, text: &str) -> u8 {
        match rule {
            Rule::or_op => 1,
            Rule::and_op => 2,
            Rule::comp_op => 3,
            Rule::coalesce_op => 4,
            Rule::pipe_op => 5,
            Rule::range_op => 6,
            Rule::bitwise_op => match text {
                "|" => 7,
                "^" => 8,
                "&" => 9,
                _ => 10, // << >>
            },
            Rule::add_op => 11,
            _ => 12, // mul_op
        }
    }

    /// Extend `left` with every operator at `min` or tighter. All levels
    /// associate to the left; a range does not associate at all.
    fn climb(
        mut left: Expr,
        operands: &mut std::vec::IntoIter<Expr>,
        operators: &mut std::iter::Peekable<std::vec::IntoIter<(Rule, String)>>,
        min: u8,
    ) -> Result<Expr, ParseError> {
        while let Some((rule, text)) = operators.peek() {
            let level = Self::precedence(*rule, text);
            if level < min {
                break;
            }
            let (rule, text) = operators.next().expect("peeked");
            let next = operands.next().ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing right operand in binary expression".to_string(),
            })?;
            let right = Self::climb(next, operands, operators, level + 1)?;
            // `a == b == c`, `a < b < c`: comparisons do not chain.
            if rule == Rule::comp_op
                && let Some((Rule::comp_op, then)) = operators.peek()
            {
                return Err(ParseError::InvalidSyntax {
                    message: format!(
                        "comparisons do not chain: `{}` follows `{}` — join two \
                         comparisons with `&&` (`a < b && b < c`), or parenthesize \
                         the one compared first",
                        then, text
                    ),
                });
            }
            let joined = match (left.span(), right.span()) {
                (Some((a, _)), Some((_, b))) => Some((a, b)),
                _ => None,
            };
            left = match rule {
                Rule::pipe_op => Expr::Pipeline {
                    left: Box::new(left),
                    right: Box::new(right),
                },
                Rule::range_op => {
                    // `a..b..c`: the ladder's range rule took one `..`.
                    if matches!(operators.peek(), Some((Rule::range_op, _))) {
                        return Err(ParseError::InvalidSyntax {
                            message: "a range's bound cannot itself be a range: parenthesize \
                                      the one that is meant"
                                .to_string(),
                        });
                    }
                    Expr::Range {
                        start: Box::new(left),
                        end: Box::new(right),
                        inclusive: text == "..=",
                    }
                }
                Rule::matmul_op => Expr::Call {
                    callee: Box::new(Expr::Identifier(MATMUL_BUILTIN.to_string())),
                    arguments: vec![Argument::Positional(left), Argument::Positional(right)],
                },
                Rule::bitwise_op => Expr::BitwiseOp {
                    left: Box::new(left),
                    op: match text.as_str() {
                        "&" => BitwiseOp::And,
                        "|" => BitwiseOp::Or,
                        "^" => BitwiseOp::Xor,
                        "<<" => BitwiseOp::Shl,
                        _ => BitwiseOp::Shr,
                    },
                    right: Box::new(right),
                },
                _ => Expr::BinaryOp {
                    left: Box::new(left),
                    op: match text.as_str() {
                        "||" => BinaryOp::Or,
                        "&&" => BinaryOp::And,
                        "??" => BinaryOp::Coalesce,
                        "==" => BinaryOp::Equal,
                        "!=" => BinaryOp::NotEqual,
                        "<" => BinaryOp::LessThan,
                        "<=" => BinaryOp::LessThanEqual,
                        ">" => BinaryOp::GreaterThan,
                        ">=" => BinaryOp::GreaterThanEqual,
                        "+" => BinaryOp::Add,
                        "-" => BinaryOp::Subtract,
                        "*" => BinaryOp::Multiply,
                        "/" => BinaryOp::Divide,
                        _ => BinaryOp::Modulo,
                    },
                    right: Box::new(right),
                },
            };
            // A spans parse: the operation covers its operands.
            if let Some((start, end)) = joined {
                left = Expr::At {
                    start,
                    end,
                    expr: Box::new(left),
                };
            }
        }
        Ok(left)
    }

    fn build_call_expr(&self, mut pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let first_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing primary expression in call expression".to_string(),
        })?;
        let start = first_pair.as_span().start();
        let mut last_end = first_pair.as_span().end();
        let mut expr = self.build_primary(first_pair.into_inner())?;

        // Process all operations in sequence
        let mut pending_args = Vec::new();

        for pair in pairs {
            let pair_end = pair.as_span().end();
            let step = pair.as_rule() != Rule::primary;
            last_end = pair_end;
            match pair.as_rule() {
                Rule::primary => {
                    // Space-separated argument - collect for function call
                    let arg = self.build_primary(pair.into_inner())?;
                    pending_args.push(Argument::Positional(arg));
                }
                Rule::function_call => {
                    // Special case: Check if this is Ok(...) or Err(...) pattern
                    if let Expr::Identifier(name) = expr.bare()
                        && (name == "Ok" || name == "Err")
                        && pending_args.is_empty()
                    {
                        // This is a result expression, not a function call
                        let args = if let Some(arg_list_pair) = pair.into_inner().next() {
                            self.build_arg_list(arg_list_pair.into_inner())?
                        } else {
                            Vec::new()
                        };
                        if args.len() == 1 {
                            let arg = args.into_iter().next().ok_or_else(|| {
                                ParseError::InvalidSyntax {
                                    message: format!("{} expression missing argument", name),
                                }
                            })?;
                            let inner = match arg {
                                Argument::Positional(e) => e,
                                Argument::Named { .. } => {
                                    return Err(ParseError::InvalidSyntax {
                                        message: format!(
                                            "{} expressions cannot use named arguments",
                                            name
                                        ),
                                    });
                                }
                            };
                            // Keep looping so trailing postfix operations
                            // (`?`, `.field`, indexing) still apply —
                            // returning here silently dropped them
                            expr = match name.as_str() {
                                "Ok" => Expr::ResultOk(Box::new(inner)),
                                "Err" => Expr::ResultErr(Box::new(inner)),
                                _ => unreachable!(),
                            };
                            continue;
                        } else {
                            return Err(ParseError::InvalidSyntax {
                                message: format!(
                                    "{} expressions must have exactly one argument",
                                    name
                                ),
                            });
                        }
                    }

                    // Parenthesized arguments - create function call immediately
                    if !pending_args.is_empty() {
                        expr = Expr::Call {
                            callee: Box::new(expr),
                            arguments: pending_args,
                        };
                        pending_args = Vec::new();
                    }

                    // Parse arguments (if any)
                    let args = if let Some(arg_list_pair) = pair.into_inner().next() {
                        self.build_arg_list(arg_list_pair.into_inner())?
                    } else {
                        Vec::new()
                    };
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        arguments: args,
                    };
                }
                Rule::arg_list => {
                    // This shouldn't happen anymore with the new grammar, but keep for compatibility
                    let args = self.build_arg_list(pair.into_inner())?;
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        arguments: args,
                    };
                }
                Rule::identifier | Rule::member_name => {
                    // Field access - create field access immediately
                    if !pending_args.is_empty() {
                        expr = Expr::Call {
                            callee: Box::new(expr),
                            arguments: pending_args,
                        };
                        pending_args = Vec::new();
                    }
                    let field_name = pair.as_str().to_string();
                    expr = Expr::FieldAccess {
                        object: Box::new(expr),
                        field: field_name,
                    };
                }
                Rule::expr => {
                    // Bracket indexing - create index expression immediately
                    if !pending_args.is_empty() {
                        expr = Expr::Call {
                            callee: Box::new(expr),
                            arguments: pending_args,
                        };
                        pending_args = Vec::new();
                    }
                    let index_expr = self.build_expr(pair.into_inner())?;
                    expr = match index_expr {
                        // `xs[a..b]`, `xs[a..=b]`: a slice (OL-309).
                        Expr::Range {
                            start,
                            end,
                            inclusive,
                        } => Self::slice_call(expr, Some(*start), Some(*end), inclusive),
                        index_expr => Expr::Index {
                            object: Box::new(expr),
                            index: Box::new(index_expr),
                        },
                    };
                }
                Rule::slice_open => {
                    if !pending_args.is_empty() {
                        expr = Expr::Call {
                            callee: Box::new(expr),
                            arguments: pending_args,
                        };
                        pending_args = Vec::new();
                    }
                    let side = pair.into_inner().next().ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing slice bound".to_string(),
                    })?;
                    let upto = side.as_rule() == Rule::slice_upto;
                    let mut bound = None;
                    let mut inclusive = false;
                    for part in side.into_inner() {
                        match part.as_rule() {
                            Rule::range_op => inclusive = part.as_str() == "..=",
                            Rule::expr => bound = Some(self.build_expr(part.into_inner())?),
                            _ => {}
                        }
                    }
                    if !upto && inclusive {
                        return Err(ParseError::InvalidSyntax {
                            message: "`xs[a..=]` has no last element to include: write \
                                      `xs[a..]` for the rest from `a`"
                                .to_string(),
                        });
                    }
                    expr = if upto {
                        Self::slice_call(expr, None, bound, inclusive)
                    } else {
                        Self::slice_call(expr, bound, None, false)
                    };
                }
                Rule::postfix_op => {
                    // `r?.f` is reserved (it would read as optional
                    // chaining); `?` then a field is `(r?).f`.
                    let span = pair.as_span();
                    if span.get_input()[span.end()..].starts_with('.') {
                        return Err(ParseError::invalid_syntax_at(
                            "`?.` is reserved: write `(r?).f` to read a field of what `?` \
                             unwraps"
                                .to_string(),
                            PositionInfo::from_pair(&pair),
                        ));
                    }
                    // Postfix operator - create Try expression
                    if !pending_args.is_empty() {
                        expr = Expr::Call {
                            callee: Box::new(expr),
                            arguments: pending_args,
                        };
                        pending_args = Vec::new();
                    }

                    // Currently only ? is supported
                    if pair.as_str() == "?" {
                        expr = Expr::Try(Box::new(expr));
                    } else {
                        return Err(ParseError::InvalidSyntax {
                            message: format!("Unknown postfix operator: {}", pair.as_str()),
                        });
                    }
                }
                _ => {}
            }
            // A spans parse: each call, field and index covers the chain
            // so far.
            if step {
                expr = self.at(expr, start, pair_end);
            }
        }

        // Handle any remaining space-separated arguments
        if !pending_args.is_empty() {
            expr = Expr::Call {
                callee: Box::new(expr),
                arguments: pending_args,
            };
        }

        Ok(self.at(expr, start, last_end))
    }

    fn build_arg_list(&self, pairs: Pairs<Rule>) -> Result<Vec<Argument>, ParseError> {
        let mut args = Vec::new();
        for pair in pairs {
            match pair.as_rule() {
                Rule::argument => {
                    args.push(self.build_argument(pair.into_inner())?);
                }
                Rule::expr => {
                    // Legacy support for direct expressions
                    args.push(Argument::Positional(self.build_expr(pair.into_inner())?));
                }
                _ => {}
            }
        }
        Ok(args)
    }

    fn build_argument(&self, mut pairs: Pairs<Rule>) -> Result<Argument, ParseError> {
        let first_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Empty argument".to_string(),
        })?;

        match first_pair.as_rule() {
            Rule::named_arg => {
                let mut inner_pairs = first_pair.into_inner();
                let name = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing argument name".to_string(),
                    })?
                    .as_str()
                    .to_string();
                let value = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing argument value".to_string(),
                    })?;
                Ok(Argument::Named {
                    name,
                    value: self.build_expr(value.into_inner())?,
                })
            }
            Rule::positional_arg => {
                let expr_pair =
                    first_pair
                        .into_inner()
                        .next()
                        .ok_or_else(|| ParseError::InvalidSyntax {
                            message: "Missing positional argument expression".to_string(),
                        })?;
                Ok(Argument::Positional(
                    self.build_expr(expr_pair.into_inner())?,
                ))
            }
            _ => Err(ParseError::InvalidSyntax {
                message: format!("Invalid argument rule: {:?}", first_pair.as_rule()),
            }),
        }
    }

    fn build_primary(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        if !self.spans.get() {
            return self.build_primary_at(pairs);
        }
        let range = Self::pairs_range(&pairs);
        let e = self.build_primary_at(pairs)?;
        Ok(match range {
            Some((a, b)) => self.at(e, a, b),
            None => e,
        })
    }

    fn build_primary_at(&self, mut pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        // Check for unary expressions
        if let Some(first) = pairs.peek()
            && first.as_rule() == Rule::unary_op
        {
            return self.build_unary_expr(pairs);
        }
        // Fallback to existing logic
        let pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Empty primary expression".to_string(),
        })?;
        match pair.as_rule() {
            Rule::lambda => {
                let line = self.pair_line(&pair);
                self.build_lambda(pair.into_inner(), line)
            }
            Rule::spawn_expr => self.build_spawn_expr(pair.into_inner()),
            Rule::match_expr => self.build_match_expr(pair.into_inner()),
            Rule::if_expr => self.build_if_expr(pair.into_inner()),
            Rule::struct_literal => self.build_struct_literal(pair.into_inner()),
            Rule::anonymous_object => self.build_anonymous_object(pair.into_inner()),
            Rule::map_literal => self.build_map_literal(pair.into_inner()),
            Rule::literal => self.build_literal(pair.into_inner()),
            Rule::identifier => Ok(Expr::Identifier(pair.as_str().to_string())),
            Rule::macro_call => {
                self.saw_macro_call.set(true);
                let span = (pair.as_span().start(), pair.as_span().end());
                let line = self.line_col(pair.as_span().start_pos()).0 as u32;
                let mut inner = pair.into_inner();
                let name = inner
                    .next()
                    .map(|p| p.as_str().to_string())
                    .unwrap_or_default();
                // The single arg_list child, if present; each argument is
                // carried as its source text (already validated by this
                // parse — the total-parse law).
                let args_src = inner
                    .flat_map(|p| p.into_inner())
                    .map(|a| a.as_str().trim().to_string())
                    .collect();
                Ok(Expr::MacroCall {
                    name,
                    args_src,
                    span,
                    line,
                })
            }
            Rule::block => self.build_block(pair.into_inner()),
            Rule::paren_expr => self.build_paren_expr(pair.into_inner()),
            Rule::expr => self.build_expr(pair.into_inner()),
            _ => Err(ParseError::InvalidSyntax {
                message: format!("Invalid primary rule: {:?}", pair.as_rule()),
            }),
        }
    }

    /// Build a parenthesized expression: a single inner expression is a
    /// grouping (unwrapped to that expression), two or more comma-separated
    /// expressions form a tuple. Grouping and tuples share one grammar rule so
    /// the inner expression list is parsed exactly once — see `paren_expr` in
    /// grammar.pest for why two separate `(`-prefixed alternatives caused
    /// exponential backtracking on nested parentheses.
    fn build_paren_expr(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let mut items = Vec::new();
        for p in pairs {
            if p.as_rule() == Rule::expr {
                items.push(self.build_expr(p.into_inner())?);
            }
        }
        if items.len() == 1 {
            Ok(items.into_iter().next().unwrap())
        } else {
            Ok(Expr::Tuple(items.into()))
        }
    }

    fn build_unary_expr(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let mut operators = Vec::new();
        let mut call_expr_pair = None;

        // Collect all unary operators first
        for pair in pairs {
            match pair.as_rule() {
                Rule::unary_op => {
                    let op = match pair.as_str() {
                        "-" => UnaryOp::Negate,
                        "!" => UnaryOp::Not,
                        _ => {
                            return Err(ParseError::InvalidSyntax {
                                message: format!("Unknown unary operator: {}", pair.as_str()),
                            });
                        }
                    };
                    operators.push(op);
                }
                Rule::call_expr => {
                    call_expr_pair = Some(pair);
                    break;
                }
                _ => {}
            }
        }

        let outer = self.chain_deeper(operators.len(), call_expr_pair.as_ref())?;
        let built = self.finish_unary(operators, call_expr_pair);
        self.expr_depth.set(outer);
        built
    }

    fn finish_unary(
        &self,
        operators: Vec<UnaryOp>,
        call_expr_pair: Option<Pair<Rule>>,
    ) -> Result<Expr, ParseError> {
        // `-9223372036854775808`: the smallest Int is written as the
        // negation of a literal one past the largest, which alone does
        // not fit; the pair is read as the one literal it spells.
        if operators.last() == Some(&UnaryOp::Negate)
            && let Some(pair) = &call_expr_pair
            && pair.as_str().replace('_', "") == "9223372036854775808"
        {
            let mut result = Expr::Integer(i64::MIN);
            for op in operators.into_iter().rev().skip(1) {
                result = Expr::UnaryOp {
                    op,
                    operand: Box::new(result),
                };
            }
            return Ok(result);
        }

        // Parse the base expression
        let base_expr = if let Some(pair) = call_expr_pair {
            self.build_call_expr(pair.into_inner())?
        } else {
            return Err(ParseError::InvalidSyntax {
                message: "Missing call expression in unary expression".to_string(),
            });
        };

        // Apply unary operators from right to left
        let mut result = base_expr;
        for op in operators.into_iter().rev() {
            result = Expr::UnaryOp {
                op,
                operand: Box::new(result),
            };
        }

        Ok(result)
    }

    fn build_lambda(&self, mut pairs: Pairs<Rule>, line: u32) -> Result<Expr, ParseError> {
        let mut parameters = Vec::new();
        let mut lets = Vec::new();
        let mut return_type = None;
        let mut body = None;

        // The param list is optional (`() => 3` has none), so the first pair
        // may already be the body — treat every pair uniformly rather than
        // special-casing the first and silently discarding it
        for pair in pairs.by_ref() {
            match pair.as_rule() {
                Rule::param_list => {
                    (parameters, lets) = self.build_param_list(pair.into_inner())?;
                }
                Rule::type_annotation => {
                    return_type = Some(self.build_type_annotation(pair.into_inner())?);
                }
                Rule::block => {
                    body = Some(self.build_block(pair.into_inner())?);
                }
                Rule::expr => {
                    body = Some(self.build_expr(pair.into_inner())?);
                }
                _ => {}
            }
        }

        let body_expr = body.ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing lambda body".to_string(),
        })?;

        Ok(Expr::Lambda {
            parameters,
            return_type,
            body: Box::new(Self::destructure_params(lets, body_expr)),
            line: crate::ast::SrcLine(line),
        })
    }

    fn build_spawn_expr(&self, mut pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        // The keyword is its own pair now (bounded so `spawn_cost` is a
        // name, not a spawn); the spawned call follows it.
        let expr = pairs
            .find(|p| p.as_rule() == Rule::call_expr)
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing expression in spawn".to_string(),
            })?;

        let spawned_expr = self.build_call_expr(expr.into_inner())?;

        Ok(Expr::Spawn(Box::new(spawned_expr)))
    }

    /// A parameter list's parameters, and a `let` for each one written
    /// as a pattern (`((i, w)) => …`): the parameter takes the pattern's
    /// own text as its name — never a name a program can write, so it
    /// shadows nothing — and the `let` destructures it at the top of the
    /// body (`destructure_params`). Every tier then runs the pattern as
    /// the `let` it is.
    fn build_param_list(
        &self,
        pairs: Pairs<Rule>,
    ) -> Result<(Vec<Parameter>, Vec<Statement>), ParseError> {
        let mut params = Vec::new();
        let mut lets = Vec::new();

        for pair in pairs {
            if pair.as_rule() == Rule::parameter {
                let (param, destructure) = self.build_parameter(pair.into_inner())?;
                params.push(param);
                lets.extend(destructure);
            }
        }

        Ok((params, lets))
    }

    /// A body that first binds its pattern parameters (`build_param_list`).
    fn destructure_params(lets: Vec<Statement>, body: Expr) -> Expr {
        if lets.is_empty() {
            return body;
        }
        let mut statements = lets;
        match body.into_bare() {
            Expr::Block(inner) => statements.extend(inner),
            other => statements.push(Statement::Expression(other)),
        }
        Expr::Block(statements)
    }

    fn build_parameter(
        &self,
        mut pairs: Pairs<Rule>,
    ) -> Result<(Parameter, Option<Statement>), ParseError> {
        let first = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing parameter name".to_string(),
        })?;
        let mut destructure = None;
        let name = if first.as_rule() == Rule::param_pattern {
            let (line, column) = self.line_col(first.as_span().start_pos());
            let name = first
                .as_str()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let inner = first
                .into_inner()
                .next()
                .ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing parameter pattern".to_string(),
                })?;
            let pattern = self.build_base_pattern(inner)?;
            destructure = Some(Statement::Located {
                line: line as u32,
                column: column as u32,
                stmt: Box::new(Statement::LetDecl(LetDecl {
                    pattern,
                    type_annotation: None,
                    value: Some(Expr::Identifier(name.clone())),
                    name_span: Some((line as u32, column as u32)),
                    mutable: false,
                })),
            });
            name
        } else {
            first.as_str().to_string()
        };

        let mut type_annotation = None;
        let mut default_value = None;

        // Parse optional type annotation and default value
        for pair in pairs {
            match pair.as_rule() {
                Rule::type_annotation => {
                    type_annotation = Some(self.build_type_annotation(pair.into_inner())?);
                }
                Rule::expr => {
                    default_value = Some(self.build_expr(pair.into_inner())?);
                }
                _ => {}
            }
        }

        Ok((
            Parameter {
                name,
                type_annotation,
                default_value,
            },
            destructure,
        ))
    }

    fn build_type_annotation(&self, mut pairs: Pairs<Rule>) -> Result<TypeAnnotation, ParseError> {
        let pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Empty type annotation".to_string(),
        })?;

        match pair.as_rule() {
            Rule::union_type => {
                let inner = pair.into_inner();
                let mut types = Vec::new();
                for type_pair in inner {
                    types.push(self.build_type_annotation(type_pair.into_inner())?);
                }
                Ok(TypeAnnotation::Union { types })
            }
            Rule::intersection_type => {
                let inner = pair.into_inner();
                let mut types = Vec::new();
                for type_pair in inner {
                    types.push(self.build_type_annotation(type_pair.into_inner())?);
                }
                Ok(TypeAnnotation::Intersection { types })
            }
            Rule::literal_type => {
                let inner = pair
                    .into_inner()
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Empty literal type".to_string(),
                    })?;
                let value = match inner.as_rule() {
                    Rule::string => crate::ast::Value::String(std::sync::Arc::new(
                        self.unquote_string(inner.as_str())?,
                    )),
                    Rule::integer => {
                        let v = inner.as_str().parse::<i64>().map_err(|_| {
                            ParseError::InvalidSyntax {
                                message: "Invalid integer in literal type".to_string(),
                            }
                        })?;
                        crate::ast::Value::Integer(v)
                    }
                    Rule::boolean => {
                        let v = inner.as_str().parse::<bool>().map_err(|_| {
                            ParseError::InvalidSyntax {
                                message: "Invalid boolean in literal type".to_string(),
                            }
                        })?;
                        crate::ast::Value::Boolean(v)
                    }
                    _ => {
                        return Err(ParseError::InvalidSyntax {
                            message: format!("Invalid literal type: {:?}", inner.as_rule()),
                        });
                    }
                };
                Ok(TypeAnnotation::Literal {
                    value: Box::new(value),
                })
            }
            Rule::basic_type => match pair.as_str() {
                "Int" => Ok(TypeAnnotation::Int),
                "Float" => Ok(TypeAnnotation::Float),
                "String" => Ok(TypeAnnotation::String),
                "Bool" => Ok(TypeAnnotation::Bool),
                "Map" => Ok(TypeAnnotation::Custom("Map".to_string())), // Fallback for standalone Map
                _ => Err(ParseError::InvalidSyntax {
                    message: format!("Unknown basic type: {}", pair.as_str()),
                }),
            },
            Rule::map_type => {
                let mut inner_pairs = pair.into_inner();
                // Skip "Map" literal
                inner_pairs.next();

                let key_type = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing key type for Map".to_string(),
                    })?;
                let key_annotation = self.build_type_annotation(key_type.into_inner())?;

                let value_type = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing value type for Map".to_string(),
                    })?;
                let value_annotation = self.build_type_annotation(value_type.into_inner())?;

                Ok(TypeAnnotation::Map {
                    key_type: Box::new(key_annotation),
                    value_type: Box::new(value_annotation),
                })
            }
            Rule::unit_type => Ok(TypeAnnotation::Unit),
            Rule::custom_type => Ok(TypeAnnotation::Custom(pair.as_str().to_string())),
            Rule::generic_type => {
                let mut inner_pairs = pair.into_inner();

                let base_type = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing base type for generic type".to_string(),
                    })?
                    .as_str()
                    .to_string();

                // Parse type arguments
                let mut type_args = Vec::new();
                for arg_pair in inner_pairs {
                    if arg_pair.as_rule() == Rule::type_annotation {
                        type_args.push(self.build_type_annotation(arg_pair.into_inner())?);
                    }
                }

                Ok(TypeAnnotation::Generic {
                    base_type,
                    type_args,
                })
            }
            Rule::result_type => {
                let mut inner_pairs = pair.into_inner();

                let ok_type = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing ok type for Result".to_string(),
                    })?;
                let ok_annotation = self.build_type_annotation(ok_type.into_inner())?;

                let err_type = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing error type for Result".to_string(),
                    })?;
                let err_annotation = self.build_type_annotation(err_type.into_inner())?;

                Ok(TypeAnnotation::Result {
                    ok_type: Box::new(ok_annotation),
                    err_type: Box::new(err_annotation),
                })
            }
            Rule::list_type => {
                let mut inner_pairs = pair.into_inner();
                let inner_type = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing inner type for list".to_string(),
                    })?;
                let inner_annotation = self.build_type_annotation(inner_type.into_inner())?;
                Ok(TypeAnnotation::List(Box::new(inner_annotation)))
            }
            Rule::tuple_type => {
                let inner_pairs = pair.into_inner();
                let mut types = Vec::new();

                // Parse all type annotations in the tuple
                for type_pair in inner_pairs {
                    if type_pair.as_rule() == Rule::type_annotation {
                        types.push(self.build_type_annotation(type_pair.into_inner())?);
                    }
                }

                if types.len() < 2 {
                    return Err(ParseError::InvalidSyntax {
                        message: "Tuple type must have at least 2 elements".to_string(),
                    });
                }

                Ok(TypeAnnotation::Tuple(types))
            }
            Rule::function_type => {
                // `(A, B) -> R`: the grammar gives every parameter's type and
                // then the return type, all at one level. `() -> R` has no
                // parameter types (OL-515: the first two were read as one
                // parameter and the return type, and `()` as no return type).
                let mut types = pair
                    .into_inner()
                    .filter(|p| p.as_rule() == Rule::type_annotation)
                    .map(|p| self.build_type_annotation(p.into_inner()))
                    .collect::<Result<Vec<_>, _>>()?;
                let return_annotation = types.pop().ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing return type in function type".to_string(),
                })?;

                Ok(TypeAnnotation::Function {
                    params: types,
                    return_type: Box::new(return_annotation),
                })
            }
            Rule::anonymous_struct_type => {
                let fields = if let Some(field_list) = pair.into_inner().next() {
                    self.build_struct_field_list(field_list.into_inner())?
                } else {
                    Vec::new()
                };
                Ok(TypeAnnotation::Record { fields })
            }
            _ => Err(ParseError::InvalidSyntax {
                message: format!("Invalid type annotation rule: {:?}", pair.as_rule()),
            }),
        }
    }

    fn build_match_expr(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let value = if let Some(pair) = pairs.next() {
            if pair.as_rule() == Rule::expr {
                self.build_expr(pair.into_inner())?
            } else {
                return Err(ParseError::InvalidSyntax {
                    message: "Missing match value".to_string(),
                });
            }
        } else {
            return Err(ParseError::InvalidSyntax {
                message: "Missing match value".to_string(),
            });
        };

        let mut arms = Vec::new();
        for pair in pairs {
            if pair.as_rule() == Rule::match_arm {
                arms.push(self.build_match_arm(pair.into_inner())?);
            }
        }

        Ok(Expr::Match {
            value: Box::new(value),
            arms,
        })
    }

    fn build_match_arm(&self, pairs: Pairs<Rule>) -> Result<MatchArm, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let pattern = if let Some(pair) = pairs.next() {
            self.build_pattern(pair.into_inner())?
        } else {
            return Err(ParseError::InvalidSyntax {
                message: "Missing pattern in match arm".to_string(),
            });
        };

        let mut guard = None;
        let mut expression = None;

        // Check for optional guard clause and main expression
        while let Some(pair) = pairs.next() {
            if pair.as_rule() == Rule::expr {
                if guard.is_none() && pairs.peek().is_some() {
                    // This is a guard expression (there's another expr following)
                    guard = Some(Box::new(self.build_expr(pair.into_inner())?));
                } else {
                    // This is the main expression
                    expression = Some(self.build_expr(pair.into_inner())?);
                    break;
                }
            }
        }

        let expression = expression.ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing expression in match arm".to_string(),
        })?;

        Ok(MatchArm {
            pattern,
            guard,
            expression,
        })
    }

    fn build_pattern(&self, mut pairs: Pairs<Rule>) -> Result<Pattern, ParseError> {
        let pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Empty pattern".to_string(),
        })?;

        match pair.as_rule() {
            Rule::range_pattern => {
                let pattern_str = pair.as_str();
                let mut inner = pair.into_inner();
                let start_pair = inner.next().ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing start in range pattern".to_string(),
                })?;
                let operator_pair = inner.next().ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing operator in range pattern".to_string(),
                })?;
                let end_pair = inner.next().ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing end in range pattern".to_string(),
                })?;

                let inclusive = operator_pair.as_str() == "..=";

                // Handle both integer and char patterns
                let start_pattern =
                    match start_pair.as_rule() {
                        Rule::integer => {
                            let value = start_pair.as_str().parse::<i64>().map_err(|_| {
                                ParseError::InvalidSyntax {
                                    message: "Invalid integer in range pattern".to_string(),
                                }
                            })?;
                            Pattern::Literal(crate::ast::Value::Integer(value))
                        }
                        Rule::char_literal => {
                            let char_str = start_pair.as_str().trim_matches('\'');
                            let value = char_str.chars().next().ok_or_else(|| {
                                ParseError::InvalidSyntax {
                                    message: "Invalid character in range pattern".to_string(),
                                }
                            })?;
                            Pattern::Literal(crate::ast::Value::String(value.to_string().into()))
                        }
                        _ => {
                            return Err(ParseError::InvalidSyntax {
                                message: format!(
                                    "Invalid start type in range pattern '{}': {:?}",
                                    pattern_str,
                                    start_pair.as_rule()
                                ),
                            });
                        }
                    };

                let end_pattern =
                    match end_pair.as_rule() {
                        Rule::integer => {
                            let value = end_pair.as_str().parse::<i64>().map_err(|_| {
                                ParseError::InvalidSyntax {
                                    message: "Invalid integer in range pattern".to_string(),
                                }
                            })?;
                            Pattern::Literal(crate::ast::Value::Integer(value))
                        }
                        Rule::char_literal => {
                            let char_str = end_pair.as_str().trim_matches('\'');
                            let value = char_str.chars().next().ok_or_else(|| {
                                ParseError::InvalidSyntax {
                                    message: "Invalid character in range pattern".to_string(),
                                }
                            })?;
                            Pattern::Literal(crate::ast::Value::String(value.to_string().into()))
                        }
                        _ => {
                            return Err(ParseError::InvalidSyntax {
                                message: format!(
                                    "Invalid end type in range pattern '{}': {:?}",
                                    pattern_str,
                                    end_pair.as_rule()
                                ),
                            });
                        }
                    };

                Ok(Pattern::Range {
                    start: Box::new(start_pattern),
                    end: Box::new(end_pattern),
                    inclusive,
                })
            }
            Rule::or_pattern => {
                let mut inner = pair.into_inner();
                let first = inner.next().ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Empty or-pattern".to_string(),
                })?;
                let first_pattern = self.build_base_pattern(first)?;

                let mut alternatives = vec![first_pattern];
                for alt_pair in inner {
                    alternatives.push(self.build_base_pattern(alt_pair)?);
                }

                if alternatives.len() == 1 {
                    // Safe unwrap since we verified len() == 1
                    alternatives
                        .into_iter()
                        .next()
                        .ok_or_else(|| ParseError::InvalidSyntax {
                            message: "Internal error: expected one alternative in or-pattern"
                                .to_string(),
                        })
                } else {
                    Ok(Pattern::Or { alternatives })
                }
            }
            Rule::result_pattern => {
                // Handle Ok(...) and Err(...) patterns
                let full_str = pair.as_str(); // Get string before moving
                let inner_pairs = pair.into_inner();

                // The children hold the inner pattern and, sometimes, the
                // `Ok`/`Err` token; failing that, the variant is read from
                // the pattern's own text.
                let pairs_vec: Vec<_> = inner_pairs.collect();

                let mut variant = None;
                let mut inner_pattern = None;

                for p in pairs_vec.iter() {
                    match p.as_rule() {
                        Rule::pattern => {
                            inner_pattern = Some(self.build_pattern(p.clone().into_inner())?);
                        }
                        _ => {
                            // a literal token: `Ok` or `Err`
                            let token_str = p.as_str();
                            if token_str == "Ok" {
                                variant = Some("Ok");
                            } else if token_str == "Err" {
                                variant = Some("Err");
                            }
                        }
                    }
                }

                // no token: read the variant from the source text
                if variant.is_none() {
                    if full_str.starts_with("Ok(") {
                        variant = Some("Ok");
                    } else if full_str.starts_with("Err(") {
                        variant = Some("Err");
                    }
                }

                let variant = variant.ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Could not determine result pattern variant (Ok or Err)".to_string(),
                })?;

                let inner_pattern = inner_pattern.ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing inner pattern in result pattern".to_string(),
                })?;

                match variant {
                    "Ok" => Ok(Pattern::Ok(Box::new(inner_pattern))),
                    "Err" => Ok(Pattern::Err(Box::new(inner_pattern))),
                    _ => unreachable!(),
                }
            }
            Rule::identifier => {
                let name = pair.as_str().to_string();
                Ok(Pattern::Identifier(name))
            }
            Rule::pattern_wildcard => Ok(Pattern::Wildcard),
            // `()` as a pattern: the Unit value, matched literally.
            Rule::unit => Ok(Pattern::Literal(crate::ast::Value::Unit)),
            Rule::integer => {
                let value =
                    pair.as_str()
                        .parse::<i64>()
                        .map_err(|_| ParseError::InvalidSyntax {
                            message: "Invalid integer in pattern".to_string(),
                        })?;
                Ok(Pattern::Literal(crate::ast::Value::Integer(value)))
            }
            Rule::string => {
                let value = self.unquote_string(pair.as_str())?;
                Ok(Pattern::Literal(crate::ast::Value::String(value.into())))
            }
            Rule::boolean => {
                let value =
                    pair.as_str()
                        .parse::<bool>()
                        .map_err(|_| ParseError::InvalidSyntax {
                            message: "Invalid boolean in pattern".to_string(),
                        })?;
                Ok(Pattern::Literal(crate::ast::Value::Boolean(value)))
            }
            Rule::rest_pattern => {
                let mut inner = pair.into_inner();
                let identifier = inner.next().ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing identifier in rest pattern".to_string(),
                })?;
                Ok(Pattern::Rest(identifier.as_str().to_string()))
            }
            Rule::tuple_pattern => {
                let mut patterns = Vec::new();
                for p in pair.into_inner() {
                    if p.as_rule() == Rule::pattern {
                        patterns.push(self.build_pattern(p.into_inner())?);
                    }
                }
                Ok(Pattern::Tuple(patterns))
            }
            Rule::list_pattern => {
                let mut patterns = Vec::new();
                let mut rest = None;

                for p in pair.into_inner() {
                    if p.as_rule() == Rule::list_pattern_inner {
                        for inner_p in p.into_inner() {
                            match inner_p.as_rule() {
                                Rule::pattern => {
                                    patterns.push(self.build_pattern(inner_p.into_inner())?);
                                }
                                Rule::rest_pattern => {
                                    let mut rest_inner = inner_p.into_inner();
                                    if let Some(identifier) = rest_inner.next() {
                                        rest = Some(identifier.as_str().to_string());
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }

                Ok(Pattern::List { patterns, rest })
            }
            Rule::enum_variant_pattern => {
                let mut inner_pairs = pair.into_inner();
                let variant_name = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing variant name in enum pattern".to_string(),
                    })?
                    .as_str()
                    .to_string();

                let mut patterns = Vec::new();
                for p in inner_pairs {
                    if p.as_rule() == Rule::pattern {
                        patterns.push(self.build_pattern(p.into_inner())?);
                    }
                }

                Ok(Pattern::EnumVariant {
                    variant_name,
                    patterns,
                })
            }
            Rule::struct_pattern => {
                let mut inner_pairs = pair.into_inner();
                let type_name = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing type name in struct pattern".to_string(),
                    })?
                    .as_str()
                    .to_string();

                let mut field_patterns = Vec::new();
                for field_pair in inner_pairs {
                    if field_pair.as_rule() == Rule::struct_pattern_fields {
                        for field_inner in field_pair.into_inner() {
                            if field_inner.as_rule() == Rule::struct_pattern_field {
                                let mut field_inner_pairs = field_inner.into_inner();
                                let field_name = field_inner_pairs
                                    .next()
                                    .ok_or_else(|| ParseError::InvalidSyntax {
                                        message: "Missing field name in struct pattern".to_string(),
                                    })?
                                    .as_str()
                                    .to_string();

                                if let Some(pattern_pair) = field_inner_pairs.next() {
                                    // Long form: field_name: pattern
                                    let field_pattern =
                                        self.build_pattern(pattern_pair.into_inner())?;
                                    field_patterns.push((field_name.clone(), field_pattern));
                                } else {
                                    // Shorthand: field_name (equivalent to field_name: field_name)
                                    field_patterns.push((
                                        field_name.clone(),
                                        Pattern::Identifier(field_name),
                                    ));
                                }
                            }
                        }
                    }
                }

                Ok(Pattern::Struct {
                    type_name,
                    field_patterns,
                })
            }
            Rule::anonymous_struct_pattern => {
                let mut field_patterns = Vec::new();
                for field_pair in pair.into_inner() {
                    if field_pair.as_rule() == Rule::struct_pattern_fields {
                        for field_inner in field_pair.into_inner() {
                            if field_inner.as_rule() == Rule::struct_pattern_field {
                                let mut field_inner_pairs = field_inner.into_inner();
                                let field_name = field_inner_pairs
                                    .next()
                                    .ok_or_else(|| ParseError::InvalidSyntax {
                                        message: "Missing field name in anonymous struct pattern"
                                            .to_string(),
                                    })?
                                    .as_str()
                                    .to_string();

                                if let Some(pattern_pair) = field_inner_pairs.next() {
                                    // Long form: field_name: pattern
                                    let field_pattern =
                                        self.build_pattern(pattern_pair.into_inner())?;
                                    field_patterns.push((field_name.clone(), field_pattern));
                                } else {
                                    // Shorthand: field_name (equivalent to field_name: field_name)
                                    field_patterns.push((
                                        field_name.clone(),
                                        Pattern::Identifier(field_name),
                                    ));
                                }
                            }
                        }
                    }
                }

                Ok(Pattern::AnonymousStruct { field_patterns })
            }
            Rule::base_pattern => {
                // Handle base_pattern by recursing into its inner content
                let inner = pair
                    .into_inner()
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Empty base pattern".to_string(),
                    })?;
                self.build_base_pattern(inner)
            }
            _ => Err(ParseError::InvalidSyntax {
                message: format!("Invalid pattern rule: {:?}", pair.as_rule()),
            }),
        }
    }

    fn build_base_pattern(&self, pair: Pair<Rule>) -> Result<Pattern, ParseError> {
        match pair.as_rule() {
            Rule::range_pattern => {
                let pattern_str = pair.as_str();
                let mut inner = pair.into_inner();
                let start_pair = inner.next().ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing start in range pattern".to_string(),
                })?;
                let operator_pair = inner.next().ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing operator in range pattern".to_string(),
                })?;
                let end_pair = inner.next().ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing end in range pattern".to_string(),
                })?;

                let inclusive = operator_pair.as_str() == "..=";

                // Handle both integer and char patterns
                let start_pattern =
                    match start_pair.as_rule() {
                        Rule::integer => {
                            let value = start_pair.as_str().parse::<i64>().map_err(|_| {
                                ParseError::InvalidSyntax {
                                    message: "Invalid integer in range pattern".to_string(),
                                }
                            })?;
                            Pattern::Literal(crate::ast::Value::Integer(value))
                        }
                        Rule::char_literal => {
                            let char_str = start_pair.as_str().trim_matches('\'');
                            let value = char_str.chars().next().ok_or_else(|| {
                                ParseError::InvalidSyntax {
                                    message: "Invalid character in range pattern".to_string(),
                                }
                            })?;
                            Pattern::Literal(crate::ast::Value::String(value.to_string().into()))
                        }
                        _ => {
                            return Err(ParseError::InvalidSyntax {
                                message: format!(
                                    "Invalid start type in range pattern '{}': {:?}",
                                    pattern_str,
                                    start_pair.as_rule()
                                ),
                            });
                        }
                    };

                let end_pattern =
                    match end_pair.as_rule() {
                        Rule::integer => {
                            let value = end_pair.as_str().parse::<i64>().map_err(|_| {
                                ParseError::InvalidSyntax {
                                    message: "Invalid integer in range pattern".to_string(),
                                }
                            })?;
                            Pattern::Literal(crate::ast::Value::Integer(value))
                        }
                        Rule::char_literal => {
                            let char_str = end_pair.as_str().trim_matches('\'');
                            let value = char_str.chars().next().ok_or_else(|| {
                                ParseError::InvalidSyntax {
                                    message: "Invalid character in range pattern".to_string(),
                                }
                            })?;
                            Pattern::Literal(crate::ast::Value::String(value.to_string().into()))
                        }
                        _ => {
                            return Err(ParseError::InvalidSyntax {
                                message: format!(
                                    "Invalid end type in range pattern '{}': {:?}",
                                    pattern_str,
                                    end_pair.as_rule()
                                ),
                            });
                        }
                    };

                Ok(Pattern::Range {
                    start: Box::new(start_pattern),
                    end: Box::new(end_pattern),
                    inclusive,
                })
            }
            Rule::or_pattern => {
                let mut inner = pair.into_inner();
                let first = inner.next().ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Empty or-pattern".to_string(),
                })?;
                let first_pattern = self.build_base_pattern(first)?;

                let mut alternatives = vec![first_pattern];
                for alt_pair in inner {
                    alternatives.push(self.build_base_pattern(alt_pair)?);
                }

                if alternatives.len() == 1 {
                    // Safe unwrap since we verified len() == 1
                    alternatives
                        .into_iter()
                        .next()
                        .ok_or_else(|| ParseError::InvalidSyntax {
                            message: "Internal error: expected one alternative in or-pattern"
                                .to_string(),
                        })
                } else {
                    Ok(Pattern::Or { alternatives })
                }
            }
            Rule::result_pattern => {
                // Handle Ok(...) and Err(...) patterns
                let full_str = pair.as_str(); // Get string before moving
                let inner_pairs = pair.into_inner();

                // The children hold the inner pattern and, sometimes, the
                // `Ok`/`Err` token; failing that, the variant is read from
                // the pattern's own text.
                let pairs_vec: Vec<_> = inner_pairs.collect();

                let mut variant = None;
                let mut inner_pattern = None;

                for p in pairs_vec.iter() {
                    match p.as_rule() {
                        Rule::pattern => {
                            inner_pattern = Some(self.build_pattern(p.clone().into_inner())?);
                        }
                        _ => {
                            // a literal token: `Ok` or `Err`
                            let token_str = p.as_str();
                            if token_str == "Ok" {
                                variant = Some("Ok");
                            } else if token_str == "Err" {
                                variant = Some("Err");
                            }
                        }
                    }
                }

                // no token: read the variant from the source text
                if variant.is_none() {
                    if full_str.starts_with("Ok(") {
                        variant = Some("Ok");
                    } else if full_str.starts_with("Err(") {
                        variant = Some("Err");
                    }
                }

                let variant = variant.ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Could not determine result pattern variant (Ok or Err)".to_string(),
                })?;

                let inner_pattern = inner_pattern.ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing inner pattern in result pattern".to_string(),
                })?;

                match variant {
                    "Ok" => Ok(Pattern::Ok(Box::new(inner_pattern))),
                    "Err" => Ok(Pattern::Err(Box::new(inner_pattern))),
                    _ => unreachable!(),
                }
            }
            Rule::identifier => {
                let name = pair.as_str().to_string();
                Ok(Pattern::Identifier(name))
            }
            Rule::pattern_wildcard => Ok(Pattern::Wildcard),
            // `()` as a pattern: the Unit value, matched literally.
            Rule::unit => Ok(Pattern::Literal(crate::ast::Value::Unit)),
            Rule::integer => {
                let value =
                    pair.as_str()
                        .parse::<i64>()
                        .map_err(|_| ParseError::InvalidSyntax {
                            message: "Invalid integer in pattern".to_string(),
                        })?;
                Ok(Pattern::Literal(crate::ast::Value::Integer(value)))
            }
            Rule::string => {
                let value = self.unquote_string(pair.as_str())?;
                Ok(Pattern::Literal(crate::ast::Value::String(value.into())))
            }
            Rule::boolean => {
                let value =
                    pair.as_str()
                        .parse::<bool>()
                        .map_err(|_| ParseError::InvalidSyntax {
                            message: "Invalid boolean in pattern".to_string(),
                        })?;
                Ok(Pattern::Literal(crate::ast::Value::Boolean(value)))
            }
            Rule::list_pattern => {
                let mut patterns = Vec::new();
                let mut rest = None;

                for p in pair.into_inner() {
                    if p.as_rule() == Rule::list_pattern_inner {
                        for inner_p in p.into_inner() {
                            match inner_p.as_rule() {
                                Rule::pattern => {
                                    patterns.push(self.build_pattern(inner_p.into_inner())?);
                                }
                                Rule::rest_pattern => {
                                    let mut rest_inner = inner_p.into_inner();
                                    if let Some(identifier) = rest_inner.next() {
                                        rest = Some(identifier.as_str().to_string());
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }

                Ok(Pattern::List { patterns, rest })
            }
            Rule::rest_pattern => {
                let mut inner = pair.into_inner();
                let identifier = inner.next().ok_or_else(|| ParseError::InvalidSyntax {
                    message: "Missing identifier in rest pattern".to_string(),
                })?;
                Ok(Pattern::Rest(identifier.as_str().to_string()))
            }
            Rule::tuple_pattern => {
                let mut patterns = Vec::new();
                for p in pair.into_inner() {
                    if p.as_rule() == Rule::pattern {
                        patterns.push(self.build_pattern(p.into_inner())?);
                    }
                }
                Ok(Pattern::Tuple(patterns))
            }
            Rule::enum_variant_pattern => {
                let mut inner_pairs = pair.into_inner();
                let variant_name = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing variant name in enum pattern".to_string(),
                    })?
                    .as_str()
                    .to_string();

                let mut patterns = Vec::new();
                for p in inner_pairs {
                    if p.as_rule() == Rule::pattern {
                        patterns.push(self.build_pattern(p.into_inner())?);
                    }
                }

                Ok(Pattern::EnumVariant {
                    variant_name,
                    patterns,
                })
            }
            Rule::struct_pattern => {
                let mut inner_pairs = pair.into_inner();
                let type_name = inner_pairs
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing type name in struct pattern".to_string(),
                    })?
                    .as_str()
                    .to_string();

                let mut field_patterns = Vec::new();
                for field_pair in inner_pairs {
                    if field_pair.as_rule() == Rule::struct_pattern_fields {
                        for field_inner in field_pair.into_inner() {
                            if field_inner.as_rule() == Rule::struct_pattern_field {
                                let mut field_inner_pairs = field_inner.into_inner();
                                let field_name = field_inner_pairs
                                    .next()
                                    .ok_or_else(|| ParseError::InvalidSyntax {
                                        message: "Missing field name in struct pattern".to_string(),
                                    })?
                                    .as_str()
                                    .to_string();

                                if let Some(pattern_pair) = field_inner_pairs.next() {
                                    // Long form: field_name: pattern
                                    let field_pattern =
                                        self.build_pattern(pattern_pair.into_inner())?;
                                    field_patterns.push((field_name.clone(), field_pattern));
                                } else {
                                    // Shorthand: field_name (equivalent to field_name: field_name)
                                    field_patterns.push((
                                        field_name.clone(),
                                        Pattern::Identifier(field_name),
                                    ));
                                }
                            }
                        }
                    }
                }

                Ok(Pattern::Struct {
                    type_name,
                    field_patterns,
                })
            }
            Rule::anonymous_struct_pattern => {
                let mut field_patterns = Vec::new();
                for field_pair in pair.into_inner() {
                    if field_pair.as_rule() == Rule::struct_pattern_fields {
                        for field_inner in field_pair.into_inner() {
                            if field_inner.as_rule() == Rule::struct_pattern_field {
                                let mut field_inner_pairs = field_inner.into_inner();
                                let field_name = field_inner_pairs
                                    .next()
                                    .ok_or_else(|| ParseError::InvalidSyntax {
                                        message: "Missing field name in anonymous struct pattern"
                                            .to_string(),
                                    })?
                                    .as_str()
                                    .to_string();

                                if let Some(pattern_pair) = field_inner_pairs.next() {
                                    // Long form: field_name: pattern
                                    let field_pattern =
                                        self.build_pattern(pattern_pair.into_inner())?;
                                    field_patterns.push((field_name.clone(), field_pattern));
                                } else {
                                    // Shorthand: field_name (equivalent to field_name: field_name)
                                    field_patterns.push((
                                        field_name.clone(),
                                        Pattern::Identifier(field_name),
                                    ));
                                }
                            }
                        }
                    }
                }

                Ok(Pattern::AnonymousStruct { field_patterns })
            }
            Rule::base_pattern => {
                // Handle base_pattern by recursing into its inner content
                let inner = pair
                    .into_inner()
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Empty base pattern".to_string(),
                    })?;
                self.build_base_pattern(inner)
            }
            _ => Err(ParseError::InvalidSyntax {
                message: format!("Invalid pattern rule: {:?}", pair.as_rule()),
            }),
        }
    }

    fn build_literal(&self, mut pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Empty literal".to_string(),
        })?;

        match pair.as_rule() {
            // `()` is the empty tuple, which is what Unit *is* — so it
            // needs no Expr variant of its own, and every tier that
            // already handles tuples handles it.
            Rule::unit => Ok(Expr::Tuple(std::sync::Arc::new(Vec::new()))),
            Rule::integer => {
                // Remove numeric separators
                let s = pair.as_str().replace('_', "");
                let value = s.parse::<i64>().map_err(|_| {
                    ParseError::invalid_syntax_at(
                        "Invalid integer literal".to_string(),
                        PositionInfo::from_pair(&pair),
                    )
                })?;
                Ok(Expr::Integer(value))
            }
            Rule::float => {
                let s = pair.as_str().replace('_', "");
                let value = s.parse::<f64>().map_err(|_| {
                    ParseError::invalid_syntax_at(
                        "Invalid float literal".to_string(),
                        PositionInfo::from_pair(&pair),
                    )
                })?;
                // A Float is never inf: a literal beyond f64's range is a
                // syntax error, not infinity.
                if !value.is_finite() {
                    return Err(ParseError::invalid_syntax_at(
                        format!(
                            "Float literal {} is out of range (the largest float is about 1.8e308)",
                            s
                        ),
                        PositionInfo::from_pair(&pair),
                    ));
                }
                Ok(Expr::Float(value))
            }
            Rule::binary => {
                let raw = pair.as_str().replace('_', "");
                let (sign, digits) = if let Some(rest) = raw.strip_prefix("-0b") {
                    (-1i64, rest)
                } else if let Some(rest) = raw.strip_prefix("+0b") {
                    (1i64, rest)
                } else {
                    (1i64, &raw[2..])
                };
                let parsed = i64::from_str_radix(digits, 2).map_err(|_| {
                    ParseError::invalid_syntax_at(
                        "Invalid binary literal".to_string(),
                        PositionInfo::from_pair(&pair),
                    )
                })?;
                Ok(Expr::Integer(sign * parsed))
            }
            Rule::octal => {
                let raw = pair.as_str().replace('_', "");
                let (sign, digits) = if let Some(rest) = raw.strip_prefix("-0o") {
                    (-1i64, rest)
                } else if let Some(rest) = raw.strip_prefix("+0o") {
                    (1i64, rest)
                } else {
                    (1i64, &raw[2..])
                };
                let parsed = i64::from_str_radix(digits, 8).map_err(|_| {
                    ParseError::invalid_syntax_at(
                        "Invalid octal literal".to_string(),
                        PositionInfo::from_pair(&pair),
                    )
                })?;
                Ok(Expr::Integer(sign * parsed))
            }
            Rule::hex => {
                let raw = pair.as_str().replace('_', "");
                let (sign, digits) = if let Some(rest) = raw.strip_prefix("-0x") {
                    (-1i64, rest)
                } else if let Some(rest) = raw.strip_prefix("+0x") {
                    (1i64, rest)
                } else {
                    (1i64, &raw[2..])
                };
                let parsed = i64::from_str_radix(digits, 16).map_err(|_| {
                    ParseError::invalid_syntax_at(
                        "Invalid hex literal".to_string(),
                        PositionInfo::from_pair(&pair),
                    )
                })?;
                Ok(Expr::Integer(sign * parsed))
            }
            Rule::string => {
                let full_str = pair.as_str();
                // Extract content between quotes, handling edge cases
                if full_str.len() >= 2 && full_str.starts_with('"') && full_str.ends_with('"') {
                    let raw_value = &full_str[1..full_str.len() - 1];
                    let value = self.process_string_escapes(raw_value)?;
                    Ok(Expr::String(value.into()))
                } else {
                    Err(ParseError::invalid_syntax_at(
                        "Malformed string literal".to_string(),
                        PositionInfo::from_pair(&pair),
                    ))
                }
            }
            Rule::raw_string => {
                let raw_value = pair.as_str();
                // Remove r" and ending ", but do not process escapes
                let value = &raw_value[2..raw_value.len() - 1];
                Ok(Expr::RawString(Rc::new(value.to_string())))
            }
            Rule::char_literal => {
                let char_str = pair.as_str().trim_matches('\'');
                let value = char_str.chars().next().ok_or_else(|| {
                    ParseError::invalid_syntax_at(
                        "Invalid character literal".to_string(),
                        PositionInfo::from_pair(&pair),
                    )
                })?;
                Ok(Expr::String(value.to_string().into()))
            }
            Rule::template_string => {
                // a template's own errors (an unclosed `${`) placed at the
                // template, as every other parse error is (OL-388)
                let at = PositionInfo::from_pair(&pair);
                self.build_template_string(pair.into_inner())
                    .map_err(|e| match e {
                        ParseError::InvalidSyntax { message } => {
                            ParseError::invalid_syntax_at(message, at)
                        }
                        other => other,
                    })
            }
            Rule::boolean => {
                let value = pair.as_str().parse::<bool>().map_err(|_| {
                    ParseError::invalid_syntax_at(
                        "Invalid boolean literal".to_string(),
                        PositionInfo::from_pair(&pair),
                    )
                })?;
                Ok(Expr::Boolean(value))
            }
            Rule::list => {
                let mut items = Vec::new();
                for p in pair.into_inner() {
                    if p.as_rule() == Rule::expr {
                        items.push(self.build_expr(p.into_inner())?);
                    }
                }
                Ok(Expr::List(items.into()))
            }
            _ => Err(ParseError::invalid_syntax_at(
                format!("Invalid literal rule: {:?}", pair.as_rule()),
                PositionInfo::from_pair(&pair),
            )),
        }
    }

    fn build_block(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let mut statements = Vec::new();
        // Where the last statement ends, in the whole input: what follows
        // it before the block's `}` says whether it ends in `;`.
        let mut last_end: Option<(&str, usize)> = None;

        for pair in pairs {
            if pair.as_rule() == Rule::statement {
                let (line, column) = self.line_col(pair.as_span().start_pos());
                self.note_statement(line, column, pair.as_span());
                last_end = Some((pair.as_span().get_input(), pair.as_span().end()));
                let inner = pair
                    .into_inner()
                    .next()
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Empty statement in block".to_string(),
                    })?;
                statements.push(Self::locate(self.build_statement(inner)?, line, column));
            }
        }

        // A block's value is its last expression's. A block that ends in
        // a `let` (or any statement followed by `;`) has no last
        // expression, and its value is `()` — on every tier, since the
        // parser says so.
        let ends_in_let = statements
            .last()
            .is_some_and(|s| matches!(s.unwrapped(), Statement::LetDecl(_)));
        let ends_in_semicolon =
            last_end.is_some_and(|(input, end)| Self::semicolon_follows(input, end));
        if ends_in_let || ends_in_semicolon {
            statements.push(Statement::Expression(Expr::Tuple(std::sync::Arc::new(
                Vec::new(),
            ))));
        }

        Ok(Expr::Block(statements))
    }

    /// Whether `text` is `{}`, with nothing but whitespace and comments
    /// between the braces.
    fn is_empty_braces(text: &str) -> bool {
        let Some(inner) = text
            .trim()
            .strip_prefix('{')
            .and_then(|t| t.strip_suffix('}'))
        else {
            return false;
        };
        let mut rest = inner;
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix("//") {
                rest = after.find('\n').map_or("", |i| &after[i..]);
                continue;
            }
            return rest.is_empty();
        }
    }

    /// Whether a `;` comes after `at` in `input` before anything but
    /// whitespace, newlines and comments.
    fn semicolon_follows(input: &str, at: usize) -> bool {
        let mut rest = &input[at..];
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix("//") {
                rest = after.find('\n').map_or("", |i| &after[i..]);
                continue;
            }
            return rest.starts_with(';');
        }
    }

    fn build_if_expr(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let condition_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing condition in if expression".to_string(),
        })?;
        let condition = self.build_expr(condition_pair.into_inner())?;

        let then_branch = if let Some(pair) = pairs.next() {
            match pair.as_rule() {
                Rule::block => self.build_block(pair.into_inner())?,
                Rule::expr => self.build_expr(pair.into_inner())?,
                _ => {
                    return Err(ParseError::InvalidSyntax {
                        message: "Invalid then branch in if expression".to_string(),
                    });
                }
            }
        } else {
            return Err(ParseError::InvalidSyntax {
                message: "Missing then branch in if expression".to_string(),
            });
        };

        let else_branch = if let Some(pair) = pairs.next() {
            match pair.as_rule() {
                // `else if ...` — the else branch is itself a full if-expression,
                // so the chain nests without requiring `else => if ...`.
                Rule::if_expr => Some(Box::new(self.build_if_expr(pair.into_inner())?)),
                Rule::block => Some(Box::new(self.build_block(pair.into_inner())?)),
                Rule::expr => Some(Box::new(self.build_expr(pair.into_inner())?)),
                _ => None,
            }
        } else {
            None
        };

        Ok(Expr::If {
            condition: Box::new(condition),
            then_branch: Box::new(then_branch),
            else_branch,
        })
    }

    fn build_trait_decl(&self, pairs: Pairs<Rule>) -> Result<crate::ast::TraitDecl, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let name = pairs
            .next()
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing trait name".to_string(),
            })?
            .as_str()
            .to_string();

        let mut methods = Vec::new();
        for pair in pairs {
            if pair.as_rule() == Rule::trait_method {
                methods.push(self.build_trait_method(pair.into_inner())?);
            }
        }
        Ok(crate::ast::TraitDecl { name, methods })
    }

    fn build_trait_method(
        &self,
        pairs: Pairs<Rule>,
    ) -> Result<crate::ast::TraitMethod, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let name = pairs
            .next()
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing trait method name".to_string(),
            })?
            .as_str()
            .to_string();

        let mut parameters = Vec::new();
        let mut lets = Vec::new();
        let mut default_body = None;
        for pair in pairs {
            match pair.as_rule() {
                Rule::param_list => {
                    (parameters, lets) = self.build_param_list(pair.into_inner())?
                }
                Rule::expr => default_body = Some(self.build_expr(pair.into_inner())?),
                // return-type annotation is accepted but not retained at runtime
                _ => {}
            }
        }
        Ok(crate::ast::TraitMethod {
            name,
            parameters,
            default_body: default_body.map(|body| Self::destructure_params(lets, body)),
        })
    }

    fn build_impl_decl(&self, pairs: Pairs<Rule>) -> Result<crate::ast::ImplDecl, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let trait_name = pairs
            .next()
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing trait name in impl".to_string(),
            })?
            .as_str()
            .to_string();
        let type_name = pairs
            .next()
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing type name in impl".to_string(),
            })?
            .as_str()
            .to_string();

        let mut methods = Vec::new();
        for pair in pairs {
            if pair.as_rule() == Rule::function_decl {
                methods.push(self.build_function_decl(pair.into_inner())?);
            }
        }
        Ok(crate::ast::ImplDecl {
            trait_name,
            type_name,
            methods,
        })
    }

    /// Parse a `type_params` pair into (names, bounds). Each `type_param` is
    /// `identifier (: trait (+ trait)*)?`; bounds are (param name, traits).
    fn parse_type_params(&self, pair: Pair<Rule>) -> (Vec<String>, Vec<(String, Vec<String>)>) {
        let mut names = Vec::new();
        let mut bounds = Vec::new();
        for type_param in pair.into_inner() {
            if type_param.as_rule() != Rule::type_param {
                continue;
            }
            let mut idents = type_param
                .into_inner()
                .filter(|p| p.as_rule() == Rule::identifier);
            if let Some(name_pair) = idents.next() {
                let name = name_pair.as_str().to_string();
                let traits: Vec<String> = idents.map(|p| p.as_str().to_string()).collect();
                if !traits.is_empty() {
                    bounds.push((name.clone(), traits));
                }
                names.push(name);
            }
        }
        (names, bounds)
    }

    fn build_function_decl(&self, pairs: Pairs<Rule>) -> Result<FunctionDecl, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let name_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing name".to_string(),
        })?;
        let (nl, nc) = self.line_col(name_pair.as_span().start_pos());
        let name_span = Some((nl as u32, nc as u32));
        let name = name_pair.as_str().to_string();

        let mut type_params = Vec::new();
        let mut type_param_bounds = Vec::new();
        let mut parameters = Vec::new();
        let mut lets = Vec::new();
        let mut return_type = None;
        let mut body_expr = None;

        for pair in pairs {
            match pair.as_rule() {
                Rule::type_params => {
                    let (names, bounds) = self.parse_type_params(pair);
                    type_params = names;
                    type_param_bounds = bounds;
                }
                Rule::param_list => {
                    (parameters, lets) = self.build_param_list(pair.into_inner())?;
                }
                Rule::type_annotation => {
                    return_type = Some(self.build_type_annotation(pair.into_inner())?);
                }
                Rule::expr => {
                    // `fn f() = {}` is an empty body, as `if c => {}` is an
                    // empty branch: a block whose value is `()`, not an
                    // empty object (write `#{}` or `({})` for one).
                    body_expr = Some(if Self::is_empty_braces(pair.as_str()) {
                        Expr::Block(Vec::new())
                    } else {
                        self.build_expr(pair.into_inner())?
                    });
                }
                _ => {}
            }
        }

        let body = body_expr.ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing function body".to_string(),
        })?;
        let body = Self::destructure_params(lets, body);

        Ok(FunctionDecl {
            name,
            name_span,
            type_params,
            type_param_bounds,
            parameters,
            return_type,
            body,
        })
    }

    fn build_type_decl(&self, pairs: Pairs<Rule>) -> Result<TypeDecl, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let name_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing name".to_string(),
        })?;
        let (nl, nc) = self.line_col(name_pair.as_span().start_pos());
        let name_span = Some((nl as u32, nc as u32));
        let name = name_pair.as_str().to_string();

        let mut type_params = Vec::new();
        let mut definition = None;

        for pair in pairs {
            match pair.as_rule() {
                Rule::type_params => {
                    let (names, _bounds) = self.parse_type_params(pair);
                    type_params = names;
                }
                Rule::type_definition => {
                    definition = Some(self.build_type_definition(pair.into_inner())?);
                }
                _ => {}
            }
        }

        let definition = definition.ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing type definition".to_string(),
        })?;

        Ok(TypeDecl {
            name,
            name_span,
            type_params,
            definition,
        })
    }

    fn build_type_definition(&self, mut pairs: Pairs<Rule>) -> Result<TypeDefinition, ParseError> {
        let pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Empty type definition".to_string(),
        })?;

        match pair.as_rule() {
            Rule::union_type_def => {
                let mut types = Vec::new();
                for type_pair in pair.into_inner() {
                    if type_pair.as_rule() == Rule::type_annotation {
                        types.push(self.build_type_annotation(type_pair.into_inner())?);
                    }
                }
                Ok(TypeDefinition::Union { types })
            }
            Rule::struct_def => {
                let fields = if let Some(field_list) = pair
                    .into_inner()
                    .find(|p| p.as_rule() == Rule::struct_field_list)
                {
                    self.build_struct_field_list(field_list.into_inner())?
                } else {
                    Vec::new()
                };
                Ok(TypeDefinition::Struct { fields })
            }
            Rule::enum_def => {
                let variants = if let Some(variant_list) = pair
                    .into_inner()
                    .find(|p| p.as_rule() == Rule::enum_variant_list)
                {
                    self.build_enum_variant_list(variant_list.into_inner())?
                } else {
                    Vec::new()
                };
                Ok(TypeDefinition::Enum { variants })
            }
            Rule::alias_def => {
                let inner = pair
                    .into_inner()
                    .find(|p| p.as_rule() == Rule::type_annotation)
                    .ok_or_else(|| ParseError::InvalidSyntax {
                        message: "Missing annotation in type alias".to_string(),
                    })?;
                Ok(TypeDefinition::Alias {
                    target: self.build_type_annotation(inner.into_inner())?,
                })
            }
            _ => Err(ParseError::InvalidSyntax {
                message: format!("Invalid type definition: {:?}", pair.as_rule()),
            }),
        }
    }

    fn build_struct_field_list(&self, pairs: Pairs<Rule>) -> Result<Vec<StructField>, ParseError> {
        let mut fields = Vec::new();
        for pair in pairs {
            if pair.as_rule() == Rule::struct_field {
                fields.push(self.build_struct_field(pair.into_inner())?);
            }
        }
        Ok(fields)
    }

    fn build_struct_field(&self, mut pairs: Pairs<Rule>) -> Result<StructField, ParseError> {
        let name = pairs
            .next()
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing field name".to_string(),
            })?
            .as_str()
            .to_string();

        let field_type = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing field type".to_string(),
        })?;

        let type_annotation = self.build_type_annotation(field_type.into_inner())?;

        Ok(StructField {
            name,
            field_type: type_annotation,
        })
    }

    fn build_enum_variant_list(&self, pairs: Pairs<Rule>) -> Result<Vec<EnumVariant>, ParseError> {
        let mut variants = Vec::new();
        for pair in pairs {
            if pair.as_rule() == Rule::enum_variant {
                variants.push(self.build_enum_variant(pair.into_inner())?);
            }
        }
        Ok(variants)
    }

    fn build_enum_variant(&self, mut pairs: Pairs<Rule>) -> Result<EnumVariant, ParseError> {
        let name = pairs
            .next()
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing variant name".to_string(),
            })?
            .as_str()
            .to_string();

        let data = if let Some(pair) = pairs.next() {
            match pair.as_rule() {
                Rule::type_annotation => {
                    // Tuple-style variant: collect all type annotations
                    let mut types = vec![self.build_type_annotation(pair.into_inner())?];
                    for remaining_pair in pairs {
                        if remaining_pair.as_rule() == Rule::type_annotation {
                            types.push(self.build_type_annotation(remaining_pair.into_inner())?);
                        }
                    }
                    Some(types)
                }
                Rule::struct_field_list => {
                    // `C { n: Int }` declared a variant built only as
                    // `C(1)`, its field names read nowhere: refused, so a
                    // struct variant stays free to mean one later.
                    return Err(ParseError::InvalidSyntax {
                        message: format!(
                            "enum variant '{}' has named fields, which an enum variant \
                             cannot have: declare it with positional fields (`{}(Int)`), \
                             or give it a struct type (`{}(Point)`)",
                            name, name, name
                        ),
                    });
                }
                _ => {
                    // Unknown rule - treat as no data
                    None
                }
            }
        } else {
            // No additional data - unit variant
            None
        };

        Ok(EnumVariant { name, data })
    }

    fn build_struct_literal(&self, mut pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let type_name = pairs
            .next()
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing struct type name".to_string(),
            })?
            .as_str()
            .to_string();

        let mut items = Vec::new();
        for pair in pairs {
            if pair.as_rule() == Rule::field_value_list {
                items.extend(
                    pair.into_inner()
                        .filter(|field_pair| field_pair.as_rule() == Rule::field_value),
                );
            } else if pair.as_rule() == Rule::field_value {
                items.push(pair);
            }
        }
        let mut fields = Vec::new();
        for item in items {
            if let Some(key) = item.clone().into_inner().next()
                && key.as_rule() == Rule::string
            {
                return Err(ParseError::invalid_syntax_at(
                    format!(
                        "a declared struct's literal names its fields: `{type_name} {{ name: … }}`, \
                         not a quoted key (an object `{{ \"k\": v }}` or a map `#{{ \"k\": v }}` \
                         takes one)"
                    ),
                    PositionInfo::from_pair(&key),
                ));
            }
            fields.push(self.build_field_value(item.into_inner())?);
        }

        Ok(Expr::StructLiteral(StructLiteral { type_name, fields }))
    }

    fn build_field_value<'i>(
        &self,
        pairs: impl Iterator<Item = pest::iterators::Pair<'i, Rule>>,
    ) -> Result<FieldValue, ParseError> {
        let mut pairs = pairs.peekable();
        if let Some(first) = pairs.peek()
            && first.as_rule() == Rule::spread
        {
            return Err(ParseError::InvalidSyntax {
                message: "a spread `...` is not supported in a declared struct's literal: its \
                          fields are fixed — write `map_merge(p, #{ ... })`, or each field"
                    .to_string(),
            });
        }
        let key = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing field name".to_string(),
        })?;
        // `{ holes, depth }`: each field the name of the same spelling
        // (OL-592), built as `{ holes: holes, depth: depth }`, so every
        // tier and tool reads the long form.
        if key.as_rule() == Rule::field_shorthand {
            let name = key.as_str().trim().to_string();
            return Ok(FieldValue {
                name: name.clone(),
                value: Expr::Identifier(name),
            });
        }
        // `{ "P(B > A)": 0.9 }`: a key that is not a name, quoted.
        let name = if key.as_rule() == Rule::string {
            self.unquote_string(key.as_str())?
        } else {
            key.as_str().to_string()
        };

        let value = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing field value".to_string(),
        })?;

        let expr = self.build_expr(value.into_inner())?;

        Ok(FieldValue { name, value: expr })
    }

    fn build_anonymous_object(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let mut items = Vec::new();
        for pair in pairs {
            if pair.as_rule() == Rule::field_value_list {
                for field_pair in pair.into_inner() {
                    if field_pair.as_rule() == Rule::field_value {
                        items.push(field_pair);
                    }
                }
            } else if pair.as_rule() == Rule::field_value {
                items.push(pair);
            }
        }
        let mut parts: Vec<Spread<FieldValue>> = Vec::new();
        for item in items {
            let mut inner = item.into_inner().peekable();
            match inner.peek() {
                Some(p) if p.as_rule() == Rule::spread => {
                    let spread = inner.next().expect("peeked");
                    parts.push(Spread::Of(self.build_spread(spread)?));
                }
                _ => parts.push(Spread::Entry(self.build_field_value(inner)?)),
            }
        }
        Ok(Self::spread_literal(parts, |fields| {
            Expr::AnonymousObject { fields }
        }))
    }

    fn build_map_literal(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let mut items = Vec::new();
        for pair in pairs {
            if pair.as_rule() == Rule::map_entry_list {
                for entry_pair in pair.into_inner() {
                    if entry_pair.as_rule() == Rule::map_entry {
                        items.push(entry_pair);
                    }
                }
            } else if pair.as_rule() == Rule::map_entry {
                items.push(pair);
            }
        }
        let mut parts: Vec<Spread<MapEntry>> = Vec::new();
        for item in items {
            let mut inner = item.into_inner().peekable();
            match inner.peek() {
                Some(p) if p.as_rule() == Rule::spread => {
                    let spread = inner.next().expect("peeked");
                    parts.push(Spread::Of(self.build_spread(spread)?));
                }
                _ => parts.push(Spread::Entry(self.build_map_entry_from(inner)?)),
            }
        }
        Ok(Self::spread_literal(parts, |entries| Expr::MapLiteral {
            entries,
        }))
    }

    /// `...e`'s expression.
    fn build_spread(&self, pair: pest::iterators::Pair<Rule>) -> Result<Expr, ParseError> {
        let e = pair
            .into_inner()
            .next()
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "a spread `...` needs a value to spread".to_string(),
            })?;
        self.build_expr(e.into_inner())
    }

    /// A literal with spreads, `#{ ...m, "k": v }`, as the call that builds
    /// it: `__spread(#{}, m, #{ "k": v })` — an empty literal of the
    /// literal's own kind (so `#{ }` stays a map and `{ }` an object),
    /// then each spread and each run of written entries in source order;
    /// a later key wins. Without a spread the literal is itself.
    fn spread_literal<T>(parts: Vec<Spread<T>>, literal: impl Fn(Vec<T>) -> Expr) -> Expr {
        if !parts.iter().any(|p| matches!(p, Spread::Of(_))) {
            return literal(
                parts
                    .into_iter()
                    .map(|p| match p {
                        Spread::Entry(e) => e,
                        Spread::Of(_) => unreachable!("no spread"),
                    })
                    .collect(),
            );
        }
        let mut args = vec![Argument::Positional(literal(Vec::new()))];
        let mut run: Vec<T> = Vec::new();
        for part in parts {
            match part {
                Spread::Entry(e) => run.push(e),
                Spread::Of(e) => {
                    if !run.is_empty() {
                        args.push(Argument::Positional(literal(std::mem::take(&mut run))));
                    }
                    args.push(Argument::Positional(e));
                }
            }
        }
        if !run.is_empty() {
            args.push(Argument::Positional(literal(run)));
        }
        Expr::Call {
            callee: Box::new(Expr::Identifier(SPREAD_BUILTIN.to_string())),
            arguments: args,
        }
    }

    fn build_map_entry_from<'i>(
        &self,
        mut pairs: impl Iterator<Item = pest::iterators::Pair<'i, Rule>>,
    ) -> Result<MapEntry, ParseError> {
        let key = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing key in map entry".to_string(),
        })?;
        let value = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing value in map entry".to_string(),
        })?;
        Ok(MapEntry {
            key: self.build_expr(key.into_inner())?,
            value: self.build_expr(value.into_inner())?,
        })
    }

    fn build_for_loop(&self, pairs: Pairs<Rule>, parallel: bool) -> Result<Expr, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        // Expected order: binding (identifier or tuple of identifiers),
        // expr (iterable), block (body)
        let binding_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing loop variable".to_string(),
        })?;

        // A tuple binding desugars: `for (a, b) in e { body }` becomes a loop
        // over a hidden variable whose body first destructures it with
        // `let (a, b) = <hidden>`. Both tiers then see plain, existing forms.
        let tuple_names: Option<Vec<String>> = if binding_pair.as_rule() == Rule::for_binding_tuple
        {
            Some(
                binding_pair
                    .clone()
                    .into_inner()
                    .map(|p| p.as_str().to_string())
                    .collect(),
            )
        } else {
            None
        };
        let variable = if tuple_names.is_some() {
            "__for_item".to_string()
        } else {
            binding_pair.as_str().to_string()
        };

        let iterable_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing iterable expression in for loop".to_string(),
        })?;
        let iterable_expr = self.build_expr(iterable_pair.into_inner())?;

        let body_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing body in for loop".to_string(),
        })?;
        let body_expr = match body_pair.as_rule() {
            Rule::block => self.build_block(body_pair.into_inner())?,
            Rule::expr => self.build_expr(body_pair.into_inner())?,
            _ => {
                return Err(ParseError::InvalidSyntax {
                    message: "Invalid body in for loop".to_string(),
                });
            }
        };

        let body_expr = match tuple_names {
            None => body_expr,
            Some(names) => Expr::Block(vec![
                crate::ast::Statement::LetDecl(crate::ast::LetDecl {
                    name_span: None,
                    // `for (a, b) in ...` destructures the loop item: the
                    // names are loop bindings, immutable like the loop
                    // variable itself.
                    mutable: false,
                    pattern: crate::ast::Pattern::Tuple(
                        names
                            .into_iter()
                            .map(crate::ast::Pattern::Identifier)
                            .collect(),
                    ),
                    type_annotation: None,
                    value: Some(Expr::Identifier(variable.clone())),
                }),
                crate::ast::Statement::Expression(body_expr),
            ]),
        };

        Ok(if parallel {
            Expr::ParForLoop {
                variable,
                iterable: Box::new(iterable_expr),
                body: Box::new(body_expr),
            }
        } else {
            Expr::ForLoop {
                variable,
                iterable: Box::new(iterable_expr),
                body: Box::new(body_expr),
            }
        })
    }

    fn build_while_loop(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        // Expected order: expr (condition), block (body)
        let cond_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing condition in while loop".to_string(),
        })?;
        let condition_expr = self.build_expr(cond_pair.into_inner())?;

        let body_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing body in while loop".to_string(),
        })?;
        let body_expr = match body_pair.as_rule() {
            Rule::block => self.build_block(body_pair.into_inner())?,
            Rule::expr => self.build_expr(body_pair.into_inner())?,
            _ => {
                return Err(ParseError::InvalidSyntax {
                    message: "Invalid body in while loop".to_string(),
                });
            }
        };

        Ok(Expr::WhileLoop {
            condition: Box::new(condition_expr),
            body: Box::new(body_expr),
        })
    }

    fn build_loop_expr(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        // Expected: single block
        let body_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing body in loop expression".to_string(),
        })?;
        let body_expr = match body_pair.as_rule() {
            Rule::block => self.build_block(body_pair.into_inner())?,
            Rule::expr => self.build_expr(body_pair.into_inner())?,
            _ => {
                return Err(ParseError::InvalidSyntax {
                    message: "Invalid body in loop expression".to_string(),
                });
            }
        };

        Ok(Expr::Loop {
            body: Box::new(body_expr),
        })
    }

    fn build_assignment(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let mut identifier = None;
        let mut path = None;
        let mut compound = None;
        let mut value = None;
        for pair in pairs {
            match pair.as_rule() {
                Rule::identifier if identifier.is_none() => identifier = Some(pair),
                Rule::index_target => path = Some(pair),
                Rule::compound_op => compound = Some(Self::compound_binary_op(pair.as_str())),
                _ => value = Some(pair),
            }
        }
        let identifier = identifier.ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing identifier in assignment".to_string(),
        })?;
        let value = value.ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing value in assignment".to_string(),
        })?;
        let target = identifier.as_str().to_string();
        let mut element = self.build_expr(value.into_inner())?;
        let Some(path) = path else {
            // `n += e`: `n = n + e`, so every rule an assignment has holds
            // as written (OL-311).
            if let Some(op) = compound {
                element = Expr::BinaryOp {
                    left: Box::new(Expr::Identifier(target.clone())),
                    op,
                    right: Box::new(element),
                };
            }
            return Ok(Expr::Assignment {
                target,
                value: Box::new(element),
            });
        };
        // `xs[i] = v` / `m.k[i] = v`: the target rebound to itself with the
        // element replaced, so every rule an assignment has (the binding
        // must be `let mut`, not a capture) holds as written.
        let mut field = None;
        let mut index = None;
        for part in path.into_inner() {
            match part.as_rule() {
                Rule::identifier => field = Some(part.as_str().to_string()),
                Rule::expr => index = Some(self.build_expr(part.into_inner())?),
                _ => {}
            }
        }
        let mut index = index.ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing index in assignment".to_string(),
        })?;
        // `xs[i] += e`: `xs[i] = xs[i] + e` with `i` evaluated once. An
        // index that is a name or a literal is read twice as written; any
        // other is bound first, in a block of its own.
        let mut index_let = None;
        if let Some(op) = compound {
            if !matches!(
                index,
                Expr::Identifier(_)
                    | Expr::Integer(_)
                    | Expr::String(_)
                    | Expr::Boolean(_)
            ) {
                index_let = Some(std::mem::replace(
                    &mut index,
                    Expr::Identifier(COMPOUND_INDEX_NAME.to_string()),
                ));
            }
            let mut holder = Expr::Identifier(target.clone());
            if let Some(key) = &field {
                holder = Expr::FieldAccess {
                    object: Box::new(holder),
                    field: key.clone(),
                };
            }
            let current = Expr::Index {
                object: Box::new(holder),
                index: Box::new(index.clone()),
            };
            element = Expr::BinaryOp {
                left: Box::new(current),
                op,
                right: Box::new(element),
            };
        }
        let me = Argument::Positional(Expr::Identifier(target.clone()));
        let call = match field {
            None => Expr::Call {
                callee: Box::new(Expr::Identifier(INDEX_SET_BUILTIN.to_string())),
                arguments: vec![
                    me,
                    Argument::Positional(index),
                    Argument::Positional(element),
                ],
            },
            Some(key) => Expr::Call {
                callee: Box::new(Expr::Identifier(INDEX_SET_IN_BUILTIN.to_string())),
                arguments: vec![
                    me,
                    Argument::Positional(Expr::String(Arc::new(key))),
                    Argument::Positional(index),
                    Argument::Positional(element),
                ],
            },
        };
        let assignment = Expr::Assignment {
            target,
            value: Box::new(call),
        };
        Ok(match index_let {
            None => assignment,
            Some(first) => Expr::Block(vec![
                crate::ast::Statement::LetDecl(crate::ast::LetDecl {
                    name_span: None,
                    mutable: false,
                    pattern: crate::ast::Pattern::Identifier(COMPOUND_INDEX_NAME.to_string()),
                    type_annotation: None,
                    value: Some(first),
                }),
                crate::ast::Statement::Expression(assignment),
            ]),
        })
    }

    /// `xs[a..b]` as the call it is built as: `__slice(xs, a, b,
    /// inclusive)`, a bound left out passed as `()`.
    fn slice_call(object: Expr, from: Option<Expr>, to: Option<Expr>, inclusive: bool) -> Expr {
        let bound = |b: Option<Expr>| Argument::Positional(b.unwrap_or_else(|| Expr::Tuple(Arc::new(Vec::new()))));
        Expr::Call {
            callee: Box::new(Expr::Identifier(SLICE_BUILTIN.to_string())),
            arguments: vec![
                Argument::Positional(object),
                bound(from),
                bound(to),
                Argument::Positional(Expr::Boolean(inclusive)),
            ],
        }
    }

    /// The operator of a compound assignment's `+=`, `-=`, `*=`, `/=`, `%=`.
    fn compound_binary_op(text: &str) -> BinaryOp {
        match text.trim_end_matches('=') {
            "+" => BinaryOp::Add,
            "-" => BinaryOp::Subtract,
            "*" => BinaryOp::Multiply,
            "/" => BinaryOp::Divide,
            _ => BinaryOp::Modulo,
        }
    }

    fn build_template_string(&self, pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let raw = pairs
            .into_iter()
            .find(|p| p.as_rule() == Rule::template_raw_content)
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Missing template content".to_string(),
            })?;
        let raw_content = raw.as_str();

        // Manually parse the template content to preserve all spaces
        let base = self.span_base.get() + raw.as_span().start();
        self.parse_template_content(raw_content, base)
    }

    fn parse_template_content(&self, content: &str, base: usize) -> Result<Expr, ParseError> {
        let mut parts = Vec::new();
        let mut current_literal = String::new();
        let mut chars = content.char_indices().peekable();

        while let Some((at, ch)) = chars.next() {
            // The three template escapes: \` \$ \\ produce the bare
            // character (an escaped $ never starts an interpolation). Any
            // other backslash pair passes through untouched — `\n` stays
            // two characters, as template literals have always behaved.
            if ch == '\\' {
                match chars.peek().map(|c| c.1) {
                    Some('`') | Some('$') | Some('\\') => {
                        current_literal.push(chars.next().expect("peeked").1);
                    }
                    _ => current_literal.push('\\'),
                }
                continue;
            }
            if ch == '$' && chars.peek().map(|c| c.1) == Some('{') {
                // Found interpolation start
                chars.next(); // consume '{'

                // Save any accumulated literal text
                if !current_literal.is_empty() {
                    parts.push(TemplatePart::Literal(current_literal.clone()));
                    current_literal.clear();
                }

                // Extract the expression inside ${}, ignoring braces that
                // appear inside string literals (e.g. `${ "}" }`)
                let mut expr_content = String::new();
                let mut brace_count = 1;
                let mut in_string = false;
                let mut prev_escape = false;

                for (_, ch) in chars.by_ref() {
                    if in_string {
                        if prev_escape {
                            prev_escape = false;
                        } else if ch == '\\' {
                            prev_escape = true;
                        } else if ch == '"' {
                            in_string = false;
                        }
                        expr_content.push(ch);
                        continue;
                    }
                    match ch {
                        '"' => in_string = true,
                        '{' => brace_count += 1,
                        '}' => {
                            brace_count -= 1;
                            if brace_count == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    expr_content.push(ch);
                }

                if brace_count > 0 {
                    return Err(ParseError::InvalidSyntax {
                        message: "Unclosed template interpolation — if the `${...}` \
                                  contains a backtick, note that templates do not \
                                  nest; bind the inner template to a name first"
                            .to_string(),
                    });
                }

                // Parse the expression content
                // In a spans parse, the expression's spans are the file's:
                // its text starts after `${` and the spaces it trims.
                let lead = expr_content.len() - expr_content.trim_start().len();
                let saved_base = self.span_base.replace(base + at + 2 + lead);
                let expr = self.parse_expression_from_string(&expr_content);
                self.span_base.set(saved_base);
                let expr = expr?;
                parts.push(TemplatePart::Interpolation(Box::new(expr)));
            } else {
                // Regular character - add to literal
                current_literal.push(ch);
            }
        }

        // Add any remaining literal text
        if !current_literal.is_empty() {
            parts.push(TemplatePart::Literal(current_literal));
        }

        Ok(Expr::TemplateString { parts })
    }

    /// `source` with every name in `renames` renamed where it binds or
    /// refers to a value — declarations, parameters, pattern binders,
    /// uses, a template's interpolations — and left alone where it names
    /// something else: a field after `.`, an object's or struct literal's
    /// key, a named argument's key, a struct pattern's field, a type, a
    /// variant, a method of a trait or an impl, an import. Comments and
    /// strings are untouched. `Err` when `source` does not parse.
    pub fn rename_identifiers(
        source: &str,
        renames: &std::collections::HashMap<String, String>,
    ) -> Result<String, String> {
        let pairs = <OlangParser as PestParser<Rule>>::parse(Rule::program, source)
            .map_err(|e| e.to_string())?;
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        for pair in pairs {
            rename_walk(pair, None, 0, false, 0, renames, &mut edits)?;
        }
        edits.sort_by_key(|e| e.0);
        let mut out = String::with_capacity(source.len());
        let mut at = 0;
        for (start, end, name) in edits {
            out.push_str(&source[at..start]);
            out.push_str(&name);
            at = end;
        }
        out.push_str(&source[at..]);
        Ok(out)
    }

    /// The source spans of every template literal in `source`:
    /// `(line, column, raw_content)`, both 1-based, positioned at the
    /// first character after the opening backtick. Check-time lints need
    /// the source *spelling* — the parsed AST cannot distinguish `\n`
    /// from the deliberate `\\n` (both yield the same literal) — and the
    /// grammar keeps `template_raw_content` findable for exactly this.
    /// A source that does not parse yields no spans.
    pub fn template_literal_spans(source: &str) -> Vec<(u32, u32, String)> {
        // Shebang lines are masked with spaces exactly as `parse` does,
        // keeping every position identical to the file on disk.
        let masked;
        let source = if source.starts_with("#!") {
            let line_end = source.find('\n').unwrap_or(source.len());
            masked = format!("{}{}", " ".repeat(line_end), &source[line_end..]);
            masked.as_str()
        } else {
            source
        };
        let starts = line_starts_of(source);
        let Ok(pairs) = <OlangParser as PestParser<Rule>>::parse(Rule::program, source) else {
            return Vec::new();
        };
        pairs
            .flatten()
            .filter(|p| p.as_rule() == Rule::template_raw_content)
            .map(|p| {
                let (line, col) = line_col_indexed(source, &starts, p.as_span().start());
                (line as u32, col as u32, p.as_str().to_string())
            })
            .collect()
    }

    fn parse_expression_from_string(&self, expr_str: &str) -> Result<Expr, ParseError> {
        // A nested parse (a template's interpolation) indexes its own
        // text and puts the enclosing program's index back afterwards,
        // whichever way it ends.
        let saved = std::mem::take(&mut *self.line_starts.borrow_mut());
        let saved_source = std::mem::take(&mut *self.source.borrow_mut());
        let result = self.parse_expression_from_string_inner(expr_str);
        *self.line_starts.borrow_mut() = saved;
        *self.source.borrow_mut() = saved_source;
        result
    }

    fn parse_expression_from_string_inner(&self, expr_str: &str) -> Result<Expr, ParseError> {
        // Use Pest to parse just the expression
        let trimmed = expr_str.trim();
        self.index_lines(trimmed);
        let pairs = OlangParser::parse(Rule::expr, trimmed).map_err(ParseError::Pest)?;

        let expr_pair = pairs
            .into_iter()
            .next()
            .ok_or_else(|| ParseError::InvalidSyntax {
                message: "Empty expression in template interpolation".to_string(),
            })?;

        // The parse isn't anchored with EOI, so reject leftover input instead
        // of silently discarding it (`${1 + }` used to parse as just `1`)
        if expr_pair.as_span().end() != trimmed.len() {
            return Err(ParseError::InvalidSyntax {
                message: format!(
                    "Invalid expression in template interpolation: '{}'",
                    trimmed
                ),
            });
        }

        self.build_expr(expr_pair.into_inner())
    }

    /// Strip exactly one pair of surrounding quotes and process escapes.
    /// (`trim_matches('"')` also eats an escaped closing quote, and skipping
    /// escape processing made `"\n"` patterns match a literal backslash-n.)
    fn unquote_string(&self, s: &str) -> Result<String, ParseError> {
        if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
            self.process_string_escapes(&s[1..s.len() - 1])
        } else {
            Err(ParseError::InvalidSyntax {
                message: "Malformed string literal".to_string(),
            })
        }
    }

    fn process_string_escapes(&self, input: &str) -> Result<String, ParseError> {
        let mut result = String::new();
        let mut chars = input.chars().peekable();

        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => result.push('"'),
                    Some('\\') => result.push('\\'),
                    Some('/') => result.push('/'),
                    Some('b') => result.push('\u{0008}'), // backspace
                    Some('f') => result.push('\u{000C}'), // form feed
                    Some('n') => result.push('\n'),
                    Some('r') => result.push('\r'),
                    Some('t') => result.push('\t'),
                    Some('0') => result.push('\0'), // null character
                    Some('x') => {
                        // Hex escape sequence \xHH
                        let mut hex_digits = String::new();
                        for _ in 0..2 {
                            match chars.next() {
                                Some(digit) if digit.is_ascii_hexdigit() => hex_digits.push(digit),
                                _ => {
                                    return Err(ParseError::InvalidSyntax {
                                        message:
                                            "Invalid hex escape sequence: expected 2 hex digits"
                                                .to_string(),
                                    });
                                }
                            }
                        }
                        if let Ok(byte_value) = u8::from_str_radix(&hex_digits, 16) {
                            result.push(byte_value as char);
                        } else {
                            return Err(ParseError::InvalidSyntax {
                                message: "Invalid hex escape sequence".to_string(),
                            });
                        }
                    }
                    Some('u') => {
                        // Check for variable-length Unicode escape \u{H+}
                        if chars.peek() == Some(&'{') {
                            chars.next(); // consume '{'
                            let mut unicode_digits = String::new();
                            let mut brace_count = 1;

                            for ch in chars.by_ref() {
                                if ch == '{' {
                                    brace_count += 1;
                                } else if ch == '}' {
                                    brace_count -= 1;
                                    if brace_count == 0 {
                                        break;
                                    }
                                } else if ch.is_ascii_hexdigit() {
                                    unicode_digits.push(ch);
                                } else {
                                    return Err(ParseError::InvalidSyntax {
                                        message: "Invalid character in Unicode escape sequence"
                                            .to_string(),
                                    });
                                }
                            }

                            if brace_count != 0 {
                                return Err(ParseError::InvalidSyntax {
                                    message: "Unterminated Unicode escape sequence".to_string(),
                                });
                            }

                            if unicode_digits.is_empty() {
                                return Err(ParseError::InvalidSyntax {
                                    message: "Empty Unicode escape sequence".to_string(),
                                });
                            }

                            if let Ok(code_point) = u32::from_str_radix(&unicode_digits, 16) {
                                if let Some(unicode_char) = char::from_u32(code_point) {
                                    result.push(unicode_char);
                                } else {
                                    return Err(ParseError::InvalidSyntax {
                                        message: "Invalid unicode code point".to_string(),
                                    });
                                }
                            } else {
                                return Err(ParseError::InvalidSyntax {
                                    message: "Invalid Unicode escape sequence".to_string(),
                                });
                            }
                        } else {
                            // Fixed-length Unicode escape sequence \uXXXX
                            let mut unicode_digits = String::new();
                            for _ in 0..4 {
                                match chars.next() {
                                    Some(digit) if digit.is_ascii_hexdigit() => {
                                        unicode_digits.push(digit)
                                    }
                                    _ => return Err(ParseError::InvalidSyntax {
                                        message:
                                            "Invalid unicode escape sequence: expected 4 hex digits"
                                                .to_string(),
                                    }),
                                }
                            }
                            if let Ok(code_point) = u32::from_str_radix(&unicode_digits, 16) {
                                if let Some(unicode_char) = char::from_u32(code_point) {
                                    result.push(unicode_char);
                                } else {
                                    return Err(ParseError::InvalidSyntax {
                                        message: "Invalid unicode code point".to_string(),
                                    });
                                }
                            } else {
                                return Err(ParseError::InvalidSyntax {
                                    message: "Invalid unicode escape sequence".to_string(),
                                });
                            }
                        }
                    }
                    Some(other) => {
                        return Err(ParseError::InvalidSyntax {
                            message: format!("Invalid escape sequence: \\{}", other),
                        });
                    }
                    None => {
                        return Err(ParseError::InvalidSyntax {
                            message: "Incomplete escape sequence".to_string(),
                        });
                    }
                }
            } else {
                result.push(ch);
            }
        }

        Ok(result)
    }

    fn build_share_decl(&self, pairs: Pairs<Rule>) -> Result<ShareDecl, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let inner_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing declaration in share".to_string(),
        })?;

        match inner_pair.as_rule() {
            Rule::function_decl => Ok(ShareDecl::Function(
                self.build_function_decl(inner_pair.into_inner())?,
            )),
            Rule::let_decl => Ok(ShareDecl::Let(
                self.build_let_decl(inner_pair.into_inner())?,
            )),
            Rule::type_decl => Ok(ShareDecl::Type(
                self.build_type_decl(inner_pair.into_inner())?,
            )),
            Rule::use_decl => Ok(ShareDecl::Use(
                self.build_use_decl(inner_pair.into_inner())?,
            )),
            Rule::trait_decl => Ok(ShareDecl::Trait(
                self.build_trait_decl(inner_pair.into_inner())?,
            )),
            Rule::impl_decl => Ok(ShareDecl::Impl(
                self.build_impl_decl(inner_pair.into_inner())?,
            )),
            _ => Err(ParseError::InvalidSyntax {
                message: "Invalid declaration in share".to_string(),
            }),
        }
    }

    fn build_use_decl(&self, pairs: Pairs<Rule>) -> Result<UseDecl, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        let path_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing path in use".to_string(),
        })?;
        let mut path = Vec::new();
        for part in path_pair.into_inner() {
            if part.as_rule() == Rule::identifier {
                path.push(part.as_str().to_string());
            }
        }

        // `use a.b as x`: a whole module takes no alias (OL-591), said where
        // it is written rather than failing on `as` when the program runs
        if let Some(alias) = pairs.next_if(|p| p.as_rule() == Rule::use_module_alias) {
            let (line, column) = alias.line_col();
            let module = path.join(".");
            let last = path.last().cloned().unwrap_or_default();
            let text = sanitize_snippet(
                alias
                    .get_input()
                    .lines()
                    .nth(line.saturating_sub(1))
                    .unwrap_or(""),
            );
            let snippet = format!(
                "{line:4} | {text}\n     | {}^",
                " ".repeat(column.saturating_sub(1))
            );
            return Err(ParseError::InvalidSyntaxWithPosition {
                message: format!(
                    "a whole module takes no alias: write `use {module} {{}}` and call `{last}.name(...)`, \
                     or name what you take, `use {module} {{ name as other }}`"
                ),
                line,
                column,
                snippet: snippet.into(),
            });
        }

        // No `{ ... }`: a stdlib module (`use gg`, `use str`) binds its
        // namespace alone — `gg.plot(...)` — so its many short names
        // (`plot`, `summary`, `folds`, `text`) never land on a program's
        // own or on another module's; any other module (a file, a
        // package) imports everything it shares, `use foo { * }`.
        let Some(open) = pairs.next() else {
            let stdlib = match path.as_slice() {
                [one] => {
                    crate::stdlib::embedded::is_embedded(one)
                        || crate::stdlib::native_members().contains_key(one)
                }
                [std, one] if std == "std" => crate::stdlib::native_members().contains_key(one),
                _ => false,
            };
            let items = if stdlib {
                Vec::new()
            } else {
                vec![crate::ast::UseItem::Wildcard]
            };
            return Ok(UseDecl { path, items });
        };
        debug_assert_eq!(open.as_rule(), Rule::use_open);
        // `use m {}`: the namespace alone.
        let Some(list_pair) = pairs.next() else {
            return Ok(UseDecl {
                path,
                items: Vec::new(),
            });
        };
        let mut items = Vec::new();
        for item in list_pair.into_inner() {
            if item.as_rule() == Rule::use_item {
                let inner = item.into_inner().next().unwrap();
                match inner.as_rule() {
                    Rule::identifier => {
                        items.push(crate::ast::UseItem::Specific(inner.as_str().to_string()));
                    }
                    Rule::use_alias => {
                        let mut ids = inner
                            .into_inner()
                            .filter(|p| p.as_rule() == Rule::identifier);
                        let name = ids.next().unwrap().as_str().to_string();
                        let alias = ids.next().unwrap().as_str().to_string();
                        items.push(crate::ast::UseItem::Aliased { name, alias });
                    }
                    Rule::wildcard => {
                        items.push(crate::ast::UseItem::Wildcard);
                    }
                    _ => {
                        return Err(ParseError::InvalidSyntax {
                            message: format!("Invalid use item: {:?}", inner.as_rule()),
                        });
                    }
                }
            }
        }

        Ok(UseDecl { path, items })
    }

    fn build_test_decl(&self, pairs: Pairs<Rule>) -> Result<TestDecl, ParseError> {
        let mut pairs = pairs.filter(|p| !Self::is_kw_pair(p.as_rule())).peekable();

        // Get test name from string literal
        let name_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing test name".to_string(),
        })?;
        let name = self.unquote_string(name_pair.as_str())?;

        // Get test block with statements
        let block_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing test block".to_string(),
        })?;

        let mut body = Vec::new();
        for statement_pair in block_pair.into_inner() {
            if statement_pair.as_rule() == Rule::test_statement {
                // `build_statement` handles assertions like any other
                // statement form now, so there is nothing special left to
                // do at a test block's top level — except its position:
                // a test body's statements are located like every other
                // statement, so a failure or a lint inside one names its
                // own line rather than the block's.
                let (line, column) = self.line_col(statement_pair.as_span().start_pos());
                self.note_statement(line, column, statement_pair.as_span());
                let inner = statement_pair.into_inner().next().unwrap();
                body.push(Statement::Located {
                    line: line as u32,
                    column: column as u32,
                    stmt: Box::new(self.build_statement(inner)?),
                });
            }
        }

        Ok(TestDecl { name, body })
    }

    fn build_assertion(&self, mut pairs: Pairs<Rule>) -> Result<Expr, ParseError> {
        let assertion_pair = pairs.next().ok_or_else(|| ParseError::InvalidSyntax {
            message: "Missing assertion type".to_string(),
        })?;

        match assertion_pair.as_rule() {
            Rule::assert_eq => {
                let mut inner = assertion_pair.into_inner();
                let actual = self.build_expr(inner.next().unwrap().into_inner())?;
                let expected = self.build_expr(inner.next().unwrap().into_inner())?;
                let message = if let Some(msg_pair) = inner.next() {
                    Some(self.unquote_string(msg_pair.as_str())?)
                } else {
                    None
                };
                Ok(Expr::AssertEq {
                    actual: Box::new(actual),
                    expected: Box::new(expected),
                    message,
                })
            }
            Rule::assert_ne => {
                let mut inner = assertion_pair.into_inner();
                let actual = self.build_expr(inner.next().unwrap().into_inner())?;
                let expected = self.build_expr(inner.next().unwrap().into_inner())?;
                let message = if let Some(msg_pair) = inner.next() {
                    Some(self.unquote_string(msg_pair.as_str())?)
                } else {
                    None
                };
                Ok(Expr::AssertNe {
                    actual: Box::new(actual),
                    expected: Box::new(expected),
                    message,
                })
            }
            Rule::assert => {
                let mut inner = assertion_pair.into_inner();
                let condition = self.build_expr(inner.next().unwrap().into_inner())?;
                let message = if let Some(msg_pair) = inner.next() {
                    Some(self.unquote_string(msg_pair.as_str())?)
                } else {
                    None
                };
                Ok(Expr::Assert {
                    condition: Box::new(condition),
                    message,
                })
            }
            Rule::assert_true => {
                let mut inner = assertion_pair.into_inner();
                let expression = self.build_expr(inner.next().unwrap().into_inner())?;
                let message = if let Some(msg_pair) = inner.next() {
                    Some(self.unquote_string(msg_pair.as_str())?)
                } else {
                    None
                };
                Ok(Expr::AssertTrue {
                    expression: Box::new(expression),
                    message,
                })
            }
            Rule::assert_false => {
                let mut inner = assertion_pair.into_inner();
                let expression = self.build_expr(inner.next().unwrap().into_inner())?;
                let message = if let Some(msg_pair) = inner.next() {
                    Some(self.unquote_string(msg_pair.as_str())?)
                } else {
                    None
                };
                Ok(Expr::AssertFalse {
                    expression: Box::new(expression),
                    message,
                })
            }
            _ => Err(ParseError::invalid_syntax_at(
                format!("Unknown assertion type: {:?}", assertion_pair.as_rule()),
                PositionInfo::from_pair(&assertion_pair),
            )),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ErrorSuggestion {
    pub message: String,
    pub fix: Option<String>,
    pub help: Option<String>,
    pub severity: SuggestionSeverity,
}

#[derive(Debug, Clone)]
pub enum SuggestionSeverity {
    Error,
    Warning,
    Hint,
    Info,
}

pub struct ErrorSuggestionEngine {
    // Common patterns and their suggestions
}

impl Default for ErrorSuggestionEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ErrorSuggestionEngine {
    pub fn new() -> Self {
        Self {}
    }

    pub fn suggest_for_parse_error(&self, error: &ParseError, input: &str) -> Vec<ErrorSuggestion> {
        match error {
            ParseError::Pest(pest_error) => self.suggest_for_pest_error(pest_error, input),
            ParseError::InvalidSyntaxWithPosition {
                message,
                line,
                column,
                ..
            } => self.suggest_for_invalid_syntax(message, *line, *column, input),
            ParseError::UnexpectedTokenWithPosition {
                token,
                line,
                column,
                ..
            } => self.suggest_for_unexpected_token(token, *line, *column, input),
            ParseError::InvalidSyntax { message } => {
                self.suggest_for_generic_syntax_error(message, input)
            }
            ParseError::UnexpectedToken { token } => {
                self.suggest_for_generic_token_error(token, input)
            }
        }
    }

    fn suggest_for_pest_error(
        &self,
        pest_error: &pest::error::Error<Rule>,
        _input: &str,
    ) -> Vec<ErrorSuggestion> {
        let mut suggestions = Vec::new();

        // Analyze the pest error for common patterns
        let error_msg = format!("{}", pest_error);

        Self::suggest_let_mut_typo(pest_error.line(), &mut suggestions);

        // Check for common syntax issues
        if error_msg.contains("expected") {
            if error_msg.contains("expected `)`") {
                suggestions.push(ErrorSuggestion {
                    message: "Missing closing parenthesis".to_string(),
                    fix: Some("Add `)` to close the parenthesis".to_string()),
                    help: Some(
                        "Check that all opening parentheses have matching closing ones".to_string(),
                    ),
                    severity: SuggestionSeverity::Error,
                });
            }

            if error_msg.contains("expected `}`") {
                suggestions.push(ErrorSuggestion {
                    message: "Missing closing brace".to_string(),
                    fix: Some("Add `}` to close the brace".to_string()),
                    help: Some(
                        "Check that all opening braces have matching closing ones".to_string(),
                    ),
                    severity: SuggestionSeverity::Error,
                });
            }

            if error_msg.contains("expected `]`") {
                suggestions.push(ErrorSuggestion {
                    message: "Missing closing bracket".to_string(),
                    fix: Some("Add `]` to close the bracket".to_string()),
                    help: Some(
                        "Check that all opening brackets have matching closing ones".to_string(),
                    ),
                    severity: SuggestionSeverity::Error,
                });
            }

            if error_msg.contains("expected `\"`") {
                suggestions.push(ErrorSuggestion {
                    message: "Missing closing quote".to_string(),
                    fix: Some("Add `\"` to close the string".to_string()),
                    help: Some("String literals must be enclosed in double quotes".to_string()),
                    severity: SuggestionSeverity::Error,
                });
            }
        }

        // Check for function-related errors
        if error_msg.contains("fn") {
            suggestions.push(ErrorSuggestion {
                message: "Function declaration syntax error".to_string(),
                fix: Some(
                    "Check function syntax: `fn name(params) = body` or `fn name(params) { body }`"
                        .to_string(),
                ),
                help: Some(
                    "Functions can be declared with expression bodies (=) or block bodies ({ })"
                        .to_string(),
                ),
                severity: SuggestionSeverity::Hint,
            });
        }

        // Check for let declaration errors
        if error_msg.contains("let") {
            suggestions.push(ErrorSuggestion {
                message: "Let declaration syntax error".to_string(),
                fix: Some(
                    "Check let syntax: `let name = value` or `let pattern = value`".to_string(),
                ),
                help: Some(
                    "Let declarations support pattern matching and type annotations".to_string(),
                ),
                severity: SuggestionSeverity::Hint,
            });
        }

        suggestions
    }

    /// `let m f = ...` — a mistyped `mut` reads as a binding name
    /// followed by a stray identifier, and the generic "expected the end
    /// of the file" points at the wrong problem. Recognize the shape on
    /// the offending line and name the likely fix.
    fn suggest_let_mut_typo(line: &str, suggestions: &mut Vec<ErrorSuggestion>) {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("let ") {
            let mut words = rest.split_whitespace();
            if let (Some(first), Some(second)) = (words.next(), words.next())
                && first != "mut"
                // An annotated binding (`let xs: List<Int> = ...`) is not
                // a mistyped `mut`; the second word is its type.
                && !first.ends_with(':')
                && !second.starts_with(':')
                && second != "="
                && !second.starts_with('=')
                && second
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || c == '_')
            {
                suggestions.push(ErrorSuggestion {
                    message: format!(
                        "`let {} {}` binds `{}` and then trips on `{}`",
                        first, second, first, second
                    ),
                    fix: Some(format!("Did you mean `let mut {}`?", second)),
                    help: Some(
                        "A binding takes one name; `let mut name = ...` declares it reassignable"
                            .to_string(),
                    ),
                    severity: SuggestionSeverity::Error,
                });
            }
        }
    }

    /// The innermost delimiter still open at the error position, with the
    /// line/column where it was opened. String literals (with escapes) and
    /// `//` comments are skipped so a bracket inside either never counts.
    ///
    /// Only an opener the whole input never closes is reported: an error
    /// inside a closed `{ ... }` (a form the grammar has no rule for) is
    /// not a missing `}`, and saying so sent the reader to the wrong line.
    fn unclosed_opener_before(
        input: &str,
        err_line: usize,
        err_column: usize,
    ) -> Option<(char, usize, usize)> {
        let mut stack: Vec<(char, usize, usize)> = Vec::new();
        let mut line = 1usize;
        let mut col = 1usize;
        let mut chars = input.chars().peekable();
        // The innermost opener at the error, once the scan passes it, and
        // the depth it sits at; it is closed when the stack falls below.
        let mut at_error: Option<((char, usize, usize), usize)> = None;
        while let Some(c) = chars.next() {
            if at_error.is_none() && (line > err_line || (line == err_line && col >= err_column)) {
                {
                    let top = stack.last()?;
                    at_error = Some((*top, stack.len()))
                }
            }
            if let Some((_, depth)) = at_error
                && stack.len() < depth
            {
                return None;
            }
            match c {
                '\n' => {
                    line += 1;
                    col = 1;
                    continue;
                }
                '"' => {
                    // consume the string body, honoring escapes
                    col += 1;
                    while let Some(&s) = chars.peek() {
                        chars.next();
                        col += 1;
                        match s {
                            '\\' => {
                                if chars.next().is_some() {
                                    col += 1;
                                }
                            }
                            '"' => break,
                            '\n' => {
                                line += 1;
                                col = 1;
                            }
                            _ => {}
                        }
                    }
                    continue;
                }
                '/' if chars.peek() == Some(&'/') => {
                    // comment: skip to end of line
                    while let Some(&s) = chars.peek() {
                        if s == '\n' {
                            break;
                        }
                        chars.next();
                        col += 1;
                    }
                    col += 1;
                    continue;
                }
                '(' | '[' | '{' => stack.push((c, line, col)),
                ')' | ']' | '}' => {
                    let wants = match c {
                        ')' => '(',
                        ']' => '[',
                        _ => '{',
                    };
                    if stack.last().map(|(o, _, _)| *o) == Some(wants) {
                        stack.pop();
                    }
                }
                _ => {}
            }
            col += 1;
        }
        match at_error {
            Some((opener, depth)) if stack.len() >= depth => Some(opener),
            Some(_) => None,
            None => stack.pop(),
        }
    }

    /// When the parse position sits under an unclosed delimiter, say WHERE
    /// it was opened — "expected an operator" three lines later teaches
    /// nothing on its own.
    fn suggest_unclosed_opener(
        line: usize,
        column: usize,
        input: &str,
        suggestions: &mut Vec<ErrorSuggestion>,
    ) -> bool {
        if let Some((opener, oline, ocol)) = Self::unclosed_opener_before(input, line, column) {
            let closer = match opener {
                '(' => ')',
                '[' => ']',
                _ => '}',
            };
            suggestions.push(ErrorSuggestion {
                message: format!(
                    "Unclosed `{}` opened at line {}, column {}",
                    opener, oline, ocol
                ),
                fix: Some(format!("Add the matching `{}`", closer)),
                help: Some(format!(
                    "Everything after that `{}` is still inside it — the parser \
                     trips where the missing `{}` first matters, not where it \
                     belongs",
                    opener, closer
                )),
                severity: SuggestionSeverity::Error,
            });
            return true;
        }
        false
    }

    fn suggest_for_invalid_syntax(
        &self,
        message: &str,
        line: usize,
        column: usize,
        input: &str,
    ) -> Vec<ErrorSuggestion> {
        let mut suggestions = Vec::new();

        let lines: Vec<&str> = input.lines().collect();
        let line_content = if line > 0 && line <= lines.len() {
            lines[line - 1]
        } else {
            ""
        };

        // The bare-impl error names its own fix; the line heuristics below
        // read `impl Counter {` as unmatched brackets
        if message.starts_with("olang has no inherent impl blocks") {
            return suggestions;
        }

        Self::suggest_let_mut_typo(line_content, &mut suggestions);
        Self::suggest_unclosed_opener(line, column, input, &mut suggestions);

        // Check for common typos and mistakes
        if message.contains("integer") {
            suggestions.push(ErrorSuggestion {
                message: "Invalid integer format".to_string(),
                fix: Some(
                    "Use decimal (123), binary (0b1010), octal (0o123), or hex (0xFF) format"
                        .to_string(),
                ),
                help: Some(
                    "Integer literals support underscores for readability: 1_000_000".to_string(),
                ),
                severity: SuggestionSeverity::Error,
            });
        }

        if message.contains("float") {
            suggestions.push(ErrorSuggestion {
                message: "Invalid float format".to_string(),
                fix: Some(
                    "Use decimal point format: 3.14, 2.0, or scientific notation: 1e10".to_string(),
                ),
                help: Some(
                    "Float literals require a decimal point or scientific notation".to_string(),
                ),
                severity: SuggestionSeverity::Error,
            });
        }

        if message.contains("string") {
            suggestions.push(ErrorSuggestion {
                message: "Invalid string format".to_string(),
                fix: Some("Enclose strings in double quotes: \"hello world\"".to_string()),
                help: Some(
                    "Use raw strings for literals with backslashes: r\"C:\\path\\to\\file\""
                        .to_string(),
                ),
                severity: SuggestionSeverity::Error,
            });
        }

        // C-style `if cond { ... }` — the single most common habit from
        // other languages. Only `if`/`else` need the arrow; `while` and
        // `for` take braces directly, so the check is scoped to those two.
        let trimmed = line_content.trim_start();
        if (trimmed.starts_with("if ")
            || trimmed.starts_with("} else")
            || trimmed.starts_with("else"))
            && !line_content.contains("=>")
            && line_content.trim_end().ends_with('{')
        {
            let fixed = format!("{}=> {{", line_content.trim_end().trim_end_matches('{'));
            suggestions.push(ErrorSuggestion {
                message: "`if` takes an arrow before its branch".to_string(),
                fix: Some(format!("Write `{}`", fixed.trim_start())),
                help: Some(
                    "olang branches are `if cond => expr else => expr`; a block is an \
                     expression, so `if cond => { ... }` works too. Only `if`/`else` \
                     use `=>` — `while` and `for` take braces directly"
                        .to_string(),
                ),
                severity: SuggestionSeverity::Error,
            });
            return suggestions;
        }

        // Check for bracket mismatches
        if self.has_unmatched_brackets(line_content) {
            suggestions.push(ErrorSuggestion {
                message: "Unmatched brackets detected".to_string(),
                fix: Some(
                    "Check that all brackets, parentheses, and braces are properly matched"
                        .to_string(),
                ),
                help: Some(
                    "Use an editor with bracket matching to help identify issues".to_string(),
                ),
                severity: SuggestionSeverity::Error,
            });
        }

        // `p.x += 1`: a compound assignment writes a name or an element
        // (`n += 1`, `xs[i] += 1`, OL-311), not a field (OL-345)
        if let Some((name, op, rhs)) = compound_assignment(line_content)
            && let Some((record, field)) = name.rsplit_once('.')
        {
            suggestions.push(ErrorSuggestion {
                message: format!("`{op}=` assigns a name or an element, not a field"),
                fix: Some(format!(
                    "Write `{record} = {{ ...{record}, {field}: {name} {op} {rhs} }}`"
                )),
                help: Some(format!(
                    "`{record}` must be bound with `let mut` to be assigned again"
                )),
                severity: SuggestionSeverity::Hint,
            });
        } else if is_condition_with_assignment(line_content) {
            // `if x = 1 => …`: a comparison is `==`
            suggestions.push(ErrorSuggestion {
                message: "Possible assignment in a condition".to_string(),
                fix: Some("Use `==` to compare".to_string()),
                help: Some(
                    "`=` binds a name (`let x = …`) or assigns a `let mut` again (`x = …`)"
                        .to_string(),
                ),
                severity: SuggestionSeverity::Hint,
            });
        }

        // Check character at column position for specific suggestions
        if column > 0 && column <= line_content.len() {
            let char_at_pos = line_content.chars().nth(column - 1);
            if let Some(ch) = char_at_pos
                && ch == ';'
            {
                suggestions.push(ErrorSuggestion {
                    message: "Semicolons are not used in olang".to_string(),
                    fix: Some("Remove the semicolon".to_string()),
                    help: Some("olang uses newlines and expression-based syntax".to_string()),
                    severity: SuggestionSeverity::Error,
                });
            }
        }

        suggestions
    }

    fn suggest_for_unexpected_token(
        &self,
        token: &str,
        line: usize,
        column: usize,
        input: &str,
    ) -> Vec<ErrorSuggestion> {
        let mut suggestions = Vec::new();

        Self::suggest_unclosed_opener(line, column, input, &mut suggestions);

        // Common token-specific suggestions
        match token {
            ";" => {
                suggestions.push(ErrorSuggestion {
                    message: "Semicolons are not used in olang".to_string(),
                    fix: Some("Remove the semicolon".to_string()),
                    help: Some(
                        "olang uses newlines and expression-based syntax, not semicolons"
                            .to_string(),
                    ),
                    severity: SuggestionSeverity::Error,
                });
            }
            "=" => {
                suggestions.push(ErrorSuggestion {
                    message: "Unexpected assignment operator".to_string(),
                    fix: Some(
                        "Use `==` for comparison or `let` for variable declarations".to_string(),
                    ),
                    help: Some(
                        "Single `=` is only used in let declarations and function parameters"
                            .to_string(),
                    ),
                    severity: SuggestionSeverity::Error,
                });
            }
            ")" | "}" | "]" => {
                suggestions.push(ErrorSuggestion {
                    message: "Unexpected closing bracket".to_string(),
                    fix: Some(
                        "Check for missing opening bracket or extra closing bracket".to_string(),
                    ),
                    help: Some("Make sure all brackets are properly paired".to_string()),
                    severity: SuggestionSeverity::Error,
                });
            }
            _ => {
                // Generic token suggestions
                suggestions.push(ErrorSuggestion {
                    message: format!("Unexpected token: {}", token),
                    fix: Some("Check the syntax around this token".to_string()),
                    help: Some("Refer to the language documentation for valid syntax".to_string()),
                    severity: SuggestionSeverity::Error,
                });
            }
        }

        suggestions
    }

    fn suggest_for_generic_syntax_error(
        &self,
        _message: &str,
        input: &str,
    ) -> Vec<ErrorSuggestion> {
        let mut suggestions = Vec::new();

        // Analyze the input for common patterns
        if input.contains("console.log") {
            suggestions.push(ErrorSuggestion {
                message: "JavaScript-style console.log detected".to_string(),
                fix: Some("Use `println(...)` instead of `console.log(...)`".to_string()),
                help: Some("olang uses `println` for output, not `console.log`".to_string()),
                severity: SuggestionSeverity::Hint,
            });
        }

        if input.contains("printf") {
            suggestions.push(ErrorSuggestion {
                message: "C-style printf detected".to_string(),
                fix: Some(
                    "Use `println(...)` or string interpolation `\"Hello {name}\"`".to_string(),
                ),
                help: Some(
                    "olang uses `println` and string interpolation instead of printf".to_string(),
                ),
                severity: SuggestionSeverity::Hint,
            });
        }

        if input.contains("print(") && !input.contains("println(") {
            suggestions.push(ErrorSuggestion {
                message: "Use println for output".to_string(),
                fix: Some("Use `println(...)` instead of `print(...)`".to_string()),
                help: Some("olang's print function is called `println`".to_string()),
                severity: SuggestionSeverity::Hint,
            });
        }

        suggestions
    }

    fn suggest_for_generic_token_error(&self, token: &str, _input: &str) -> Vec<ErrorSuggestion> {
        // Similar to suggest_for_unexpected_token but without position info
        vec![ErrorSuggestion {
            message: format!("Unexpected token: {}", token),
            fix: Some("Check the syntax around this token".to_string()),
            help: Some("Refer to the language documentation for valid syntax".to_string()),
            severity: SuggestionSeverity::Error,
        }]
    }

    fn has_unmatched_brackets(&self, line: &str) -> bool {
        let mut paren_count = 0;
        let mut brace_count = 0;
        let mut bracket_count = 0;
        let mut in_string = false;
        let mut escape_next = false;

        for ch in line.chars() {
            if escape_next {
                escape_next = false;
                continue;
            }

            match ch {
                '"' if !in_string => in_string = true,
                '"' if in_string => in_string = false,
                '\\' if in_string => escape_next = true,
                '(' if !in_string => paren_count += 1,
                ')' if !in_string => paren_count -= 1,
                '{' if !in_string => brace_count += 1,
                '}' if !in_string => brace_count -= 1,
                '[' if !in_string => bracket_count += 1,
                ']' if !in_string => bracket_count -= 1,
                _ => {}
            }
        }

        paren_count != 0 || brace_count != 0 || bracket_count != 0
    }
}

/// One step of `Parser::rename_identifiers`: `pair` sits under `parent`,
/// is its `index`-th identifier child, and `offset` places a nested
/// parse (a template interpolation) in the whole source.
fn rename_walk(
    pair: Pair<Rule>,
    parent: Option<Rule>,
    index: usize,
    in_type_body: bool,
    offset: usize,
    renames: &std::collections::HashMap<String, String>,
    edits: &mut Vec<(usize, usize, String)>,
) -> Result<(), String> {
    let rule = pair.as_rule();
    if rule == Rule::identifier {
        let keyed_first = matches!(
            parent,
            Some(Rule::named_arg | Rule::field_value | Rule::struct_pattern_field)
        ) && index == 0;
        let not_a_value = matches!(
            parent,
            Some(
                Rule::call_expr
                    | Rule::index_target
                    | Rule::struct_field
                    | Rule::type_decl
                    | Rule::custom_type
                    | Rule::generic_type
                    | Rule::type_param
                    | Rule::enum_variant
                    | Rule::enum_variant_pattern
                    | Rule::struct_pattern
                    | Rule::struct_literal
                    | Rule::type_name_upper
                    | Rule::error_type_decl
                    | Rule::error_variant
                    | Rule::trait_decl
                    | Rule::trait_method
                    | Rule::impl_decl
                    | Rule::use_path
                    | Rule::use_item
                    | Rule::use_alias
            )
        );
        let method_name = in_type_body && parent == Some(Rule::function_decl) && index == 0;
        if !keyed_first
            && !not_a_value
            && !method_name
            && let Some(new) = renames.get(pair.as_str())
        {
            let span = pair.as_span();
            edits.push((offset + span.start(), offset + span.end(), new.clone()));
        }
        return Ok(());
    }
    if rule == Rule::template_raw_content {
        let content = pair.as_str();
        let base = offset + pair.as_span().start();
        for (start, end) in template_interpolations(content) {
            let segment = &content[start..end];
            let lead = segment.len() - segment.trim_start().len();
            let trimmed = segment.trim();
            if trimmed.is_empty() {
                continue;
            }
            let inner = <OlangParser as PestParser<Rule>>::parse(Rule::expr, trimmed)
                .map_err(|e| e.to_string())?;
            for p in inner {
                rename_walk(p, None, 0, false, base + start + lead, renames, edits)?;
            }
        }
        return Ok(());
    }
    let in_type_body = in_type_body || matches!(rule, Rule::impl_decl | Rule::trait_decl);
    let mut ident_index = 0;
    for child in pair.into_inner() {
        let is_ident = child.as_rule() == Rule::identifier;
        rename_walk(
            child,
            Some(rule),
            ident_index,
            // A method's own name stays; inside its body, names are values.
            in_type_body && (rule != Rule::function_decl || is_ident),
            offset,
            renames,
            edits,
        )?;
        if is_ident {
            ident_index += 1;
        }
    }
    Ok(())
}

/// The byte ranges of a template's `${…}` interpolations, inside
/// `content` (the text between the backticks), as `parse_template_content`
/// finds them.
fn template_interpolations(content: &str) -> Vec<(usize, usize)> {
    let bytes = content.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'$' if bytes.get(i + 1) == Some(&b'{') => {
                let start = i + 2;
                let mut depth = 1;
                let mut j = start;
                let mut in_string = false;
                let mut escaped = false;
                while j < bytes.len() {
                    let c = bytes[j];
                    if in_string {
                        if escaped {
                            escaped = false;
                        } else if c == b'\\' {
                            escaped = true;
                        } else if c == b'"' {
                            in_string = false;
                        }
                    } else if c == b'"' {
                        in_string = true;
                    } else if c == b'{' {
                        depth += 1;
                    } else if c == b'}' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    j += 1;
                }
                out.push((start, j.min(bytes.len())));
                i = j + 1;
            }
            _ => i += 1,
        }
    }
    out
}

/// `name op= rhs` on a line (`total += 1`, `p.x *= 2`): its name, the
/// operator and the right-hand side.
fn compound_assignment(line: &str) -> Option<(String, String, String)> {
    let t = line.trim();
    for op in ["+", "-", "*", "/", "%"] {
        let pat = format!("{op}=");
        let Some(at) = t.find(&pat) else { continue };
        let name = t[..at].trim();
        let rhs = t[at + pat.len()..].trim();
        let is_name = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
            && !name.starts_with(|c: char| c.is_ascii_digit());
        if is_name && !rhs.is_empty() && !rhs.starts_with('=') {
            return Some((name.to_string(), op.to_string(), rhs.to_string()));
        }
    }
    None
}

/// An `if`/`while` line whose condition holds a lone `=` (not `==`, `!=`,
/// `<=`, `>=` or an arm's `=>`).
fn is_condition_with_assignment(line: &str) -> bool {
    let t = line.trim_start();
    if !(t.starts_with("if ") || t.starts_with("while ") || t.contains(" if ")) {
        return false;
    }
    let cond = t.split("=>").next().unwrap_or(t);
    let cleaned = cond
        .replace("==", "")
        .replace("!=", "")
        .replace("<=", "")
        .replace(">=", "");
    cleaned.contains('=')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_enhanced_string_escapes() {
        let parser = Parser::new();

        // Test basic string parsing
        let input = r#""Hello\nWorld""#;
        let result = parser.parse(input);
        assert!(
            result.is_ok(),
            "Failed to parse string with escape sequence: {:?}",
            result
        );

        // Test unicode escapes
        let input = r#""Hello\u0041""#;
        let result = parser.parse(input);
        assert!(
            result.is_ok(),
            "Failed to parse string with unicode escape: {:?}",
            result
        );

        // Test escaped quotes
        let input = r#""He said \"Hello\"""#;
        let result = parser.parse(input);
        assert!(
            result.is_ok(),
            "Failed to parse string with escaped quotes: {:?}",
            result
        );
    }

    #[test]
    fn test_named_arguments_parsing() {
        let parser = Parser::new();

        // Test function call with named arguments
        let input = "greet(name: \"Alice\", age: 25)";
        let result = parser.parse(input);
        assert!(
            result.is_ok(),
            "Failed to parse named arguments: {:?}",
            result
        );

        if let Ok(program) = result {
            assert_eq!(program.statements.len(), 1);
            if let Statement::Expression(Expr::Call { arguments, .. }) =
                program.statements[0].unwrapped()
            {
                assert_eq!(arguments.len(), 2);

                // Check first argument is named
                if let Argument::Named { name, .. } = &arguments[0] {
                    assert_eq!(name, "name");
                } else {
                    panic!("Expected named argument, got: {:?}", arguments[0]);
                }

                // Check second argument is named
                if let Argument::Named { name, .. } = &arguments[1] {
                    assert_eq!(name, "age");
                } else {
                    panic!("Expected named argument, got: {:?}", arguments[1]);
                }
            } else {
                panic!("Expected function call, got: {:?}", program.statements[0]);
            }
        }
    }

    #[test]
    fn test_mixed_arguments_parsing() {
        let parser = Parser::new();

        // Test function call with mixed positional and named arguments
        let input = "connect(\"localhost\", port: 8080, timeout: 30)";
        let result = parser.parse(input);
        assert!(
            result.is_ok(),
            "Failed to parse mixed arguments: {:?}",
            result
        );

        if let Ok(program) = result {
            assert_eq!(program.statements.len(), 1);
            if let Statement::Expression(Expr::Call { arguments, .. }) =
                program.statements[0].unwrapped()
            {
                assert_eq!(arguments.len(), 3);

                // Check first argument is positional
                assert!(matches!(arguments[0], Argument::Positional(_)));

                // Check second argument is named
                if let Argument::Named { name, .. } = &arguments[1] {
                    assert_eq!(name, "port");
                } else {
                    panic!("Expected named argument, got: {:?}", arguments[1]);
                }

                // Check third argument is named
                if let Argument::Named { name, .. } = &arguments[2] {
                    assert_eq!(name, "timeout");
                } else {
                    panic!("Expected named argument, got: {:?}", arguments[2]);
                }
            } else {
                panic!("Expected function call, got: {:?}", program.statements[0]);
            }
        }
    }

    #[test]
    fn test_positional_arguments_still_work() {
        let parser = Parser::new();

        // Test function call with only positional arguments
        let input = "add(1, 2, 3)";
        let result = parser.parse(input);
        assert!(
            result.is_ok(),
            "Failed to parse positional arguments: {:?}",
            result
        );

        if let Ok(program) = result {
            assert_eq!(program.statements.len(), 1);
            if let Statement::Expression(Expr::Call { arguments, .. }) =
                program.statements[0].unwrapped()
            {
                assert_eq!(arguments.len(), 3);

                // All arguments should be positional
                for arg in arguments {
                    assert!(matches!(arg, Argument::Positional(_)));
                }
            } else {
                panic!("Expected function call, got: {:?}", program.statements[0]);
            }
        }
    }

    #[test]
    fn test_complex_named_argument_values() {
        let parser = Parser::new();

        // Test named arguments with complex expressions
        let input = "process(data: [1, 2, 3], transform: (x) => x * 2, config: {debug: true})";
        let result = parser.parse(input);
        assert!(
            result.is_ok(),
            "Failed to parse complex named arguments: {:?}",
            result
        );

        if let Ok(program) = result {
            assert_eq!(program.statements.len(), 1);
            if let Statement::Expression(Expr::Call { arguments, .. }) =
                program.statements[0].unwrapped()
            {
                assert_eq!(arguments.len(), 3);

                // Check all arguments are named with proper names
                let names: Vec<&str> = arguments
                    .iter()
                    .map(|arg| match arg {
                        Argument::Named { name, .. } => name.as_str(),
                        _ => panic!("Expected named argument"),
                    })
                    .collect();

                assert_eq!(names, vec!["data", "transform", "config"]);
            } else {
                panic!("Expected function call, got: {:?}", program.statements[0]);
            }
        }
    }

    #[test]
    fn test_nested_function_calls_with_named_args() {
        let parser = Parser::new();

        // Test nested function calls with named arguments
        let input = "outer(inner(value: 42), name: \"test\")";
        let result = parser.parse(input);
        assert!(
            result.is_ok(),
            "Failed to parse nested calls with named arguments: {:?}",
            result
        );

        if let Ok(program) = result {
            assert_eq!(program.statements.len(), 1);
            if let Statement::Expression(Expr::Call { arguments, .. }) =
                program.statements[0].unwrapped()
            {
                assert_eq!(arguments.len(), 2);

                // First argument should be positional (the inner call)
                assert!(matches!(arguments[0], Argument::Positional(_)));

                // Second argument should be named
                if let Argument::Named { name, .. } = &arguments[1] {
                    assert_eq!(name, "name");
                } else {
                    panic!("Expected named argument, got: {:?}", arguments[1]);
                }
            } else {
                panic!("Expected function call, got: {:?}", program.statements[0]);
            }
        }
    }

    // Regression: deeply nested parentheses once triggered catastrophic
    // exponential-time backtracking because grouping `(e)` and the `tuple`
    // literal were two separate `(`-prefixed alternatives in `primary`. A plain
    // `((((…))))` made the tuple branch parse the inner expression, fail at the
    // missing comma, then the grouping branch re-parse it — doubling the work at
    // every nesting level, so ~25 levels hung indefinitely. `paren_expr` now
    // parses the inner expression exactly once. Parsing must be roughly linear;
    // a generous wall-clock bound turns any regression back into a hang into a
    // failing test rather than a stuck suite.
    #[test]
    fn test_deeply_nested_parens_parse_in_linear_time() {
        use crate::clock::Instant;
        use std::time::Duration;

        // Recursive-descent AST building needs a deep stack for 100 nested
        // levels; a debug test thread's default 2 MiB stack overflows on the
        // recursion alone (unrelated to the backtracking bug this guards). Run
        // on a generously sized stack so the test is deterministic in both debug
        // and release, then let the time bound catch any exponential regression.
        std::thread::Builder::new()
            .stack_size(256 * 1024 * 1024)
            .spawn(|| {
                let parser = Parser::new();
                for depth in [25usize, 100] {
                    let input = format!("{}1{}", "(".repeat(depth), ")".repeat(depth));
                    let start = Instant::now();
                    let result = parser.parse(&input);
                    let elapsed = start.elapsed();
                    assert!(
                        result.is_ok(),
                        "Failed to parse {depth}-deep parenthesized expression: {result:?}",
                    );
                    assert!(
                        elapsed < Duration::from_secs(2),
                        "Parsing {depth}-deep parens took {elapsed:?}; expected roughly linear \
                         time (exponential backtracking has regressed)",
                    );
                }
            })
            .expect("spawn parser thread")
            .join()
            .expect("deeply-nested-paren parsing panicked or overflowed its stack");
    }

    // Guard the semantics the exponential-backtracking fix had to preserve: one
    // inner expression is a grouping (unwrapped), two or more is a tuple, and
    // nesting composes both.
    #[test]
    fn test_paren_grouping_vs_tuple_semantics() {
        let parser = Parser::new();

        let grouping = parser.parse("(2 + 3) * 4").expect("grouping should parse");
        assert!(
            matches!(
                grouping.statements[0].unwrapped(),
                Statement::Expression(Expr::BinaryOp { .. })
            ),
            "grouping should unwrap to its inner expression, got: {:?}",
            grouping.statements[0]
        );

        let tuple = parser.parse("(1, 2, 3)").expect("tuple should parse");
        if let Statement::Expression(Expr::Tuple(items)) = tuple.statements[0].unwrapped() {
            assert_eq!(items.len(), 3, "expected a 3-element tuple");
        } else {
            panic!("expected a tuple, got: {:?}", tuple.statements[0]);
        }

        let nested = parser
            .parse("((1, 2), (3, 4))")
            .expect("nested tuple should parse");
        if let Statement::Expression(Expr::Tuple(items)) = nested.statements[0].unwrapped() {
            assert_eq!(items.len(), 2, "outer tuple should have 2 elements");
            assert!(
                matches!(&items[0], Expr::Tuple(inner) if inner.len() == 2),
                "first element should itself be a 2-tuple, got: {:?}",
                items[0]
            );
        } else {
            panic!("expected a nested tuple, got: {:?}", nested.statements[0]);
        }

        assert!(
            parser.parse("(x) => x + 1").is_ok(),
            "single-parameter lambda should still parse"
        );
        assert!(
            parser.parse("(a, b) => a * b").is_ok(),
            "multi-parameter lambda should still parse"
        );
    }
}
