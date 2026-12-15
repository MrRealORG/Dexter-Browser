//! Restricted classic script grammar. Expressions live in a flat arena so a
//! chain of left-associative operators never produces a recursive drop.
//! Patterns and function headers nest at most as deep as the syntax guard.
use super::{Result, Text};
use std::rc::Rc;

#[derive(Clone, Debug)]
enum Token {
    Name(Text),
    Num(f64),
    Str(Text),
    Template(Vec<Text>, Vec<Vec<Tok>>),
    Op(&'static str),
    /// Regular expression literal: pattern and flags.
    Regex(Text, Text),
    End,
}
#[derive(Clone, Debug)]
struct Tok {
    at: usize,
    /// A line terminator precedes this token (automatic semicolon insertion).
    nl: bool,
    t: Token,
}

const OPS: [&str; 52] = [
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "++", "--",
    "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "==", "!=", "<=", ">=", "&&", "||", "??", "?.",
    "**", "<<", ">>", "!", "=", "+", "-", "*", "/", "%", "<", ">", "(", ")", "{", "}", ",", ".",
    ";", "?", ":", "[",
];
const MORE_OPS: [&str; 5] = ["]", "&", "|", "^", "~"];

fn hex(s: &str) -> Result<char> {
    u32::from_str_radix(s, 16)
        .ok()
        .and_then(char::from_u32)
        .ok_or_else(|| "Invalid escape".into())
}

fn escape(src: &str, i: &mut usize, s: &mut String) -> Result<()> {
    let e = src[*i..].chars().next().ok_or("Missing escape")?;
    *i += e.len_utf8();
    match e {
        'n' => s.push('\n'),
        't' => s.push('\t'),
        'r' => s.push('\r'),
        'b' => s.push('\u{8}'),
        'f' => s.push('\u{c}'),
        'v' => s.push('\u{b}'),
        '0' if !src[*i..].starts_with(|c: char| c.is_ascii_digit()) => s.push('\0'),
        'x' => {
            let h = src.get(*i..*i + 2).ok_or("Invalid escape")?;
            s.push(hex(h)?);
            *i += 2;
        }
        'u' => {
            if src[*i..].starts_with('{') {
                let end = src[*i..].find('}').ok_or("Invalid escape")?;
                s.push(hex(&src[*i + 1..*i + end])?);
                *i += end + 1;
            } else {
                let h = src.get(*i..*i + 4).ok_or("Invalid escape")?;
                let unit = u32::from_str_radix(h, 16).map_err(|_| "Invalid escape")?;
                *i += 4;
                // Combine a surrogate pair written as two escapes.
                if (0xD800..0xDC00).contains(&unit)
                    && src[*i..].starts_with("\\u")
                    && let Some(low) = src
                        .get(*i + 2..*i + 6)
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                    && (0xDC00..0xE000).contains(&low)
                {
                    *i += 6;
                    s.push(
                        char::from_u32(0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00))
                            .ok_or("Invalid escape")?,
                    );
                } else {
                    s.push(char::from_u32(unit).unwrap_or('\u{fffd}'));
                }
            }
        }
        '\r' => {
            if src[*i..].starts_with('\n') {
                *i += 1
            }
        }
        '\n' | '\u{2028}' | '\u{2029}' => {}
        '1'..='9' => return Err("Unsupported escape".into()),
        _ => s.push(e),
    }
    Ok(())
}

fn lex(src: &str, limit: &mut usize) -> Result<Vec<Tok>> {
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    let mut nl = false;
    let b = src.as_bytes();
    while i < src.len() {
        let start = i;
        let rest = &src[i..];
        if b[i] == b'\n' || b[i] == b'\r' {
            nl = true;
            i += 1;
            continue;
        }
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if let Some(c) = rest.chars().next()
            && !c.is_ascii()
            && (c.is_whitespace() || c == '\u{feff}')
        {
            nl |= matches!(c, '\u{2028}' | '\u{2029}');
            i += c.len_utf8();
            continue;
        }
        if rest.starts_with("//") {
            i += rest.find(['\n', '\r']).unwrap_or(rest.len());
            continue;
        }
        if let Some(comment) = rest.strip_prefix("/*") {
            let end = comment.find("*/").ok_or("Unclosed comment")?;
            nl |= comment[..end].contains(['\n', '\r']);
            i += 4 + end;
            continue;
        }
        let tok = match b[i] {
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'$')) {
                    i += 1
                }
                if i - start > 128 {
                    return Err("Identifier too long".into());
                }
                Token::Name(src[start..i].into())
            }
            b'0'..=b'9' | b'.' if b[i] != b'.' || b.get(i + 1).is_some_and(u8::is_ascii_digit) => {
                let radix = match (b[i], b.get(i + 1).map(u8::to_ascii_lowercase)) {
                    (b'0', Some(b'x')) => 16,
                    (b'0', Some(b'o')) => 8,
                    (b'0', Some(b'b')) => 2,
                    _ => 10,
                };
                let text: String;
                let value = if radix != 10 {
                    i += 2;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                        i += 1
                    }
                    text = src[start + 2..i].replace('_', "");
                    let mut v = 0f64;
                    for c in text.chars() {
                        let d = c.to_digit(radix).ok_or("Invalid number")?;
                        v = v * f64::from(radix) + f64::from(d);
                    }
                    if text.is_empty() {
                        return Err("Invalid number".into());
                    }
                    v
                } else {
                    let digits = |i: &mut usize| {
                        while *i < b.len() && (b[*i].is_ascii_digit() || b[*i] == b'_') {
                            *i += 1
                        }
                    };
                    digits(&mut i);
                    if b.get(i) == Some(&b'.') {
                        i += 1;
                        digits(&mut i);
                    }
                    if matches!(b.get(i), Some(b'e' | b'E')) {
                        i += 1;
                        if matches!(b.get(i), Some(b'+' | b'-')) {
                            i += 1
                        }
                        digits(&mut i);
                    }
                    text = src[start..i].replace('_', "");
                    text.parse().map_err(|_| "Invalid number")?
                };
                if b.get(i)
                    .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
                {
                    return Err("Invalid number".into());
                }
                Token::Num(value)
            }
            b'\'' | b'"' => {
                let quote = b[i] as char;
                i += 1;
                let mut s = String::new();
                loop {
                    let c = src[i..].chars().next().ok_or("Unclosed string")?;
                    i += c.len_utf8();
                    if c == quote {
                        break;
                    }
                    match c {
                        '\\' => escape(src, &mut i, &mut s)?,
                        '\n' | '\r' => return Err("Newline inside string".into()),
                        _ => s.push(c),
                    }
                    if s.len() > super::STRING_LIMIT {
                        return Err("String too long".into());
                    }
                }
                Token::Str(s.into())
            }
            b'`' => {
                i += 1;
                let mut parts = vec![];
                let mut exprs = vec![];
                let mut s = String::new();
                loop {
                    let c = src[i..].chars().next().ok_or("Unclosed template")?;
                    i += c.len_utf8();
                    match c {
                        '`' => break,
                        '\\' => escape(src, &mut i, &mut s)?,
                        '$' if src[i..].starts_with('{') => {
                            i += 1;
                            let end = i + template_end(&src[i..])?;
                            parts.push(std::mem::take(&mut s).into());
                            exprs.push(lex(&src[i..end], limit)?);
                            i = end + 1;
                        }
                        '\r' => {
                            s.push('\n');
                            if src[i..].starts_with('\n') {
                                i += 1
                            }
                        }
                        _ => s.push(c),
                    }
                    if s.len() > super::STRING_LIMIT || exprs.len() > 64 {
                        return Err("Template too long".into());
                    }
                }
                parts.push(s.into());
                Token::Template(parts, exprs)
            }
            b'/' if regex_allowed(out.last()) => {
                i += 1;
                let mut class = false;
                loop {
                    let c = src[i..]
                        .chars()
                        .next()
                        .ok_or("Unterminated regular expression")?;
                    i += c.len_utf8();
                    match c {
                        '\\' => {
                            let e = src[i..]
                                .chars()
                                .next()
                                .ok_or("Unterminated regular expression")?;
                            if matches!(e, '\n' | '\r') {
                                return Err("Unterminated regular expression".into());
                            }
                            i += e.len_utf8();
                        }
                        '[' => class = true,
                        ']' => class = false,
                        '/' if !class => break,
                        '\n' | '\r' | '\u{2028}' | '\u{2029}' => {
                            return Err("Unterminated regular expression".into());
                        }
                        _ => {}
                    }
                }
                let body = &src[start + 1..i - 1];
                let fstart = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'$')) {
                    i += 1
                }
                if body.len() > 4096 {
                    return Err("Regular expression too long".into());
                }
                Token::Regex(body.into(), src[fstart..i].into())
            }
            _ => {
                let op = OPS
                    .into_iter()
                    .chain(MORE_OPS)
                    .find(|op| rest.starts_with(op))
                    .ok_or_else(|| format!("Unsupported token at byte {start}"))?;
                // `a?.5:b` is a conditional, not optional chaining.
                let op = if op == "?." && b.get(i + 2).is_some_and(u8::is_ascii_digit) {
                    "?"
                } else {
                    op
                };
                i += op.len();
                Token::Op(op)
            }
        };
        out.push(Tok {
            at: start,
            nl: std::mem::take(&mut nl),
            t: tok,
        });
        *limit = limit.checked_sub(1).ok_or("Too many tokens")?;
    }
    out.push(Tok {
        at: i,
        nl: true,
        t: Token::End,
    });
    Ok(out)
}

