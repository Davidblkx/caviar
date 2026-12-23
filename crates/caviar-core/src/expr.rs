//! Small deterministic expression language over [`RRValue`], used by `switch` cases,
//! `transform` and `{{ ... }}` placeholders.
//!
//! ```text
//! $amount_cents > 10000 && contains(lower($vendor), "edp")
//! triage.$branch == "invoice" || exists($input.file_ids)
//! parse_pdf.full_text ?? ""
//! ```
//!
//! Precedence, highest first: unary `!` `-`; comparisons `== != < <= > >=`; `??`; `&&`; `||`.
//! References use the interpolation path syntax (see [`crate::interpolate`]). A reference to
//! something that does not exist is `null`. `null` works with `==`, `!=`, `??`, `exists` and
//! `is_empty`; ordering, boolean operators and the other functions report a type error.
//! `&&` and `||` short-circuit, so `exists(a.b) && a.b > 1` never fails. So does
//! `if(condition, then, else)`, which evaluates only the branch it returns.
//!
//! Array helpers: `first`, `last`, `pluck(arr, "a.b")`, `join(arr, sep)`, `flatten`,
//! `unique`, `sum`, and `map` / `filter` / `find(arr, "expr")`, whose expression string is
//! evaluated per element with `$item` and `$index` bound (outer references still work):
//!
//! ```text
//! filter($items, "$item.amount > 100 && $item.currency == $input.currency")
//! sum(map($lines, "$item.cents"))
//! ```
//!
//! Time: `now`, `today`, `is_after_today(date)` and `is_before_today(date)` read the scope's
//! clock, which is in the configured `general.timezone`.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

use chrono::{DateTime, NaiveDate, SecondsFormat};
use chrono_tz::Tz;
use rr_value::RRValue;

use crate::interpolate::{InterpolationScope, ItemBinding, render, render_path};

/// Largest compiled regex accepted by `regex_extract`, bounding memory use.
const REGEX_SIZE_LIMIT: usize = 1 << 20;

/// Deepest nesting of `map` / `filter` / `find` expressions.
const MAX_ITEM_DEPTH: usize = 8;

/// Largest expression accepted by the parser, in tokens and in nesting. The parser and the
/// syntax tree are recursive, so without a bound a huge input would overflow the stack.
const MAX_TOKENS: usize = 10_000;
const MAX_PARSE_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ExprError {
    #[error("syntax error at {pos}: {message}")]
    Syntax { pos: usize, message: String },
    #[error("type error: {0}")]
    Type(String),
    /// A type error caused by a `null` operand, which `switch` cases treat as false.
    #[error("type error: {0}")]
    NullType(String),
    #[error("invalid regex: {0}")]
    InvalidRegex(String),
}

impl ExprError {
    /// Whether the error comes from using `null` where another type is needed.
    pub fn is_null_type(&self) -> bool {
        matches!(self, Self::NullType(_))
    }
}

fn syntax(pos: usize, message: impl Into<String>) -> ExprError {
    ExprError::Syntax {
        pos,
        message: message.into(),
    }
}

fn type_err(message: impl Into<String>) -> ExprError {
    ExprError::Type(message.into())
}

/// A value's type as expressions spell it (`null`, not `none`).
fn type_name(v: &RRValue) -> &'static str {
    if v.is_none() { "null" } else { v.type_name() }
}

/// The type error for using `v` where its type does not fit.
fn type_err_for(v: &RRValue, message: impl Into<String>) -> ExprError {
    if v.is_none() {
        ExprError::NullType(message.into())
    } else {
        type_err(message)
    }
}

/// Root of a reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefRoot {
    /// `$` / `$field`: output of the previous node.
    Prev,
    /// `$input`: the job's trigger payload.
    Input,
    /// `$job`: `{ id, workflow_id, correlation_id }`.
    Job,
    /// `node_id`: output of an earlier node; `node_id.$branch` is the branch it took.
    Node(String),
}

/// A parsed reference such as `triage.items.0."odd.key"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub root: RefRoot,
    /// Remaining path segments (`text`, `quoted`).
    pub segments: Vec<(String, bool)>,
}

impl Reference {
    /// `rr-value` path of the segments, or `None` for the whole value.
    pub fn path(&self) -> Option<String> {
        (!self.segments.is_empty()).then(|| render_path(&self.segments))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Func {
    If,
    Contains,
    StartsWith,
    EndsWith,
    IsEmpty,
    Exists,
    Len,
    Lower,
    Upper,
    Trim,
    Concat,
    ToCents,
    RegexExtract,
    First,
    Last,
    Get,
    Pluck,
    Filter,
    Map,
    Find,
    Join,
    Flatten,
    Unique,
    Sum,
    Now,
    Today,
    IsAfterToday,
    IsBeforeToday,
}

/// Documentation of one built-in function, shown by the expression editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExprFunctionMeta {
    pub func: Func,
    pub name: &'static str,
    /// `string`, `collection`, `check`, `number` or `time`.
    pub category: &'static str,
    /// E.g. `contains(haystack, needle)`.
    pub signature: &'static str,
    pub description: &'static str,
    pub example: &'static str,
}

/// Every built-in function. The parser resolves names through this table, so a function
/// cannot be called without being documented here.
const CATALOG: &[ExprFunctionMeta] = &[
    ExprFunctionMeta {
        func: Func::If,
        name: "if",
        category: "check",
        signature: "if(condition, then_value, else_value)",
        description: "Returns `then_value` when `condition` is `true`, otherwise `else_value`. Only the chosen branch is evaluated.",
        example: "if($amount > 100, \"high\", \"low\")",
    },
    ExprFunctionMeta {
        func: Func::Exists,
        name: "exists",
        category: "check",
        signature: "exists(value)",
        description: "Returns `true` if the value exists and is not `null`.",
        example: "exists($tracking_id)",
    },
    ExprFunctionMeta {
        func: Func::IsEmpty,
        name: "is_empty",
        category: "check",
        signature: "is_empty(value)",
        description: "Returns `true` for `null`, `\"\"`, `[]` or `{}`.",
        example: "is_empty($input.file_ids)",
    },
    ExprFunctionMeta {
        func: Func::Contains,
        name: "contains",
        category: "string",
        signature: "contains(haystack, needle)",
        description: "Checks whether a string contains a substring, an array contains an element, or a map contains a key.",
        example: "contains(lower($vendor), \"edp\")",
    },
    ExprFunctionMeta {
        func: Func::StartsWith,
        name: "starts_with",
        category: "string",
        signature: "starts_with(text, prefix)",
        description: "Returns `true` if `text` starts with `prefix`.",
        example: "starts_with($subject, \"Invoice\")",
    },
    ExprFunctionMeta {
        func: Func::EndsWith,
        name: "ends_with",
        category: "string",
        signature: "ends_with(text, suffix)",
        description: "Returns `true` if `text` ends with `suffix`.",
        example: "ends_with($filename, \".pdf\")",
    },
    ExprFunctionMeta {
        func: Func::Lower,
        name: "lower",
        category: "string",
        signature: "lower(text)",
        description: "Converts a string to lowercase.",
        example: "lower($vendor)",
    },
    ExprFunctionMeta {
        func: Func::Upper,
        name: "upper",
        category: "string",
        signature: "upper(text)",
        description: "Converts a string to uppercase.",
        example: "upper($currency)",
    },
    ExprFunctionMeta {
        func: Func::Trim,
        name: "trim",
        category: "string",
        signature: "trim(text)",
        description: "Strips leading and trailing whitespace.",
        example: "trim($name)",
    },
    ExprFunctionMeta {
        func: Func::Concat,
        name: "concat",
        category: "string",
        signature: "concat(a, b, ...)",
        description: "Concatenates one or more values into a single string. Numbers and booleans are formatted as text; `null` is treated as empty.",
        example: "concat(\"INV-\", $reference)",
    },
    ExprFunctionMeta {
        func: Func::RegexExtract,
        name: "regex_extract",
        category: "string",
        signature: "regex_extract(text, pattern, group?)",
        description: "Extracts a regex match: the first capture group by default (the whole match if there is none), or the group with the given index. Returns `null` if nothing matches.",
        example: "regex_extract($subject, \"Order #([0-9]+)\")",
    },
    ExprFunctionMeta {
        func: Func::ToCents,
        name: "to_cents",
        category: "number",
        signature: "to_cents(value)",
        description: "Parses a number or formatted currency string (e.g. `\"12,50 €\"`) into integer cents.",
        example: "to_cents($total)",
    },
    ExprFunctionMeta {
        func: Func::Sum,
        name: "sum",
        category: "number",
        signature: "sum(array)",
        description: "Adds an array of numbers. The result is an integer if every element is one, else a float.",
        example: "sum(pluck($lines, \"amount\"))",
    },
    ExprFunctionMeta {
        func: Func::Len,
        name: "len",
        category: "collection",
        signature: "len(value)",
        description: "Returns the number of characters in a string, or of elements in an array or map.",
        example: "len($items) > 0",
    },
    ExprFunctionMeta {
        func: Func::First,
        name: "first",
        category: "collection",
        signature: "first(array)",
        description: "Returns the first element of an array, or `null` if it is empty.",
        example: "first($input.file_ids)",
    },
    ExprFunctionMeta {
        func: Func::Last,
        name: "last",
        category: "collection",
        signature: "last(array)",
        description: "Returns the last element of an array, or `null` if it is empty.",
        example: "last($messages)",
    },
    ExprFunctionMeta {
        func: Func::Get,
        name: "get",
        category: "collection",
        signature: "get(collection, key)",
        description: "Looks up a dynamic key in a map, or a 0-based index in an array. Returns `null` if it is missing.",
        example: "get(cats.by_name, classify.choice)",
    },
    ExprFunctionMeta {
        func: Func::Pluck,
        name: "pluck",
        category: "collection",
        signature: "pluck(array, path)",
        description: "Takes the field at a dot path from each element of an array. Missing paths become `null`.",
        example: "pluck($items, \"vendor.name\")",
    },
    ExprFunctionMeta {
        func: Func::Map,
        name: "map",
        category: "collection",
        signature: "map(array, expr)",
        description: "Evaluates `expr` for each element (`$item`, `$index`) and returns the results as an array.",
        example: "map($lines, \"$item.cents\")",
    },
    ExprFunctionMeta {
        func: Func::Filter,
        name: "filter",
        category: "collection",
        signature: "filter(array, expr)",
        description: "Keeps the elements for which `expr` (`$item`, `$index`) is truthy.",
        example: "filter($items, \"$item.amount > 100\")",
    },
    ExprFunctionMeta {
        func: Func::Find,
        name: "find",
        category: "collection",
        signature: "find(array, expr)",
        description: "Returns the first element for which `expr` (`$item`, `$index`) is truthy, or `null`.",
        example: "find($items, \"$item.id == $input.id\")",
    },
    ExprFunctionMeta {
        func: Func::Join,
        name: "join",
        category: "collection",
        signature: "join(array, separator)",
        description: "Joins the non-null elements into a string with `separator` between them.",
        example: "join($tags, \", \")",
    },
    ExprFunctionMeta {
        func: Func::Flatten,
        name: "flatten",
        category: "collection",
        signature: "flatten(array)",
        description: "Flattens one level of nested arrays.",
        example: "flatten(pluck($orders, \"items\"))",
    },
    ExprFunctionMeta {
        func: Func::Unique,
        name: "unique",
        category: "collection",
        signature: "unique(array)",
        description: "Removes duplicate elements and keeps the original order.",
        example: "unique(pluck($items, \"vendor\"))",
    },
    ExprFunctionMeta {
        func: Func::Now,
        name: "now",
        category: "time",
        signature: "now()",
        description: "Returns the current date and time in the configured timezone as an RFC 3339 string.",
        example: "now()",
    },
    ExprFunctionMeta {
        func: Func::Today,
        name: "today",
        category: "time",
        signature: "today()",
        description: "Returns today's date in the configured timezone as `YYYY-MM-DD`.",
        example: "today()",
    },
    ExprFunctionMeta {
        func: Func::IsAfterToday,
        name: "is_after_today",
        category: "time",
        signature: "is_after_today(date)",
        description: "Returns `true` if `date` (`YYYY-MM-DD` or RFC 3339) is after today in the configured timezone.",
        example: "is_after_today($due_date)",
    },
    ExprFunctionMeta {
        func: Func::IsBeforeToday,
        name: "is_before_today",
        category: "time",
        signature: "is_before_today(date)",
        description: "Returns `true` if `date` (`YYYY-MM-DD` or RFC 3339) is before today in the configured timezone.",
        example: "is_before_today($due_date)",
    },
];

impl Func {
    /// Documentation of every built-in function.
    pub fn catalog() -> &'static [ExprFunctionMeta] {
        CATALOG
    }

