//! CSS tokenizer and rule parser (D04).
//!
//! Follows the structure of [CSS Syntax Level 3](https://www.w3.org/TR/css-syntax-3/):
//! the input is preprocessed (CR LF, CR and FF become LF, U+0000 becomes
//! U+FFFD), split into tokens, grouped into component values (simple blocks
//! and functions) and then into rules and declarations with the
//! specification's error recovery. Comments are dropped by the tokenizer.
//!
//! Selectors and property values are interpreted by [`crate::selector`] and
//! [`crate::properties`]; this module only knows the generic syntax.

use std::fmt::Write as _;

/// One CSS token.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Token {
    Ident(String),
    Function(String),
    AtKeyword(String),
    /// `#name`; `true` when the name is a valid identifier ("id" type).
    Hash(String, bool),
    Str(String),
    BadString,
    Url(String),
    BadUrl,
    Delim(char),
    /// A number; `true` when written as an integer.
    Number(f64, bool),
    Percentage(f64),
    Dimension(f64, String),
    Whitespace,
    Cdo,
    Cdc,
    Colon,
    Semicolon,
    Comma,
    LBracket,
    RBracket,
    LParen,
    RParen,
    LBrace,
    RBrace,
}

/// A token with the position where it started.
#[derive(Clone, Debug)]
pub(crate) struct Tok {
    pub(crate) token: Token,
    /// Index into the preprocessed character array.
    pub(crate) pos: u32,
}

/// Preprocessed stylesheet text.
pub(crate) struct Source {
    chars: Vec<char>,
    /// Start index of every line.
    line_starts: Vec<u32>,
}

impl Source {
    pub(crate) fn new(text: &str) -> Source {
        let mut chars = Vec::with_capacity(text.len());
        let mut it = text.chars().peekable();
        while let Some(c) = it.next() {
            match c {
                '\r' => {
                    if it.peek() == Some(&'\n') {
                        it.next();
                    }
                    chars.push('\n');
                }
                '\x0C' => chars.push('\n'),
                '\0' => chars.push('\u{FFFD}'),
                c => chars.push(c),
            }
        }
        let mut line_starts = vec![0];
        for (i, &c) in chars.iter().enumerate() {
            if c == '\n' {
                line_starts.push(u32::try_from(i + 1).unwrap_or(u32::MAX));
            }
        }
        Source { chars, line_starts }
    }

    /// 1-based line and column of a character index.
    pub(crate) fn line_col(&self, pos: u32) -> (u32, u32) {
        let line = self.line_starts.partition_point(|&s| s <= pos);
        let start = self.line_starts[line.saturating_sub(1)];
        (
            u32::try_from(line).unwrap_or(u32::MAX),
            pos.saturating_sub(start) + 1,
        )
    }
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}

fn is_name(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-'
}

fn is_non_printable(c: char) -> bool {
    matches!(c, '\0'..='\x08' | '\x0B' | '\x0E'..='\x1F' | '\x7F')
}

/// Tokenizer over a [`Source`].
pub(crate) struct Tokenizer<'a> {
    s: &'a [char],
    i: usize,
}

