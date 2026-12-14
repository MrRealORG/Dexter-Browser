//! Restricted classic script grammar. Expressions live in a flat arena so a
//! chain of left-associative operators never produces a recursive drop.
use super::{Result, Text};

#[derive(Clone, Debug)]
enum Token {
    Name(Text),
    Num(f64),
    Str(Text),
    Op(&'static str),
    End,
}

fn lex(src: &str) -> Result<Vec<(usize, Token)>> {
    let mut out = Vec::new();
    let mut i = 0;
    let b = src.as_bytes();
    while i < src.len() {
        let start = i;
        let rest = &src[i..];
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if rest.starts_with("//") {
            i += rest.find(['\n', '\r']).unwrap_or(rest.len());
            continue;
        }
        if let Some(comment) = rest.strip_prefix("/*") {
            i += 4 + comment.find("*/").ok_or("Unclosed comment")?;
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
            b'0'..=b'9' => {
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1
                }
                if b.get(i) == Some(&b'.') {
                    i += 1;
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1
                    }
                }
                Token::Num(src[start..i].parse().map_err(|_| "Invalid number")?)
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
                        '\\' => {
                            let e = src[i..].chars().next().ok_or("Missing escape")?;
                            i += e.len_utf8();
                            s.push(match e {
                                'n' => '\n',
                                't' => '\t',
                                'r' => '\r',
                                '\\' | '\'' | '"' => e,
                                _ => return Err("Unsupported escape".into()),
                            });
                        }
                        '\n' | '\r' => return Err("Newline inside string".into()),
                        _ => s.push(c),
                    }
                }
                if s.len() > super::STRING_LIMIT {
                    return Err("String too long".into());
                }
                Token::Str(s.into())
            }
            _ => {
                let op = [
                    "===", "!==", "=>", "++", "--", "+=", "-=", "*=", "/=", "==", "!=", "<=", ">=",
                    "&&", "||", "!", "=", "+", "-", "*", "/", "%", "<", ">", "(", ")", "{", "}",
                    ",", ".", ";", "?", ":", "[", "]",
                ]
                .into_iter()
                .find(|op| rest.starts_with(op))
                .ok_or_else(|| format!("Unsupported token at byte {start}"))?;
                i += op.len();
                Token::Op(op)
            }
        };
        out.push((start, tok));
        if out.len() > 8192 {
            return Err("Too many tokens".into());
        }
    }
    out.push((i, Token::End));
    Ok(out)
}