    fn parse(name: &str) -> Option<Self> {
        CATALOG.iter().find(|m| m.name == name).map(|m| m.func)
    }

    fn arity(self) -> (usize, usize) {
        match self {
            Self::Now | Self::Today => (0, 0),
            Self::If => (3, 3),
            Self::Contains
            | Self::StartsWith
            | Self::EndsWith
            | Self::Get
            | Self::Pluck
            | Self::Filter
            | Self::Map
            | Self::Find
            | Self::Join => (2, 2),
            Self::RegexExtract => (2, 3),
            Self::Concat => (1, usize::MAX),
            _ => (1, 1),
        }
    }
}

/// Expression syntax tree.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Literal(RRValue),
    Ref(Reference),
    Array(Vec<Expr>),
    Map(Vec<(String, Expr)>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Cmp(CmpOp, Box<Expr>, Box<Expr>),
    Coalesce(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Call(Func, Vec<Expr>),
}

// ---------------------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Str(String),
    Int(i64),
    Float(f64),
    True,
    False,
    Null,
    Ref(Reference),
    Func(String),
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Not,
    Minus,
    Cmp(CmpOp),
    And,
    Or,
    Coalesce,
}

struct Lexer {
    chars: Vec<char>,
    pos: usize,
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

impl Lexer {
    fn new(src: &str) -> Self {
        Self {
            chars: src.chars().collect(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn tokens(mut self) -> Result<Vec<(usize, Tok)>, ExprError> {
        let mut out = Vec::new();
        loop {
            while self.peek().is_some_and(char::is_whitespace) {
                self.pos += 1;
            }
            let start = self.pos;
            let Some(c) = self.peek() else { break };
            let two = (c, self.peek_at(1));
            let tok = match two {
                ('=', Some('=')) => self.take(2, Tok::Cmp(CmpOp::Eq)),
                ('!', Some('=')) => self.take(2, Tok::Cmp(CmpOp::Ne)),
                ('<', Some('=')) => self.take(2, Tok::Cmp(CmpOp::Le)),
                ('>', Some('=')) => self.take(2, Tok::Cmp(CmpOp::Ge)),
                ('&', Some('&')) => self.take(2, Tok::And),
                ('|', Some('|')) => self.take(2, Tok::Or),
                ('?', Some('?')) => self.take(2, Tok::Coalesce),
                ('<', _) => self.take(1, Tok::Cmp(CmpOp::Lt)),
                ('>', _) => self.take(1, Tok::Cmp(CmpOp::Gt)),
                ('!', _) => self.take(1, Tok::Not),
                ('-', _) => self.take(1, Tok::Minus),
                ('(', _) => self.take(1, Tok::LParen),
                (')', _) => self.take(1, Tok::RParen),
                ('[', _) => self.take(1, Tok::LBracket),
                (']', _) => self.take(1, Tok::RBracket),
                ('{', _) => self.take(1, Tok::LBrace),
                ('}', _) => self.take(1, Tok::RBrace),
                (',', _) => self.take(1, Tok::Comma),
                (':', _) => self.take(1, Tok::Colon),
                ('"', _) => Tok::Str(self.string()?),
                (c, _) if c.is_ascii_digit() => self.number()?,
                (c, _) if c == '$' || c.is_ascii_alphabetic() || c == '_' => self.reference()?,
                (c, _) => return Err(syntax(start, format!("unexpected character `{c}`"))),
            };
            out.push((start, tok));
        }
        Ok(out)
    }

    fn take(&mut self, n: usize, tok: Tok) -> Tok {
        self.pos += n;
        tok
    }

    /// `"..."` with `\"`, `\\`, `\n` and `\t` escapes.
    fn string(&mut self) -> Result<String, ExprError> {
        let start = self.pos;
        self.pos += 1;
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err(syntax(start, "unterminated string")),
                Some('"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some('\\') => {
                    let escaped = match self.peek_at(1) {
                        Some('"') => '"',
                        Some('\\') => '\\',
                        Some('n') => '\n',
                        Some('t') => '\t',
                        _ => return Err(syntax(self.pos, "unknown escape")),
                    };
                    out.push(escaped);
                    self.pos += 2;
                }
                Some(c) => {
                    out.push(c);
                    self.pos += 1;
                }
            }
        }
    }

    fn number(&mut self) -> Result<Tok, ExprError> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        let is_float =
            self.peek() == Some('.') && self.peek_at(1).is_some_and(|c| c.is_ascii_digit());
        if is_float {
            self.pos += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        if is_float {
            text.parse::<f64>()
                .ok()
                .filter(|f| f.is_finite())
                .map(Tok::Float)
                .ok_or_else(|| syntax(start, "invalid number"))
        } else {
            text.parse::<i64>()
                .map(Tok::Int)
                .map_err(|_| syntax(start, "integer out of range"))
        }
    }

    fn ident(&mut self) -> String {
        let start = self.pos;
        while self.peek().is_some_and(is_ident_char) {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    /// A path such as `$`, `$input.a.0`, `node.$branch` or `node."x.y"`; or a keyword, or a
    /// function name when followed by `(`.
    fn reference(&mut self) -> Result<Tok, ExprError> {
        let start = self.pos;
        let first = if self.peek() == Some('$') {
            self.pos += 1;
            format!("${}", self.ident())
        } else {
            self.ident()
        };
        let mut segments: Vec<(String, bool)> = Vec::new();
        while self.peek() == Some('.') {
            match self.peek_at(1) {
                Some('"') => {
                    self.pos += 1;
                    segments.push((self.string()?, true));
                }
                Some('$') => {
                    self.pos += 2;
                    segments.push((format!("${}", self.ident()), false));
                }
                Some(c) if is_ident_char(c) => {
                    self.pos += 1;
                    segments.push((self.ident(), false));
                }
                _ => return Err(syntax(self.pos, "expected a path segment after `.`")),
            }
        }

        if segments.is_empty() && !first.starts_with('$') {
            match first.as_str() {
                "true" => return Ok(Tok::True),
                "false" => return Ok(Tok::False),
                "null" => return Ok(Tok::Null),
                _ => {}
            }
            let mut look = self.pos;
            while self.chars.get(look).is_some_and(|c| c.is_whitespace()) {
                look += 1;
            }
            if self.chars.get(look) == Some(&'(') {
                return Ok(Tok::Func(first));
            }
        }

        let root = match first.as_str() {
            "$" => RefRoot::Prev,
            "$input" => RefRoot::Input,
            "$job" => RefRoot::Job,
            s if s.starts_with('$') => {
                segments.insert(0, (s[1..].to_owned(), false));
                RefRoot::Prev
            }
            _ => RefRoot::Node(first),
        };
        if segments
            .iter()
            .any(|(text, quoted)| !quoted && text == "$branch")
            && !(matches!(root, RefRoot::Node(_)) && segments.len() == 1)
        {
            return Err(syntax(
                start,
                "`$branch` is only valid as `node_id.$branch`",
            ));
        }
        Ok(Tok::Ref(Reference { root, segments }))
    }
}

// ---------------------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------------------

struct Parser {
    toks: Vec<(usize, Tok)>,
    i: usize,
    end: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|(_, t)| t)
    }

    fn pos(&self) -> usize {
        self.toks.get(self.i).map_or(self.end, |(p, _)| *p)
    }

    fn eat(&mut self, tok: &Tok) -> bool {
        if self.peek() == Some(tok) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, tok: &Tok, what: &str) -> Result<(), ExprError> {
        if self.eat(tok) {
            Ok(())
        } else {
            Err(syntax(self.pos(), format!("expected {what}")))
        }
    }

    fn or(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.and()?;
        while self.eat(&Tok::Or) {
            left = Expr::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.coalesce()?;
        while self.eat(&Tok::And) {
            left = Expr::And(Box::new(left), Box::new(self.coalesce()?));
        }
        Ok(left)
    }

    fn coalesce(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.comparison()?;
        while self.eat(&Tok::Coalesce) {
            left = Expr::Coalesce(Box::new(left), Box::new(self.comparison()?));
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<Expr, ExprError> {
        let left = self.unary()?;
        if let Some(Tok::Cmp(op)) = self.peek().cloned() {
            self.i += 1;
            let right = self.unary()?;
            if matches!(self.peek(), Some(Tok::Cmp(_))) {
                return Err(syntax(
                    self.pos(),
                    "comparisons cannot be chained; use && to combine them",
                ));
            }
            return Ok(Expr::Cmp(op, Box::new(left), Box::new(right)));
        }
        Ok(left)
    }

    /// Every nested expression passes through here, so this is where depth is counted.
    fn unary(&mut self) -> Result<Expr, ExprError> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(syntax(self.pos(), "expression is nested too deeply"));
        }
        self.depth += 1;
        let expr = self.unary_inner();
        self.depth -= 1;
        expr
    }

    fn unary_inner(&mut self) -> Result<Expr, ExprError> {
        if self.eat(&Tok::Not) {
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        if self.eat(&Tok::Minus) {
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr, ExprError> {
        let pos = self.pos();
        let Some(tok) = self.peek().cloned() else {
            return Err(syntax(pos, "unexpected end of expression"));
        };
        self.i += 1;
        Ok(match tok {
            Tok::Str(s) => Expr::Literal(RRValue::from(s)),
            Tok::Int(n) => Expr::Literal(RRValue::Int(n)),
            Tok::Float(f) => Expr::Literal(RRValue::Float(f)),
            Tok::True => Expr::Literal(RRValue::Bool(true)),
            Tok::False => Expr::Literal(RRValue::Bool(false)),
            Tok::Null => Expr::Literal(RRValue::None),
            Tok::Ref(r) => Expr::Ref(r),
            Tok::LParen => {
                let inner = self.or()?;
                self.expect(&Tok::RParen, "`)`")?;
                inner
            }
            Tok::LBracket => {
                let mut items = Vec::new();
                if !self.eat(&Tok::RBracket) {
                    loop {
                        items.push(self.or()?);
                        if self.eat(&Tok::RBracket) {
                            break;
                        }
                        self.expect(&Tok::Comma, "`,` or `]`")?;
                    }
                }
                Expr::Array(items)
            }
            Tok::LBrace => {
                let mut entries = Vec::new();
                if !self.eat(&Tok::RBrace) {
                    loop {
                        let key = match self.peek().cloned() {
                            Some(Tok::Str(s)) => s,
                            Some(Tok::Ref(Reference {
                                root: RefRoot::Node(name),
                                segments,
                                ..
                            })) if segments.is_empty() => name,
                            _ => return Err(syntax(self.pos(), "expected a map key")),
                        };
                        self.i += 1;
                        self.expect(&Tok::Colon, "`:`")?;
                        entries.push((key, self.or()?));
                        if self.eat(&Tok::RBrace) {
                            break;
                        }
                        self.expect(&Tok::Comma, "`,` or `}`")?;
                    }
                }
                Expr::Map(entries)
            }
            Tok::Func(name) => {
                let func = Func::parse(&name)
                    .ok_or_else(|| syntax(pos, format!("unknown function `{name}`")))?;
                self.expect(&Tok::LParen, "`(`")?;
                let mut args = Vec::new();
                if !self.eat(&Tok::RParen) {
                    loop {
                        args.push(self.or()?);
                        if self.eat(&Tok::RParen) {
                            break;
                        }
                        self.expect(&Tok::Comma, "`,` or `)`")?;
                    }
                }
                let (min, max) = func.arity();
                if args.len() < min || args.len() > max {
                    let expected = if min == max {
                        min.to_string()
                    } else if max == usize::MAX {
                        format!("at least {min}")
                    } else {
                        format!("{min} to {max}")
                    };
                    return Err(syntax(
                        pos,
                        format!("`{name}` takes {expected} argument(s), got {}", args.len()),
                    ));
                }
                if func == Func::RegexExtract
                    && let Expr::Literal(RRValue::String(pattern)) = &args[1]
                {
                    compile_regex(pattern)?;
                }
                // A literal per-item expression is checked now, like a literal regex.
                if matches!(func, Func::Filter | Func::Map | Func::Find)
                    && let Expr::Literal(RRValue::String(src)) = &args[1]
                {
                    parse_expr(src)
                        .map_err(|e| syntax(pos, format!("in the `{name}` expression: {e}")))?;
                }
                Expr::Call(func, args)
            }
            other => return Err(syntax(pos, format!("unexpected token {other:?}"))),
        })
    }
}

/// Parses an expression. Unknown functions, wrong argument counts and invalid literal
/// regex patterns are reported here, so workflows can be validated before running.
pub fn parse_expr(src: &str) -> Result<Expr, ExprError> {
    let toks = Lexer::new(src).tokens()?;
    if toks.is_empty() {
        return Err(syntax(0, "empty expression"));
    }
    if let Some((pos, _)) = toks.get(MAX_TOKENS) {
        return Err(syntax(*pos, "expression is too long"));
    }
    let mut parser = Parser {
        toks,
        i: 0,
        end: src.chars().count(),
        depth: 0,
    };
    let expr = parser.or()?;
    if parser.i < parser.toks.len() {
        return Err(syntax(parser.pos(), "unexpected trailing input"));
    }
    Ok(expr)
}

// ---------------------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------------------

/// Evaluates an expression to a value.
pub fn eval_expr(expr: &Expr, scope: &InterpolationScope<'_>) -> Result<RRValue, ExprError> {
    match expr {
        Expr::Literal(v) => Ok(v.clone()),
        Expr::Ref(r) => Ok(scope.resolve(r)),
        Expr::Array(items) => items
            .iter()
            .map(|e| eval_expr(e, scope))
            .collect::<Result<Vec<_>, _>>()
            .map(RRValue::Array),
        Expr::Map(entries) => entries
            .iter()
            .map(|(k, e)| Ok((k.clone(), eval_expr(e, scope)?)))
            .collect::<Result<BTreeMap<_, _>, ExprError>>()
            .map(RRValue::Map),
        Expr::Not(inner) => Ok(RRValue::Bool(!as_bool(&eval_expr(inner, scope)?, "!")?)),
        Expr::Neg(inner) => match eval_expr(inner, scope)? {
            RRValue::Int(n) => n
                .checked_neg()
                .map(RRValue::Int)
                .ok_or_else(|| type_err("integer overflow")),
            RRValue::Float(f) => Ok(RRValue::Float(-f)),
            other => Err(type_err_for(
                &other,
                format!("cannot negate {}", type_name(&other)),
            )),
        },
        Expr::Cmp(op, a, b) => {
            let (a, b) = (eval_expr(a, scope)?, eval_expr(b, scope)?);
            compare(*op, &a, &b).map(RRValue::Bool)
        }
        Expr::Coalesce(left, right) => match eval_expr(left, scope)? {
            RRValue::None => eval_expr(right, scope),
            value => Ok(value),
        },
        Expr::And(a, b) => {
            if !as_bool(&eval_expr(a, scope)?, "&&")? {
                return Ok(RRValue::Bool(false));
            }
            Ok(RRValue::Bool(as_bool(&eval_expr(b, scope)?, "&&")?))
        }
        Expr::Or(a, b) => {
            if as_bool(&eval_expr(a, scope)?, "||")? {
                return Ok(RRValue::Bool(true));
            }
            Ok(RRValue::Bool(as_bool(&eval_expr(b, scope)?, "||")?))
        }
        Expr::Call(func, args) => call(*func, args, scope),
    }
}

/// Evaluates an expression that must produce a boolean (e.g. a `switch` case).
pub fn eval_bool(expr: &Expr, scope: &InterpolationScope<'_>) -> Result<bool, ExprError> {
    as_bool(&eval_expr(expr, scope)?, "condition")
}

fn as_bool(v: &RRValue, ctx: &str) -> Result<bool, ExprError> {
    match v {
        RRValue::Bool(b) => Ok(*b),
        other => Err(type_err_for(
            other,
            format!("{ctx} expects a boolean, found {}", type_name(other)),
        )),
    }
}

fn as_number(v: &RRValue) -> Option<f64> {
    match v {
        RRValue::Int(n) => Some(*n as f64),
        RRValue::Float(f) => Some(*f),
        _ => None,
    }
}

/// Equality used by `==`, `!=` and array `contains`: numbers compare across int/float,
/// other values compare structurally, and different types are simply unequal.
fn values_equal(a: &RRValue, b: &RRValue) -> bool {
    match (a, b) {
        (RRValue::Int(x), RRValue::Int(y)) => x == y,
        _ => match (as_number(a), as_number(b)) {
            (Some(x), Some(y)) => x == y,
            _ => a == b,
        },
    }
}

fn compare(op: CmpOp, a: &RRValue, b: &RRValue) -> Result<bool, ExprError> {
    match op {
        CmpOp::Eq => return Ok(values_equal(a, b)),
        CmpOp::Ne => return Ok(!values_equal(a, b)),
        _ => {}
    }
    let ordering = match (a, b) {
        (RRValue::Int(x), RRValue::Int(y)) => x.cmp(y),
        (RRValue::String(x), RRValue::String(y)) => x.as_str().cmp(y.as_str()),
        _ => match (as_number(a), as_number(b)) {
            (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
            _ => {
                return Err(type_err_for(
                    if b.is_none() { b } else { a },
                    format!("cannot order {} and {}", type_name(a), type_name(b)),
                ));
            }
        },
    };
    Ok(match op {
        CmpOp::Lt => ordering.is_lt(),
        CmpOp::Le => ordering.is_le(),
        CmpOp::Gt => ordering.is_gt(),
        CmpOp::Ge => ordering.is_ge(),
        CmpOp::Eq | CmpOp::Ne => unreachable!("handled above"),
    })
}

fn as_str<'v>(v: &'v RRValue, func: &str) -> Result<&'v str, ExprError> {
    v.as_str().ok_or_else(|| {
        type_err_for(
            v,
            format!("{func} expects a string, found {}", type_name(v)),
        )
    })
}

fn compile_regex(pattern: &str) -> Result<regex::Regex, ExprError> {
    regex::RegexBuilder::new(pattern)
        .size_limit(REGEX_SIZE_LIMIT)
        .build()
        .map_err(|e| ExprError::InvalidRegex(e.to_string()))
}

fn call(func: Func, args: &[Expr], scope: &InterpolationScope<'_>) -> Result<RRValue, ExprError> {
    if func == Func::If {
        let cond = as_bool(&eval_expr(&args[0], scope)?, "if")?;
        return eval_expr(if cond { &args[1] } else { &args[2] }, scope);
    }
    let values = args
        .iter()
        .map(|a| eval_expr(a, scope))
        .collect::<Result<Vec<_>, _>>()?;
    let arg = |i: usize| &values[i];
    Ok(match func {
        Func::If => unreachable!("handled above"),
        Func::Contains => RRValue::Bool(match arg(0) {
            RRValue::String(s) => s.contains(as_str(arg(1), "contains")?),
            RRValue::Array(items) => items.iter().any(|item| values_equal(item, arg(1))),
            RRValue::Map(map) => map.contains_key(as_str(arg(1), "contains")?),
            other => {
                return Err(type_err_for(
                    other,
                    format!(
                        "contains expects a string, array or map, found {}",
                        type_name(other)
                    ),
                ));
            }
        }),
        Func::StartsWith => RRValue::Bool(
            as_str(arg(0), "starts_with")?.starts_with(as_str(arg(1), "starts_with")?),
        ),
        Func::EndsWith => {
            RRValue::Bool(as_str(arg(0), "ends_with")?.ends_with(as_str(arg(1), "ends_with")?))
        }
        Func::Exists => RRValue::Bool(!arg(0).is_none()),
        Func::IsEmpty => RRValue::Bool(match arg(0) {
            RRValue::None => true,
            RRValue::String(s) => s.is_empty(),
            RRValue::Array(a) => a.is_empty(),
            RRValue::Map(m) => m.is_empty(),
            _ => false,
        }),
        Func::Len => RRValue::Int(match arg(0) {
            RRValue::String(s) => s.chars().count(),
            RRValue::Array(a) => a.len(),
            RRValue::Map(m) => m.len(),
            other => {
                return Err(type_err_for(
                    other,
                    format!(
                        "len expects a string, array or map, found {}",
                        type_name(other)
                    ),
                ));
            }
        } as i64),
        Func::Lower => RRValue::from(as_str(arg(0), "lower")?.to_lowercase()),
        Func::Upper => RRValue::from(as_str(arg(0), "upper")?.to_uppercase()),
        Func::Trim => RRValue::from(as_str(arg(0), "trim")?.trim()),
        Func::Concat => RRValue::from(values.iter().map(render).collect::<String>()),
        Func::ToCents => RRValue::Int(to_cents(arg(0))?),
        Func::RegexExtract => {
            let text = as_str(arg(0), "regex_extract")?;
            let re = compile_regex(as_str(arg(1), "regex_extract")?)?;
            let group = match values.get(2) {
                Some(RRValue::Int(g)) if *g >= 0 => *g as usize,
                Some(other) => {
                    return Err(type_err_for(
                        other,
                        format!(
                            "regex_extract group must be a non-negative integer, found {}",
                            type_name(other)
                        ),
                    ));
                }
                // Default: the first capture group if there is one, else the whole match.
                None => usize::from(re.captures_len() > 1),
            };
            re.captures(text)
                .and_then(|caps| caps.get(group))
                .map_or(RRValue::None, |m| RRValue::from(m.as_str()))
        }
        Func::First => as_array(arg(0), "first")?
            .first()
            .cloned()
            .unwrap_or(RRValue::None),
        Func::Last => as_array(arg(0), "last")?
            .last()
            .cloned()
            .unwrap_or(RRValue::None),
        Func::Get => match (arg(0), arg(1)) {
            (RRValue::None, _) | (RRValue::Map(_) | RRValue::Array(_), RRValue::None) => {
                RRValue::None
            }
            (RRValue::Map(map), RRValue::String(key)) => {
                map.get(key.as_str()).cloned().unwrap_or(RRValue::None)
            }
            (RRValue::Array(items), RRValue::Int(index)) => usize::try_from(*index)
                .ok()
                .and_then(|i| items.get(i))
                .cloned()
                .unwrap_or(RRValue::None),
            (collection, key) => {
                return Err(ExprError::Type(format!(
                    "get expects a map and a string key, or an array and an integer index, \
                     found {} and {}",
                    type_name(collection),
                    type_name(key)
                )));
            }
        },
        Func::Pluck => {
            let path = as_str(arg(1), "pluck")?;
            RRValue::Array(
                as_array(arg(0), "pluck")?
                    .iter()
                    .map(|item| pluck(item, path))
                    .collect(),
            )
        }
        Func::Filter | Func::Map | Func::Find => {
            return iterate(func, as_array(arg(0), func.name())?, arg(1), scope);
        }
        Func::Join => {
            let sep = as_str(arg(1), "join")?;
            let parts: Vec<String> = as_array(arg(0), "join")?
                .iter()
                .filter(|v| !matches!(v, RRValue::None))
                .map(render)
                .collect();
            RRValue::from(parts.join(sep))
        }
        Func::Flatten => {
            let mut out = Vec::new();
            for item in as_array(arg(0), "flatten")? {
                match item {
                    RRValue::Array(inner) => out.extend(inner.iter().cloned()),
                    other => out.push(other.clone()),
                }
            }
            RRValue::Array(out)
        }
        Func::Unique => {
            let mut out: Vec<RRValue> = Vec::new();
            for item in as_array(arg(0), "unique")? {
                if !out.iter().any(|seen| values_equal(seen, item)) {
                    out.push(item.clone());
                }
            }
            RRValue::Array(out)
        }
        Func::Sum => sum(as_array(arg(0), "sum")?)?,
        Func::Now => RRValue::from(scope.now.to_rfc3339_opts(SecondsFormat::Secs, false)),
        Func::Today => RRValue::from(scope.now.date_naive().format("%Y-%m-%d").to_string()),
        Func::IsAfterToday => {
            let date = parse_date_in_tz(arg(0), scope.now.timezone(), "is_after_today")?;
            RRValue::Bool(date > scope.now.date_naive())
        }
        Func::IsBeforeToday => {
            let date = parse_date_in_tz(arg(0), scope.now.timezone(), "is_before_today")?;
            RRValue::Bool(date < scope.now.date_naive())
        }
    })
}

impl Func {
    fn name(self) -> &'static str {
        match self {
            Self::Filter => "filter",
            Self::Map => "map",
            Self::Find => "find",
            _ => "function",
        }
    }
}

/// The calendar date of a `YYYY-MM-DD` string, or of an RFC 3339 datetime as seen in `tz`.
fn parse_date_in_tz(v: &RRValue, tz: Tz, func: &str) -> Result<NaiveDate, ExprError> {
    let raw = as_str(v, func)?.trim();
    if let Ok(date) = NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        return Ok(date);
    }
    DateTime::parse_from_rfc3339(raw)
        .map(|ts| ts.with_timezone(&tz).date_naive())
        .map_err(|_| {
            type_err(format!(
                "{func} expects a YYYY-MM-DD date or RFC 3339 datetime, found {raw:?}"
            ))
        })
}

fn as_array<'v>(v: &'v RRValue, func: &str) -> Result<&'v [RRValue], ExprError> {
    match v {
        RRValue::Array(items) => Ok(items),
        other => Err(type_err_for(
            other,
            format!("{func} expects an array, found {}", type_name(other)),
        )),
    }
}

/// `pluck`'s lookup: dot-separated keys (array indexes allowed); missing or empty path → null.
fn pluck(item: &RRValue, path: &str) -> RRValue {
    if path.is_empty() {
        return RRValue::None;
    }
    let mut current = item;
    for segment in path.split('.') {
        if segment.is_empty() {
            return RRValue::None;
        }
        let next = match current {
            RRValue::Map(map) => map.get(segment),
            RRValue::Array(items) => segment.parse::<usize>().ok().and_then(|i| items.get(i)),
            _ => None,
        };
        match next {
            Some(v) => current = v,
            None => return RRValue::None,
        }
    }
    current.clone()
}

/// Truthiness for `filter` / `find`: `false`, `null`, `0`, `NaN`, `""` and empty collections
/// are false; everything else is true.
fn truthy(v: &RRValue) -> bool {
    match v {
        RRValue::None => false,
        RRValue::Bool(b) => *b,
        RRValue::Int(n) => *n != 0,
        RRValue::Float(f) => *f != 0.0 && !f.is_nan(),
        RRValue::String(s) => !s.is_empty(),
        RRValue::Array(a) => !a.is_empty(),
        RRValue::Map(m) => !m.is_empty(),
    }
}

/// `map` / `filter` / `find`: parses the expression once, then evaluates it per element
/// with `$item` / `$index` bound on top of the outer scope.
fn iterate(
    func: Func,
    items: &[RRValue],
    src: &RRValue,
    scope: &InterpolationScope<'_>,
) -> Result<RRValue, ExprError> {
    let name = func.name();
    let src = as_str(src, name)?;
    let depth = scope.item.map_or(0, |b| b.depth) + 1;
    if depth > MAX_ITEM_DEPTH {
        return Err(type_err(format!(
            "{name} is nested more than {MAX_ITEM_DEPTH} levels deep"
        )));
    }
    let expr = parse_expr(src).map_err(|e| match e {
        ExprError::Syntax { pos, message } => {
            type_err(format!("in the {name} expression at {pos}: {message}"))
        }
        other => other,
    })?;
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let binding = ItemBinding { item, index, depth };
        let inner = InterpolationScope {
            item: Some(&binding),
            ..*scope
        };
        let value = eval_expr(&expr, &inner)?;
        match func {
            Func::Map => out.push(value),
            Func::Filter if truthy(&value) => out.push(item.clone()),
            Func::Find if truthy(&value) => return Ok(item.clone()),
            _ => {}
        }
    }
    Ok(match func {
        Func::Find => RRValue::None,
        _ => RRValue::Array(out),
    })
}

