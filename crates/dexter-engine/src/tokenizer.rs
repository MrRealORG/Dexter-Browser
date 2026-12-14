//! HTML tokenizer.
//!
//! A state machine following the WHATWG "Tokenization" section for the states
//! Dexter supports: data, RCDATA, RAWTEXT, script data (including the escaped
//! and double-escaped states), PLAINTEXT, tags and attributes, comments,
//! DOCTYPEs, CDATA sections (foreign content only) and character references.
//!
//! The tokenizer is pulled one token at a time by the tree builder, which may
//! switch the tokenizer state between tokens (for example after `<style>`).
//! The tokenizer never runs ahead past a tag, so such switches are always
//! applied at the right input position.

use std::collections::VecDeque;

use crate::diagnostics::{Severity, Sink};
use crate::dom::Attribute;
use crate::entities;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DoctypeToken {
    pub(crate) name: Option<String>,
    pub(crate) public_id: Option<String>,
    pub(crate) system_id: Option<String>,
    pub(crate) force_quirks: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct Tag {
    pub(crate) name: String,
    pub(crate) attrs: Vec<Attribute>,
    pub(crate) self_closing: bool,
}

impl Tag {
    pub(crate) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.value.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Token {
    Doctype(DoctypeToken),
    StartTag(Tag),
    EndTag(Tag),
    Characters(String),
    Comment(String),
    Eof,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum State {
    Data,
    Rcdata,
    Rawtext,
    ScriptData,
    Plaintext,
    TagOpen,
    EndTagOpen,
    TagName,
    RcdataLessThan,
    RawtextLessThan,
    ScriptDataLessThan,
    ScriptDataEscapeStart,
    ScriptDataEscapeStartDash,
    ScriptDataEscaped,
    ScriptDataEscapedDash,
    ScriptDataEscapedDashDash,
    ScriptDataEscapedLessThan,
    ScriptDataDoubleEscapeStart,
    ScriptDataDoubleEscaped,
    ScriptDataDoubleEscapedDash,
    ScriptDataDoubleEscapedDashDash,
    ScriptDataDoubleEscapedLessThan,
    ScriptDataDoubleEscapeEnd,
    BeforeAttributeName,
    AttributeName,
    AfterAttributeName,
    BeforeAttributeValue,
    AttributeValueDoubleQuoted,
    AttributeValueSingleQuoted,
    AttributeValueUnquoted,
    AfterAttributeValueQuoted,
    SelfClosingStartTag,
    BogusComment,
    MarkupDeclarationOpen,
    CommentStart,
    CommentStartDash,
    Comment,
    CommentLessThan,
    CommentLessThanBang,
    CommentLessThanBangDash,
    CommentLessThanBangDashDash,
    CommentEndDash,
    CommentEnd,
    CommentEndBang,
    Doctype,
    BeforeDoctypeName,
    DoctypeName,
    AfterDoctypeName,
    AfterDoctypePublicKeyword,
    BeforeDoctypePublicId,
    DoctypePublicIdDoubleQuoted,
    DoctypePublicIdSingleQuoted,
    AfterDoctypePublicId,
    BetweenDoctypePublicAndSystemIds,
    AfterDoctypeSystemKeyword,
    BeforeDoctypeSystemId,
    DoctypeSystemIdDoubleQuoted,
    DoctypeSystemIdSingleQuoted,
    AfterDoctypeSystemId,
    BogusDoctype,
    CdataSection,
    CdataSectionBracket,
    CdataSectionEnd,
}

fn is_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0C' | ' ')
}

/// Windows-1252 replacements for numeric references in 0x80..=0x9F.
fn c1_replacement(n: u32) -> Option<u32> {
    Some(match n {
        0x80 => 0x20AC,
        0x82 => 0x201A,
        0x83 => 0x0192,
        0x84 => 0x201E,
        0x85 => 0x2026,
        0x86 => 0x2020,
        0x87 => 0x2021,
        0x88 => 0x02C6,
        0x89 => 0x2030,
        0x8A => 0x0160,
        0x8B => 0x2039,
        0x8C => 0x0152,
        0x8E => 0x017D,
        0x91 => 0x2018,
        0x92 => 0x2019,
        0x93 => 0x201C,
        0x94 => 0x201D,
        0x95 => 0x2022,
        0x96 => 0x2013,
        0x97 => 0x2014,
        0x98 => 0x02DC,
        0x99 => 0x2122,
        0x9A => 0x0161,
        0x9B => 0x203A,
        0x9C => 0x0153,
        0x9E => 0x017E,
        0x9F => 0x0178,
        _ => return None,
    })
}

fn is_noncharacter(n: u32) -> bool {
    (0xFDD0..=0xFDEF).contains(&n) || (n & 0xFFFE) == 0xFFFE
}

pub(crate) struct Tokenizer<'i> {
    input: &'i str,
    pos: usize,
    state: State,
    text: String,
    text_start: usize,
    queue: VecDeque<(Token, usize)>,
    // current tag
    tag: Tag,
    tag_is_end: bool,
    tag_start: usize,
    attr_name: String,
    attr_value: String,
    attr_active: bool,
    attr_limit_reported: bool,
    max_attrs: usize,
    // current comment / doctype
    comment: String,
    comment_start: usize,
    doctype: DoctypeToken,
    temp: String,
    last_start_tag: String,
    /// Set by the tree builder: the adjusted current node is in a foreign
    /// namespace (enables CDATA sections).
    pub(crate) foreign: bool,
    eof_emitted: bool,
    pub(crate) sink: Sink,
}

impl<'i> Tokenizer<'i> {
    pub(crate) fn new(input: &'i str, max_attrs: usize, sink: Sink) -> Tokenizer<'i> {
        Tokenizer {
            input,
            pos: 0,
            state: State::Data,
            text: String::new(),
            text_start: 0,
            queue: VecDeque::new(),
            tag: Tag::default(),
            tag_is_end: false,
            tag_start: 0,
            attr_name: String::new(),
            attr_value: String::new(),
            attr_active: false,
            attr_limit_reported: false,
            max_attrs,
            comment: String::new(),
            comment_start: 0,
            doctype: DoctypeToken {
                name: None,
                public_id: None,
                system_id: None,
                force_quirks: false,
            },
            temp: String::new(),
            last_start_tag: String::new(),
            foreign: false,
            eof_emitted: false,
            sink,
        }
    }

    pub(crate) fn set_state(&mut self, s: State) {
        self.state = s;
    }

    /// Current byte offset (used for tree-construction diagnostics).
    pub(crate) fn offset(&self) -> usize {
        self.pos
    }

    fn err(&mut self, code: &'static str) {
        let off = self.pos;
        self.sink.push(Severity::ParseError, code, off, "");
    }

    fn err_detail(&mut self, code: &'static str, detail: String) {
        let off = self.pos;
        self.sink.push(Severity::ParseError, code, off, detail);
    }

    // ----- input -------------------------------------------------------------

    #[inline]
    fn consume(&mut self) -> Option<char> {
        let c = self.input[self.pos..].chars().next()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    #[inline]
    fn unconsume(&mut self, c: Option<char>) {
        if let Some(c) = c {
            self.pos -= c.len_utf8();
        }
    }

    #[inline]
    fn reconsume(&mut self, c: Option<char>, s: State) {
        self.unconsume(c);
        self.state = s;
    }

    fn rest(&self) -> &'i str {
        &self.input[self.pos..]
    }

    fn starts_with_ci(&self, pat: &str) -> bool {
        let r = self.rest().as_bytes();
        r.len() >= pat.len() && r[..pat.len()].eq_ignore_ascii_case(pat.as_bytes())
    }

    // ----- emission ----------------------------------------------------------

    #[inline]
    fn emit_char(&mut self, c: char) {
        if self.text.is_empty() {
            self.text_start = self.pos.saturating_sub(c.len_utf8());
        }
        self.text.push(c);
    }

    fn emit_str(&mut self, s: &str, start: usize) {
        if s.is_empty() {
            return;
        }
        if self.text.is_empty() {
            self.text_start = start;
        }
        self.text.push_str(s);
    }

    fn flush_text(&mut self) {
        if !self.text.is_empty() {
            let t = std::mem::take(&mut self.text);
            self.queue
                .push_back((Token::Characters(t), self.text_start));
        }
    }

    fn emit(&mut self, t: Token, offset: usize) {
        self.flush_text();
        self.queue.push_back((t, offset));
    }

    fn emit_eof(&mut self) {
        let off = self.pos;
        self.emit(Token::Eof, off);
        self.eof_emitted = true;
    }

    fn new_tag(&mut self, is_end: bool, start: usize) {
        self.tag = Tag::default();
        self.tag_is_end = is_end;
        self.tag_start = start;
        self.attr_active = false;
        self.attr_limit_reported = false;
    }

    fn start_attr(&mut self) {
        self.commit_attr();
        self.attr_name.clear();
        self.attr_value.clear();
        self.attr_active = true;
    }

    fn commit_attr(&mut self) {
        if !self.attr_active {
            return;
        }
        self.attr_active = false;
        let name = std::mem::take(&mut self.attr_name);
        let value = std::mem::take(&mut self.attr_value);
        if self.tag.attrs.iter().any(|a| a.name == name) {
            self.err_detail("duplicate-attribute", name);
            return;
        }
        if self.tag.attrs.len() >= self.max_attrs {
            if !self.attr_limit_reported {
                self.attr_limit_reported = true;
                let off = self.pos;
                let detail = format!("max_attributes={} on <{}>", self.max_attrs, self.tag.name);
                self.sink
                    .push(Severity::Limit, "attribute-limit-reached", off, detail);
            }
            return;
        }
        self.tag.attrs.push(Attribute { name, value });
    }

    fn emit_tag(&mut self) {
        self.commit_attr();
        let mut tag = std::mem::take(&mut self.tag);
        let start = self.tag_start;
        if self.tag_is_end {
            if !tag.attrs.is_empty() {
                self.err("end-tag-with-attributes");
                tag.attrs.clear();
            }
            if tag.self_closing {
                self.err("end-tag-with-trailing-solidus");
                tag.self_closing = false;
            }
            self.emit(Token::EndTag(tag), start);
        } else {
            self.last_start_tag.clone_from(&tag.name);
            self.emit(Token::StartTag(tag), start);
        }
    }

    fn emit_comment(&mut self) {
        let c = std::mem::take(&mut self.comment);
        let start = self.comment_start;
        self.emit(Token::Comment(c), start);
    }

    fn new_doctype(&mut self) {
        self.doctype = DoctypeToken {
            name: None,
            public_id: None,
            system_id: None,
            force_quirks: false,
        };
        self.comment_start = self.pos.saturating_sub(2);
    }

    fn emit_doctype(&mut self) {
        let d = self.doctype.clone();
        let start = self.comment_start;
        self.emit(Token::Doctype(d), start);
    }

    // ----- character references ---------------------------------------------

    /// Called with the `&` already consumed. Returns the text to append.
    ///
    /// Follows the WHATWG character reference, named character reference and
    /// ambiguous ampersand states: the longest name in the complete table
    /// that matches the input wins, whatever its length.
    fn char_ref(&mut self, in_attr: bool) -> String {
        let rest = self.rest();
        let Some(first) = rest.chars().next() else {
            return "&".into();
        };
        if first == '#' {
            return self.numeric_char_ref();
        }
        if !first.is_ascii_alphanumeric() {
            return "&".into();
        }
        if let Some((len, text)) = entities::longest_match(rest.as_bytes()) {
            // Every name is ASCII, so `len` is a char boundary.
            let name = &rest[..len];
            if !name.ends_with(';') {
                let next = rest.as_bytes().get(len).copied();
                if in_attr && next.is_some_and(|n| n == b'=' || n.is_ascii_alphanumeric()) {
                    // Historical rule: the matched text stays as written and
                    // the characters after `&` are reprocessed as normal.
                    return "&".into();
                }
                self.pos += len;
                self.err_detail(
                    "missing-semicolon-after-character-reference",
                    name.to_string(),
                );
            } else {
                self.pos += len;
            }
            return text.to_string();
        }
        // Ambiguous ampersand: the alphanumerics are reprocessed as text; a
        // `;` right after them names a reference the table does not have.
        let run_len = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric())
            .count();
        if rest[run_len..].starts_with(';') {
            self.err_detail(
                "unknown-named-character-reference",
                rest[..run_len].to_string(),
            );
        }
        "&".into()
    }

    fn numeric_char_ref(&mut self) -> String {
        let save = self.pos;
        self.pos += 1; // '#'
        let hex = matches!(self.rest().as_bytes().first(), Some(b'x' | b'X'));
        if hex {
            self.pos += 1;
        }
        let digits = self
            .rest()
            .bytes()
            .take_while(|b| {
                if hex {
                    b.is_ascii_hexdigit()
                } else {
                    b.is_ascii_digit()
                }
            })
            .count();
        if digits == 0 {
            self.err("absence-of-digits-in-numeric-character-reference");
            self.pos = save;
            return "&".into();
        }
        let radix = if hex { 16 } else { 10 };
        let mut value: u32 = 0;
        for b in self.rest()[..digits].bytes() {
            let d = (b as char).to_digit(radix).unwrap_or(0);
            value = value.saturating_mul(radix).saturating_add(d).min(0x11_0000);
        }
        self.pos += digits;
        if self.rest().starts_with(';') {
            self.pos += 1;
        } else {
            self.err("missing-semicolon-after-character-reference");
        }
        let out = if value == 0 {
            self.err("null-character-reference");
            0xFFFD
        } else if value > 0x10_FFFF {
            self.err("character-reference-outside-unicode-range");
            0xFFFD
        } else if (0xD800..=0xDFFF).contains(&value) {
            self.err("surrogate-character-reference");
            0xFFFD
        } else {
            if is_noncharacter(value) {
                self.err("noncharacter-character-reference");
            }
            let is_control = value == 0x0D
                || (value < 0x20 && !matches!(value, 0x09 | 0x0A | 0x0C))
                || (0x7F..=0x9F).contains(&value);
            if is_control {
                self.err("control-character-reference");
            }
            c1_replacement(value).unwrap_or(value)
        };
        char::from_u32(out).unwrap_or('\u{FFFD}').to_string()
    }

    /// In RCDATA/RAWTEXT/script data after `</`: if an appropriate end tag
    /// follows, start it and return true.
    fn try_appropriate_end_tag(&mut self) -> bool {
        let rest = self.rest();
        let n = rest.bytes().take_while(|b| b.is_ascii_alphabetic()).count();
        if n == 0 || n != self.last_start_tag.len() {
            return false;
        }
        if !rest[..n].eq_ignore_ascii_case(&self.last_start_tag) {
            return false;
        }
        if !matches!(
            rest[n..].chars().next(),
            Some('\t' | '\n' | '\x0C' | ' ' | '/' | '>')
        ) {
            return false;
        }
        let start = self.pos - 2;
        self.new_tag(true, start);
        self.tag.name = rest[..n].to_ascii_lowercase();
        self.pos += n;
        self.state = State::TagName;
        true
    }

    // ----- driver ------------------------------------------------------------

    pub(crate) fn next_token(&mut self) -> (Token, usize) {
        loop {
            if let Some(t) = self.queue.pop_front() {
                return t;
            }
            if self.eof_emitted {
                return (Token::Eof, self.input.len());
            }
            self.step();
        }
    }

    /// Fast path for text-like states: copy a run of ordinary characters.
    fn text_run(&mut self, stops: &[u8]) -> bool {
        let rest = self.rest();
        let n = rest.bytes().take_while(|b| !stops.contains(b)).count();
        if n == 0 {
            return false;
        }
        let start = self.pos;
        let s = &rest[..n];
        self.emit_str(s, start);
        self.pos += n;
        true
    }

    #[allow(clippy::cognitive_complexity)]
    fn step(&mut self) {
        use State as S;
        match self.state {
            S::Data => {
                if self.text_run(b"<&\0") {
                    return;
                }
                let c = self.consume();
                match c {
                    Some('&') => {
                        let start = self.pos - 1;
                        let s = self.char_ref(false);
                        self.emit_str(&s, start);
                    }
                    Some('<') => self.state = S::TagOpen,
                    Some('\0') => {
                        // Emitted as is: the tree builder drops it (HTML
                        // content) or replaces it with U+FFFD (foreign
                        // content), depending on the insertion point.
                        self.err("unexpected-null-character");
                        self.emit_char('\0');
                    }
                    Some(c) => self.emit_char(c),
                    None => self.emit_eof(),
                }
            }
            S::Rcdata => {
                if self.text_run(b"<&\0") {
                    return;
                }
                let c = self.consume();
                match c {
                    Some('&') => {
                        let start = self.pos - 1;
                        let s = self.char_ref(false);
                        self.emit_str(&s, start);
                    }
                    Some('<') => self.state = S::RcdataLessThan,
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.emit_char('\u{FFFD}');
                    }
                    Some(c) => self.emit_char(c),
                    None => self.emit_eof(),
                }
            }
            S::Rawtext | S::ScriptData | S::Plaintext => {
                let stops: &[u8] = if self.state == S::Plaintext {
                    b"\0"
                } else {
                    b"<\0"
                };
                if self.text_run(stops) {
                    return;
                }
                let c = self.consume();
                match c {
                    Some('<') if self.state == S::Rawtext => self.state = S::RawtextLessThan,
                    Some('<') if self.state == S::ScriptData => self.state = S::ScriptDataLessThan,
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.emit_char('\u{FFFD}');
                    }
                    Some(c) => self.emit_char(c),
                    None => self.emit_eof(),
                }
            }
            S::RcdataLessThan | S::RawtextLessThan => {
                let back = if self.state == S::RcdataLessThan {
                    S::Rcdata
                } else {
                    S::Rawtext
                };
                let c = self.consume();
                if c == Some('/') {
                    if !self.try_appropriate_end_tag() {
                        let start = self.pos - 2;
                        self.emit_str("</", start);
                        self.state = back;
                    }
                } else {
                    let start = self.pos.saturating_sub(1);
                    self.emit_str("<", start.min(self.pos));
                    self.reconsume(c, back);
                }
            }
            S::ScriptDataLessThan => {
                let c = self.consume();
                match c {
                    Some('/') => {
                        if !self.try_appropriate_end_tag() {
                            let start = self.pos - 2;
                            self.emit_str("</", start);
                            self.state = S::ScriptData;
                        }
                    }
                    Some('!') => {
                        let start = self.pos - 2;
                        self.emit_str("<!", start);
                        self.state = S::ScriptDataEscapeStart;
                    }
                    _ => {
                        let start = self.pos;
                        self.emit_str("<", start);
                        self.reconsume(c, S::ScriptData);
                    }
                }
            }
            S::ScriptDataEscapeStart | S::ScriptDataEscapeStartDash => {
                let c = self.consume();
                if c == Some('-') {
                    self.emit_char('-');
                    self.state = if self.state == S::ScriptDataEscapeStart {
                        S::ScriptDataEscapeStartDash
                    } else {
                        S::ScriptDataEscapedDashDash
                    };
                } else {
                    self.reconsume(c, S::ScriptData);
                }
            }
            S::ScriptDataEscaped | S::ScriptDataEscapedDash | S::ScriptDataEscapedDashDash => {
                let st = self.state;
                let c = self.consume();
                match c {
                    Some('-') => {
                        self.emit_char('-');
                        self.state = match st {
                            S::ScriptDataEscaped => S::ScriptDataEscapedDash,
                            _ => S::ScriptDataEscapedDashDash,
                        };
                    }
                    Some('<') => self.state = S::ScriptDataEscapedLessThan,
                    Some('>') if st == S::ScriptDataEscapedDashDash => {
                        self.emit_char('>');
                        self.state = S::ScriptData;
                    }
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.emit_char('\u{FFFD}');
                        self.state = S::ScriptDataEscaped;
                    }
                    Some(c) => {
                        self.emit_char(c);
                        self.state = S::ScriptDataEscaped;
                    }
                    None => {
                        self.err("eof-in-script-html-comment-like-text");
                        self.emit_eof();
                    }
                }
            }
            S::ScriptDataEscapedLessThan => {
                let c = self.consume();
                match c {
                    Some('/') => {
                        if !self.try_appropriate_end_tag() {
                            let start = self.pos - 2;
                            self.emit_str("</", start);
                            self.state = S::ScriptDataEscaped;
                        }
                    }
                    Some(a) if a.is_ascii_alphabetic() => {
                        self.temp.clear();
                        let start = self.pos - 1;
                        self.emit_str("<", start);
                        self.reconsume(c, S::ScriptDataDoubleEscapeStart);
                    }
                    _ => {
                        let start = self.pos;
                        self.emit_str("<", start);
                        self.reconsume(c, S::ScriptDataEscaped);
                    }
                }
            }
            S::ScriptDataDoubleEscapeStart | S::ScriptDataDoubleEscapeEnd => {
                let st = self.state;
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) || ch == '/' || ch == '>' => {
                        self.emit_char(ch);
                        let is_script = self.temp == "script";
                        self.state = match (st, is_script) {
                            (S::ScriptDataDoubleEscapeStart, true) => S::ScriptDataDoubleEscaped,
                            (S::ScriptDataDoubleEscapeStart, false) => S::ScriptDataEscaped,
                            (_, true) => S::ScriptDataEscaped,
                            (_, false) => S::ScriptDataDoubleEscaped,
                        };
                    }
                    Some(ch) if ch.is_ascii_alphabetic() => {
                        self.temp.push(ch.to_ascii_lowercase());
                        self.emit_char(ch);
                    }
                    _ => {
                        let back = if st == S::ScriptDataDoubleEscapeStart {
                            S::ScriptDataEscaped
                        } else {
                            S::ScriptDataDoubleEscaped
                        };
                        self.reconsume(c, back);
                    }
                }
            }
            S::ScriptDataDoubleEscaped
            | S::ScriptDataDoubleEscapedDash
            | S::ScriptDataDoubleEscapedDashDash => {
                let st = self.state;
                let c = self.consume();
                match c {
                    Some('-') => {
                        self.emit_char('-');
                        self.state = match st {
                            S::ScriptDataDoubleEscaped => S::ScriptDataDoubleEscapedDash,
                            _ => S::ScriptDataDoubleEscapedDashDash,
                        };
                    }
                    Some('<') => {
                        self.emit_char('<');
                        self.state = S::ScriptDataDoubleEscapedLessThan;
                    }
                    Some('>') if st == S::ScriptDataDoubleEscapedDashDash => {
                        self.emit_char('>');
                        self.state = S::ScriptData;
                    }
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.emit_char('\u{FFFD}');
                        self.state = S::ScriptDataDoubleEscaped;
                    }
                    Some(ch) => {
                        self.emit_char(ch);
                        self.state = S::ScriptDataDoubleEscaped;
                    }
                    None => {
                        self.err("eof-in-script-html-comment-like-text");
                        self.emit_eof();
                    }
                }
            }
            S::ScriptDataDoubleEscapedLessThan => {
                let c = self.consume();
                if c == Some('/') {
                    self.temp.clear();
                    self.emit_char('/');
                    self.state = S::ScriptDataDoubleEscapeEnd;
                } else {
                    self.reconsume(c, S::ScriptDataDoubleEscaped);
                }
            }
            S::TagOpen => {
                let c = self.consume();
                match c {
                    Some('!') => self.state = S::MarkupDeclarationOpen,
                    Some('/') => self.state = S::EndTagOpen,
                    Some(a) if a.is_ascii_alphabetic() => {
                        let start = self.pos - 2;
                        self.new_tag(false, start);
                        self.reconsume(c, S::TagName);
                    }
                    Some('?') => {
                        self.err("unexpected-question-mark-instead-of-tag-name");
                        self.comment.clear();
                        self.comment_start = self.pos - 2;
                        self.reconsume(c, S::BogusComment);
                    }
                    None => {
                        self.err("eof-before-tag-name");
                        let start = self.pos - 1;
                        self.emit_str("<", start);
                        self.emit_eof();
                    }
                    _ => {
                        self.err("invalid-first-character-of-tag-name");
                        let start = self.pos.saturating_sub(2);
                        self.emit_str("<", start);
                        self.reconsume(c, S::Data);
                    }
                }
            }
            S::EndTagOpen => {
                let c = self.consume();
                match c {
                    Some(a) if a.is_ascii_alphabetic() => {
                        let start = self.pos - 3;
                        self.new_tag(true, start);
                        self.reconsume(c, S::TagName);
                    }
                    Some('>') => {
                        self.err("missing-end-tag-name");
                        self.state = S::Data;
                    }
                    None => {
                        self.err("eof-before-tag-name");
                        let start = self.pos - 2;
                        self.emit_str("</", start);
                        self.emit_eof();
                    }
                    _ => {
                        self.err("invalid-first-character-of-tag-name");
                        self.comment.clear();
                        self.comment_start = self.pos.saturating_sub(3);
                        self.reconsume(c, S::BogusComment);
                    }
                }
            }
            S::TagName => {
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => self.state = S::BeforeAttributeName,
                    Some('/') => self.state = S::SelfClosingStartTag,
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_tag();
                    }
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.tag.name.push('\u{FFFD}');
                    }
                    Some(ch) => self.tag.name.push(ch.to_ascii_lowercase()),
                    None => {
                        self.err("eof-in-tag");
                        self.emit_eof();
                    }
                }
            }
            S::BeforeAttributeName => {
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => {}
                    Some('/') | Some('>') | None => self.reconsume(c, S::AfterAttributeName),
                    Some('=') => {
                        self.err("unexpected-equals-sign-before-attribute-name");
                        self.start_attr();
                        self.attr_name.push('=');
                        self.state = S::AttributeName;
                    }
                    _ => {
                        self.start_attr();
                        self.reconsume(c, S::AttributeName);
                    }
                }
            }
            S::AttributeName => {
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) || ch == '/' || ch == '>' => {
                        self.reconsume(c, S::AfterAttributeName)
                    }
                    None => self.reconsume(c, S::AfterAttributeName),
                    Some('=') => self.state = S::BeforeAttributeValue,
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.attr_name.push('\u{FFFD}');
                    }
                    Some(ch) => {
                        if matches!(ch, '"' | '\'' | '<') {
                            self.err("unexpected-character-in-attribute-name");
                        }
                        self.attr_name.push(ch.to_ascii_lowercase());
                    }
                }
            }
            S::AfterAttributeName => {
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => {}
                    Some('/') => self.state = S::SelfClosingStartTag,
                    Some('=') => self.state = S::BeforeAttributeValue,
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_tag();
                    }
                    None => {
                        self.err("eof-in-tag");
                        self.emit_eof();
                    }
                    _ => {
                        self.start_attr();
                        self.reconsume(c, S::AttributeName);
                    }
                }
            }
            S::BeforeAttributeValue => {
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => {}
                    Some('"') => self.state = S::AttributeValueDoubleQuoted,
                    Some('\'') => self.state = S::AttributeValueSingleQuoted,
                    Some('>') => {
                        self.err("missing-attribute-value");
                        self.state = S::Data;
                        self.emit_tag();
                    }
                    _ => self.reconsume(c, S::AttributeValueUnquoted),
                }
            }
            S::AttributeValueDoubleQuoted | S::AttributeValueSingleQuoted => {
                let quote = if self.state == S::AttributeValueDoubleQuoted {
                    '"'
                } else {
                    '\''
                };
                // fast path
                let rest = self.rest();
                let n = rest
                    .bytes()
                    .take_while(|&b| b != quote as u8 && b != b'&' && b != 0)
                    .count();
                if n > 0 {
                    self.attr_value.push_str(&rest[..n]);
                    self.pos += n;
                    return;
                }
                let c = self.consume();
                match c {
                    Some(q) if q == quote => self.state = S::AfterAttributeValueQuoted,
                    Some('&') => {
                        let s = self.char_ref(true);
                        self.attr_value.push_str(&s);
                    }
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.attr_value.push('\u{FFFD}');
                    }
                    Some(ch) => self.attr_value.push(ch),
                    None => {
                        self.err("eof-in-tag");
                        self.emit_eof();
                    }
                }
            }
            S::AttributeValueUnquoted => {
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => self.state = S::BeforeAttributeName,
                    Some('&') => {
                        let s = self.char_ref(true);
                        self.attr_value.push_str(&s);
                    }
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_tag();
                    }
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.attr_value.push('\u{FFFD}');
                    }
                    Some(ch) => {
                        if matches!(ch, '"' | '\'' | '<' | '=' | '`') {
                            self.err("unexpected-character-in-unquoted-attribute-value");
                        }
                        self.attr_value.push(ch);
                    }
                    None => {
                        self.err("eof-in-tag");
                        self.emit_eof();
                    }
                }
            }
            S::AfterAttributeValueQuoted => {
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => self.state = S::BeforeAttributeName,
                    Some('/') => self.state = S::SelfClosingStartTag,
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_tag();
                    }
                    None => {
                        self.err("eof-in-tag");
                        self.emit_eof();
                    }
                    _ => {
                        self.err("missing-whitespace-between-attributes");
                        self.reconsume(c, S::BeforeAttributeName);
                    }
                }
            }
            S::SelfClosingStartTag => {
                let c = self.consume();
                match c {
                    Some('>') => {
                        self.tag.self_closing = true;
                        self.state = S::Data;
                        self.emit_tag();
                    }
                    None => {
                        self.err("eof-in-tag");
                        self.emit_eof();
                    }
                    _ => {
                        self.err("unexpected-solidus-in-tag");
                        self.reconsume(c, S::BeforeAttributeName);
                    }
                }
            }
            S::BogusComment => {
                let c = self.consume();
                match c {
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_comment();
                    }
                    None => {
                        self.emit_comment();
                        self.emit_eof();
                    }
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.comment.push('\u{FFFD}');
                    }
                    Some(ch) => self.comment.push(ch),
                }
            }
            S::MarkupDeclarationOpen => {
                if self.rest().starts_with("--") {
                    self.pos += 2;
                    self.comment.clear();
                    self.comment_start = self.pos - 4;
                    self.state = S::CommentStart;
                } else if self.starts_with_ci("doctype") {
                    self.pos += 7;
                    self.state = S::Doctype;
                } else if self.rest().starts_with("[CDATA[") {
                    self.pos += 7;
                    if self.foreign {
                        self.state = S::CdataSection;
                    } else {
                        self.err("cdata-in-html-content");
                        self.comment.clear();
                        self.comment.push_str("[CDATA[");
                        self.comment_start = self.pos - 9;
                        self.state = S::BogusComment;
                    }
                } else {
                    self.err("incorrectly-opened-comment");
                    self.comment.clear();
                    self.comment_start = self.pos.saturating_sub(2);
                    self.state = S::BogusComment;
                }
            }
            S::CommentStart => {
                let c = self.consume();
                match c {
                    Some('-') => self.state = S::CommentStartDash,
                    Some('>') => {
                        self.err("abrupt-closing-of-empty-comment");
                        self.state = S::Data;
                        self.emit_comment();
                    }
                    _ => self.reconsume(c, S::Comment),
                }
            }
            S::CommentStartDash => {
                let c = self.consume();
                match c {
                    Some('-') => self.state = S::CommentEnd,
                    Some('>') => {
                        self.err("abrupt-closing-of-empty-comment");
                        self.state = S::Data;
                        self.emit_comment();
                    }
                    None => {
                        self.err("eof-in-comment");
                        self.emit_comment();
                        self.emit_eof();
                    }
                    _ => {
                        self.comment.push('-');
                        self.reconsume(c, S::Comment);
                    }
                }
            }
            S::Comment => {
                let rest = self.rest();
                let n = rest
                    .bytes()
                    .take_while(|b| !matches!(b, b'<' | b'-' | 0))
                    .count();
                if n > 0 {
                    self.comment.push_str(&rest[..n]);
                    self.pos += n;
                    return;
                }
                let c = self.consume();
                match c {
                    Some('<') => {
                        self.comment.push('<');
                        self.state = S::CommentLessThan;
                    }
                    Some('-') => self.state = S::CommentEndDash,
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.comment.push('\u{FFFD}');
                    }
                    Some(ch) => self.comment.push(ch),
                    None => {
                        self.err("eof-in-comment");
                        self.emit_comment();
                        self.emit_eof();
                    }
                }
            }
            S::CommentLessThan => {
                let c = self.consume();
                match c {
                    Some('!') => {
                        self.comment.push('!');
                        self.state = S::CommentLessThanBang;
                    }
                    Some('<') => self.comment.push('<'),
                    _ => self.reconsume(c, S::Comment),
                }
            }
            S::CommentLessThanBang => {
                let c = self.consume();
                if c == Some('-') {
                    self.state = S::CommentLessThanBangDash;
                } else {
                    self.reconsume(c, S::Comment);
                }
            }
            S::CommentLessThanBangDash => {
                let c = self.consume();
                if c == Some('-') {
                    self.state = S::CommentLessThanBangDashDash;
                } else {
                    self.reconsume(c, S::CommentEndDash);
                }
            }
            S::CommentLessThanBangDashDash => {
                let c = self.consume();
                if !matches!(c, Some('>') | None) {
                    self.err("nested-comment");
                }
                self.reconsume(c, S::CommentEnd);
            }
            S::CommentEndDash => {
                let c = self.consume();
                match c {
                    Some('-') => self.state = S::CommentEnd,
                    None => {
                        self.err("eof-in-comment");
                        self.emit_comment();
                        self.emit_eof();
                    }
                    _ => {
                        self.comment.push('-');
                        self.reconsume(c, S::Comment);
                    }
                }
            }
            S::CommentEnd => {
                let c = self.consume();
                match c {
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_comment();
                    }
                    Some('!') => self.state = S::CommentEndBang,
                    Some('-') => self.comment.push('-'),
                    None => {
                        self.err("eof-in-comment");
                        self.emit_comment();
                        self.emit_eof();
                    }
                    _ => {
                        self.comment.push_str("--");
                        self.reconsume(c, S::Comment);
                    }
                }
            }
            S::CommentEndBang => {
                let c = self.consume();
                match c {
                    Some('-') => {
                        self.comment.push_str("--!");
                        self.state = S::CommentEndDash;
                    }
                    Some('>') => {
                        self.err("incorrectly-closed-comment");
                        self.state = S::Data;
                        self.emit_comment();
                    }
                    None => {
                        self.err("eof-in-comment");
                        self.emit_comment();
                        self.emit_eof();
                    }
                    _ => {
                        self.comment.push_str("--!");
                        self.reconsume(c, S::Comment);
                    }
                }
            }
            S::Doctype => {
                self.new_doctype();
                self.comment_start = self.pos.saturating_sub(9);
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => self.state = S::BeforeDoctypeName,
                    Some('>') => self.reconsume(c, S::BeforeDoctypeName),
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    _ => {
                        self.err("missing-whitespace-before-doctype-name");
                        self.reconsume(c, S::BeforeDoctypeName);
                    }
                }
            }
            S::BeforeDoctypeName => {
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => {}
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.doctype.name = Some("\u{FFFD}".into());
                        self.state = S::DoctypeName;
                    }
                    Some('>') => {
                        self.err("missing-doctype-name");
                        self.doctype.force_quirks = true;
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    Some(ch) => {
                        self.doctype.name = Some(ch.to_ascii_lowercase().to_string());
                        self.state = S::DoctypeName;
                    }
                }
            }
            S::DoctypeName => {
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => self.state = S::AfterDoctypeName,
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.doctype.name.get_or_insert_default().push('\u{FFFD}');
                    }
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    Some(ch) => self
                        .doctype
                        .name
                        .get_or_insert_default()
                        .push(ch.to_ascii_lowercase()),
                }
            }
            S::AfterDoctypeName => {
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => {}
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    _ => {
                        self.unconsume(c);
                        if self.starts_with_ci("public") {
                            self.pos += 6;
                            self.state = S::AfterDoctypePublicKeyword;
                        } else if self.starts_with_ci("system") {
                            self.pos += 6;
                            self.state = S::AfterDoctypeSystemKeyword;
                        } else {
                            self.err("invalid-character-sequence-after-doctype-name");
                            self.doctype.force_quirks = true;
                            self.state = S::BogusDoctype;
                        }
                    }
                }
            }
            S::AfterDoctypePublicKeyword | S::AfterDoctypeSystemKeyword => {
                let public = self.state == S::AfterDoctypePublicKeyword;
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => {
                        self.state = if public {
                            S::BeforeDoctypePublicId
                        } else {
                            S::BeforeDoctypeSystemId
                        }
                    }
                    Some(q @ ('"' | '\'')) => {
                        self.err(if public {
                            "missing-whitespace-after-doctype-public-keyword"
                        } else {
                            "missing-whitespace-after-doctype-system-keyword"
                        });
                        self.open_doctype_id(public, q);
                    }
                    Some('>') => {
                        self.err(if public {
                            "missing-doctype-public-identifier"
                        } else {
                            "missing-doctype-system-identifier"
                        });
                        self.doctype.force_quirks = true;
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    _ => {
                        self.err(if public {
                            "missing-quote-before-doctype-public-identifier"
                        } else {
                            "missing-quote-before-doctype-system-identifier"
                        });
                        self.doctype.force_quirks = true;
                        self.reconsume(c, S::BogusDoctype);
                    }
                }
            }
            S::BeforeDoctypePublicId | S::BeforeDoctypeSystemId => {
                let public = self.state == S::BeforeDoctypePublicId;
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => {}
                    Some(q @ ('"' | '\'')) => self.open_doctype_id(public, q),
                    Some('>') => {
                        self.err(if public {
                            "missing-doctype-public-identifier"
                        } else {
                            "missing-doctype-system-identifier"
                        });
                        self.doctype.force_quirks = true;
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    _ => {
                        self.err(if public {
                            "missing-quote-before-doctype-public-identifier"
                        } else {
                            "missing-quote-before-doctype-system-identifier"
                        });
                        self.doctype.force_quirks = true;
                        self.reconsume(c, S::BogusDoctype);
                    }
                }
            }
            S::DoctypePublicIdDoubleQuoted
            | S::DoctypePublicIdSingleQuoted
            | S::DoctypeSystemIdDoubleQuoted
            | S::DoctypeSystemIdSingleQuoted => {
                let st = self.state;
                let public = matches!(
                    st,
                    S::DoctypePublicIdDoubleQuoted | S::DoctypePublicIdSingleQuoted
                );
                let quote = if matches!(
                    st,
                    S::DoctypePublicIdDoubleQuoted | S::DoctypeSystemIdDoubleQuoted
                ) {
                    '"'
                } else {
                    '\''
                };
                let c = self.consume();
                match c {
                    Some(q) if q == quote => {
                        self.state = if public {
                            S::AfterDoctypePublicId
                        } else {
                            S::AfterDoctypeSystemId
                        }
                    }
                    Some('>') => {
                        self.err(if public {
                            "abrupt-doctype-public-identifier"
                        } else {
                            "abrupt-doctype-system-identifier"
                        });
                        self.doctype.force_quirks = true;
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    Some(ch) => {
                        let ch = if ch == '\0' {
                            self.err("unexpected-null-character");
                            '\u{FFFD}'
                        } else {
                            ch
                        };
                        let target = if public {
                            &mut self.doctype.public_id
                        } else {
                            &mut self.doctype.system_id
                        };
                        target.get_or_insert_default().push(ch);
                    }
                }
            }
            S::AfterDoctypePublicId | S::BetweenDoctypePublicAndSystemIds => {
                let between = self.state == S::BetweenDoctypePublicAndSystemIds;
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => self.state = S::BetweenDoctypePublicAndSystemIds,
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    Some(q @ ('"' | '\'')) => {
                        if !between {
                            self.err(
                                "missing-whitespace-between-doctype-public-and-system-identifiers",
                            );
                        }
                        self.open_doctype_id(false, q);
                    }
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    _ => {
                        self.err("missing-quote-before-doctype-system-identifier");
                        self.doctype.force_quirks = true;
                        self.reconsume(c, S::BogusDoctype);
                    }
                }
            }
            S::AfterDoctypeSystemId => {
                let c = self.consume();
                match c {
                    Some(ch) if is_ws(ch) => {}
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    _ => {
                        self.err("unexpected-character-after-doctype-system-identifier");
                        self.reconsume(c, S::BogusDoctype);
                    }
                }
            }
            S::BogusDoctype => {
                let c = self.consume();
                match c {
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    Some('\0') => self.err("unexpected-null-character"),
                    None => {
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    _ => {}
                }
            }
            S::CdataSection => {
                let c = self.consume();
                match c {
                    Some(']') => self.state = S::CdataSectionBracket,
                    None => {
                        self.err("eof-in-cdata");
                        self.emit_eof();
                    }
                    Some(ch) => self.emit_char(ch),
                }
            }
            S::CdataSectionBracket => {
                let c = self.consume();
                if c == Some(']') {
                    self.state = S::CdataSectionEnd;
                } else {
                    let start = self.pos.saturating_sub(1);
                    self.emit_str("]", start);
                    self.reconsume(c, S::CdataSection);
                }
            }
            S::CdataSectionEnd => {
                let c = self.consume();
                match c {
                    Some(']') => self.emit_char(']'),
                    Some('>') => self.state = S::Data,
                    _ => {
                        let start = self.pos.saturating_sub(2);
                        self.emit_str("]]", start);
                        self.reconsume(c, S::CdataSection);
                    }
                }
            }
        }
    }

    fn open_doctype_id(&mut self, public: bool, quote: char) {
        let dq = quote == '"';
        if public {
            self.doctype.public_id = Some(String::new());
            self.state = if dq {
                State::DoctypePublicIdDoubleQuoted
            } else {
                State::DoctypePublicIdSingleQuoted
            };
        } else {
            self.doctype.system_id = Some(String::new());
            self.state = if dq {
                State::DoctypeSystemIdDoubleQuoted
            } else {
                State::DoctypeSystemIdSingleQuoted
            };
        }
    }
}