// A slash starts a regular expression where an expression may begin.
fn regex_allowed(prev: Option<&Tok>) -> bool {
    match prev.map(|t| &t.t) {
        None => true,
        Some(Token::Op(op)) => !matches!(*op, ")" | "]" | "}" | "++" | "--"),
        Some(Token::Name(n)) => matches!(
            n.as_ref(),
            "return"
                | "typeof"
                | "instanceof"
                | "in"
                | "of"
                | "new"
                | "delete"
                | "void"
                | "throw"
                | "case"
                | "do"
                | "else"
                | "yield"
                | "await"
        ),
        _ => false,
    }
}

// Find the brace closing a template substitution, skipping nested strings,
// templates and comments.
fn template_end(src: &str) -> Result<usize> {
    let b = src.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'{' => depth += 1,
            b'}' if depth == 0 => return Ok(i),
            b'}' => depth -= 1,
            q @ (b'\'' | b'"') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'`' => {
                i += 1;
                while i < b.len() && b[i] != b'`' {
                    if b[i] == b'\\' {
                        i += 1
                    } else if b[i] == b'$' && b.get(i + 1) == Some(&b'{') {
                        i += 2 + template_end(&src[i + 2..])?;
                    }
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    Err("Unclosed template substitution".into())
}

pub type Id = usize;
/// Parameters with defaults, then an optional rest pattern.
type Params = (Vec<(Pattern, Option<Id>)>, Option<Pattern>);
pub struct Program {
    pub code: Vec<Node>,
    pub root: Id,
    /// Whether each node's subtree creates a function or class.
    pub captures: Vec<bool>,
    /// Whether each node's subtree awaits, not counting nested functions.
    pub awaits: Vec<bool>,
}
/// Declaration kind. `var` binds in the nearest function scope.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Let,
    Const,
    Var,
}
pub enum Key {
    Name(Text),
    Computed(Id),
}
pub enum Pattern {
    Name(Text),
    /// A member expression on the left of a destructuring assignment.
    Target(Id),
    Array(Vec<Option<(Pattern, Option<Id>)>>, Option<Box<Pattern>>),
    Object(Vec<(Key, Pattern, Option<Id>)>, Option<Box<Pattern>>),
}
pub struct FnInfo {
    pub name: Option<Text>,
    pub params: Vec<(Pattern, Option<Id>)>,
    pub rest: Option<Pattern>,
    pub body: Id,
    pub inline: bool,
    pub arrow: bool,
    /// The body creates functions, so its frames may outlive the call.
    pub captures: bool,
    /// An async function: calls return a promise and the body may await.
    pub is_async: bool,
}
pub struct ClassInfo {
    pub name: Option<Text>,
    pub parent: Option<Id>,
    pub ctor: Option<Id>,
    /// Methods, static flag.
    pub methods: Vec<(Key, Id, bool)>,
    /// Getters and setters: key, function, static flag, setter flag.
    pub accessors: Vec<(Key, Id, bool, bool)>,
    /// Instance and static field initializers.
    pub fields: Vec<(Key, Option<Id>, bool)>,
}
pub enum Prop {
    Field(Key, Id),
    /// `get key() {}` or, when the flag is set, `set key(v) {}`.
    Accessor(Key, Id, bool),
    Spread(Id),
}
pub enum Node {
    Number(f64),
    String(Text),
    /// `await` inside an async function body.
    Await(Id),
    /// Regular expression literal, compiled once at parse time.
    Regex(Rc<super::regex::Regex>),
    Template(Vec<Text>, Vec<Id>),
    Name(Text),
    This,
    Super,
    Function(Rc<FnInfo>),
    Class(Rc<ClassInfo>),
    Array(Vec<Option<Id>>),
    Object(Vec<Prop>),
    Spread(Id),
    Index(Id, Id, bool),
    Member(Id, Text, bool),
    Call(Id, Vec<Id>, bool),
    New(Id, Vec<Id>),
    Unary(&'static str, Id),
    Binary(&'static str, Id, Id),
    Update(Id, &'static str, Option<Id>),
    Prefix(&'static str, Id),
    Destructure(Pattern, Id),
    Choose(Id, Id, Id),
    Sequence(Vec<Id>),
    Declare(Kind, Vec<(Pattern, Option<Id>)>),
    FunctionDecl(Text, Id),
    ClassDecl(Text, Id),
    Return(Option<Id>),
    If(Id, Id, Option<Id>),
    While(Id, Id),
    DoWhile(Id, Id),
    For(Id, Option<Id>, Option<Id>, Id),
    /// for (kind pattern of/in object) body. True for `of`.
    ForEach(Option<Kind>, Pattern, Id, Id, bool),
    Block(Vec<Id>),
    Expr(Id),
    Break(Option<Text>),
    Continue(Option<Text>),
    Labeled(Text, Id),
    Throw(Id),
    Try(Id, Option<(Option<Pattern>, Id)>, Option<Id>),
    Switch(Id, Vec<(Option<Id>, Vec<Id>)>),
}
struct Parser {
    tokens: Vec<Tok>,
    pos: usize,
    code: Vec<Node>,
    budget: usize,
    /// Expressions written inside parentheses.
    parens: Vec<Id>,
    /// The next function or arrow parsed is async.
    next_async: bool,
    /// Parsing the body of an async function, where await is an operator.
    in_async: bool,
}
pub fn parse(src: &str) -> Result<Program> {
    let mut budget = 8192;
    let tokens = lex(src, &mut budget)?;
    let mut p = Parser {
        tokens,
        pos: 0,
        code: vec![],
        budget: 0,
        parens: vec![],
        next_async: false,
        in_async: false,
    };
    let mut body = vec![];
    while !matches!(p.peek(), Token::End) {
        body.push(
            p.statement(0, false)
                .map_err(|e| format!("{e} near byte {}", p.tokens[p.pos].at))?,
        );
    }
    let root = p.add(Node::Block(body));
    // Children always precede their parent in the arena.
    let mut captures = vec![false; p.code.len()];
    for (i, n) in p.code.iter().enumerate() {
        captures[i] = matches!(n, Node::Function(_) | Node::Class(_))
            || children(n).into_iter().any(|c| captures[c]);
    }
    let mut awaits = vec![false; p.code.len()];
    for (i, n) in p.code.iter().enumerate() {
        awaits[i] = matches!(n, Node::Await(_)) || children(n).into_iter().any(|c| awaits[c]);
    }
    Ok(Program {
        code: p.code,
        root,
        captures,
        awaits,
    })
}
fn guard(depth: usize) -> Result<()> {
    if depth > 32 {
        return Err("Syntax nesting limit".into());
    }
    Ok(())
}
const RESERVED: [&str; 30] = [
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "extends",
    "finally",
    "for",
    "function",
    "if",
    "in",
    "instanceof",
    "let",
    "new",
    "return",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "super",
    "yield",
];
impl Parser {
    fn add(&mut self, n: Node) -> Id {
        self.code.push(n);
        self.budget += 1;
        self.code.len() - 1
    }
    fn peek(&self) -> &Token {
        &self.tokens[self.pos].t
    }
    fn peek_at(&self, n: usize) -> &Token {
        &self.tokens[(self.pos + n).min(self.tokens.len() - 1)].t
    }
    fn newline(&self) -> bool {
        self.tokens[self.pos].nl
    }
    fn take(&mut self) -> Token {
        let t = self.peek().clone();
        if !matches!(t, Token::End) {
            self.pos += 1
        }
        t
    }
    fn at(&self, s: &str) -> bool {
        match self.peek() {
            Token::Name(x) => x.as_ref() == s,
            Token::Op(x) => *x == s,
            _ => false,
        }
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.at(s) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> Result<()> {
        if self.eat(s) {
            Ok(())
        } else {
            Err(format!("Expected {s}"))
        }
    }
    fn name(&mut self) -> Result<Text> {
        match self.take() {
            Token::Name(n) if !RESERVED.contains(&n.as_ref()) => Ok(n),
            _ => Err("Expected identifier".into()),
        }
    }
    // Any identifier, including reserved words, after a dot or as a key.
    fn property_name(&mut self) -> Result<Text> {
        if let Token::Name(n) = self.take() {
            Ok(n)
        } else {
            Err("Expected property name".into())
        }
    }
    fn end(&mut self) -> Result<()> {
        if self.eat(";") || self.at("}") || matches!(self.peek(), Token::End) || self.newline() {
            Ok(())
        } else {
            Err("Expected semicolon".into())
        }
    }
    fn block(&mut self, d: usize, inside: bool) -> Result<Id> {
        self.expect("{")?;
        let mut body = vec![];
        while !self.eat("}") {
            if matches!(self.peek(), Token::End) {
                return Err("Expected }".into());
            }
            body.push(self.statement(d + 1, inside)?)
        }
        Ok(self.add(Node::Block(body)))
    }
    // Anonymous functions and classes take the name they are bound to.
    fn infer_name(&mut self, id: Id, name: &Text) {
        match &mut self.code[id] {
            Node::Function(info) if info.name.is_none() => {
                if let Some(i) = Rc::get_mut(info) {
                    i.name = Some(name.clone())
                }
            }
            Node::Class(info) if info.name.is_none() => {
                if let Some(i) = Rc::get_mut(info) {
                    i.name = Some(name.clone())
                }
            }
            _ => {}
        }
    }
    fn declaration(&mut self, d: usize) -> Result<Node> {
        let kind = match self.take() {
            Token::Name(n) if &*n == "const" => Kind::Const,
            Token::Name(n) if &*n == "let" => Kind::Let,
            _ => Kind::Var,
        };
        let mut list = vec![];
        loop {
            let pattern = self.pattern(d + 1)?;
            let value = if self.eat("=") {
                let v = self.expr(1, d + 1)?;
                if let Pattern::Name(n) = &pattern {
                    let n = n.clone();
                    self.infer_name(v, &n);
                }
                Some(v)
            } else if kind == Kind::Const && !self.at("of") && !self.at("in") {
                return Err("const requires a value".into());
            } else if !matches!(pattern, Pattern::Name(_)) && !self.at("of") && !self.at("in") {
                return Err("Destructuring requires a value".into());
            } else {
                None
            };
            list.push((pattern, value));
            if list.len() > 64 {
                return Err("Too many declarations".into());
            }
            if !self.eat(",") {
                break;
            }
        }
        Ok(Node::Declare(kind, list))
    }
    fn statement(&mut self, d: usize, inside: bool) -> Result<Id> {
        guard(d)?;
        if let Token::Name(label) = self.peek().clone()
            && matches!(self.peek_at(1), Token::Op(":"))
            && !RESERVED.contains(&label.as_ref())
        {
            self.pos += 2;
            let body = self.statement(d + 1, inside)?;
            return Ok(self.add(Node::Labeled(label, body)));
        }
        let n = if self.eat(";") {
            Node::Block(vec![])
        } else if self.at("{") {
            return self.block(d, inside);
        } else if self.at("const")
            || self.at("var")
            || (self.at("let") && matches!(self.peek_at(1), Token::Name(_) | Token::Op("[" | "{")))
        {
            let n = self.declaration(d)?;
            self.end()?;
            n
        } else if self.at("function") && matches!(self.peek_at(1), Token::Name(_)) {
            self.pos += 1;
            let name = self.name()?;
            let f = self.function(Some(name.clone()), d + 1)?;
            Node::FunctionDecl(name, f)
        } else if self.at("async")
            && matches!(self.peek_at(1), Token::Name(n) if &**n == "function")
            && !self.tokens[self.pos + 1].nl
            && matches!(self.peek_at(2), Token::Name(_))
        {
            self.pos += 2;
            let name = self.name()?;
            self.next_async = true;
            let f = self.function(Some(name.clone()), d + 1)?;
            Node::FunctionDecl(name, f)
        } else if self.at("class") && matches!(self.peek_at(1), Token::Name(_)) {
            self.pos += 1;
            let name = self.name()?;
            let c = self.class(Some(name.clone()), d + 1)?;
            Node::ClassDecl(name, c)
        } else if self.eat("return") {
            if !inside {
                return Err("return outside function".into());
            }
            let value = if self.at(";") || self.at("}") || self.newline() {
                None
            } else {
                Some(self.expr(1, d + 1)?)
            };
            self.end()?;
            Node::Return(value)
        } else if self.at("break") || self.at("continue") {
            let brk = self.eat("break");
            if !brk {
                self.pos += 1;
            }
            let label = match self.peek() {
                Token::Name(n) if !self.newline() && !RESERVED.contains(&n.as_ref()) => {
                    Some(self.name()?)
                }
                _ => None,
            };
            self.end()?;
            if brk {
                Node::Break(label)
            } else {
                Node::Continue(label)
            }
        } else if self.eat("throw") {
            if self.newline() {
                return Err("Illegal newline after throw".into());
            }
            let e = self.expr(1, d + 1)?;
            self.end()?;
            Node::Throw(e)
        } else if self.eat("try") {
            let body = self.block(d + 1, inside)?;
            let catch = if self.eat("catch") {
                let binding = if self.eat("(") {
                    let p = self.pattern(d + 1)?;
                    self.expect(")")?;
                    Some(p)
                } else {
                    None
                };
                Some((binding, self.block(d + 1, inside)?))
            } else {
                None
            };
            let finally = if self.eat("finally") {
                Some(self.block(d + 1, inside)?)
            } else {
                None
            };
            if catch.is_none() && finally.is_none() {
                return Err("Missing catch or finally".into());
            }
            Node::Try(body, catch, finally)
        } else if self.eat("switch") {
            self.expect("(")?;
            let test = self.expr(1, d + 1)?;
            self.expect(")")?;
            self.expect("{")?;
            let mut cases = vec![];
            let mut default = false;
            while !self.eat("}") {
                let test = if self.eat("default") {
                    if std::mem::replace(&mut default, true) {
                        return Err("Duplicate default".into());
                    }
                    None
                } else {
                    self.expect("case")?;
                    Some(self.expr(1, d + 1)?)
                };
                self.expect(":")?;
                let mut body = vec![];
                while !self.at("case") && !self.at("default") && !self.at("}") {
                    if matches!(self.peek(), Token::End) {
                        return Err("Expected }".into());
                    }
                    body.push(self.statement(d + 1, inside)?);
                }
                cases.push((test, body));
            }
            Node::Switch(test, cases)
        } else if self.eat("do") {
            let body = self.statement(d + 1, inside)?;
            self.expect("while")?;
            self.expect("(")?;
            let test = self.expr(1, d + 1)?;
            self.expect(")")?;
            self.eat(";");
            Node::DoWhile(body, test)
        } else if self.eat("for") {
            self.expect("(")?;
            let save = self.pos;
            // for (let x of y) / for (const [a,b] of y) / for (x in y)
            let kind = if self.at("let") || self.at("const") || self.at("var") {
                Some(match self.take() {
                    Token::Name(n) if &*n == "const" => Kind::Const,
                    Token::Name(n) if &*n == "let" => Kind::Let,
                    _ => Kind::Var,
                })
            } else {
                None
            };
            let mark = self.code.len();
            if let Ok(pattern) = self.pattern(d + 1)
                && (self.at("of") || self.at("in"))
            {
                let of = self.eat("of");
                if !of {
                    self.pos += 1;
                }
                let object = self.expr(1, d + 1)?;
                self.expect(")")?;
                let body = self.statement(d + 1, inside)?;
                Node::ForEach(kind, pattern, object, body, of)
            } else {
                self.code.truncate(mark);
                self.pos = save;
                let init = if self.at("let") || self.at("const") || self.at("var") {
                    let n = self.declaration(d)?;
                    self.expect(";")?;
                    self.add(n)
                } else if self.eat(";") {
                    self.add(Node::Block(vec![]))
                } else {
                    let e = self.expr(0, d + 1)?;
                    self.expect(";")?;
                    self.add(Node::Expr(e))
                };
                let test = if self.eat(";") {
                    None
                } else {
                    let e = self.expr(0, d + 1)?;
                    self.expect(";")?;
                    Some(e)
                };
                let step = if self.eat(")") {
                    None
                } else {
                    let e = self.expr(0, d + 1)?;
                    self.expect(")")?;
                    Some(e)
                };
                Node::For(init, test, step, self.statement(d + 1, inside)?)
            }
        } else if self.at("if") || self.at("while") {
            let repeat = self.eat("while");
            if !repeat {
                self.take();
            }
            self.expect("(")?;
            let test = self.expr(0, d + 1)?;
            self.expect(")")?;
            let body = self.statement(d + 1, inside)?;
            if repeat {
                Node::While(test, body)
            } else {
                let other = if self.eat("else") {
                    Some(self.statement(d + 1, inside)?)
                } else {
                    None
                };
                Node::If(test, body, other)
            }
        } else {
            let expr = self.expr(0, d + 1)?;
            self.end()?;
            Node::Expr(expr)
        };
        Ok(self.add(n))
    }
    fn key(&mut self, d: usize) -> Result<Key> {
        Ok(match self.take() {
            Token::Name(n) => Key::Name(n),
            Token::Str(k) => Key::Name(k),
            Token::Num(k) => Key::Name(super::number_text(k)),
            Token::Op("[") => {
                let e = self.expr(1, d + 1)?;
                self.expect("]")?;
                Key::Computed(e)
            }
            _ => return Err("Expected property name".into()),
        })
    }
    fn default(&mut self, d: usize) -> Result<Option<Id>> {
        Ok(if self.eat("=") {
            Some(self.expr(1, d + 1)?)
        } else {
            None
        })
    }
    fn pattern(&mut self, d: usize) -> Result<Pattern> {
        guard(d)?;
        if self.eat("[") {
            let mut items = vec![];
            let mut rest = None;
            while !self.eat("]") {
                if items.len() >= 64 {
                    return Err("Pattern size limit".into());
                }
                if self.eat(",") {
                    items.push(None);
                    continue;
                }
                if self.eat("...") {
                    rest = Some(Box::new(self.pattern(d + 1)?));
                    self.expect("]")?;
                    break;
                }
                let p = self.pattern(d + 1)?;
                items.push(Some((p, self.default(d)?)));
                if !self.at("]") {
                    self.expect(",")?;
                }
            }
            Ok(Pattern::Array(items, rest))
        } else if self.eat("{") {
            let mut fields = vec![];
            let mut rest = None;
            while !self.eat("}") {
                if fields.len() >= 64 {
                    return Err("Pattern size limit".into());
                }
                if self.eat("...") {
                    rest = Some(Box::new(Pattern::Name(self.name()?)));
                    self.expect("}")?;
                    break;
                }
                let key = self.key(d)?;
                let p = if self.eat(":") {
                    self.pattern(d + 1)?
                } else if let Key::Name(n) = &key {
                    if RESERVED.contains(&n.as_ref()) {
                        return Err("Expected identifier".into());
                    }
                    Pattern::Name(n.clone())
                } else {
                    return Err("Expected :".into());
                };
                fields.push((key, p, self.default(d)?));
                if !self.at("}") {
                    self.expect(",")?;
                }
            }
            Ok(Pattern::Object(fields, rest))
        } else {
            Ok(Pattern::Name(self.name()?))
        }
    }
    fn params(&mut self, d: usize) -> Result<Params> {
        let mut v = vec![];
        let mut rest = None;
        while !self.eat(")") {
            if v.len() >= 16 {
                return Err("Invalid parameters".into());
            }
            if self.eat("...") {
                rest = Some(self.pattern(d + 1)?);
                self.expect(")")?;
                break;
            }
            let p = self.pattern(d + 1)?;
            v.push((p, self.default(d)?));
            if !self.at(")") {
                self.expect(",")?;
            }
        }
        Ok((v, rest))
    }
    fn captures(&self, from: usize) -> bool {
        self.code[from..]
            .iter()
            .any(|n| matches!(n, Node::Function(_) | Node::Class(_)))
    }
    fn function(&mut self, name: Option<Text>, d: usize) -> Result<Id> {
        let is_async = std::mem::take(&mut self.next_async);
        self.expect("(")?;
        let start = self.code.len();
        let (params, rest) = self.params(d)?;
        let outer = std::mem::replace(&mut self.in_async, is_async);
        let body = self.block(d + 1, true);
        self.in_async = outer;
        let body = body?;
        let captures = self.captures(start);
        Ok(self.add(Node::Function(Rc::new(FnInfo {
            name,
            params,
            rest,
            body,
            inline: false,
            arrow: false,
            captures,
            is_async,
        }))))
    }
    fn arrow(
        &mut self,
        params: Vec<(Pattern, Option<Id>)>,
        rest: Option<Pattern>,
        start: usize,
        d: usize,
    ) -> Result<Id> {
        let is_async = std::mem::take(&mut self.next_async);
        let inline = !self.at("{");
        let outer = std::mem::replace(&mut self.in_async, is_async);
        let body = if inline {
            self.expr(1, d + 1)
        } else {
            self.block(d + 1, true)
        };
        self.in_async = outer;
        let body = body?;
        let captures = self.captures(start);
        Ok(self.add(Node::Function(Rc::new(FnInfo {
            name: None,
            params,
            rest,
            body,
            inline,
            arrow: true,
            captures,
            is_async,
        }))))
    }
    fn class(&mut self, name: Option<Text>, d: usize) -> Result<Id> {
        let parent = if self.eat("extends") {
            Some(self.member_only(d + 1)?)
        } else {
            None
        };
        self.expect("{")?;
        let mut info = ClassInfo {
            name,
            parent,
            ctor: None,
            methods: vec![],
            accessors: vec![],
            fields: vec![],
        };
        while !self.eat("}") {
            if self.eat(";") {
                continue;
            }
            if info.methods.len() + info.fields.len() + info.accessors.len() >= 128 {
                return Err("Class member limit".into());
            }
            let is_static =
                self.at("static") && !matches!(self.peek_at(1), Token::Op("(" | "=" | ";" | "}"));
            if is_static {
                self.pos += 1;
            }
            let is_async = self.at("async")
                && !matches!(self.peek_at(1), Token::Op("(" | "=" | ";" | "}"))
                && !self.tokens[self.pos + 1].nl;
            if is_async {
                self.pos += 1;
            }
            if !is_async
                && matches!(self.peek(), Token::Name(n) if &**n == "get" || &**n == "set")
                && !matches!(self.peek_at(1), Token::Op("(" | "=" | ";" | "}"))
            {
                let setter = self.at("set");
                self.pos += 1;
                let key = self.key(d)?;
                let fname = match &key {
                    Key::Name(n) => Some(n.clone()),
                    Key::Computed(_) => None,
                };
                let f = self.function(fname, d + 1)?;
                info.accessors.push((key, f, is_static, setter));
                continue;
            }
            let key = self.key(d)?;
            if is_async && !self.at("(") {
                return Err("Expected ( after async".into());
            }
            if self.at("(") {
                let fname = match &key {
                    Key::Name(n) => Some(n.clone()),
                    Key::Computed(_) => None,
                };
                self.next_async = is_async;
                let f = self.function(fname, d + 1)?;
                if !is_static && matches!(&key, Key::Name(n) if &**n == "constructor") {
                    info.ctor = Some(f);
                } else {
                    info.methods.push((key, f, is_static));
                }
            } else {
                let value = self.default(d)?;
                self.end()?;
                info.fields.push((key, value, is_static));
            }
        }
        Ok(self.add(Node::Class(Rc::new(info))))
    }
    // A constructor or base class reference: members but no call.
    fn member_only(&mut self, d: usize) -> Result<Id> {
        guard(d)?;
        let mut lhs = self.primary(d)?;
        loop {
            lhs = if self.eat(".") {
                let key = self.property_name()?;
                self.add(Node::Member(lhs, key, false))
            } else if self.eat("[") {
                let key = self.expr(0, d + 1)?;
                self.expect("]")?;
                self.add(Node::Index(lhs, key, false))
            } else {
                return Ok(lhs);
            };
        }
    }
    fn arguments(&mut self, d: usize) -> Result<Vec<Id>> {
        let mut args = vec![];
        while !self.eat(")") {
            if args.len() >= 16 {
                return Err("Too many arguments".into());
            }
            let arg = if self.eat("...") {
                let e = self.expr(1, d + 1)?;
                self.add(Node::Spread(e))
            } else {
                self.expr(1, d + 1)?
            };
            args.push(arg);
            if !self.at(")") {
                self.expect(",")?;
            }
        }
        Ok(args)
    }
    fn template(&mut self, parts: Vec<Text>, exprs: Vec<Vec<Tok>>, d: usize) -> Result<Id> {
        let mut ids = vec![];
        for tokens in exprs {
            let outer = std::mem::replace(&mut self.tokens, tokens);
            let pos = std::mem::replace(&mut self.pos, 0);
            let r = self.expr(0, d + 1).and_then(|e| {
                if matches!(self.peek(), Token::End) {
                    Ok(e)
                } else {
                    Err("Unexpected token in template".into())
                }
            });
            self.tokens = outer;
            self.pos = pos;
            ids.push(r?);
        }
        Ok(self.add(Node::Template(parts, ids)))
    }
    // Convert an array or object literal on the left of `=` into a pattern.
    fn as_pattern(&mut self, id: Id, d: usize) -> Result<Pattern> {
        guard(d)?;
        let node = std::mem::replace(&mut self.code[id], Node::Number(0.));
        Ok(match node {
            Node::Name(n) => Pattern::Name(n),
            n @ (Node::Member(_, _, false) | Node::Index(_, _, false)) => {
                self.code[id] = n;
                Pattern::Target(id)
            }
            Node::Update(target, "=", Some(value)) => {
                return Err(format!("Nested default {target}/{value} needs a pattern"));
            }
            Node::Array(items) => {
                let mut out = vec![];
                let mut rest = None;
                let count = items.len();
                for (i, item) in items.into_iter().enumerate() {
                    match item {
                        None => out.push(None),
                        Some(e) => match std::mem::replace(&mut self.code[e], Node::Number(0.)) {
                            Node::Spread(inner) if i + 1 == count => {
                                rest = Some(Box::new(self.as_pattern(inner, d + 1)?))
                            }
                            Node::Update(t, "=", Some(v)) => {
                                out.push(Some((self.as_pattern(t, d + 1)?, Some(v))))
                            }
                            other => {
                                self.code[e] = other;
                                out.push(Some((self.as_pattern(e, d + 1)?, None)))
                            }
                        },
                    }
                }
                Pattern::Array(out, rest)
            }
            Node::Object(props) => {
                let mut out = vec![];
                for p in props {
                    let Prop::Field(key, value) = p else {
                        return Err("Invalid destructuring target".into());
                    };
                    match std::mem::replace(&mut self.code[value], Node::Number(0.)) {
                        Node::Update(t, "=", Some(v)) => {
                            out.push((key, self.as_pattern(t, d + 1)?, Some(v)))
                        }
                        other => {
                            self.code[value] = other;
                            out.push((key, self.as_pattern(value, d + 1)?, None))
                        }
                    }
                }
                Pattern::Object(out, None)
            }
            _ => return Err("Invalid assignment target".into()),
        })
    }
    fn primary(&mut self, d: usize) -> Result<Id> {
        let start = self.code.len();
        Ok(match self.take() {
            Token::Op("[") => {
                let mut v = vec![];
                while !self.eat("]") {
                    if v.len() >= 512 {
                        return Err("Array size limit".into());
                    }
                    if self.eat(",") {
                        v.push(None);
                        continue;
                    }
                    let item = if self.eat("...") {
                        let e = self.expr(1, d + 1)?;
                        self.add(Node::Spread(e))
                    } else {
                        self.expr(1, d + 1)?
                    };
                    v.push(Some(item));
                    if !self.at("]") {
                        self.expect(",")?;
                    }
                }
                self.add(Node::Array(v))
            }
            Token::Op("{") => {
                let mut fields = vec![];
                while !self.eat("}") {
                    if fields.len() >= 128 {
                        return Err("Property count limit".into());
                    }
                    if self.eat("...") {
                        let e = self.expr(1, d + 1)?;
                        fields.push(Prop::Spread(e));
                    } else {
                        let is_async = self.at("async")
                            && !matches!(self.peek_at(1), Token::Op("(" | ":" | "," | "}" | "="))
                            && !self.tokens[self.pos + 1].nl;
                        if is_async {
                            self.pos += 1;
                            let key = self.key(d)?;
                            let name = match &key {
                                Key::Name(n) => Some(n.clone()),
                                _ => None,
                            };
                            self.next_async = true;
                            let f = self.function(name, d + 1)?;
                            fields.push(Prop::Field(key, f));
                            if !self.at("}") {
                                self.expect(",")?;
                            }
                            continue;
                        }
                        if matches!(self.peek(), Token::Name(n) if &**n == "get" || &**n == "set")
                            && !matches!(self.peek_at(1), Token::Op("(" | ":" | "," | "}"))
                        {
                            let setter = self.at("set");
                            self.pos += 1;
                            let key = self.key(d)?;
                            let name = match &key {
                                Key::Name(n) => Some(n.clone()),
                                _ => None,
                            };
                            let f = self.function(name, d + 1)?;
                            fields.push(Prop::Accessor(key, f, setter));
                            if !self.at("}") {
                                self.expect(",")?;
                            }
                            continue;
                        }
                        let short = matches!(self.peek(), Token::Name(_));
                        let key = self.key(d)?;
                        let value = if self.eat(":") {
                            let v = self.expr(1, d + 1)?;
                            if let Key::Name(n) = &key {
                                let n = n.clone();
                                self.infer_name(v, &n);
                            }
                            v
                        } else if self.at("(") {
                            let name = match &key {
                                Key::Name(n) => Some(n.clone()),
                                _ => None,
                            };
                            self.function(name, d + 1)?
                        } else if let (true, Key::Name(n)) = (short, &key) {
                            let n = n.clone();
                            if RESERVED.contains(&n.as_ref()) {
                                return Err("Expected identifier".into());
                            }
                            let name = self.add(Node::Name(n));
                            // Shorthand default, only valid as a pattern.
                            if self.eat("=") {
                                let v = self.expr(1, d + 1)?;
                                self.add(Node::Update(name, "=", Some(v)))
                            } else {
                                name
                            }
                        } else {
                            return Err("Expected :".into());
                        };
                        fields.push(Prop::Field(key, value));
                    }
                    if !self.at("}") {
                        self.expect(",")?;
                    }
                }
                self.add(Node::Object(fields))
            }
            Token::Num(x) => self.add(Node::Number(x)),
            Token::Str(x) => self.add(Node::String(x)),
            Token::Regex(body, flags) => {
                let re = super::regex::Regex::new(&body, &flags)
                    .map_err(|e| format!("SyntaxError: {e}"))?;
                self.add(Node::Regex(Rc::new(re)))
            }
            Token::Template(parts, exprs) => self.template(parts, exprs, d)?,
            Token::Name(x) if &*x == "function" => {
                let name = match self.peek() {
                    Token::Name(_) => Some(self.name()?),
                    _ => None,
                };
                self.function(name, d + 1)?
            }
            Token::Name(x) if &*x == "class" => {
                let name = match self.peek() {
                    Token::Name(n) if &**n != "extends" => Some(self.name()?),
                    _ => None,
                };
                self.class(name, d + 1)?
            }
            Token::Name(x)
                if &*x == "async"
                    && !self.newline()
                    && matches!(self.peek(), Token::Name(n) if &**n == "function") =>
            {
                self.pos += 1;
                let name = match self.peek() {
                    Token::Name(_) => Some(self.name()?),
                    _ => None,
                };
                self.next_async = true;
                self.function(name, d + 1)?
            }
            Token::Name(x)
                if &*x == "async"
                    && !self.newline()
                    && matches!(self.peek(), Token::Name(_))
                    && matches!(self.peek_at(1), Token::Op("=>")) =>
            {
                let Token::Name(param) = self.take() else {
                    unreachable!()
                };
                self.pos += 1;
                self.next_async = true;
                return self.arrow(vec![(Pattern::Name(param), None)], None, start, d);
            }
            Token::Name(x) if &*x == "async" && !self.newline() && self.at("(") => {
                let pos = self.pos;
                self.pos += 1;
                if let Ok((params, rest)) = self.params(d)
                    && self.at("=>")
                    && !self.newline()
                {
                    self.pos += 1;
                    self.next_async = true;
                    return self.arrow(params, rest, start, d);
                }
                self.code.truncate(start);
                self.pos = pos;
                self.add(Node::Name(x))
            }
            Token::Name(x) if &*x == "await" && self.in_async => {
                let val = self.expr(11, d + 1)?;
                self.add(Node::Await(val))
            }
            Token::Name(x) if &*x == "this" => self.add(Node::This),
            Token::Name(x) if &*x == "super" => self.add(Node::Super),
            Token::Name(x) if &*x == "new" => {
                let callee = self.member_only(d + 1)?;
                let args = if self.eat("(") {
                    self.arguments(d)?
                } else {
                    vec![]
                };
                self.add(Node::New(callee, args))
            }
            Token::Name(x) if matches!(&*x, "typeof" | "void" | "delete") => {
                let op = match &*x {
                    "typeof" => "typeof",
                    "void" => "void",
                    _ => "delete",
                };
                let val = self.expr(11, d + 1)?;
                self.add(Node::Unary(op, val))
            }
            Token::Name(x) if self.at("=>") && !self.newline() => {
                if RESERVED.contains(&x.as_ref()) {
                    return Err("Expected identifier".into());
                }
                self.pos += 1;
                return self.arrow(vec![(Pattern::Name(x), None)], None, start, d);
            }
            Token::Name(x) if RESERVED.contains(&x.as_ref()) => {
                return Err(format!("Unexpected keyword {x}"));
            }
            Token::Name(x) => self.add(Node::Name(x)),
            Token::Op(op @ ("!" | "-" | "+" | "~")) => {
                let val = self.expr(11, d + 1)?;
                self.add(Node::Unary(op, val))
            }
            Token::Op(op @ ("++" | "--")) => {
                let val = self.expr(11, d + 1)?;
                if !matches!(
                    self.code[val],
                    Node::Name(_) | Node::Member(..) | Node::Index(..)
                ) {
                    return Err("Invalid update target".into());
                }
                self.add(Node::Prefix(op, val))
            }
            Token::Op("(") => {
                let pos = self.pos;
                if let Ok((params, rest)) = self.params(d)
                    && self.at("=>")
                    && !self.newline()
                {
                    self.pos += 1;
                    return self.arrow(params, rest, start, d);
                }
                self.code.truncate(start);
                self.pos = pos;
                let inner = self.expr(0, d + 1)?;
                self.expect(")")?;
                self.parens.push(inner);
                inner
            }
            _ => return Err("Expected expression".into()),
        })
    }
    fn expr(&mut self, min: u8, d: usize) -> Result<Id> {
        guard(d)?;
        if self.budget > 65536 {
            return Err("Syntax size limit".into());
        }
        let mut lhs = self.primary(d)?;
        loop {
            let Token::Op(op) = *self.peek() else {
                // `in` and `instanceof` are relational operators.
                match self.peek() {
                    Token::Name(n) if (&**n == "in" || &**n == "instanceof") && min <= 7 => {
                        let op = if &**n == "in" { "in" } else { "instanceof" };
                        self.pos += 1;
                        let rhs = self.expr(8, d + 1)?;
                        lhs = self.add(Node::Binary(op, lhs, rhs));
                        continue;
                    }
                    Token::Template(..) => return Err("Tagged templates are not supported".into()),
                    _ => break,
                }
            };
            let prec = match op {
                "," => 0,
                "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "**=" | "<<=" | ">>=" | ">>>=" | "&="
                | "|=" | "^=" | "&&=" | "||=" | "??=" => 1,
                "?" => 2,
                "??" => 3,
                "||" => 3,
                "&&" => 4,
                "|" => 5,
                "^" => 5,
                "&" => 5,
                "==" | "!=" | "===" | "!==" => 6,
                "<" | ">" | "<=" | ">=" => 7,
                "<<" | ">>" | ">>>" => 8,
                "+" | "-" => 9,
                "*" | "/" | "%" => 10,
                "**" => 11,
                "++" | "--" if self.newline() => break,
                "++" | "--" => 12,
                "." | "(" | "[" | "?." => 13,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.pos += 1;
            let node = match op {
                "," => {
                    let mut list = vec![lhs, self.expr(1, d + 1)?];
                    while self.eat(",") {
                        if list.len() >= 64 {
                            return Err("Sequence limit".into());
                        }
                        list.push(self.expr(1, d + 1)?);
                    }
                    Node::Sequence(list)
                }
                "[" => {
                    let key = self.expr(0, d + 1)?;
                    self.expect("]")?;
                    Node::Index(lhs, key, false)
                }
                "." => Node::Member(lhs, self.property_name()?, false),
                "?." => {
                    if self.eat("(") {
                        Node::Call(lhs, self.arguments(d)?, true)
                    } else if self.eat("[") {
                        let key = self.expr(0, d + 1)?;
                        self.expect("]")?;
                        Node::Index(lhs, key, true)
                    } else {
                        Node::Member(lhs, self.property_name()?, true)
                    }
                }
                "(" => Node::Call(lhs, self.arguments(d)?, false),
                "++" | "--" => {
                    if !matches!(
                        self.code[lhs],
                        Node::Name(_) | Node::Member(..) | Node::Index(..)
                    ) {
                        return Err("Invalid update target".into());
                    }
                    Node::Update(lhs, op, None)
                }
                "?" => {
                    let yes = self.expr(1, d + 1)?;
                    self.expect(":")?;
                    Node::Choose(lhs, yes, self.expr(1, d + 1)?)
                }
                "=" if matches!(self.code[lhs], Node::Array(_) | Node::Object(_)) => {
                    let pattern = self.as_pattern(lhs, d + 1)?;
                    Node::Destructure(pattern, self.expr(1, d + 1)?)
                }
                _ if prec == 1 => {
                    if !matches!(
                        self.code[lhs],
                        Node::Name(_) | Node::Member(_, _, false) | Node::Index(_, _, false)
                    ) {
                        return Err("Invalid assignment target".into());
                    }
                    Node::Update(lhs, op, Some(self.expr(1, d + 1)?))
                }
                // Exponent is right-associative.
                "**" => {
                    if matches!(self.code[lhs], Node::Unary(..)) && !self.parens.contains(&lhs) {
                        return Err("Unary operator before ** needs parentheses".into());
                    }
                    Node::Binary(op, lhs, self.expr(prec, d + 1)?)
                }
                _ => Node::Binary(op, lhs, self.expr(prec + 1, d + 1)?),
            };
            lhs = self.add(node);
        }
        Ok(lhs)
    }
}

pub fn children(n: &Node) -> Vec<Id> {
    let mut v: Vec<Id> = vec![];
    fn pat(p: &Pattern, v: &mut Vec<Id>) {
        match p {
            Pattern::Name(_) => {}
            Pattern::Target(id) => v.push(*id),
            Pattern::Array(items, rest) => {
                for (p, dflt) in items.iter().flatten() {
                    pat(p, v);
                    v.extend(dflt);
                }
                if let Some(r) = rest {
                    pat(r, v)
                }
            }
            Pattern::Object(fields, rest) => {
                for (k, p, dflt) in fields {
                    if let Key::Computed(e) = k {
                        v.push(*e)
                    }
                    pat(p, v);
                    v.extend(dflt);
                }
                if let Some(r) = rest {
                    pat(r, v)
                }
            }
        }
    }
    match n {
        Node::Number(_)
        | Node::String(_)
        | Node::Regex(_)
        | Node::Name(_)
        | Node::This
        | Node::Super => {}
        Node::Break(_) | Node::Continue(_) => {}
        // Functions and classes count as one opaque capture point.
        Node::Function(_) | Node::Class(_) => {}
        Node::Template(_, e) | Node::Sequence(e) | Node::Block(e) => v.extend(e),
        Node::Array(e) => v.extend(e.iter().flatten()),
        Node::Object(props) => {
            for p in props {
                match p {
                    Prop::Field(k, e) | Prop::Accessor(k, e, _) => {
                        if let Key::Computed(c) = k {
                            v.push(*c)
                        }
                        v.push(*e)
                    }
                    Prop::Spread(e) => v.push(*e),
                }
            }
        }
        Node::Spread(e)
        | Node::Await(e)
        | Node::Unary(_, e)
        | Node::Prefix(_, e)
        | Node::Expr(e)
        | Node::Throw(e) => v.push(*e),
        Node::Member(e, _, _) | Node::Labeled(_, e) => v.push(*e),
        Node::Index(a, b, _) | Node::Binary(_, a, b) | Node::While(a, b) | Node::DoWhile(a, b) => {
            v.extend([*a, *b])
        }
        Node::Call(c, a, _) | Node::New(c, a) => {
            v.push(*c);
            v.extend(a)
        }
        Node::Update(a, _, b) => {
            v.push(*a);
            v.extend(b)
        }
        Node::Destructure(p, e) => {
            pat(p, &mut v);
            v.push(*e)
        }
        Node::Choose(a, b, c) => v.extend([*a, *b, *c]),
        Node::Declare(_, list) => {
            for (p, e) in list {
                pat(p, &mut v);
                v.extend(e)
            }
        }
        Node::FunctionDecl(_, f) | Node::ClassDecl(_, f) => v.push(*f),
        Node::Return(e) => v.extend(e),
        Node::If(a, b, c) => {
            v.extend([*a, *b]);
            v.extend(c)
        }
        Node::For(a, b, c, e) => {
            v.push(*a);
            v.extend(b);
            v.extend(c);
            v.push(*e)
        }
        Node::ForEach(_, p, a, b, _) => {
            pat(p, &mut v);
            v.extend([*a, *b])
        }
        Node::Try(a, c, f) => {
            v.push(*a);
            if let Some((p, b)) = c {
                if let Some(p) = p {
                    pat(p, &mut v)
                }
                v.push(*b)
            }
            v.extend(f)
        }
        Node::Switch(t, cases) => {
            v.push(*t);
            for (c, body) in cases {
                v.extend(c);
                v.extend(body)
            }
        }
    }
    v
}