/// `sum`: an integer while every element is one (checked), a float otherwise.
fn sum(items: &[RRValue]) -> Result<RRValue, ExprError> {
    let mut int_total: i64 = 0;
    let mut float_total: Option<f64> = None;
    for item in items {
        match (item, float_total.as_mut()) {
            (RRValue::Int(n), None) => {
                int_total = int_total
                    .checked_add(*n)
                    .ok_or_else(|| type_err("integer overflow in sum"))?;
            }
            (RRValue::Int(n), Some(f)) => *f += *n as f64,
            (RRValue::Float(x), None) => float_total = Some(int_total as f64 + x),
            (RRValue::Float(x), Some(f)) => *f += x,
            (other, _) => {
                return Err(type_err_for(
                    other,
                    format!("sum expects numbers, found {}", type_name(other)),
                ));
            }
        }
    }
    match float_total {
        None => Ok(RRValue::Int(int_total)),
        Some(f) if f.is_finite() => Ok(RRValue::Float(f)),
        Some(_) => Err(type_err("numeric overflow in sum")),
    }
}

/// Converts an amount to integer cents without floating-point drift.
///
/// Accepts integers (`12` → `1200`), floats (`12.45` → `1245`, via their shortest decimal
/// form) and strings such as `"19.99"`, `"12,5"`, `"€ 1.234,56"`, `"1,234.56"` or `"-3"`.
/// The last `.`/`,` is the decimal separator unless that character repeats (then it groups
/// thousands); earlier separators group thousands and must split 3-digit groups, so
/// `"11.99.5"` is an error. Trailing punctuation (`"11.99€."`) is ignored. More than two
/// decimals round half away from zero. The result is already in cents: do not apply
/// `to_cents` to it again.
pub fn to_cents(value: &RRValue) -> Result<i64, ExprError> {
    match value {
        RRValue::Int(n) => n
            .checked_mul(100)
            .ok_or_else(|| type_err("amount out of range")),
        RRValue::Float(f) => parse_cents(&format!("{f}")),
        RRValue::String(s) => parse_cents(s),
        other => Err(type_err_for(
            other,
            format!(
                "to_cents expects a number or string, found {}",
                type_name(other)
            ),
        )),
    }
}