pub type Id = usize;
pub struct Program {
    pub code: Vec<Node>,
    pub root: Id,
}
pub enum Node {
    Number(f64),
    String(Text),
    Name(Text),
    Function(Vec<Text>, Id, bool, bool),
    Array(Vec<Id>),
    Object(Vec<(Text, Id)>),
    Index(Id, Id),
    For(Id, Option<Id>, Option<Id>, Id),
    Member(Id, Text),
    Call(Id, Vec<Id>),
    Unary(&'static str, Id),
    Binary(&'static str, Id, Id),
    Update(Id, &'static str, Option<Id>),
    Choose(Id, Id, Id),
    Declare(Text, Option<Id>, bool),
    Return(Option<Id>),
    If(Id, Id, Option<Id>),
    While(Id, Id),
    Block(Vec<Id>),
    Expr(Id),
}
struct Parser {
    tokens: Vec<(usize, Token)>,
    pos: usize,
    code: Vec<Node>,
}
pub fn parse(src: &str) -> Result<Program> {
    let mut p = Parser {
        tokens: lex(src)?,
        pos: 0,
        code: vec![],
    };
    let mut body = vec![];
    while !matches!(p.peek(), Token::End) {
        body.push(
            p.statement(0, false)
                .map_err(|e| format!("{e} near byte {}", p.tokens[p.pos].0))?,
        );
    }
    let root = p.add(Node::Block(body));
    Ok(Program { code: p.code, root })
}
fn guard(depth: usize) -> Result<()> {
    if depth > 32 {
        return Err("Syntax nesting limit".into());
    }
    Ok(())
}
impl Parser {
    fn add(&mut self, n: Node) -> Id {
        self.code.push(n);
        self.code.len() - 1
    }
    fn peek(&self) -> &Token {
        &self.tokens[self.pos].1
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
        if let Token::Name(n) = self.take() {
            Ok(n)
        } else {
            Err("Expected identifier".into())
        }
    }
    fn end(&mut self) -> Result<()> {
        if self.eat(";") || self.at("}") || matches!(self.peek(), Token::End) {
            Ok(())
        } else {
            Err("Expected semicolon".into())
        }
    }
    fn block(&mut self, d: usize, inside: bool) -> Result<Id> {
        self.expect("{")?;
        let mut body = vec![];
        while !self.eat("}") {
            body.push(self.statement(d + 1, inside)?)
        }
        Ok(self.add(Node::Block(body)))
    }
    fn statement(&mut self, d: usize, inside: bool) -> Result<Id> {
        guard(d)?;
        let n = if self.eat(";") {
            Node::Block(vec![])
        } else if self.at("{") {
            return self.block(d, inside);
        } else if self.at("const") || self.at("let") || self.at("var") {
            let fixed = self.eat("const");
            if !fixed {
                self.take();
            }
            let name = self.name()?;
            let val = if self.eat("=") {
                Some(self.expr(1, d + 1)?)
            } else if fixed {
                return Err("const requires a value".into());
            } else {
                None
            };
            self.end()?;
            Node::Declare(name, val, fixed)
        } else if self.eat("function") {
            let name = self.name()?;
            let f = self.function(d + 1)?;
            Node::Declare(name, Some(f), false)
        } else if self.eat("return") {
            if !inside {
                return Err("return outside function".into());
            }
            let value = if self.at(";") || self.at("}") {
                None
            } else {
                Some(self.expr(1, d + 1)?)
            };
            self.end()?;
            Node::Return(value)
        } else if self.eat("for") {
            self.expect("(")?;
            let init = if self.at("let") || self.at("const") || self.at("var") {
                self.statement(d + 1, inside)?
            } else if self.eat(";") {
                self.add(Node::Block(vec![]))
            } else {
                let e = self.expr(1, d + 1)?;
                self.expect(";")?;
                self.add(Node::Expr(e))
            };
            let test = if self.eat(";") {
                None
            } else {
                let e = self.expr(1, d + 1)?;
                self.expect(";")?;
                Some(e)
            };
            let step = if self.eat(")") {
                None
            } else {
                let e = self.expr(1, d + 1)?;
                self.expect(")")?;
                Some(e)
            };
            Node::For(init, test, step, self.statement(d + 1, inside)?)
        } else if self.at("if") || self.at("while") {
            let repeat = self.eat("while");
            if !repeat {
                self.take();
            }
            self.expect("(")?;
            let test = self.expr(1, d + 1)?;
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
            let expr = self.expr(1, d + 1)?;
            self.end()?;
            Node::Expr(expr)
        };
        Ok(self.add(n))
    }
    fn params(&mut self) -> Result<Vec<Text>> {
        let mut v = vec![];
        if !self.eat(")") {
            loop {
                let name = self.name()?;
                if v.len() >= 16 || v.contains(&name) {
                    return Err("Invalid parameters".into());
                }
                v.push(name);
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        Ok(v)
    }
    fn function(&mut self, d: usize) -> Result<Id> {
        self.expect("(")?;
        let args = self.params()?;
        let body = self.block(d + 1, true)?;
        Ok(self.add(Node::Function(args, body, false, false)))
    }
    fn arrow(&mut self, args: Vec<Text>, d: usize) -> Result<Id> {
        let inline = !self.at("{");
        let body = if inline {
            self.expr(1, d + 1)?
        } else {
            self.block(d + 1, true)?
        };
        Ok(self.add(Node::Function(args, body, inline, true)))
    }
    fn expr(&mut self, min: u8, d: usize) -> Result<Id> {
        guard(d)?;
        let mut lhs = match self.take() {
            Token::Op("[") => {
                let mut v = vec![];
                while !self.eat("]") {
                    if v.len() >= 512 {
                        return Err("Array size limit".into());
                    }
                    v.push(self.expr(1, d + 1)?);
                    if self.eat("]") {
                        break;
                    }
                    self.expect(",")?;
                }
                self.add(Node::Array(v))
            }
            Token::Op("{") => {
                let mut fields = vec![];
                while !self.eat("}") {
                    if fields.len() >= 128 {
                        return Err("Property count limit".into());
                    }
                    let (key, short) = match self.take() {
                        Token::Name(n) => (n, true),
                        Token::Str(k) => (k, false),
                        Token::Num(k) => (k.to_string().into(), false),
                        _ => return Err("Expected property name".into()),
                    };
                    let value = if self.eat(":") {
                        self.expr(1, d + 1)?
                    } else if self.at("(") {
                        self.function(d + 1)?
                    } else if short {
                        self.add(Node::Name(key.clone()))
                    } else {
                        return Err("Expected :".into());
                    };
                    fields.push((key, value));
                    if self.eat("}") {
                        break;
                    }
                    self.expect(",")?;
                }
                self.add(Node::Object(fields))
            }
            Token::Num(x) => self.add(Node::Number(x)),
            Token::Str(x) => self.add(Node::String(x)),
            Token::Name(x) if &*x == "function" => self.function(d + 1)?,
            Token::Name(x) if self.eat("=>") => return self.arrow(vec![x], d),
            Token::Name(x) => self.add(Node::Name(x)),
            Token::Op(op @ ("!" | "-" | "+")) => {
                let val = self.expr(9, d + 1)?;
                self.add(Node::Unary(op, val))
            }
            Token::Op("(") => {
                let pos = self.pos;
                if let Ok(args) = self.params()
                    && self.eat("=>")
                {
                    return self.arrow(args, d);
                }
                self.pos = pos;
                let inner = self.expr(1, d + 1)?;
                self.expect(")")?;
                inner
            }
            _ => return Err("Expected expression".into()),
        };
        while let Token::Op(op) = *self.peek() {
            let prec = match op {
                "=" | "+=" | "-=" | "*=" | "/=" => 1,
                "?" => 2,
                "||" => 3,
                "&&" => 4,
                "==" | "!=" | "===" | "!==" => 5,
                "<" | ">" | "<=" | ">=" => 6,
                "+" | "-" => 7,
                "*" | "/" | "%" => 8,
                "++" | "--" => 10,
                "." | "(" | "[" => 11,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.pos += 1;
            let node = match op {
                "[" => {
                    let key = self.expr(1, d + 1)?;
                    self.expect("]")?;
                    Node::Index(lhs, key)
                }
                "." => Node::Member(lhs, self.name()?),
                "(" => {
                    let mut args = vec![];
                    if !self.eat(")") {
                        loop {
                            if args.len() >= 16 {
                                return Err("Too many arguments".into());
                            }
                            args.push(self.expr(1, d + 1)?);
                            if self.eat(")") {
                                break;
                            }
                            self.expect(",")?;
                        }
                    }
                    Node::Call(lhs, args)
                }
                "++" | "--" => Node::Update(lhs, op, None),
                "?" => {
                    let yes = self.expr(1, d + 1)?;
                    self.expect(":")?;
                    Node::Choose(lhs, yes, self.expr(1, d + 1)?)
                }
                _ if prec == 1 => Node::Update(lhs, op, Some(self.expr(1, d + 1)?)),
                _ => Node::Binary(op, lhs, self.expr(prec + 1, d + 1)?),
            };
            lhs = self.add(node);
        }
        Ok(lhs)
    }
}