impl<'a> Tokenizer<'a> {
    pub(crate) fn new(src: &'a Source) -> Tokenizer<'a> {
        Tokenizer {
            s: &src.chars,
            i: 0,
        }
    }

    fn at(&self, k: usize) -> Option<char> {
        self.s.get(self.i + k).copied()
    }

    fn valid_escape_at(&self, k: usize) -> bool {
        self.at(k) == Some('\\') && self.at(k + 1).is_some_and(|c| c != '\n')
    }

    fn starts_ident_at(&self, k: usize) -> bool {
        match self.at(k) {
            Some('-') => {
                self.at(k + 1).is_some_and(|c| is_name_start(c) || c == '-')
                    || self.valid_escape_at(k + 1)
            }
            Some('\\') => self.valid_escape_at(k),
            Some(c) => is_name_start(c),
            None => false,
        }
    }

    fn starts_number_at(&self, k: usize) -> bool {
        match self.at(k) {
            Some('+' | '-') => {
                self.at(k + 1).is_some_and(|c| c.is_ascii_digit())
                    || (self.at(k + 1) == Some('.')
                        && self.at(k + 2).is_some_and(|c| c.is_ascii_digit()))
            }
            Some('.') => self.at(k + 1).is_some_and(|c| c.is_ascii_digit()),
            Some(c) => c.is_ascii_digit(),
            None => false,
        }
    }

    /// Consume an escape (the backslash already consumed).
    fn escape(&mut self) -> char {
        let Some(c) = self.at(0) else {
            return '\u{FFFD}';
        };
        if c.is_ascii_hexdigit() {
            let mut v: u32 = 0;
            let mut n = 0;
            while n < 6
                && let Some(h) = self.at(0).and_then(|c| c.to_digit(16))
            {
                v = v * 16 + h;
                self.i += 1;
                n += 1;
            }
            if matches!(self.at(0), Some(' ' | '\t' | '\n')) {
                self.i += 1;
            }
            if v == 0 || (0xD800..=0xDFFF).contains(&v) || v > 0x10FFFF {
                '\u{FFFD}'
            } else {
                char::from_u32(v).unwrap_or('\u{FFFD}')
            }
        } else {
            self.i += 1;
            c
        }
    }

    fn name(&mut self) -> String {
        let mut out = String::new();
        loop {
            match self.at(0) {
                Some(c) if is_name(c) => {
                    out.push(c);
                    self.i += 1;
                }
                Some('\\') if self.valid_escape_at(0) => {
                    self.i += 1;
                    out.push(self.escape());
                }
                _ => return out,
            }
        }
    }

    fn number(&mut self) -> (f64, bool) {
        let mut repr = String::new();
        let mut int = true;
        if let Some(c @ ('+' | '-')) = self.at(0) {
            repr.push(c);
            self.i += 1;
        }
        while let Some(c) = self.at(0).filter(char::is_ascii_digit) {
            repr.push(c);
            self.i += 1;
        }
        if self.at(0) == Some('.') && self.at(1).is_some_and(|c| c.is_ascii_digit()) {
            int = false;
            repr.push('.');
            self.i += 1;
            while let Some(c) = self.at(0).filter(char::is_ascii_digit) {
                repr.push(c);
                self.i += 1;
            }
        }
        if matches!(self.at(0), Some('e' | 'E'))
            && (self.at(1).is_some_and(|c| c.is_ascii_digit())
                || (matches!(self.at(1), Some('+' | '-'))
                    && self.at(2).is_some_and(|c| c.is_ascii_digit())))
        {
            int = false;
            repr.push('e');
            self.i += 1;
            if let Some(c @ ('+' | '-')) = self.at(0) {
                repr.push(c);
                self.i += 1;
            }
            while let Some(c) = self.at(0).filter(char::is_ascii_digit) {
                repr.push(c);
                self.i += 1;
            }
        }
        // Rust's float parsing is correctly rounded, so this is deterministic.
        let v = repr.parse::<f64>().unwrap_or(0.0);
        (if v.is_finite() { v } else { 0.0 }, int)
    }

    fn numeric(&mut self) -> Token {
        let (v, int) = self.number();
        if self.starts_ident_at(0) {
            let unit = self.name();
            Token::Dimension(v, unit)
        } else if self.at(0) == Some('%') {
            self.i += 1;
            Token::Percentage(v)
        } else {
            Token::Number(v, int)
        }
    }

    fn string(&mut self, quote: char) -> Token {
        let mut out = String::new();
        loop {
            match self.at(0) {
                None => return Token::Str(out),
                Some(c) if c == quote => {
                    self.i += 1;
                    return Token::Str(out);
                }
                Some('\n') => return Token::BadString,
                Some('\\') => match self.at(1) {
                    None => self.i += 1,
                    Some('\n') => self.i += 2,
                    Some(_) => {
                        self.i += 1;
                        out.push(self.escape());
                    }
                },
                Some(c) => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
    }

    fn bad_url_rest(&mut self) {
        while let Some(c) = self.at(0) {
            if c == ')' {
                self.i += 1;
                return;
            }
            if self.valid_escape_at(0) {
                self.i += 1;
                self.escape();
            } else {
                self.i += 1;
            }
        }
    }

    fn url(&mut self) -> Token {
        let mut out = String::new();
        while matches!(self.at(0), Some(' ' | '\t' | '\n')) {
            self.i += 1;
        }
        loop {
            match self.at(0) {
                None => return Token::Url(out),
                Some(')') => {
                    self.i += 1;
                    return Token::Url(out);
                }
                Some(' ' | '\t' | '\n') => {
                    while matches!(self.at(0), Some(' ' | '\t' | '\n')) {
                        self.i += 1;
                    }
                    match self.at(0) {
                        None => return Token::Url(out),
                        Some(')') => {
                            self.i += 1;
                            return Token::Url(out);
                        }
                        _ => {
                            self.bad_url_rest();
                            return Token::BadUrl;
                        }
                    }
                }
                Some('"' | '\'' | '(') => {
                    self.bad_url_rest();
                    return Token::BadUrl;
                }
                Some(c) if is_non_printable(c) => {
                    self.bad_url_rest();
                    return Token::BadUrl;
                }
                Some('\\') => {
                    if self.valid_escape_at(0) {
                        self.i += 1;
                        out.push(self.escape());
                    } else {
                        self.bad_url_rest();
                        return Token::BadUrl;
                    }
                }
                Some(c) => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
    }

    fn ident_like(&mut self) -> Token {
        let name = self.name();
        if self.at(0) == Some('(') {
            self.i += 1;
            if name.eq_ignore_ascii_case("url") {
                let mut k = 0;
                while matches!(self.at(k), Some(' ' | '\t' | '\n')) {
                    k += 1;
                }
                if matches!(self.at(k), Some('"' | '\'')) {
                    return Token::Function(name);
                }
                return self.url();
            }
            Token::Function(name)
        } else {
            Token::Ident(name)
        }
    }

    /// Next token, or `None` at the end. Comments are skipped.
    pub(crate) fn next_token(&mut self) -> Option<Tok> {
        loop {
            if self.at(0) == Some('/') && self.at(1) == Some('*') {
                self.i += 2;
                loop {
                    match self.at(0) {
                        None => break,
                        Some('*') if self.at(1) == Some('/') => {
                            self.i += 2;
                            break;
                        }
                        _ => self.i += 1,
                    }
                }
                continue;
            }
            break;
        }
        let pos = u32::try_from(self.i).unwrap_or(u32::MAX);
        let c = self.at(0)?;
        let token = match c {
            ' ' | '\t' | '\n' => {
                while matches!(self.at(0), Some(' ' | '\t' | '\n')) {
                    self.i += 1;
                }
                Token::Whitespace
            }
            '"' | '\'' => {
                self.i += 1;
                self.string(c)
            }
            '#' => {
                if self.at(1).is_some_and(is_name) || self.valid_escape_at(1) {
                    self.i += 1;
                    let is_id = self.starts_ident_at(0);
                    Token::Hash(self.name(), is_id)
                } else {
                    self.i += 1;
                    Token::Delim('#')
                }
            }
            '(' => {
                self.i += 1;
                Token::LParen
            }
            ')' => {
                self.i += 1;
                Token::RParen
            }
            '+' | '.' if self.starts_number_at(0) => self.numeric(),
            '-' => {
                if self.starts_number_at(0) {
                    self.numeric()
                } else if self.at(1) == Some('-') && self.at(2) == Some('>') {
                    self.i += 3;
                    Token::Cdc
                } else if self.starts_ident_at(0) {
                    self.ident_like()
                } else {
                    self.i += 1;
                    Token::Delim('-')
                }
            }
            ',' => {
                self.i += 1;
                Token::Comma
            }
            ':' => {
                self.i += 1;
                Token::Colon
            }
            ';' => {
                self.i += 1;
                Token::Semicolon
            }
            '<' if self.at(1) == Some('!')
                && self.at(2) == Some('-')
                && self.at(3) == Some('-') =>
            {
                self.i += 4;
                Token::Cdo
            }
            '@' => {
                if self.starts_ident_at(1) {
                    self.i += 1;
                    Token::AtKeyword(self.name())
                } else {
                    self.i += 1;
                    Token::Delim('@')
                }
            }
            '[' => {
                self.i += 1;
                Token::LBracket
            }
            ']' => {
                self.i += 1;
                Token::RBracket
            }
            '{' => {
                self.i += 1;
                Token::LBrace
            }
            '}' => {
                self.i += 1;
                Token::RBrace
            }
            '\\' => {
                if self.valid_escape_at(0) {
                    self.ident_like()
                } else {
                    self.i += 1;
                    Token::Delim('\\')
                }
            }
            c if c.is_ascii_digit() => self.numeric(),
            c if is_name_start(c) => self.ident_like(),
            c => {
                self.i += 1;
                Token::Delim(c)
            }
        };
        Some(Tok { token, pos })
    }
}

/// A component value: a preserved token, a simple block or a function.
#[derive(Clone, Debug)]
pub(crate) enum Cv {
    Token(Tok),
    /// A block opened by `{`, `[` or `(` (the opening token is kept).
    Block(Token, Vec<Cv>, u32),
    /// A function with its name and arguments.
    Function(String, Vec<Cv>, u32),
}

impl Cv {
    pub(crate) fn token(&self) -> Option<&Token> {
        match self {
            Cv::Token(t) => Some(&t.token),
            _ => None,
        }
    }

    pub(crate) fn is_ws(&self) -> bool {
        matches!(self.token(), Some(Token::Whitespace))
    }

    pub(crate) fn pos(&self) -> u32 {
        match self {
            Cv::Token(t) => t.pos,
            Cv::Block(_, _, p) | Cv::Function(_, _, p) => *p,
        }
    }
}

/// Maximum nesting of blocks and functions kept; deeper input is skipped.
pub(crate) const MAX_BLOCK_DEPTH: usize = 32;

/// Groups the token stream into component values. Iterative, so nesting
/// depth cannot exhaust the stack; content deeper than
/// [`MAX_BLOCK_DEPTH`] is dropped and reported through `too_deep`.
pub(crate) fn component_values(src: &Source, too_deep: &mut bool) -> Vec<Cv> {
    enum Frame {
        Block(Token, Vec<Cv>, u32),
        Function(String, Vec<Cv>, u32),
    }
    fn closer(open: &Token) -> Token {
        match open {
            Token::LBrace => Token::RBrace,
            Token::LBracket => Token::RBracket,
            _ => Token::RParen,
        }
    }
    let mut tk = Tokenizer::new(src);
    let mut top: Vec<Cv> = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    // Depth of skipped blocks beyond the limit.
    let mut skipping: Vec<Token> = Vec::new();
    while let Some(t) = tk.next_token() {
        if let Some(open) = skipping.last() {
            if t.token == closer(open) {
                skipping.pop();
            } else if matches!(
                t.token,
                Token::LBrace | Token::LBracket | Token::LParen | Token::Function(_)
            ) {
                skipping.push(match t.token {
                    Token::Function(_) => Token::LParen,
                    other => other,
                });
            }
            continue;
        }
        let expected = stack.last().map(|f| match f {
            Frame::Block(open, _, _) => closer(open),
            Frame::Function(..) => Token::RParen,
        });
        if expected.as_ref() == Some(&t.token) {
            let done = match stack.pop() {
                Some(Frame::Block(open, v, p)) => Cv::Block(open, v, p),
                Some(Frame::Function(n, v, p)) => Cv::Function(n, v, p),
                None => unreachable!("expected implies a frame"),
            };
            match stack.last_mut() {
                Some(Frame::Block(_, v, _) | Frame::Function(_, v, _)) => v.push(done),
                None => top.push(done),
            }
            continue;
        }
        let opens = matches!(
            t.token,
            Token::LBrace | Token::LBracket | Token::LParen | Token::Function(_)
        );
        if opens && stack.len() >= MAX_BLOCK_DEPTH {
            *too_deep = true;
            skipping.push(match t.token {
                Token::Function(_) => Token::LParen,
                other => other,
            });
            continue;
        }
        match t.token {
            Token::LBrace | Token::LBracket | Token::LParen => {
                stack.push(Frame::Block(t.token, Vec::new(), t.pos));
            }
            Token::Function(name) => stack.push(Frame::Function(name, Vec::new(), t.pos)),
            _ => match stack.last_mut() {
                Some(Frame::Block(_, v, _) | Frame::Function(_, v, _)) => v.push(Cv::Token(t)),
                None => top.push(Cv::Token(t)),
            },
        }
    }
    // Close everything still open at the end of input.
    while let Some(f) = stack.pop() {
        let done = match f {
            Frame::Block(open, v, p) => Cv::Block(open, v, p),
            Frame::Function(n, v, p) => Cv::Function(n, v, p),
        };
        match stack.last_mut() {
            Some(Frame::Block(_, v, _) | Frame::Function(_, v, _)) => v.push(done),
            None => top.push(done),
        }
    }
    top
}

/// A rule from the top level of a stylesheet.
#[derive(Debug)]
pub(crate) enum RawRule {
    /// Selector prelude and declaration block contents.
    Qualified {
        prelude: Vec<Cv>,
        block: Vec<Cv>,
        pos: u32,
    },
    /// An at-rule (`@media`, `@import`, ...). Dexter 0.1 ignores all of them.
    At { name: String, pos: u32 },
    /// A rule cut off by the end of input (no block).
    Incomplete { pos: u32 },
}

/// Splits top-level component values into rules (CSS Syntax "consume a
/// list of rules" with the top-level flag set).
pub(crate) fn rules(values: Vec<Cv>) -> Vec<RawRule> {
    let mut out = Vec::new();
    let mut it = values.into_iter().peekable();
    while let Some(cv) = it.next() {
        match cv.token() {
            Some(Token::Whitespace | Token::Cdo | Token::Cdc) => continue,
            Some(Token::AtKeyword(name)) => {
                let name = name.clone();
                let pos = cv.pos();
                // Prelude runs to `;` or a `{}` block.
                for v in it.by_ref() {
                    if matches!(v.token(), Some(Token::Semicolon)) {
                        break;
                    }
                    if matches!(&v, Cv::Block(Token::LBrace, _, _)) {
                        break;
                    }
                }
                out.push(RawRule::At { name, pos });
            }
            _ => {
                let pos = cv.pos();
                let mut prelude = vec![cv];
                let mut block = None;
                if let Some(Cv::Block(Token::LBrace, v, _)) = prelude.last() {
                    block = Some(v.clone());
                    prelude.pop();
                }
                while block.is_none() {
                    match it.next() {
                        None => break,
                        Some(Cv::Block(Token::LBrace, v, _)) => block = Some(v),
                        Some(v) => prelude.push(v),
                    }
                }
                match block {
                    Some(block) => out.push(RawRule::Qualified {
                        prelude,
                        block,
                        pos,
                    }),
                    None => out.push(RawRule::Incomplete { pos }),
                }
            }
        }
    }
    out
}

/// One declaration before its value is interpreted.
#[derive(Debug)]
pub(crate) struct RawDecl {
    /// Property name, ASCII-lowercased.
    pub(crate) name: String,
    /// Value with leading and trailing whitespace and `!important` removed.
    pub(crate) value: Vec<Cv>,
    pub(crate) important: bool,
    pub(crate) pos: u32,
}

/// Why a piece of a declaration list was dropped.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DeclError {
    /// Not of the form `name: value`.
    Malformed,
    /// A nested rule or at-rule inside a declaration list.
    NestedRule,
}

/// Parses the contents of a declaration block (or a `style` attribute).
/// Invalid pieces are reported and skipped up to the next `;`, so valid
/// neighbours survive.
pub(crate) fn declarations(values: &[Cv], errors: &mut Vec<(DeclError, u32)>) -> Vec<RawDecl> {
    let mut out = Vec::new();
    for piece in values.split(|v| matches!(v.token(), Some(Token::Semicolon))) {
        let mut i = 0;
        while i < piece.len() && piece[i].is_ws() {
            i += 1;
        }
        if i == piece.len() {
            continue;
        }
        let pos = piece[i].pos();
        let name = match piece[i].token() {
            Some(Token::Ident(n)) => n.to_ascii_lowercase(),
            Some(Token::AtKeyword(_)) => {
                errors.push((DeclError::NestedRule, pos));
                continue;
            }
            _ => {
                errors.push((DeclError::Malformed, pos));
                continue;
            }
        };
        i += 1;
        while i < piece.len() && piece[i].is_ws() {
            i += 1;
        }
        if !matches!(piece.get(i).and_then(Cv::token), Some(Token::Colon)) {
            errors.push((DeclError::Malformed, pos));
            continue;
        }
        i += 1;
        let mut value: Vec<Cv> = piece[i..].to_vec();
        while value.last().is_some_and(Cv::is_ws) {
            value.pop();
        }
        while value.first().is_some_and(Cv::is_ws) {
            value.remove(0);
        }
        // `! important` at the end, ASCII case-insensitive.
        let mut important = false;
        let mut k = value.len();
        if k > 0
            && let Some(Token::Ident(id)) = value[k - 1].token()
            && id.eq_ignore_ascii_case("important")
        {
            k -= 1;
            while k > 0 && value[k - 1].is_ws() {
                k -= 1;
            }
            if k > 0 && matches!(value[k - 1].token(), Some(Token::Delim('!'))) {
                important = true;
                value.truncate(k - 1);
                while value.last().is_some_and(Cv::is_ws) {
                    value.pop();
                }
            }
        }
        if value
            .iter()
            .any(|v| matches!(v, Cv::Block(Token::LBrace, _, _)))
        {
            errors.push((DeclError::NestedRule, pos));
            continue;
        }
        out.push(RawDecl {
            name,
            value,
            important,
            pos,
        });
    }
    out
}

/// Writes component values back as text (diagnostics and tests).
pub(crate) fn to_text(values: &[Cv]) -> String {
    let mut s = String::new();
    for v in values {
        match v {
            Cv::Token(t) => token_text(&t.token, &mut s),
            Cv::Block(open, inner, _) => {
                token_text(open, &mut s);
                s.push_str(&to_text(inner));
                s.push(match open {
                    Token::LBrace => '}',
                    Token::LBracket => ']',
                    _ => ')',
                });
            }
            Cv::Function(n, inner, _) => {
                let _ = write!(s, "{n}(");
                s.push_str(&to_text(inner));
                s.push(')');
            }
        }
    }
    s
}

fn token_text(t: &Token, s: &mut String) {
    match t {
        Token::Ident(x) => s.push_str(x),
        Token::Function(x) => {
            let _ = write!(s, "{x}(");
        }
        Token::AtKeyword(x) => {
            let _ = write!(s, "@{x}");
        }
        Token::Hash(x, _) => {
            let _ = write!(s, "#{x}");
        }
        Token::Str(x) => {
            let _ = write!(s, "\"{x}\"");
        }
        Token::BadString => s.push_str("\"<bad>"),
        Token::Url(x) => {
            let _ = write!(s, "url({x})");
        }
        Token::BadUrl => s.push_str("url(<bad>)"),
        Token::Delim(c) => s.push(*c),
        Token::Number(v, _) => {
            let _ = write!(s, "{v}");
        }
        Token::Percentage(v) => {
            let _ = write!(s, "{v}%");
        }
        Token::Dimension(v, u) => {
            let _ = write!(s, "{v}{u}");
        }
        Token::Whitespace => s.push(' '),
        Token::Cdo => s.push_str("<!--"),
        Token::Cdc => s.push_str("-->"),
        Token::Colon => s.push(':'),
        Token::Semicolon => s.push(';'),
        Token::Comma => s.push(','),
        Token::LBracket => s.push('['),
        Token::RBracket => s.push(']'),
        Token::LParen => s.push('('),
        Token::RParen => s.push(')'),
        Token::LBrace => s.push('{'),
        Token::RBrace => s.push('}'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Token> {
        let src = Source::new(s);
        let mut t = Tokenizer::new(&src);
        let mut v = Vec::new();
        while let Some(x) = t.next_token() {
            v.push(x.token);
        }
        v
    }

    #[test]
    fn tokens_basic() {
        assert_eq!(
            toks("a{color:#fff}"),
            vec![
                Token::Ident("a".into()),
                Token::LBrace,
                Token::Ident("color".into()),
                Token::Colon,
                Token::Hash("fff".into(), true),
                Token::RBrace
            ]
        );
        assert_eq!(
            toks("16px 1.5 -2e1% /*x*/ .5em"),
            vec![
                Token::Dimension(16.0, "px".into()),
                Token::Whitespace,
                Token::Number(1.5, false),
                Token::Whitespace,
                Token::Percentage(-20.0),
                Token::Whitespace,
                Token::Whitespace,
                Token::Dimension(0.5, "em".into()),
            ]
        );
        assert_eq!(toks("\\41 b"), vec![Token::Ident("Ab".into())]);
        assert_eq!(toks("'a\nb'")[0], Token::BadString);
        assert_eq!(toks("url( x.png )"), vec![Token::Url("x.png".into())]);
        assert_eq!(
            toks("<!-- -->"),
            vec![Token::Cdo, Token::Whitespace, Token::Cdc]
        );
        assert_eq!(toks("#1a")[0], Token::Hash("1a".into(), false));
    }

    #[test]
    fn deep_blocks_are_bounded() {
        let s = "(".repeat(100_000) + &")".repeat(100_000);
        let src = Source::new(&s);
        let mut deep = false;
        let v = component_values(&src, &mut deep);
        assert!(deep);
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn declarations_recover() {
        let src = Source::new("color: red; 12: x; width: 3px !IMPORTANT; height");
        let mut deep = false;
        let v = component_values(&src, &mut deep);
        let mut errs = Vec::new();
        let d = declarations(&v, &mut errs);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].name, "color");
        assert!(d[1].important);
        assert_eq!(to_text(&d[1].value), "3px");
        assert_eq!(errs.len(), 2);
    }
}