fn parse_cents(raw: &str) -> Result<i64, ExprError> {
    let bad = || type_err(format!("cannot parse {raw:?} as an amount"));
    let mut negative = false;
    let mut cleaned = String::new();
    for c in raw.chars() {
        match c {
            '0'..='9' | '.' | ',' => cleaned.push(c),
            '-' if cleaned.is_empty() && !negative => negative = true,
            '+' if cleaned.is_empty() => {}
            c if c.is_whitespace() || matches!(c, '€' | '$' | '£' | '\'' | ':' | '\u{a0}') => {}
            // Currency codes such as "EUR 12" or "12 EUR".
            c if c.is_alphabetic() => {}
            _ => return Err(bad()),
        }
    }
    // Stray punctuation around the number ("11.99€.", "Total. 11.99") is not a separator.
    // A lone leading separator is kept so ".5" still reads as 0.50.
    let mut cleaned = cleaned.trim_end_matches(['.', ',']);
    let unprefixed = cleaned.trim_start_matches(['.', ',']);
    if unprefixed.contains(['.', ',']) {
        cleaned = unprefixed;
    }
    if !cleaned.chars().any(|c| c.is_ascii_digit()) {
        return Err(bad());
    }

    // The decimal separator is the last `.`/`,` if that kind appears exactly once;
    // a kind repeated on its own (`1.234.567`) is a thousands separator. Thousands
    // separators must split the number into 3-digit groups, so a typo such as
    // `11.99.5` is rejected instead of being read as whole units.
    let last_sep = cleaned.rfind(['.', ',']);
    let (int_part, frac_part) = match last_sep {
        Some(i) => {
            let sep = cleaned.as_bytes()[i] as char;
            let other = if sep == '.' { ',' } else { '.' };
            match cleaned.matches(sep).count() {
                1 => {
                    let int_part = &cleaned[..i];
                    if int_part.contains(other) && !is_thousands_grouped(int_part, other) {
                        return Err(bad());
                    }
                    (int_part, &cleaned[i + 1..])
                }
                _ if cleaned.contains(other) => return Err(bad()),
                _ if is_thousands_grouped(cleaned, sep) => (cleaned, ""),
                _ => return Err(bad()),
            }
        }
        None => (cleaned, ""),
    };
    let int_digits: String = int_part.chars().filter(char::is_ascii_digit).collect();
    if !frac_part.chars().all(|c| c.is_ascii_digit()) {
        return Err(bad());
    }

    let whole: i64 = if int_digits.is_empty() {
        0
    } else {
        int_digits.parse().map_err(|_| bad())?
    };
    let mut frac_digits = frac_part.chars();
    let tens = frac_digits.next().map_or(0, |c| c as i64 - '0' as i64);
    let units = frac_digits.next().map_or(0, |c| c as i64 - '0' as i64);
    let round_up = frac_digits.next().is_some_and(|c| c >= '5');

    let cents = whole
        .checked_mul(100)
        .and_then(|c| c.checked_add(tens * 10 + units + i64::from(round_up)))
        .ok_or_else(bad)?;
    Ok(if negative { -cents } else { cents })
}

/// Whether `digits` (digits and `sep` only) reads as `1`–`3` leading digits followed by
/// `sep`-separated groups of exactly three digits, e.g. `1.234.567`.
fn is_thousands_grouped(digits: &str, sep: char) -> bool {
    let mut groups = digits.split(sep);
    let first_ok = groups.next().is_some_and(|g| (1..=3).contains(&g.len()));
    first_ok && groups.all(|g| g.len() == 3)
}

impl fmt::Display for CmpOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpolate::{JobMetaRef, StoredNodeResult};
    use rr_value::rr_value;
    use std::collections::HashMap;
    use uuid::Uuid;

    struct Fixture {
        prev: RRValue,
        input: RRValue,
        results: HashMap<String, StoredNodeResult>,
        now: DateTime<Tz>,
    }

    /// A fixture whose clock shows `utc` in `tz`.
    fn at(utc: &str, tz: Tz) -> Fixture {
        Fixture {
            now: DateTime::parse_from_rfc3339(utc)
                .unwrap()
                .with_timezone(&tz),
            ..Fixture::new()
        }
    }

    impl Fixture {
        fn new() -> Self {
            let mut results = HashMap::new();
            results.insert(
                "triage".to_owned(),
                StoredNodeResult {
                    branch: "invoice".into(),
                    value: rr_value!({ is_invoice: true, vendor: "EDP Comercial", items: [{ name: "kWh" }] }),
                },
            );
            Self {
                prev: rr_value!({ a: 1, b: 2, c: 3, amount: 12.5, name: "Ana", none: RRValue::None, flag: true }),
                input: rr_value!({ amount: "19.99", tags: ["x", "y"] }),
                results,
                now: DateTime::UNIX_EPOCH.with_timezone(&chrono_tz::UTC),
            }
        }

        fn scope(&self) -> InterpolationScope<'_> {
            InterpolationScope {
                prev_output: Some(&self.prev),
                job_input: &self.input,
                job_meta: JobMetaRef {
                    id: Uuid::nil(),
                    workflow_id: Uuid::nil(),
                    correlation_id: Uuid::nil(),
                },
                node_results: &self.results,
                item: None,
                now: self.now,
            }
        }

        fn eval(&self, src: &str) -> Result<RRValue, ExprError> {
            eval_expr(&parse_expr(src)?, &self.scope())
        }

        fn is(&self, src: &str) -> bool {
            match self.eval(src) {
                Ok(RRValue::Bool(b)) => b,
                other => panic!("{src}: expected bool, got {other:?}"),
            }
        }
    }

    #[test]
    fn precedence_and_grouping() {
        let f = Fixture::new();
        // && binds tighter than ||.
        assert!(f.is("$a == 1 || $b == 5 && $c == 3"));
        assert!(f.is("$a == 9 || $b == 2 && $c == 3"));
        assert!(!f.is("$a == 9 || $b == 5 && $c == 3"));
        // Parentheses override.
        assert!(!f.is("($a == 1 || $b == 5) && $c == 4"));
        // Unary not binds tightest.
        assert!(f.is("!($a == 2)"));
        assert!(f.is("!false && true"));
        assert!(!f.is("!$flag"));
        // ?? binds tighter than && and looser than comparisons.
        assert!(f.is("$missing ?? true && $a == 1"));
        assert_eq!(f.eval("-$a").unwrap(), RRValue::Int(-1));
        assert_eq!(f.eval("--2.5").unwrap(), RRValue::Float(2.5));
    }

    #[test]
    fn comparisons_across_types() {
        let f = Fixture::new();
        assert!(f.is("$a == 1.0"));
        assert!(f.is("$amount > 12"));
        assert!(f.is("$amount <= 12.5"));
        assert!(f.is("$a < $b"));
        assert!(f.is("$name == \"Ana\""));
        assert!(f.is("\"abc\" < \"abd\""));
        assert!(f.is("$flag == true"));
        assert!(f.is("$none == null"));
        assert!(f.is("$name != 1"));
        assert!(!f.is("\"1\" == 1"));
        assert!(f.is("[1, 2] == [1, 2]"));
        assert!(matches!(f.eval("$name > 1"), Err(ExprError::Type(_))));
        assert!(matches!(f.eval("true < false"), Err(ExprError::Type(_))));
    }

    #[test]
    fn references() {
        let f = Fixture::new();
        assert_eq!(f.eval("$").unwrap(), f.prev);
        assert_eq!(f.eval("$input.amount").unwrap(), RRValue::from("19.99"));
        assert_eq!(f.eval("$input.tags.1").unwrap(), RRValue::from("y"));
        assert_eq!(f.eval("triage.$branch").unwrap(), RRValue::from("invoice"));
        assert_eq!(f.eval("triage.items.0.name").unwrap(), RRValue::from("kWh"));
        assert_eq!(
            f.eval("$job.id").unwrap(),
            RRValue::from(Uuid::nil().to_string())
        );
        for missing in [
            "$nope.x",
            "$input.tags.9",
            "unknown_node.x",
            "unknown_node.$branch",
        ] {
            assert_eq!(f.eval(missing), Ok(RRValue::None), "{missing}");
        }
        assert!(parse_expr("$input.$branch").is_err());
    }

    #[test]
    fn builtin_helpers() {
        let f = Fixture::new();
        assert!(f.is("contains(triage.vendor, \"EDP\")"));
        assert!(f.is("contains($input.tags, \"y\")"));
        assert!(!f.is("contains($input.tags, \"z\")"));
        assert!(f.is("contains($, \"name\")"));
        assert!(f.is("starts_with(lower(triage.vendor), \"edp\")"));
        assert!(f.is("ends_with($name, \"na\")"));
        assert!(f.is("is_empty($none)"));
        assert!(f.is("is_empty(\"\") && is_empty([]) && is_empty({})"));
        assert!(!f.is("is_empty($name)"));
        assert!(f.is("exists($name)"));
        assert!(!f.is("exists($none)"));
        assert!(!f.is("exists(parse_pdf.full_text)"));
        assert_eq!(f.eval("len($input.tags)").unwrap(), RRValue::Int(2));
        assert_eq!(f.eval("len(\"ação\")").unwrap(), RRValue::Int(4));
        assert_eq!(f.eval("upper(trim(\"  x \"))").unwrap(), RRValue::from("X"));
        assert_eq!(f.eval("to_cents(\"19.99\")").unwrap(), RRValue::Int(1999));
        assert_eq!(f.eval("to_cents(\"12,50\")").unwrap(), RRValue::Int(1250));
        assert_eq!(f.eval("to_cents($amount)").unwrap(), RRValue::Int(1250));
        assert!(f.is("to_cents($input.amount) == 1999"));
        assert_eq!(
            f.eval(r#"regex_extract("Total: 45,90 EUR", "([0-9]+,[0-9]{2})")"#)
                .unwrap(),
            RRValue::from("45,90")
        );
        assert_eq!(
            f.eval(r#"regex_extract("Ref ABC-123", "[A-Z]+-([0-9]+)", 0)"#)
                .unwrap(),
            RRValue::from("ABC-123")
        );
        assert_eq!(
            f.eval(r#"regex_extract("none", "\\d+")"#).unwrap(),
            RRValue::None
        );
        assert!(matches!(
            parse_expr(r#"regex_extract("x", "(unclosed")"#),
            Err(ExprError::InvalidRegex(_))
        ));
        assert!(matches!(
            f.eval(r#"regex_extract("x", $missing ?? "(")"#),
            Err(ExprError::InvalidRegex(_))
        ));
    }

    #[test]
    fn to_cents_is_exact() {
        let cases: [(RRValue, i64); 21] = [
            (RRValue::from("19.99"), 1999),
            (RRValue::from("12,5"), 1250),
            (RRValue::from("42"), 4200),
            (RRValue::Int(12), 1200),
            (RRValue::Float(0.1), 10),
            (RRValue::Float(19.99), 1999),
            (RRValue::Float(1e3), 100_000),
            (RRValue::from("€ 1.234,56"), 123_456),
            (RRValue::from("1,234.56"), 123_456),
            (RRValue::from("1.234.567"), 123_456_700),
            (RRValue::from("EUR 0,05"), 5),
            (RRValue::from("-3.10"), -310),
            (RRValue::from("1.005"), 101),
            (RRValue::from(".5"), 50),
            (RRValue::from("11.99€"), 1199),
            (RRValue::from("11.99€."), 1199),
            (RRValue::from("11,99 €"), 1199),
            (RRValue::from("11,99€,"), 1199),
            (RRValue::from("Total. 11.99"), 1199),
            (RRValue::from("Total: 11.99."), 1199),
            (RRValue::Float(11.99), 1199),
        ];
        for (input, expected) in cases {
            assert_eq!(to_cents(&input).unwrap(), expected, "{input:?}");
        }
        for bad in [
            "",
            "abc",
            ".",
            "1.2.3,4,5",
            "12#4",
            "11.99.5",
            "1.23.456",
            "1,23.45",
            "1234.567.890",
        ] {
            assert!(to_cents(&RRValue::from(bad)).is_err(), "{bad:?}");
        }
        assert!(to_cents(&RRValue::Bool(true)).is_err());
    }

    #[test]
    fn missing_references_are_null() {
        let f = Fixture::new();
        assert!(!f.is("exists(missing.x) && missing.x == 1"));
        assert!(f.is("!exists(missing.x) || missing.x == 1"));
        assert!(!f.is("missing.x == 1 && exists(missing.x)"));
        assert!(f.is("$missing == null"));
        assert!(!f.is("$missing == \"x\""));
        assert!(f.is("$missing != \"x\""));
        assert!(!f.is("exists($missing)"));
        assert!(f.is("is_empty($missing)"));
        assert!(!f.is("exists($missing) && contains($missing, \"a\")"));
        assert_eq!(
            f.eval(r#"map([{o: 1}, {}], "$item.o")"#).unwrap(),
            rr_value!([1, RRValue::None])
        );
        assert_eq!(f.eval("missing.x ?? $none ?? 7").unwrap(), RRValue::Int(7));
    }

    #[test]
    fn null_operands_have_their_own_type_error() {
        let f = Fixture::new();
        for src in [
            "$missing > 10",
            "10 > $missing",
            "lower($missing)",
            "contains($missing, \"a\")",
            "contains(\"a\", $missing)",
            "!$missing",
            "-$missing",
            "$missing && true",
            "false || $missing",
            "len($missing)",
            "first($missing)",
            "to_cents($missing)",
            "sum([1, $missing])",
            "regex_extract(\"a\", \"a\", $missing)",
            // `??` only replaces a null value, not an error.
            "lower($missing) ?? \"\"",
        ] {
            let err = f.eval(src).unwrap_err();
            assert!(err.is_null_type(), "{src}: {err:?}");
            assert!(err.to_string().starts_with("type error: "), "{err}");
        }
        let condition = eval_bool(&parse_expr("$missing").unwrap(), &f.scope());
        assert!(condition.unwrap_err().is_null_type());
        for src in ["contains(42, \"a\")", "lower(1)", "$name > 1", "!$name"] {
            assert!(matches!(f.eval(src), Err(ExprError::Type(_))), "{src}");
        }
    }

    #[test]
    fn literals_and_syntax_errors() {
        let f = Fixture::new();
        assert_eq!(
            f.eval(r#"{ total: $a, "label": "x\"y", list: [1, null] }"#)
                .unwrap(),
            rr_value!({ total: 1, label: "x\"y", list: [1, RRValue::None] })
        );
        for bad in [
            "",
            "$a ==",
            "($a == 1",
            "$a == 1 == true",
            "nope(1)",
            "len(1, 2)",
            "\"unterminated",
            "$a = 1",
            "1 2",
            "a.",
        ] {
            assert!(
                matches!(parse_expr(bad), Err(ExprError::Syntax { .. })),
                "{bad:?} should be a syntax error"
            );
        }
        assert!(matches!(f.eval("$name && true"), Err(ExprError::Type(_))));
        assert!(eval_bool(&parse_expr("$a").unwrap(), &f.scope()).is_err());
    }

    #[test]
    fn oversized_expressions_are_syntax_errors() {
        assert!(parse_expr(&format!("{}1{}", "(".repeat(50), ")".repeat(50))).is_ok());
        for huge in [
            format!("{}1{}", "(".repeat(5_000), ")".repeat(5_000)),
            format!("{}true", "!".repeat(5_000)),
            "[".repeat(100_000),
            format!("1{}", "||1".repeat(100_000)),
        ] {
            assert!(matches!(parse_expr(&huge), Err(ExprError::Syntax { .. })));
        }
    }

    #[test]
    fn catalog_documents_every_function() {
        let catalog = Func::catalog();
        assert_eq!(catalog.len(), 28);
        let names: std::collections::HashSet<_> = catalog.iter().map(|m| m.name).collect();
        assert_eq!(names.len(), catalog.len(), "duplicate names");
        for meta in catalog {
            assert_eq!(Func::parse(meta.name), Some(meta.func));
            assert!(
                ["string", "collection", "check", "number", "time"].contains(&meta.category),
                "{}",
                meta.name
            );
            assert!(meta.signature.starts_with(&format!("{}(", meta.name)));
            assert!(!meta.description.is_empty());
            assert!(meta.example.contains(&format!("{}(", meta.name)));
            parse_expr(meta.example).unwrap_or_else(|e| panic!("{}: {e}", meta.example));
        }
    }

    #[test]
    fn concat_renders_every_argument_as_text() {
        let f = Fixture::new();
        for (src, expected) in [
            (r#"concat("a", "b")"#, "ab"),
            (r#"concat("INV-", $name, "-", $a)"#, "INV-Ana-1"),
            ("concat(42)", "42"),
            ("concat(null)", ""),
            (r#"concat("x", $missing, "y")"#, "xy"),
            (
                r#"concat("Order #", 12, " (", null, true, ") ", $amount)"#,
                "Order #12 (true) 12.5",
            ),
            // Arrays and maps as JSON, like in a mixed template.
            (r#"concat("tags: ", $input.tags)"#, r#"tags: ["x","y"]"#),
            ("concat({k: 1})", r#"{"k":1}"#),
            (r#"if(concat($a, $b) == "12", concat("yes"), "no")"#, "yes"),
        ] {
            assert_eq!(f.eval(src), Ok(RRValue::from(expected)), "{src}");
        }
        assert_eq!(
            f.eval(r#"map([{id: 1}, {id: "b"}], "concat(\"file_\", $item.id)")"#),
            Ok(rr_value!(["file_1", "file_b"]))
        );
        let err = parse_expr("concat()").unwrap_err().to_string();
        assert!(
            err.contains("`concat` takes at least 1 argument(s), got 0"),
            "{err}"
        );
    }

    #[test]
    fn array_helpers() {
        let f = Fixture::new();
        let ok = |src: &str| f.eval(src).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert_eq!(ok("first([10, 20])"), RRValue::Int(10));
        assert_eq!(ok("first([])"), RRValue::None);
        assert_eq!(ok("last([10, 20])"), RRValue::Int(20));
        assert_eq!(ok("last([])"), RRValue::None);
        assert_eq!(
            ok(r#"pluck([{a: {b: 1}}, {a: {b: 2}}, {a: 3}], "a.b")"#),
            rr_value!([1, 2, RRValue::None])
        );
        assert_eq!(ok(r#"pluck(triage.items, "name")"#), rr_value!(["kWh"]));
        assert_eq!(
            ok(r#"filter([1, 2, 3, 4], "$item > 2")"#),
            rr_value!([3, 4])
        );
        assert_eq!(
            ok(r#"map([1, 2, 3], "{v: $item, i: $index}")"#),
            rr_value!([{ v: 1, i: 0 }, { v: 2, i: 1 }, { v: 3, i: 2 }])
        );
        assert_eq!(
            ok(r#"find([{id: 1}, {id: 2}], "$item.id == 2")"#),
            rr_value!({ id: 2 })
        );
        assert_eq!(ok(r#"find([1], "$item > 5")"#), RRValue::None);
        assert_eq!(
            ok(r#"join(["a", "b", null, "c", 1], ", ")"#),
            RRValue::from("a, b, c, 1")
        );
        assert_eq!(ok("flatten([[1, 2], [3], 4])"), rr_value!([1, 2, 3, 4]));
        assert_eq!(ok("unique([1, 2, 1, 3, 2])"), rr_value!([1, 2, 3]));
        assert_eq!(ok("sum([10, 20, 30])"), RRValue::Int(60));
        assert_eq!(ok("sum([1.5, 2.5])"), RRValue::Float(4.0));
        assert_eq!(ok("sum([1, 0.5])"), RRValue::Float(1.5));
        assert_eq!(ok("sum([])"), RRValue::Int(0));
        // Helpers compose.
        assert_eq!(
            ok(
                r#"sum(pluck(filter([{c: 5, ok: true}, {c: 7, ok: false}, {c: 1, ok: true}], "$item.ok"), "c"))"#
            ),
            RRValue::Int(6)
        );
    }

    #[test]
    fn get_looks_up_dynamic_keys() {
        let f = Fixture::new();
        for (src, expected) in [
            (r#"get({a: 1, "b c": 2}, "b c")"#, RRValue::Int(2)),
            (r#"get({a: 1}, "z")"#, RRValue::None),
            (r#"get(null, "a")"#, RRValue::None),
            ("get({a: 1}, null)", RRValue::None),
            ("get([1], null)", RRValue::None),
            ("get([1, 2], 1)", RRValue::Int(2)),
            ("get([1, 2], 2)", RRValue::None),
            ("get([1, 2], -1)", RRValue::None),
        ] {
            assert_eq!(f.eval(src), Ok(expected), "{src}");
        }
        for src in [r#"get("abc", 0)"#, "get({a: 1}, 0)", r#"get([1], "0")"#] {
            assert!(matches!(f.eval(src), Err(ExprError::Type(_))), "{src}");
        }
        assert!(Func::catalog().iter().any(|m| m.name == "get"));
    }

    #[test]
    fn if_returns_the_chosen_branch() {
        let f = Fixture::new();
        for (src, expected) in [
            (r#"if(true, "yes", "no")"#, RRValue::from("yes")),
            (r#"if(false, "yes", "no")"#, RRValue::from("no")),
            ("if($a == 1, 1, 2)", RRValue::Int(1)),
            ("if($flag, 1.5, 2)", RRValue::Float(1.5)),
            ("if(false, 1, true)", RRValue::Bool(true)),
            ("if(true, null, 1)", RRValue::None),
            ("if(true, [1, 2], null)", rr_value!([1, 2])),
            ("if(false, null, { a: 1 })", rr_value!({ a: 1 })),
            // Nesting and composition.
            (
                r#"if($amount > 100, "high", if($amount > 10, "mid", "low"))"#,
                RRValue::from("mid"),
            ),
            (
                r#"map([3, -2, 1], "if($item > 0, $item, 0)")"#,
                rr_value!([3, 0, 1]),
            ),
            (
                r#"if(true, $missing, "b") ?? "fallback""#,
                RRValue::from("fallback"),
            ),
            (r#"upper(if(true, "edp", "galp"))"#, RRValue::from("EDP")),
        ] {
            assert_eq!(f.eval(src), Ok(expected), "{src}");
        }
    }

    #[test]
    fn if_skips_the_other_branch() {
        let f = Fixture::new();
        for (src, expected) in [
            (r#"if(true, "ok", lower(123))"#, "ok"),
            (r#"if(false, lower(123), "ok")"#, "ok"),
            (
                r#"if(exists($missing), lower($missing), "fallback")"#,
                "fallback",
            ),
            (
                r#"if(!is_empty($missing), first($missing), "none")"#,
                "none",
            ),
        ] {
            assert_eq!(f.eval(src), Ok(RRValue::from(expected)), "{src}");
        }
        // The chosen branch still reports its errors.
        assert!(matches!(
            f.eval(r#"if(true, lower(123), "ok")"#),
            Err(ExprError::Type(_))
        ));
        // Both branches are checked when parsing.
        assert!(matches!(
            parse_expr(r#"if(true, "ok", regex_extract("x", "(unclosed"))"#),
            Err(ExprError::InvalidRegex(_))
        ));
    }

    #[test]
    fn if_needs_a_boolean_and_three_arguments() {
        let f = Fixture::new();
        for src in ["if($missing, 1, 2)", "if(null, 1, 2)"] {
            assert!(matches!(f.eval(src), Err(ExprError::NullType(_))), "{src}");
        }
        for src in [r#"if(1, "a", "b")"#, r#"if("true", "a", "b")"#] {
            assert!(matches!(f.eval(src), Err(ExprError::Type(_))), "{src}");
        }
        for src in ["if()", "if(true, 1)", "if(true, 1, 2, 3)"] {
            assert!(
                matches!(parse_expr(src), Err(ExprError::Syntax { .. })),
                "{src}"
            );
        }
    }

    #[test]
    fn if_is_not_a_reserved_word() {
        let mut f = Fixture::new();
        f.results.insert(
            "if".to_owned(),
            StoredNodeResult {
                branch: "ok".into(),
                value: rr_value!({ status: "done" }),
            },
        );
        assert_eq!(f.eval("{ if: 42 }"), Ok(rr_value!({ "if": 42 })));
        assert_eq!(f.eval("if.status"), Ok(RRValue::from("done")));
        assert_eq!(f.eval("if"), Ok(rr_value!({ status: "done" })));
    }

    #[test]
    fn now_and_today_use_the_configured_timezone() {
        let utc = at("2026-12-21T12:34:56.789Z", chrono_tz::UTC);
        assert_eq!(
            utc.eval("now()"),
            Ok(RRValue::from("2026-12-21T12:34:56+00:00"))
        );
        assert_eq!(utc.eval("today()"), Ok(RRValue::from("2026-12-21")));
        // Already the next day in Lisbon (summer time, UTC+1).
        let lisbon = at("2026-06-15T23:30:00Z", chrono_tz::Europe::Lisbon);
        assert_eq!(
            lisbon.eval("now()"),
            Ok(RRValue::from("2026-06-16T00:30:00+01:00"))
        );
        assert_eq!(lisbon.eval("today()"), Ok(RRValue::from("2026-06-16")));
    }

    #[test]
    fn dates_compare_with_today() {
        let mut f = at("2026-06-15T23:30:00Z", chrono_tz::Europe::Lisbon);
        // (date, before today, after today); today is 2026-06-16.
        for (date, before, after) in [
            ("2026-06-15", true, false),
            ("2026-06-16", false, false),
            ("2026-06-17", false, true),
            (" 2026-06-17 ", false, true),
            // Datetimes count as the date they fall on in Lisbon.
            ("2026-06-15T22:59:59Z", true, false),
            ("2026-06-15T23:00:00Z", false, false),
            ("2026-06-16T22:59:59Z", false, false),
            ("2026-06-16T23:00:00Z", false, true),
            ("2026-06-17T00:30:00+05:00", false, false),
        ] {
            f.prev = rr_value!({ due: date });
            assert_eq!(f.is("is_before_today($due)"), before, "{date}");
            assert_eq!(f.is("is_after_today($due)"), after, "{date}");
        }

        f.prev = rr_value!({
            due_date: "2026-06-20",
            dates: ["2026-06-01", "2026-06-16", "2026-07-01"],
        });
        assert!(!f.is("$due_date < today()"));
        assert_eq!(
            f.eval(r#"if(is_after_today($due_date), "unpaid", "undefined")"#),
            Ok(RRValue::from("unpaid"))
        );
        assert_eq!(
            f.eval(r#"filter($dates, "is_after_today($item)")"#),
            Ok(rr_value!(["2026-07-01"]))
        );
    }

    #[test]
    fn invalid_dates_are_type_errors() {
        let f = Fixture::new();
        for func in ["is_after_today", "is_before_today"] {
            for bad in ["\"not-a-date\"", "\"2026-02-30\"", "\"\"", "123"] {
                let src = format!("{func}({bad})");
                match f.eval(&src) {
                    Err(ExprError::Type(message)) => assert!(message.contains(func), "{message}"),
                    other => panic!("{src}: {other:?}"),
                }
            }
            // Like the other functions, so a `switch` case on a missing date is false.
            assert!(matches!(
                f.eval(&format!("{func}(null)")),
                Err(ExprError::NullType(_))
            ));
        }
        for src in [
            "now(1)",
            "today(1)",
            "is_after_today()",
            "is_before_today($a, $b)",
        ] {
            assert!(
                matches!(parse_expr(src), Err(ExprError::Syntax { .. })),
                "{src}"
            );
        }
    }

    #[test]
    fn item_expressions_see_the_outer_scope() {
        let f = Fixture::new();
        // `$a` is a field of the previous output; `$input` and node results resolve too.
        assert_eq!(
            f.eval(r#"filter([{s: 1}, {s: 2}], "$item.s == $a")"#)
                .unwrap(),
            rr_value!([{ s: 1 }])
        );
        assert_eq!(
            f.eval(r#"filter(["x", "z"], "contains($input.tags, $item)")"#)
                .unwrap(),
            rr_value!(["x"])
        );
        assert_eq!(
            f.eval(r#"map([1], "triage.$branch")"#).unwrap(),
            rr_value!(["invoice"])
        );
        // Nested helpers: the inner `$item` shadows the outer one.
        assert_eq!(
            f.eval(r#"map([[1, 2], [3]], "sum(map($item, \"$item\"))")"#)
                .unwrap(),
            rr_value!([3, 3])
        );
        // Outside a helper, `$item` is still a field of `$`.
        assert_eq!(f.eval("$item"), Ok(RRValue::None));
    }

    #[test]
    fn array_helper_errors() {
        let f = Fixture::new();
        for src in [
            "first($name)",
            "last(1)",
            r#"pluck($a, "x")"#,
            "pluck([], 1)",
            r#"join([1], 2)"#,
            r#"sum([1, "2"])"#,
            r#"filter($name, "true")"#,
            "map([1], 2)",
            r#"filter([1], "$missing.x > 1")"#,
        ] {
            assert!(f.eval(src).is_err(), "{src} should fail");
        }
        assert!(matches!(f.eval(r#"sum(["2"])"#), Err(ExprError::Type(_))));
        // A literal per-item expression is validated at parse time.
        assert!(matches!(
            parse_expr(r#"filter($items, "$item >")"#),
            Err(ExprError::Syntax { .. })
        ));
        assert!(matches!(
            parse_expr("map([1])"),
            Err(ExprError::Syntax { .. })
        ));
        // A dynamic expression string is parsed when evaluated: `$name` is "Ana", a
        // reference to a node that does not exist.
        assert_eq!(
            f.eval("map([1], $name)").unwrap(),
            rr_value!([RRValue::None])
        );
        assert!(matches!(
            f.eval(r#"map([1], join(["$item", ">"], " "))"#),
            Err(ExprError::Type(_))
        ));
        // Runaway nesting is bounded.
        let mut src = String::from("$item");
        for _ in 0..10 {
            let escaped = src.replace('\\', r"\\").replace('"', "\\\"");
            src = format!(r#"map([1], "{escaped}")"#);
        }
        let err = f.eval(&src).unwrap_err();
        assert!(err.to_string().contains("nested"), "{err}");
        // Float overflow in sum must not produce Infinity/NaN.
        assert!(matches!(
            sum(&[RRValue::Float(1e308), RRValue::Float(1e308)]),
            Err(ExprError::Type(_))
        ));
        assert!(!truthy(&RRValue::Float(f64::NAN)));
        // Empty or malformed pluck paths yield null instead of identity.
        assert_eq!(
            f.eval(r#"pluck([{a: 1}], "")"#).unwrap(),
            rr_value!([RRValue::None])
        );
        assert_eq!(
            f.eval(r#"pluck([{a: {b: 1}}], "a..b")"#).unwrap(),
            rr_value!([RRValue::None])
        );
    }
}
