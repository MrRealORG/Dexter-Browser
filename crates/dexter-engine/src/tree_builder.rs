//! Tree construction.
//!
//! Follows the WHATWG "Tree construction" section for the insertion modes
//! listed in `engine/README.md`: initial through after-after-body, including
//! the table modes with foster parenting, `select`, `noscript` (scripting is
//! disabled, so its content is parsed as markup), the list of active
//! formatting elements with the adoption agency algorithm, and foreign
//! (SVG/MathML) content with breakout. Documented simplifications:
//!
//! * `<template>` content becomes ordinary children of the template element
//!   and is parsed with in-body rules (no separate content fragment).
//! * `<frameset>` is not supported; the tag is ignored with a diagnostic.
//! * `select` inside a table uses the plain "in select" mode.
//! * Scripts are never executed, so there is no script nesting level, no
//!   `document.write` and no pause.
//!
//! On top of the specification, Dexter enforces [`ParseLimits`]: see
//! `insert_element` (nesting depth) and `create_node` (node count).

use crate::diagnostics::Severity;
use crate::dom::{Attribute, Doctype, Document, Element, Idx, Namespace, NodeData, QuirksMode};
use crate::limits::ParseLimits;
use crate::tags::{self, Scope};
use crate::tokenizer::{DoctypeToken, State, Tag, Token, Tokenizer};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InSelect,
    AfterBody,
    AfterAfterBody,
}

enum Step {
    Done,
    /// Reprocess the token in the (possibly changed) insertion mode.
    Again(Token),
    /// Reprocess using the HTML insertion-mode rules even if the current node
    /// is foreign.
    Html(Token),
}

#[derive(Clone, Debug)]
enum Afe {
    Marker,
    Element { node: Idx, tag: Tag },
}

/// Ancestor steps `element_depth` takes before it switches to its cache.
const SHORT_DEPTH_WALK: usize = 64;

fn key(i: Idx) -> u32 {
    u32::try_from(i.get()).unwrap_or(u32::MAX)
}

/// Scopes answered from [`StackIndex`] (the select scope is rare and shallow
/// and keeps the plain walk).
const INDEXED_SCOPES: [Scope; 4] = [Scope::Default, Scope::ListItem, Scope::Button, Scope::Table];

fn scope_slot(scope: Scope) -> Option<usize> {
    match scope {
        Scope::Default => Some(0),
        Scope::ListItem => Some(1),
        Scope::Button => Some(2),
        Scope::Table => Some(3),
        Scope::Select => None,
    }
}

/// HTML tag names the stack index keeps in a fixed table, so that pushing
/// and popping them neither hashes nor allocates. Other names (custom
/// elements, typos) go to a keyed `HashMap`; attackers choose those, so the
/// standard library's randomly keyed hasher stays in place for them.
const KNOWN_NAMES: usize = 139;

/// Slot of a known HTML tag name in [`NameMap::known`].
fn known_slot(name: &str) -> Option<usize> {
    Some(match name {
        "a" => 0,
        "abbr" => 1,
        "address" => 2,
        "applet" => 3,
        "area" => 4,
        "article" => 5,
        "aside" => 6,
        "audio" => 7,
        "b" => 8,
        "base" => 9,
        "basefont" => 10,
        "bdi" => 11,
        "bdo" => 12,
        "bgsound" => 13,
        "big" => 14,
        "blockquote" => 15,
        "body" => 16,
        "br" => 17,
        "button" => 18,
        "canvas" => 19,
        "caption" => 20,
        "center" => 21,
        "cite" => 22,
        "code" => 23,
        "col" => 24,
        "colgroup" => 25,
        "data" => 26,
        "datalist" => 27,
        "dd" => 28,
        "del" => 29,
        "details" => 30,
        "dfn" => 31,
        "dialog" => 32,
        "dir" => 33,
        "div" => 34,
        "dl" => 35,
        "dt" => 36,
        "em" => 37,
        "embed" => 38,
        "fieldset" => 39,
        "figcaption" => 40,
        "figure" => 41,
        "font" => 42,
        "footer" => 43,
        "form" => 44,
        "frame" => 45,
        "frameset" => 46,
        "h1" => 47,
        "h2" => 48,
        "h3" => 49,
        "h4" => 50,
        "h5" => 51,
        "h6" => 52,
        "head" => 53,
        "header" => 54,
        "hgroup" => 55,
        "hr" => 56,
        "html" => 57,
        "i" => 58,
        "iframe" => 59,
        "image" => 60,
        "img" => 61,
        "input" => 62,
        "ins" => 63,
        "isindex" => 64,
        "kbd" => 65,
        "keygen" => 66,
        "label" => 67,
        "legend" => 68,
        "li" => 69,
        "link" => 70,
        "listing" => 71,
        "main" => 72,
        "map" => 73,
        "mark" => 74,
        "marquee" => 75,
        "math" => 76,
        "menu" => 77,
        "menuitem" => 78,
        "meta" => 79,
        "meter" => 80,
        "nav" => 81,
        "nobr" => 82,
        "noembed" => 83,
        "noframes" => 84,
        "noscript" => 85,
        "object" => 86,
        "ol" => 87,
        "optgroup" => 88,
        "option" => 89,
        "output" => 90,
        "p" => 91,
        "param" => 92,
        "picture" => 93,
        "plaintext" => 94,
        "pre" => 95,
        "progress" => 96,
        "q" => 97,
        "rb" => 98,
        "rp" => 99,
        "rt" => 100,
        "rtc" => 101,
        "ruby" => 102,
        "s" => 103,
        "samp" => 104,
        "script" => 105,
        "search" => 106,
        "section" => 107,
        "select" => 108,
        "slot" => 109,
        "small" => 110,
        "source" => 111,
        "span" => 112,
        "strike" => 113,
        "strong" => 114,
        "style" => 115,
        "sub" => 116,
        "summary" => 117,
        "sup" => 118,
        "svg" => 119,
        "table" => 120,
        "tbody" => 121,
        "td" => 122,
        "template" => 123,
        "textarea" => 124,
        "tfoot" => 125,
        "th" => 126,
        "thead" => 127,
        "time" => 128,
        "title" => 129,
        "tr" => 130,
        "track" => 131,
        "tt" => 132,
        "u" => 133,
        "ul" => 134,
        "var" => 135,
        "video" => 136,
        "wbr" => 137,
        "xmp" => 138,
        _ => return None,
    })
}

/// Stack positions by HTML tag name.
struct NameMap {
    known: Box<[Vec<u32>]>,
    other: std::collections::HashMap<String, Vec<u32>>,
}

impl Default for NameMap {
    fn default() -> Self {
        NameMap {
            known: (0..KNOWN_NAMES).map(|_| Vec::new()).collect(),
            other: std::collections::HashMap::new(),
        }
    }
}

impl NameMap {
    fn get(&self, name: &str) -> Option<&Vec<u32>> {
        match known_slot(name) {
            Some(i) => self.known.get(i),
            None => self.other.get(name),
        }
    }

    fn get_mut(&mut self, name: &str) -> Option<&mut Vec<u32>> {
        match known_slot(name) {
            Some(i) => self.known.get_mut(i),
            None => self.other.get_mut(name),
        }
    }

    fn entry(&mut self, name: &str) -> &mut Vec<u32> {
        match known_slot(name) {
            Some(i) => &mut self.known[i],
            None => self.other.entry(name.to_owned()).or_default(),
        }
    }

    /// Drop an emptied entry for an unknown name.
    fn forget_if_empty(&mut self, name: &str) {
        if known_slot(name).is_none() && self.other.get(name).is_some_and(Vec::is_empty) {
            self.other.remove(name);
        }
    }

    fn values_mut(&mut self) -> impl Iterator<Item = &mut Vec<u32>> {
        self.known.iter_mut().chain(self.other.values_mut())
    }

    /// Non-empty entries, sorted by name (debug comparisons).
    #[cfg(debug_assertions)]
    fn sorted(&self) -> Vec<(String, Vec<u32>)> {
        let mut out: Vec<(String, Vec<u32>)> = self
            .other
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (i, n) in KNOWN_NAME_LIST.iter().enumerate() {
            if !self.known[i].is_empty() {
                out.push(((*n).to_owned(), self.known[i].clone()));
            }
        }
        out.sort();
        out
    }
}

#[cfg(debug_assertions)]
const KNOWN_NAME_LIST: [&str; KNOWN_NAMES] = [
    "a",
    "abbr",
    "address",
    "applet",
    "area",
    "article",
    "aside",
    "audio",
    "b",
    "base",
    "basefont",
    "bdi",
    "bdo",
    "bgsound",
    "big",
    "blockquote",
    "body",
    "br",
    "button",
    "canvas",
    "caption",
    "center",
    "cite",
    "code",
    "col",
    "colgroup",
    "data",
    "datalist",
    "dd",
    "del",
    "details",
    "dfn",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "em",
    "embed",
    "fieldset",
    "figcaption",
    "figure",
    "font",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "hr",
    "html",
    "i",
    "iframe",
    "image",
    "img",
    "input",
    "ins",
    "isindex",
    "kbd",
    "keygen",
    "label",
    "legend",
    "li",
    "link",
    "listing",
    "main",
    "map",
    "mark",
    "marquee",
    "math",
    "menu",
    "menuitem",
    "meta",
    "meter",
    "nav",
    "nobr",
    "noembed",
    "noframes",
    "noscript",
    "object",
    "ol",
    "optgroup",
    "option",
    "output",
    "p",
    "param",
    "picture",
    "plaintext",
    "pre",
    "progress",
    "q",
    "rb",
    "rp",
    "rt",
    "rtc",
    "ruby",
    "s",
    "samp",
    "script",
    "search",
    "section",
    "select",
    "slot",
    "small",
    "source",
    "span",
    "strike",
    "strong",
    "style",
    "sub",
    "summary",
    "sup",
    "svg",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "time",
    "title",
    "tr",
    "track",
    "tt",
    "u",
    "ul",
    "var",
    "video",
    "wbr",
    "xmp",
];

/// Positions on the stack of open elements, kept in step with it so that
/// "has an element in scope", "is on the stack" and the depth checks cost
/// O(1) instead of a walk of the whole stack (HQ-A001-05). Pushes and pops
/// update it in O(1); the rarer edits in the middle of the stack (the
/// adoption agency, removing a node) cost O(names open + elements above).
#[derive(Default)]
struct StackIndex {
    /// HTML elements by tag name: their stack positions, ascending.
    by_name: NameMap,
    /// Positions of the elements that bound each indexed scope, ascending.
    bounds: [Vec<u32>; 4],
}

impl StackIndex {
    fn add(&mut self, pos: usize, e: &Element) {
        let pos = u32::try_from(pos).unwrap_or(u32::MAX);
        if e.namespace == Namespace::Html {
            self.by_name.entry(&e.name).push(pos);
        }
        for (slot, scope) in INDEXED_SCOPES.iter().enumerate() {
            if tags::is_scope_boundary(*scope, e.namespace, &e.name) {
                self.bounds[slot].push(pos);
            }
        }
    }

    /// Undo `add` for the element at the top of the stack.
    fn remove_top(&mut self, pos: usize, e: &Element) {
        let pos = u32::try_from(pos).unwrap_or(u32::MAX);
        if e.namespace == Namespace::Html
            && let Some(v) = self.by_name.get_mut(e.name.as_str())
            && v.last() == Some(&pos)
        {
            v.pop();
            self.by_name.forget_if_empty(&e.name);
        }
        for b in &mut self.bounds {
            if b.last() == Some(&pos) {
                b.pop();
            }
        }
    }

    /// The element at `pos` (not the top) left the stack: drop it and shift
    /// the positions above it down by one.
    fn remove_at(&mut self, pos: usize) {
        let pos = u32::try_from(pos).unwrap_or(u32::MAX);
        let fix = |v: &mut Vec<u32>| {
            let i = v.partition_point(|&x| x < pos);
            if v.get(i) == Some(&pos) {
                v.remove(i);
            }
            for x in &mut v[i..] {
                *x -= 1;
            }
        };
        for v in self.by_name.values_mut() {
            fix(v);
        }
        self.by_name.other.retain(|_, v| !v.is_empty());
        for b in &mut self.bounds {
            fix(b);
        }
    }

    /// `e` was inserted at `pos` (not the top): shift the positions at and
    /// above it up by one, then record it.
    fn insert_at(&mut self, pos: usize, e: &Element) {
        let p = u32::try_from(pos).unwrap_or(u32::MAX);
        let fix = |v: &mut Vec<u32>| {
            let i = v.partition_point(|&x| x < p);
            for x in &mut v[i..] {
                *x += 1;
            }
        };
        for v in self.by_name.values_mut() {
            fix(v);
        }
        for b in &mut self.bounds {
            fix(b);
        }
        if e.namespace == Namespace::Html {
            let v = self.by_name.entry(&e.name);
            let i = v.partition_point(|&x| x < p);
            v.insert(i, p);
        }
        for (slot, scope) in INDEXED_SCOPES.iter().enumerate() {
            if tags::is_scope_boundary(*scope, e.namespace, &e.name) {
                let b = &mut self.bounds[slot];
                let i = b.partition_point(|&x| x < p);
                b.insert(i, p);
            }
        }
    }

    /// Highest stack position of an HTML element with this name.
    fn top(&self, name: &str) -> Option<u32> {
        self.by_name.get(name).and_then(|v| v.last().copied())
    }

    /// Is an element at stack position `pos` in the given scope? (Nothing
    /// that bounds the scope sits above it; the element may bound it itself.)
    fn reaches(&self, slot: usize, pos: u32) -> bool {
        self.bounds[slot].last().is_none_or(|&b| pos >= b)
    }
}

fn is_html_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0C' | '\r' | ' ')
}

/// Split a character run into its leading whitespace and the rest.
fn split_leading_ws(s: String) -> (String, String) {
    let n = s.find(|c: char| !is_html_ws(c)).unwrap_or(s.len());
    if n == 0 {
        (String::new(), s)
    } else if n == s.len() {
        (s, String::new())
    } else {
        let rest = s[n..].to_string();
        let mut ws = s;
        ws.truncate(n);
        (ws, rest)
    }
}

fn is_h(name: &str) -> bool {
    matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

fn tag_named(name: &str) -> Tag {
    Tag {
        name: name.to_string(),
        attrs: Vec::new(),
        self_closing: false,
    }
}

const QUIRKY_PUBLIC_PREFIXES: &[&str] = &[
    "+//silmaril//dtd html pro v0r11 19970101//",
    "-//as//dtd html 3.0 aswedit + extensions//",
    "-//advasoft ltd//dtd html 3.0 aswedit + extensions//",
    "-//ietf//dtd html 2.0 level 1//",
    "-//ietf//dtd html 2.0 level 2//",
    "-//ietf//dtd html 2.0 strict level 1//",
    "-//ietf//dtd html 2.0 strict level 2//",
    "-//ietf//dtd html 2.0 strict//",
    "-//ietf//dtd html 2.0//",
    "-//ietf//dtd html 2.1e//",
    "-//ietf//dtd html 3.0//",
    "-//ietf//dtd html 3.2 final//",
    "-//ietf//dtd html 3.2//",
    "-//ietf//dtd html 3//",
    "-//ietf//dtd html level 0//",
    "-//ietf//dtd html level 1//",
    "-//ietf//dtd html level 2//",
    "-//ietf//dtd html level 3//",
    "-//ietf//dtd html strict level 0//",
    "-//ietf//dtd html strict level 1//",
    "-//ietf//dtd html strict level 2//",
    "-//ietf//dtd html strict level 3//",
    "-//ietf//dtd html strict//",
    "-//ietf//dtd html//",
    "-//metrius//dtd metrius presentational//",
    "-//microsoft//dtd internet explorer 2.0 html strict//",
    "-//microsoft//dtd internet explorer 2.0 html//",
    "-//microsoft//dtd internet explorer 2.0 tables//",
    "-//microsoft//dtd internet explorer 3.0 html strict//",
    "-//microsoft//dtd internet explorer 3.0 html//",
    "-//microsoft//dtd internet explorer 3.0 tables//",
    "-//netscape comm. corp.//dtd html//",
    "-//netscape comm. corp.//dtd strict html//",
    "-//o'reilly and associates//dtd html 2.0//",
    "-//o'reilly and associates//dtd html extended 1.0//",
    "-//o'reilly and associates//dtd html extended relaxed 1.0//",
    "-//sq//dtd html 2.0 hotmetal + extensions//",
    "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
    "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//",
    "-//spyglass//dtd html 2.0 extended//",
    "-//sun microsystems corp.//dtd hotjava html//",
    "-//sun microsystems corp.//dtd hotjava strict html//",
    "-//w3c//dtd html 3 1995-03-24//",
    "-//w3c//dtd html 3.2 draft//",
    "-//w3c//dtd html 3.2 final//",
    "-//w3c//dtd html 3.2//",
    "-//w3c//dtd html 3.2s draft//",
    "-//w3c//dtd html 4.0 frameset//",
    "-//w3c//dtd html 4.0 transitional//",
    "-//w3c//dtd html experimental 19960712//",
    "-//w3c//dtd html experimental 970421//",
    "-//w3c//dtd w3 html//",
    "-//w3o//dtd w3 html 3.0//",
    "-//webtechs//dtd mozilla html 2.0//",
    "-//webtechs//dtd mozilla html//",
];

/// Quirks-mode determination for a DOCTYPE token (HTML spec, "initial").
pub(crate) fn doctype_mode(d: &DoctypeToken) -> QuirksMode {
    let public = d.public_id.as_deref().map(str::to_ascii_lowercase);
    let system = d.system_id.as_deref().map(str::to_ascii_lowercase);
    let p = public.as_deref().unwrap_or("");
    let starts = |prefixes: &[&str]| prefixes.iter().any(|x| p.starts_with(x));
    if d.force_quirks
        || d.name.as_deref() != Some("html")
        || p == "-//w3o//dtd w3 html strict 3.0//en//"
        || p == "-/w3c/dtd html 4.0 transitional/en"
        || p == "html"
        || system.as_deref() == Some("http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd")
        || (public.is_some() && starts(QUIRKY_PUBLIC_PREFIXES))
        || (system.is_none()
            && starts(&[
                "-//w3c//dtd html 4.01 frameset//",
                "-//w3c//dtd html 4.01 transitional//",
            ]))
    {
        return QuirksMode::Quirks;
    }
    if starts(&[
        "-//w3c//dtd xhtml 1.0 frameset//",
        "-//w3c//dtd xhtml 1.0 transitional//",
    ]) || (system.is_some()
        && starts(&[
            "-//w3c//dtd html 4.01 frameset//",
            "-//w3c//dtd html 4.01 transitional//",
        ]))
    {
        return QuirksMode::LimitedQuirks;
    }
    QuirksMode::NoQuirks
}

pub(crate) struct Builder<'i> {
    doc: Document,
    tok: Tokenizer<'i>,
    mode: Mode,
    original_mode: Mode,
    stack: Vec<Idx>,
    /// Index of `stack`; see [`StackIndex`].
    index: StackIndex,
    /// Element depth (html = 1) of nodes deeper than `SHORT_DEPTH_WALK`,
    /// by node index, valid while its stamp equals `depth_epoch`. Shallow
    /// documents never use it, so it costs nothing there.
    depth_cache: std::collections::HashMap<u32, (u32, u32)>,
    depth_epoch: u32,
    depth_path: Vec<Idx>,
    afe: Vec<Afe>,
    head: Option<Idx>,
    form: Option<Idx>,
    foster: bool,
    ignore_lf: bool,
    table_text: String,
    table_text_non_ws: bool,
    max_depth: usize,
    max_nodes: usize,
    /// Elements suppressed by the nesting limit, innermost last: tag name and
    /// the stack length when it was suppressed. An entry is dropped once the
    /// element that was current at that time has been popped.
    suppressed: Vec<(String, usize)>,
    suppressed_total: usize,
    /// The current raw-text element was suppressed; drop its text.
    discard_text: bool,
    stopped: bool,
    template_reported: bool,
}

impl<'i> Builder<'i> {
    pub(crate) fn new(doc: Document, tok: Tokenizer<'i>, limits: &ParseLimits) -> Builder<'i> {
        Builder {
            doc,
            tok,
            mode: Mode::Initial,
            original_mode: Mode::Initial,
            stack: Vec::new(),
            index: StackIndex::default(),
            depth_cache: std::collections::HashMap::new(),
            depth_epoch: 1,
            depth_path: Vec::new(),
            afe: Vec::new(),
            head: None,
            form: None,
            foster: false,
            ignore_lf: false,
            table_text: String::new(),
            table_text_non_ws: false,
            max_depth: limits.max_depth,
            max_nodes: limits.effective_max_nodes(),
            suppressed: Vec::new(),
            suppressed_total: 0,
            discard_text: false,
            stopped: false,
            template_reported: false,
        }
    }

    pub(crate) fn run(mut self, input: &str) -> Document {
        loop {
            self.tok.foreign = self
                .stack
                .last()
                .and_then(|&i| self.doc.element_of(i))
                .is_some_and(|e| e.namespace != Namespace::Html);
            let (token, _offset) = self.tok.next_token();
            let eof = token == Token::Eof;
            self.dispatch(token);
            if eof {
                break;
            }
            if self.stopped {
                let off = self.tok.offset();
                self.tok.sink.push(
                    Severity::Limit,
                    "parsing-stopped",
                    off,
                    format!("input after byte {off} was not parsed"),
                );
                self.dispatch(Token::Eof);
                break;
            }
        }
        self.finish(input)
    }

    fn finish(mut self, input: &str) -> Document {
        if self.suppressed_total > 1 {
            let off = self.tok.offset();
            self.tok.sink.push(
                Severity::Limit,
                "nesting-limit-summary",
                off,
                format!(
                    "{} elements suppressed in total by max_depth={}",
                    self.suppressed_total, self.max_depth
                ),
            );
        }
        if self.doc.mode != QuirksMode::NoQuirks {
            self.tok.sink.push(
                Severity::Unsupported,
                "quirks-mode-layout-unsupported",
                0,
                format!(
                    "document mode is {}; Dexter 0.1 has no legacy layout and will use standards-mode rules",
                    self.doc.mode.label()
                ),
            );
        }
        let mut sink = std::mem::replace(&mut self.tok.sink, crate::diagnostics::Sink::new(0));
        sink.resolve_positions(input);
        let mut doc = self.doc;
        doc.diagnostic_total = sink.total;
        doc.diagnostics = sink.items;
        doc.node_limit_reached = self.stopped;
        doc.depth_limit_reached = self.suppressed_total > 0;
        // Release spare arena capacity so a large parse does not keep a
        // worst-case reservation alive (R27).
        doc.nodes.shrink_to_fit();
        doc
    }

    // ----- diagnostics -------------------------------------------------------

    fn err(&mut self, code: &'static str, detail: &str) {
        let off = self.tok.offset();
        self.tok.sink.push(Severity::ParseError, code, off, detail);
    }

    // ----- node creation and insertion ----------------------------------------

    /// Create a node unless the node limit forbids it. `exempt` is used for
    /// the implied html/head/body elements and the doctype only.
    fn create_node(&mut self, data: NodeData, exempt: bool) -> Option<Idx> {
        if self.stopped && !exempt {
            return None;
        }
        if !exempt && self.doc.nodes.len() >= self.max_nodes {
            let off = self.tok.offset();
            self.tok.sink.push(
                Severity::Limit,
                "node-limit-reached",
                off,
                format!("max_nodes={}", self.max_nodes),
            );
            self.stopped = true;
            return None;
        }
        Some(self.doc.push_node(data))
    }

    fn current(&self) -> Option<Idx> {
        self.stack.last().copied()
    }

    fn el(&self, i: Idx) -> &Element {
        self.doc
            .element_of(i)
            .expect("stack and formatting list hold elements only")
    }

    fn is_html(&self, i: Idx, name: &str) -> bool {
        self.doc.element_of(i).is_some_and(|e| e.is_html(name))
    }

    fn current_is(&self, name: &str) -> bool {
        self.current().is_some_and(|c| self.is_html(c, name))
    }

    fn current_is_any(&self, names: &[&str]) -> bool {
        self.current().is_some_and(|c| {
            let e = self.el(c);
            e.namespace == Namespace::Html && names.contains(&e.name.as_str())
        })
    }

    /// Stack position of `node`, if it is open.
    fn stack_position(&self, node: Idx) -> Option<usize> {
        let e = self.doc.element_of(node)?;
        if e.namespace != Namespace::Html {
            return self.stack.iter().rposition(|&i| i == node);
        }
        self.index
            .by_name
            .get(e.name.as_str())?
            .iter()
            .rev()
            .map(|&p| p as usize)
            .find(|&p| self.stack.get(p) == Some(&node))
    }

    fn on_stack(&self, i: Idx) -> bool {
        self.stack_position(i).is_some()
    }

    fn has_template_on_stack(&self) -> bool {
        self.index.top("template").is_some()
    }

    fn push_open(&mut self, node: Idx) {
        let pos = self.stack.len();
        self.stack.push(node);
        if let Some(e) = self.doc.element_of(node) {
            self.index.add(pos, e);
        }
        self.doc.max_open_depth = self.doc.max_open_depth.max(self.stack.len());
    }

    /// Debug builds: compare the index with one rebuilt from the stack.
    #[cfg(debug_assertions)]
    fn check_index(&self) {
        let mut fresh = StackIndex::default();
        for (pos, &node) in self.stack.iter().enumerate() {
            if let Some(e) = self.doc.element_of(node) {
                fresh.add(pos, e);
            }
        }
        assert_eq!(fresh.bounds, self.index.bounds, "stack index bounds");
        assert_eq!(
            fresh.by_name.sorted(),
            self.index.by_name.sorted(),
            "stack index names"
        );
    }

    /// Remove the entry at `pos` from the stack of open elements (without
    /// the suppressed-element bookkeeping of [`Self::after_shrink`]).
    fn stack_remove(&mut self, pos: usize) {
        if pos >= self.stack.len() {
            return;
        }
        let node = self.stack.remove(pos);
        if pos == self.stack.len() {
            if let Some(e) = self.doc.element_of(node) {
                self.index.remove_top(pos, e);
            }
        } else {
            self.index.remove_at(pos);
        }
    }

    /// Insert `node` at `pos` in the stack of open elements.
    fn stack_insert(&mut self, pos: usize, node: Idx) {
        if pos >= self.stack.len() {
            self.push_open(node);
            return;
        }
        self.stack.insert(pos, node);
        if let Some(e) = self.doc.element_of(node) {
            self.index.insert_at(pos, e);
        }
        self.doc.max_open_depth = self.doc.max_open_depth.max(self.stack.len());
    }

    /// Appropriate place for inserting a node: (parent, insert-before).
    fn insertion_place(&self, override_target: Option<Idx>) -> (Idx, Option<Idx>) {
        let target = override_target
            .or_else(|| self.current())
            .unwrap_or(Idx::new(0));
        if self.foster
            && self.doc.element_of(target).is_some_and(|e| {
                e.namespace == Namespace::Html
                    && matches!(
                        e.name.as_str(),
                        "table" | "tbody" | "tfoot" | "thead" | "tr"
                    )
            })
        {
            let last_table = self.stack.iter().rposition(|&i| self.is_html(i, "table"));
            match last_table {
                None => return (self.stack[0], None),
                Some(pos) => {
                    let table = self.stack[pos];
                    if let Some(parent) = self.doc.n(table).parent {
                        return (parent, Some(table));
                    }
                    if pos > 0 {
                        return (self.stack[pos - 1], None);
                    }
                    return (self.stack[0], None);
                }
            }
        }
        (target, None)
    }

    fn place(&mut self, node: Idx, at: (Idx, Option<Idx>)) {
        match at.1 {
            Some(before) => self.doc.insert_before(at.0, node, before),
            None => self.doc.append(at.0, node),
        }
    }

    fn insert_text(&mut self, s: &str) {
        if s.is_empty() || self.discard_text {
            return;
        }
        let (parent, before) = self.insertion_place(None);
        if parent.get() == 0 {
            return; // text is never a child of the document node
        }
        let prev = match before {
            Some(b) => self.doc.n(b).prev_sibling,
            None => self.doc.n(parent).last_child,
        };
        if let Some(p) = prev
            && let NodeData::Text(t) = &mut self.doc.n_mut(p).data
        {
            t.push_str(s);
            return;
        }
        if let Some(node) = self.create_node(NodeData::Text(s.to_string()), false) {
            self.place(node, (parent, before));
        }
    }

    fn insert_comment(&mut self, data: String, parent: Option<Idx>) {
        if let Some(node) = self.create_node(NodeData::Comment(data), false) {
            let at = match parent {
                Some(p) => (p, None),
                None => self.insertion_place(None),
            };
            self.place(node, at);
        }
    }

    /// Insert an element for a start tag.
    ///
    /// `pops_at_once` is true for void elements and acknowledged self-closing
    /// foreign elements, which never stay on the stack. `exempt` marks the
    /// html/head/body elements, which ignore the limits.
    ///
    /// Nesting limit: if the element would be deeper than `max_depth`,
    /// counted either on the stack of open elements or as element ancestors
    /// of its insertion parent, it is not created. Its name is remembered so
    /// that its end tag is consumed later and the rest of the document keeps
    /// its structure; its content goes to the deepest open element.
    fn insert_element(
        &mut self,
        tag: Tag,
        ns: Namespace,
        pops_at_once: bool,
        exempt: bool,
    ) -> Option<Idx> {
        let at = self.insertion_place(None);
        if !exempt
            && (self.stack.len() >= self.max_depth || self.element_depth(at.0) >= self.max_depth)
        {
            self.suppressed_total += 1;
            if self.suppressed_total == 1 {
                let off = self.tok.offset();
                self.tok.sink.push(
                    Severity::Limit,
                    "nesting-limit-reached",
                    off,
                    format!(
                        "max_depth={}; <{}> and deeper elements are flattened into their nearest allowed ancestor",
                        self.max_depth, tag.name
                    ),
                );
            }
            if !pops_at_once {
                let anchor = self.stack.len();
                self.suppressed.push((tag.name, anchor));
            }
            return None;
        }
        if ns == Namespace::Html && tag.self_closing && !pops_at_once {
            self.err(
                "non-void-html-element-start-tag-with-trailing-solidus",
                &tag.name,
            );
        }
        let data = NodeData::Element(Element {
            name: tag.name,
            namespace: ns,
            attrs: tag.attrs.into_boxed_slice(),
        });
        let node = self.create_node(data, exempt)?;
        self.place(node, at);
        if !pops_at_once {
            self.push_open(node);
        }
        Some(node)
    }

    fn insert_html(&mut self, tag: Tag) -> Option<Idx> {
        self.insert_element(tag, Namespace::Html, false, false)
    }

    fn insert_void(&mut self, tag: Tag) {
        self.insert_element(tag, Namespace::Html, true, false);
    }

    fn insert_foreign(&mut self, mut tag: Tag, ns: Namespace) -> Option<Idx> {
        match ns {
            Namespace::Svg => {
                if let Some(n) = tags::adjust_svg_tag_name(&tag.name) {
                    tag.name = n.to_string();
                }
                for a in &mut tag.attrs {
                    if let Some(n) = tags::adjust_svg_attr_name(&a.name) {
                        a.name = n.to_string();
                    }
                }
            }
            Namespace::MathMl => {
                for a in &mut tag.attrs {
                    if a.name == "definitionurl" {
                        a.name = "definitionURL".to_string();
                    }
                }
            }
            Namespace::Html => {}
        }
        let self_closing = tag.self_closing;
        self.insert_element(tag, ns, self_closing, false)
    }

    /// "Generic raw text / RCDATA element parsing algorithm".
    fn insert_raw_text(&mut self, tag: Tag, state: State) {
        let created = self.insert_element(tag, Namespace::Html, false, false);
        if created.is_none() {
            // Suppressed by a limit: the tokenizer still treats the content as
            // raw text (it must never become markup), but it is dropped.
            self.discard_text = true;
            if !self.stopped {
                self.suppressed.pop();
            }
        }
        self.tok.set_state(state);
        self.original_mode = self.mode;
        self.mode = Mode::Text;
    }

    // ----- stack helpers ------------------------------------------------------

    fn pop(&mut self) -> Option<Idx> {
        let r = self.stack.pop();
        if let Some(node) = r
            && let Some(e) = self.doc.element_of(node)
        {
            self.index.remove_top(self.stack.len(), e);
        }
        self.after_shrink();
        r
    }

    fn after_shrink(&mut self) {
        let len = self.stack.len();
        while self
            .suppressed
            .last()
            .is_some_and(|(_, anchor)| *anchor > len)
        {
            self.suppressed.pop();
        }
    }

    /// Number of element ancestors of `node`, counting `node` itself when it
    /// is an element (html = 1). Cached per node, so a chain of insertions
    /// costs O(1) each. The adoption agency forgets the depths of the nodes
    /// it moves, and the next query walks up to the nearest valid ancestor.
    fn element_depth(&mut self, node: Idx) -> usize {
        // Shallow trees: a short exact walk, no cache.
        let mut depth = 0;
        let mut cur = Some(node);
        for _ in 0..SHORT_DEPTH_WALK {
            let Some(i) = cur else {
                return depth;
            };
            if self.doc.element_of(i).is_some() {
                depth += 1;
            }
            cur = self.doc.n(i).parent;
        }
        if cur.is_none() {
            return depth;
        }
        // Deep trees: walk up to the nearest ancestor with a valid cached
        // depth, then record the depth of every node on the way.
        let mut path = std::mem::take(&mut self.depth_path);
        path.clear();
        let mut base = 0u32;
        let mut cur = Some(node);
        while let Some(i) = cur {
            if let Some(&(d, stamp)) = self.depth_cache.get(&key(i))
                && stamp == self.depth_epoch
            {
                base = d;
                break;
            }
            path.push(i);
            cur = self.doc.n(i).parent;
        }
        let mut depth = base;
        for &i in path.iter().rev() {
            if self.doc.element_of(i).is_some() {
                depth = depth.saturating_add(1);
            }
            self.depth_cache.insert(key(i), (depth, self.depth_epoch));
        }
        self.depth_path = path;
        depth as usize
    }

    /// The subtree at `root` was moved: forget the cached depths inside it.
    /// A large subtree drops the whole cache instead of being walked.
    fn invalidate_depths_under(&mut self, root: Idx) {
        const BUDGET: usize = 1024;
        let mut visited = 0;
        let mut cur = Some(root);
        while let Some(n) = cur {
            visited += 1;
            if visited > BUDGET {
                self.invalidate_depths();
                return;
            }
            if let Some(entry) = self.depth_cache.get_mut(&key(n)) {
                entry.1 = 0;
            }
            // Pre-order walk of the subtree, never leaving `root`.
            let node = self.doc.n(n);
            cur = if node.first_child.is_some() {
                node.first_child
            } else {
                let mut up = Some(n);
                let mut next = None;
                while let Some(u) = up {
                    if u == root {
                        break;
                    }
                    if let Some(sib) = self.doc.n(u).next_sibling {
                        next = Some(sib);
                        break;
                    }
                    up = self.doc.n(u).parent;
                }
                next
            };
        }
    }

    /// Every cached depth may be stale.
    fn invalidate_depths(&mut self) {
        self.depth_epoch = self.depth_epoch.wrapping_add(1);
        if self.depth_epoch == 0 {
            // After 2^32 reparentings, start over rather than reuse stamps.
            self.depth_cache.clear();
            self.depth_epoch = 1;
        }
    }

    fn pop_until(&mut self, names: &[&str]) {
        while let Some(n) = self.pop() {
            let e = self.el(n);
            if e.namespace == Namespace::Html && names.contains(&e.name.as_str()) {
                break;
            }
        }
    }

    fn remove_from_stack(&mut self, node: Idx) {
        if let Some(p) = self.stack_position(node) {
            self.stack_remove(p);
            self.after_shrink();
        }
    }

    /// "Has an element in scope" for HTML elements with any of `names`.
    fn in_scope_any(&self, names: &[&str], scope: Scope) -> bool {
        let Some(slot) = scope_slot(scope) else {
            // Select scope: the plain walk (the stack top is shallow here).
            for &i in self.stack.iter().rev() {
                let e = self.el(i);
                if e.namespace == Namespace::Html && names.contains(&e.name.as_str()) {
                    return true;
                }
                if tags::is_scope_boundary(scope, e.namespace, &e.name) {
                    return false;
                }
            }
            return false;
        };
        names
            .iter()
            .filter_map(|n| self.index.top(n))
            .max()
            .is_some_and(|pos| self.index.reaches(slot, pos))
    }

    fn in_scope(&self, name: &str, scope: Scope) -> bool {
        self.in_scope_any(&[name], scope)
    }

    fn node_in_scope(&self, node: Idx) -> bool {
        self.stack_position(node)
            .is_some_and(|p| self.index.reaches(0, u32::try_from(p).unwrap_or(u32::MAX)))
    }

    fn generate_implied_end_tags(&mut self, except: Option<&str>) {
        while let Some(c) = self.current() {
            let e = self.el(c);
            if e.namespace == Namespace::Html
                && tags::has_implied_end(&e.name)
                && Some(e.name.as_str()) != except
            {
                self.pop();
            } else {
                break;
            }
        }
    }

    fn generate_implied_end_tags_thoroughly(&mut self) {
        while let Some(c) = self.current() {
            let e = self.el(c);
            if e.namespace == Namespace::Html && tags::has_implied_end_thorough(&e.name) {
                self.pop();
            } else {
                break;
            }
        }
    }

    fn close_p(&mut self) {
        self.generate_implied_end_tags(Some("p"));
        if !self.current_is("p") {
            self.err("end-tag-closes-open-elements", "p");
        }
        self.pop_until(&["p"]);
    }

    fn close_p_if_in_button_scope(&mut self) {
        if self.in_scope("p", Scope::Button) {
            self.close_p();
        }
    }

    fn report_unclosed_at_eof(&mut self) {
        let mut names = Vec::new();
        for &i in &self.stack {
            let e = self.el(i);
            let ok = e.namespace == Namespace::Html
                && matches!(
                    e.name.as_str(),
                    "dd" | "dt"
                        | "li"
                        | "optgroup"
                        | "option"
                        | "p"
                        | "rb"
                        | "rp"
                        | "rt"
                        | "rtc"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                        | "body"
                        | "html"
                );
            if !ok {
                names.push(e.name.clone());
            }
        }
        if !names.is_empty() {
            let detail = names.join(" ");
            self.err("eof-with-open-elements", &detail);
        }
    }

    // ----- active formatting elements ----------------------------------------

    fn push_afe(&mut self, node: Idx, tag: Tag) {
        let mut count = 0;
        let mut earliest = None;
        for (i, entry) in self.afe.iter().enumerate().rev() {
            match entry {
                Afe::Marker => break,
                Afe::Element { tag: t, .. } => {
                    if t.name == tag.name
                        && t.attrs.len() == tag.attrs.len()
                        && t.attrs.iter().all(|a| {
                            tag.attrs
                                .iter()
                                .any(|b| b.name == a.name && b.value == a.value)
                        })
                    {
                        count += 1;
                        earliest = Some(i);
                    }
                }
            }
        }
        if count >= 3
            && let Some(i) = earliest
        {
            self.afe.remove(i);
        }
        self.afe.push(Afe::Element { node, tag });
    }

    fn afe_position(&self, node: Idx) -> Option<usize> {
        self.afe
            .iter()
            .position(|e| matches!(e, Afe::Element { node: n, .. } if *n == node))
    }

    fn clear_afe_to_marker(&mut self) {
        while let Some(e) = self.afe.pop() {
            if matches!(e, Afe::Marker) {
                break;
            }
        }
    }

    fn reconstruct_afe(&mut self) {
        let Some(last) = self.afe.last() else { return };
        match last {
            Afe::Marker => return,
            Afe::Element { node, .. } if self.on_stack(*node) => return,
            _ => {}
        }
        if self.stack.len() >= self.max_depth || self.stopped {
            return;
        }
        let mut i = self.afe.len() - 1;
        while i > 0 {
            match &self.afe[i - 1] {
                Afe::Marker => break,
                Afe::Element { node, .. } if self.on_stack(*node) => break,
                _ => i -= 1,
            }
        }
        for j in i..self.afe.len() {
            let Afe::Element { tag, .. } = &self.afe[j] else {
                continue;
            };
            let mut tag = tag.clone();
            tag.self_closing = false;
            let saved = tag.clone();
            match self.insert_html(tag) {
                Some(new) => {
                    self.afe[j] = Afe::Element {
                        node: new,
                        tag: saved,
                    }
                }
                None => {
                    // A limit stopped reconstruction. A depth suppression
                    // recorded the implicit element; forget it so later end
                    // tags are processed normally.
                    if !self.stopped {
                        self.suppressed.pop();
                    }
                    break;
                }
            }
        }
    }

    /// The adoption agency algorithm. Returns false when the caller must run
    /// the "any other end tag" steps instead.
    fn adoption_agency(&mut self, subject: &str) -> bool {
        if let Some(c) = self.current()
            && self.is_html(c, subject)
            && self.afe_position(c).is_none()
        {
            self.pop();
            return true;
        }
        for _ in 0..8 {
            // formatting element: last in AFE after the last marker with this name
            let mut fe_pos = None;
            for (i, e) in self.afe.iter().enumerate().rev() {
                match e {
                    Afe::Marker => break,
                    Afe::Element { node, .. } if self.is_html(*node, subject) => {
                        fe_pos = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            let Some(fe_afe) = fe_pos else {
                return false;
            };
            let Afe::Element {
                node: fe,
                tag: fe_tag,
            } = self.afe[fe_afe].clone()
            else {
                return false;
            };
            let Some(fe_stack) = self.stack_position(fe) else {
                self.err("misnested-formatting-element", subject);
                self.afe.remove(fe_afe);
                return true;
            };
            if !self.node_in_scope(fe) {
                self.err("misnested-formatting-element", subject);
                return true;
            }
            if self.current() != Some(fe) {
                self.err("misnested-formatting-element", subject);
            }
            let furthest = (fe_stack + 1..self.stack.len()).find(|&i| {
                let e = self.el(self.stack[i]);
                tags::is_special(e.namespace, &e.name)
            });
            let Some(fb_stack) = furthest else {
                while let Some(n) = self.pop() {
                    if n == fe {
                        break;
                    }
                }
                if let Some(p) = self.afe_position(fe) {
                    self.afe.remove(p);
                }
                return true;
            };
            let furthest_block = self.stack[fb_stack];
            let common_ancestor = self.stack[fe_stack - 1];
            let mut bookmark = fe_afe;
            let mut node_index = fb_stack;
            let mut last_node = furthest_block;
            let mut inner = 0;
            loop {
                inner += 1;
                node_index -= 1;
                let mut node = self.stack[node_index];
                if node == fe {
                    break;
                }
                if inner > 3
                    && let Some(p) = self.afe_position(node)
                {
                    self.afe.remove(p);
                    if p < bookmark {
                        bookmark -= 1;
                    }
                }
                let Some(node_afe) = self.afe_position(node) else {
                    self.stack_remove(node_index);
                    continue;
                };
                let Afe::Element { tag, .. } = self.afe[node_afe].clone() else {
                    break;
                };
                let data = NodeData::Element(Element {
                    name: tag.name.clone(),
                    namespace: Namespace::Html,
                    attrs: tag.attrs.clone().into_boxed_slice(),
                });
                let Some(new) = self.create_node(data, false) else {
                    // Node limit: parsing stops; nodes may already have moved.
                    self.invalidate_depths();
                    return true;
                };
                self.afe[node_afe] = Afe::Element { node: new, tag };
                // Same tag name as the entry it replaces, so the stack
                // index is unchanged.
                self.stack[node_index] = new;
                node = new;
                if last_node == furthest_block {
                    bookmark = node_afe + 1;
                }
                self.doc.append(node, last_node);
                last_node = node;
            }
            let at = self.insertion_place(Some(common_ancestor));
            self.place(last_node, at);
            let data = NodeData::Element(Element {
                name: fe_tag.name.clone(),
                namespace: Namespace::Html,
                attrs: fe_tag.attrs.clone().into_boxed_slice(),
            });
            let Some(new) = self.create_node(data, false) else {
                self.invalidate_depths();
                return true;
            };
            self.doc.move_children(furthest_block, new);
            self.doc.append(furthest_block, new);
            // Every node this iteration moved is now inside `last_node`.
            self.invalidate_depths_under(last_node);
            if let Some(p) = self.afe_position(fe) {
                self.afe.remove(p);
                if p < bookmark {
                    bookmark -= 1;
                }
            }
            let bookmark = bookmark.min(self.afe.len());
            self.afe.insert(
                bookmark,
                Afe::Element {
                    node: new,
                    tag: fe_tag,
                },
            );
            self.remove_from_stack(fe);
            let fb_pos = self
                .stack_position(furthest_block)
                .unwrap_or(self.stack.len() - 1);
            self.stack_insert(fb_pos + 1, new);
            self.after_shrink();
        }
        true
    }

    fn any_other_end_tag(&mut self, name: &str) {
        for i in (0..self.stack.len()).rev() {
            let node = self.stack[i];
            let e = self.el(node);
            if e.is_html(name) {
                self.generate_implied_end_tags(Some(name));
                if self.current() != Some(node) {
                    self.err("end-tag-closes-open-elements", name);
                }
                while self.stack.len() > i {
                    self.pop();
                }
                return;
            }
            if tags::is_special(e.namespace, &e.name) {
                self.err("unexpected-end-tag", name);
                return;
            }
        }
    }

    fn reset_insertion_mode(&mut self) {
        for i in (0..self.stack.len()).rev() {
            let last = i == 0;
            let e = self.el(self.stack[i]);
            if e.namespace != Namespace::Html {
                if last {
                    self.mode = Mode::InBody;
                    return;
                }
                continue;
            }
            let m = match e.name.as_str() {
                "select" => Some(Mode::InSelect),
                "td" | "th" if !last => Some(Mode::InCell),
                "tr" => Some(Mode::InRow),
                "tbody" | "thead" | "tfoot" => Some(Mode::InTableBody),
                "caption" => Some(Mode::InCaption),
                "colgroup" => Some(Mode::InColumnGroup),
                "table" => Some(Mode::InTable),
                "template" => Some(Mode::InBody),
                "head" if !last => Some(Mode::InHead),
                "body" => Some(Mode::InBody),
                "html" => Some(if self.head.is_none() {
                    Mode::BeforeHead
                } else {
                    Mode::AfterHead
                }),
                _ => None,
            };
            if let Some(m) = m {
                self.mode = m;
                return;
            }
            if last {
                self.mode = Mode::InBody;
                return;
            }
        }
        self.mode = Mode::InBody;
    }

    fn add_missing_attrs(&mut self, target: Idx, attrs: Vec<Attribute>) {
        if let NodeData::Element(e) = &mut self.doc.n_mut(target).data {
            let mut all = std::mem::take(&mut e.attrs).into_vec();
            for a in attrs {
                if !all.iter().any(|x| x.name == a.name) {
                    all.push(a);
                }
            }
            e.attrs = all.into_boxed_slice();
        }
    }

    // ----- dispatch -----------------------------------------------------------

    fn use_html_rules(&self, token: &Token) -> bool {
        let Some(cur) = self.current() else {
            return true;
        };
        let e = self.el(cur);
        if e.namespace == Namespace::Html || matches!(token, Token::Eof) {
            return true;
        }
        let mathml_text_ip = e.namespace == Namespace::MathMl
            && matches!(e.name.as_str(), "mi" | "mo" | "mn" | "ms" | "mtext");
        match token {
            Token::StartTag(t) => {
                if mathml_text_ip && t.name != "mglyph" && t.name != "malignmark" {
                    return true;
                }
                if e.namespace == Namespace::MathMl && e.name == "annotation-xml" && t.name == "svg"
                {
                    return true;
                }
                self.is_html_integration_point(e)
            }
            Token::Characters(_) => mathml_text_ip || self.is_html_integration_point(e),
            _ => false,
        }
    }

    fn is_html_integration_point(&self, e: &Element) -> bool {
        match e.namespace {
            Namespace::Svg => matches!(e.name.as_str(), "foreignObject" | "desc" | "title"),
            Namespace::MathMl => {
                e.name == "annotation-xml"
                    && e.attr("encoding").is_some_and(|v| {
                        v.eq_ignore_ascii_case("text/html")
                            || v.eq_ignore_ascii_case("application/xhtml+xml")
                    })
            }
            Namespace::Html => false,
        }
    }

    fn dispatch(&mut self, mut token: Token) {
        // Elements suppressed by the nesting limit consume their end tags.
        if let Token::EndTag(t) = &token
            && self.mode != Mode::Text
            && self.suppressed.last().is_some_and(|(n, _)| *n == t.name)
        {
            self.suppressed.pop();
            return;
        }
        #[cfg(debug_assertions)]
        if self.stack.len() <= 32 && self.doc.nodes.len() <= 512 {
            self.check_index();
        }
        let mut force_html = false;
        // Every reprocess either changes the mode or the stack; this bound is
        // a defensive guarantee of termination, never expected to trigger.
        for _ in 0..64 {
            let step = if force_html || self.use_html_rules(&token) {
                self.step(token)
            } else {
                self.foreign(token)
            };
            match step {
                Step::Done => return,
                Step::Again(t) => {
                    token = t;
                    force_html = false;
                }
                Step::Html(t) => {
                    token = t;
                    force_html = true;
                }
            }
        }
        self.err("internal-reprocess-limit", "");
    }

    fn step(&mut self, token: Token) -> Step {
        match self.mode {
            Mode::Initial => self.initial(token),
            Mode::BeforeHtml => self.before_html(token),
            Mode::BeforeHead => self.before_head(token),
            Mode::InHead => self.in_head(token),
            Mode::InHeadNoscript => self.in_head_noscript(token),
            Mode::AfterHead => self.after_head(token),
            Mode::InBody => self.in_body(token),
            Mode::Text => self.text(token),
            Mode::InTable => self.in_table(token),
            Mode::InTableText => self.in_table_text(token),
            Mode::InCaption => self.in_caption(token),
            Mode::InColumnGroup => self.in_column_group(token),
            Mode::InTableBody => self.in_table_body(token),
            Mode::InRow => self.in_row(token),
            Mode::InCell => self.in_cell(token),
            Mode::InSelect => self.in_select(token),
            Mode::AfterBody => self.after_body(token),
            Mode::AfterAfterBody => self.after_after_body(token),
        }
    }

    // ----- insertion modes ----------------------------------------------------

    fn initial(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(s) => {
                let (_, rest) = split_leading_ws(s);
                if rest.is_empty() {
                    Step::Done
                } else {
                    self.missing_doctype();
                    Step::Again(Token::Characters(rest))
                }
            }
            Token::Comment(c) => {
                self.insert_comment(c, Some(Idx::new(0)));
                Step::Done
            }
            Token::Doctype(d) => {
                let mode = doctype_mode(&d);
                let conforming = d.name.as_deref() == Some("html")
                    && d.public_id.is_none()
                    && d.system_id
                        .as_deref()
                        .is_none_or(|s| s == "about:legacy-compat");
                if !conforming {
                    self.err("non-conforming-doctype", d.name.as_deref().unwrap_or(""));
                }
                let data = NodeData::Doctype(Box::new(Doctype {
                    name: d.name.unwrap_or_default(),
                    public_id: d.public_id,
                    system_id: d.system_id,
                }));
                // Exempt from the node limit, like the implied html/head/body:
                // the document mode comes from this node, so the two must
                // never disagree (at most one doctype node is ever created).
                if let Some(node) = self.create_node(data, true) {
                    self.doc.append(Idx::new(0), node);
                }
                self.doc.mode = mode;
                self.mode = Mode::BeforeHtml;
                Step::Done
            }
            other => {
                self.missing_doctype();
                Step::Again(other)
            }
        }
    }

    fn missing_doctype(&mut self) {
        self.err("missing-doctype", "");
        self.doc.mode = QuirksMode::Quirks;
        self.mode = Mode::BeforeHtml;
    }

    fn create_html_element(&mut self, attrs: Vec<Attribute>) {
        let data = NodeData::Element(Element {
            name: "html".into(),
            namespace: Namespace::Html,
            attrs: attrs.into_boxed_slice(),
        });
        if let Some(node) = self.create_node(data, true) {
            self.doc.append(Idx::new(0), node);
            self.push_open(node);
        }
        self.mode = Mode::BeforeHead;
    }

    fn before_html(&mut self, token: Token) -> Step {
        match token {
            Token::Doctype(_) => {
                self.err("unexpected-doctype", "");
                Step::Done
            }
            Token::Comment(c) => {
                self.insert_comment(c, Some(Idx::new(0)));
                Step::Done
            }
            Token::Characters(s) => {
                let (_, rest) = split_leading_ws(s);
                if rest.is_empty() {
                    return Step::Done;
                }
                self.create_html_element(Vec::new());
                Step::Again(Token::Characters(rest))
            }
            Token::StartTag(t) if t.name == "html" => {
                self.create_html_element(t.attrs);
                Step::Done
            }
            Token::EndTag(t) if !matches!(t.name.as_str(), "head" | "body" | "html" | "br") => {
                self.err("unexpected-end-tag", &t.name);
                Step::Done
            }
            other => {
                self.create_html_element(Vec::new());
                Step::Again(other)
            }
        }
    }

    fn insert_head(&mut self, tag: Tag) {
        self.head = self.insert_element(tag, Namespace::Html, false, true);
        self.mode = Mode::InHead;
    }

    fn before_head(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(s) => {
                let (_, rest) = split_leading_ws(s);
                if rest.is_empty() {
                    return Step::Done;
                }
                self.insert_head(tag_named("head"));
                Step::Again(Token::Characters(rest))
            }
            Token::Comment(c) => {
                self.insert_comment(c, None);
                Step::Done
            }
            Token::Doctype(_) => {
                self.err("unexpected-doctype", "");
                Step::Done
            }
            Token::StartTag(t) if t.name == "html" => self.in_body(Token::StartTag(t)),
            Token::StartTag(t) if t.name == "head" => {
                self.insert_head(t);
                Step::Done
            }
            Token::EndTag(t) if !matches!(t.name.as_str(), "head" | "body" | "html" | "br") => {
                self.err("unexpected-end-tag", &t.name);
                Step::Done
            }
            other => {
                self.insert_head(tag_named("head"));
                Step::Again(other)
            }
        }
    }

    fn in_head(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(s) => {
                let (ws, rest) = split_leading_ws(s);
                self.insert_text(&ws);
                if rest.is_empty() {
                    return Step::Done;
                }
                self.pop();
                self.mode = Mode::AfterHead;
                Step::Again(Token::Characters(rest))
            }
            Token::Comment(c) => {
                self.insert_comment(c, None);
                Step::Done
            }
            Token::Doctype(_) => {
                self.err("unexpected-doctype", "");
                Step::Done
            }
            Token::StartTag(t) => match t.name.as_str() {
                "html" => self.in_body(Token::StartTag(t)),
                "base" | "basefont" | "bgsound" | "link" | "meta" => {
                    self.insert_void(t);
                    Step::Done
                }
                "title" => {
                    self.insert_raw_text(t, State::Rcdata);
                    Step::Done
                }
                "noscript" => {
                    // Scripting is disabled in Dexter: parse the content.
                    if self.insert_html(t).is_some() {
                        self.mode = Mode::InHeadNoscript;
                    }
                    Step::Done
                }
                "noframes" | "style" => {
                    self.insert_raw_text(t, State::Rawtext);
                    Step::Done
                }
                "script" => {
                    // Inert: stored as text, never executed.
                    self.insert_raw_text(t, State::ScriptData);
                    Step::Done
                }
                "template" => {
                    if !self.template_reported {
                        self.template_reported = true;
                        let off = self.tok.offset();
                        self.tok.sink.push(
                            Severity::Unsupported,
                            "template-contents-inline",
                            off,
                            "template content is kept as ordinary children parsed with in-body rules",
                        );
                    }
                    if self.insert_html(t).is_some() {
                        self.afe.push(Afe::Marker);
                        self.mode = Mode::InBody;
                    }
                    Step::Done
                }
                "head" => {
                    self.err("unexpected-start-tag", "head");
                    Step::Done
                }
                _ => {
                    self.pop();
                    self.mode = Mode::AfterHead;
                    Step::Again(Token::StartTag(t))
                }
            },
            Token::EndTag(t) => match t.name.as_str() {
                "head" => {
                    self.pop();
                    self.mode = Mode::AfterHead;
                    Step::Done
                }
                "template" => {
                    if !self.has_template_on_stack() {
                        self.err("unexpected-end-tag", "template");
                        return Step::Done;
                    }
                    self.generate_implied_end_tags_thoroughly();
                    if !self.current_is("template") {
                        self.err("end-tag-closes-open-elements", "template");
                    }
                    self.pop_until(&["template"]);
                    self.clear_afe_to_marker();
                    self.reset_insertion_mode();
                    Step::Done
                }
                "body" | "html" | "br" => {
                    self.pop();
                    self.mode = Mode::AfterHead;
                    Step::Again(Token::EndTag(t))
                }
                _ => {
                    self.err("unexpected-end-tag", &t.name);
                    Step::Done
                }
            },
            Token::Eof => {
                self.pop();
                self.mode = Mode::AfterHead;
                Step::Again(Token::Eof)
            }
        }
    }

    fn in_head_noscript(&mut self, token: Token) -> Step {
        match token {
            Token::Doctype(_) => {
                self.err("unexpected-doctype", "");
                Step::Done
            }
            Token::StartTag(t) if t.name == "html" => self.in_body(Token::StartTag(t)),
            Token::EndTag(t) if t.name == "noscript" => {
                self.pop();
                self.mode = Mode::InHead;
                Step::Done
            }
            Token::Characters(s) => {
                let (ws, rest) = split_leading_ws(s);
                self.insert_text(&ws);
                if rest.is_empty() {
                    return Step::Done;
                }
                self.err("unexpected-text", "in head noscript");
                self.pop();
                self.mode = Mode::InHead;
                Step::Again(Token::Characters(rest))
            }
            Token::Comment(c) => self.in_head(Token::Comment(c)),
            Token::StartTag(t)
                if matches!(
                    t.name.as_str(),
                    "basefont" | "bgsound" | "link" | "meta" | "noframes" | "style"
                ) =>
            {
                self.in_head(Token::StartTag(t))
            }
            Token::StartTag(t) if matches!(t.name.as_str(), "head" | "noscript") => {
                self.err("unexpected-start-tag", &t.name);
                Step::Done
            }
            Token::EndTag(t) if t.name != "br" => {
                self.err("unexpected-end-tag", &t.name);
                Step::Done
            }
            other => {
                if let Token::StartTag(t) | Token::EndTag(t) = &other {
                    self.err("unexpected-start-tag", &t.name);
                }
                self.pop();
                self.mode = Mode::InHead;
                Step::Again(other)
            }
        }
    }

    fn insert_body(&mut self, tag: Tag) {
        self.insert_element(tag, Namespace::Html, false, true);
        self.mode = Mode::InBody;
    }

    fn after_head(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(s) => {
                let (ws, rest) = split_leading_ws(s);
                self.insert_text(&ws);
                if rest.is_empty() {
                    return Step::Done;
                }
                self.insert_body(tag_named("body"));
                Step::Again(Token::Characters(rest))
            }
            Token::Comment(c) => {
                self.insert_comment(c, None);
                Step::Done
            }
            Token::Doctype(_) => {
                self.err("unexpected-doctype", "");
                Step::Done
            }
            Token::StartTag(t) => match t.name.as_str() {
                "html" => self.in_body(Token::StartTag(t)),
                "body" => {
                    self.insert_body(t);
                    Step::Done
                }
                "frameset" => {
                    self.frameset_unsupported();
                    Step::Done
                }
                "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script"
                | "style" | "template" | "title" => {
                    self.err("unexpected-start-tag", &t.name);
                    let Some(head) = self.head else {
                        return self.in_head(Token::StartTag(t));
                    };
                    self.push_open(head);
                    let r = self.in_head(Token::StartTag(t));
                    self.remove_from_stack(head);
                    r
                }
                "head" => {
                    self.err("unexpected-start-tag", "head");
                    Step::Done
                }
                _ => {
                    self.insert_body(tag_named("body"));
                    Step::Again(Token::StartTag(t))
                }
            },
            Token::EndTag(t) => match t.name.as_str() {
                "template" => self.in_head(Token::EndTag(t)),
                "body" | "html" | "br" => {
                    self.insert_body(tag_named("body"));
                    Step::Again(Token::EndTag(t))
                }
                _ => {
                    self.err("unexpected-end-tag", &t.name);
                    Step::Done
                }
            },
            Token::Eof => {
                self.insert_body(tag_named("body"));
                Step::Again(Token::Eof)
            }
        }
    }

    fn frameset_unsupported(&mut self) {
        let off = self.tok.offset();
        self.tok.sink.push(
            Severity::Unsupported,
            "frameset-unsupported",
            off,
            "<frameset> is ignored",
        );
    }

    fn in_body(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(mut s) => {
                if self.ignore_lf {
                    self.ignore_lf = false;
                    if s.starts_with('\n') {
                        s.remove(0);
                    }
                }
                if s.contains('\0') {
                    s.retain(|c| c != '\0');
                }
                if !s.is_empty() {
                    self.reconstruct_afe();
                    self.insert_text(&s);
                }
                Step::Done
            }
            Token::Comment(c) => {
                self.insert_comment(c, None);
                Step::Done
            }
            Token::Doctype(_) => {
                self.err("unexpected-doctype", "");
                Step::Done
            }
            Token::StartTag(t) => self.in_body_start(t),
            Token::EndTag(t) => self.in_body_end(t),
            Token::Eof => {
                // "in template" EOF rule (template content uses in-body rules):
                // close the template and reprocess so the document still gets
                // its body.
                if self.has_template_on_stack() {
                    self.err("eof-in-template", "");
                    self.pop_until(&["template"]);
                    self.clear_afe_to_marker();
                    self.reset_insertion_mode();
                    return Step::Again(Token::Eof);
                }
                self.report_unclosed_at_eof();
                Step::Done
            }
        }
    }

    fn in_body_start(&mut self, mut t: Tag) -> Step {
        self.ignore_lf = false;
        let name = t.name.clone();
        match name.as_str() {
            "html" => {
                self.err("unexpected-start-tag", "html");
                if !self.has_template_on_stack()
                    && let Some(&html) = self.stack.first()
                {
                    self.add_missing_attrs(html, t.attrs);
                }
            }
            "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style"
            | "template" | "title" => return self.in_head(Token::StartTag(t)),
            "body" => {
                self.err("unexpected-start-tag", "body");
                if self.stack.len() > 1
                    && self.is_html(self.stack[1], "body")
                    && !self.has_template_on_stack()
                {
                    let body = self.stack[1];
                    self.add_missing_attrs(body, t.attrs);
                }
            }
            "frameset" => {
                self.err("unexpected-start-tag", "frameset");
                self.frameset_unsupported();
            }
            "address" | "article" | "aside" | "blockquote" | "center" | "details" | "dialog"
            | "dir" | "div" | "dl" | "fieldset" | "figcaption" | "figure" | "footer" | "header"
            | "hgroup" | "main" | "menu" | "nav" | "ol" | "p" | "search" | "section"
            | "summary" | "ul" => {
                self.close_p_if_in_button_scope();
                self.insert_html(t);
            }
            n if is_h(n) => {
                self.close_p_if_in_button_scope();
                if self.current().is_some_and(|c| {
                    let e = self.el(c);
                    e.namespace == Namespace::Html && is_h(&e.name)
                }) {
                    self.err("unexpected-start-tag", n);
                    self.pop();
                }
                self.insert_html(t);
            }
            "pre" | "listing" => {
                self.close_p_if_in_button_scope();
                self.insert_html(t);
                self.ignore_lf = true;
            }
            "form" => {
                let template = self.has_template_on_stack();
                if self.form.is_some() && !template {
                    self.err("unexpected-start-tag", "form");
                } else {
                    self.close_p_if_in_button_scope();
                    let node = self.insert_html(t);
                    if !template {
                        self.form = node;
                    }
                }
            }
            "li" | "dd" | "dt" => {
                let targets: &[&str] = if name == "li" { &["li"] } else { &["dd", "dt"] };
                for i in (0..self.stack.len()).rev() {
                    let e = self.el(self.stack[i]);
                    if e.namespace == Namespace::Html && targets.contains(&e.name.as_str()) {
                        let n = e.name.clone();
                        self.generate_implied_end_tags(Some(&n));
                        if !self.current_is(&n) {
                            self.err("end-tag-closes-open-elements", &n);
                        }
                        self.pop_until(&[n.as_str()]);
                        break;
                    }
                    if tags::is_special(e.namespace, &e.name)
                        && !(e.namespace == Namespace::Html
                            && matches!(e.name.as_str(), "address" | "div" | "p"))
                    {
                        break;
                    }
                }
                self.close_p_if_in_button_scope();
                self.insert_html(t);
            }
            "plaintext" => {
                self.close_p_if_in_button_scope();
                self.insert_html(t);
                self.tok.set_state(State::Plaintext);
            }
            "button" => {
                if self.in_scope("button", Scope::Default) {
                    self.err("unexpected-start-tag", "button");
                    self.generate_implied_end_tags(None);
                    self.pop_until(&["button"]);
                }
                self.reconstruct_afe();
                self.insert_html(t);
            }
            "a" => {
                let mut existing = None;
                for e in self.afe.iter().rev() {
                    match e {
                        Afe::Marker => break,
                        Afe::Element { node, .. } if self.is_html(*node, "a") => {
                            existing = Some(*node);
                            break;
                        }
                        _ => {}
                    }
                }
                if let Some(old) = existing {
                    self.err("unexpected-start-tag", "a");
                    if !self.adoption_agency("a") {
                        self.any_other_end_tag("a");
                    }
                    if let Some(p) = self.afe_position(old) {
                        self.afe.remove(p);
                    }
                    self.remove_from_stack(old);
                }
                self.reconstruct_afe();
                let saved = Tag {
                    self_closing: false,
                    ..t.clone()
                };
                if let Some(node) = self.insert_html(t) {
                    self.push_afe(node, saved);
                }
            }
            "b" | "big" | "code" | "em" | "font" | "i" | "s" | "small" | "strike" | "strong"
            | "tt" | "u" | "nobr" => {
                self.reconstruct_afe();
                if name == "nobr" && self.in_scope("nobr", Scope::Default) {
                    self.err("unexpected-start-tag", "nobr");
                    if !self.adoption_agency("nobr") {
                        self.any_other_end_tag("nobr");
                    }
                    self.reconstruct_afe();
                }
                let saved = Tag {
                    self_closing: false,
                    ..t.clone()
                };
                if let Some(node) = self.insert_html(t) {
                    self.push_afe(node, saved);
                }
            }
            "applet" | "marquee" | "object" => {
                self.reconstruct_afe();
                if self.insert_html(t).is_some() {
                    self.afe.push(Afe::Marker);
                }
            }
            "table" => {
                if self.doc.mode != QuirksMode::Quirks {
                    self.close_p_if_in_button_scope();
                }
                if self.insert_html(t).is_some() {
                    self.mode = Mode::InTable;
                }
            }
            "area" | "br" | "embed" | "img" | "keygen" | "wbr" | "input" => {
                self.reconstruct_afe();
                self.insert_void(t);
            }
            "param" | "source" | "track" => self.insert_void(t),
            "hr" => {
                self.close_p_if_in_button_scope();
                self.insert_void(t);
            }
            "image" => {
                self.err("unexpected-start-tag", "image");
                t.name = "img".into();
                return Step::Again(Token::StartTag(t));
            }
            "textarea" => {
                self.insert_raw_text(t, State::Rcdata);
                self.ignore_lf = true;
            }
            "xmp" => {
                self.close_p_if_in_button_scope();
                self.reconstruct_afe();
                self.insert_raw_text(t, State::Rawtext);
            }
            "iframe" | "noembed" => self.insert_raw_text(t, State::Rawtext),
            "select" => {
                self.reconstruct_afe();
                if self.insert_html(t).is_some() {
                    self.mode = Mode::InSelect;
                }
            }
            "optgroup" | "option" => {
                if self.current_is("option") {
                    self.pop();
                }
                self.reconstruct_afe();
                self.insert_html(t);
            }
            "rb" | "rtc" => {
                if self.in_scope("ruby", Scope::Default) {
                    self.generate_implied_end_tags(None);
                }
                self.insert_html(t);
            }
            "rp" | "rt" => {
                if self.in_scope("ruby", Scope::Default) {
                    self.generate_implied_end_tags(Some("rtc"));
                }
                self.insert_html(t);
            }
            "math" => {
                self.reconstruct_afe();
                self.insert_foreign(t, Namespace::MathMl);
            }
            "svg" => {
                self.reconstruct_afe();
                self.insert_foreign(t, Namespace::Svg);
            }
            "caption" | "col" | "colgroup" | "frame" | "head" | "tbody" | "td" | "tfoot" | "th"
            | "thead" | "tr" => {
                self.err("unexpected-start-tag", &name);
            }
            _ => {
                self.reconstruct_afe();
                self.insert_html(t);
            }
        }
        Step::Done
    }

    fn in_body_end(&mut self, t: Tag) -> Step {
        let name = t.name.as_str();
        match name {
            "template" => return self.in_head(Token::EndTag(t)),
            "body" | "html" => {
                if !self.in_scope("body", Scope::Default) {
                    self.err("unexpected-end-tag", name);
                    return Step::Done;
                }
                self.report_unclosed_at_eof_like(name);
                self.mode = Mode::AfterBody;
                if name == "html" {
                    return Step::Again(Token::EndTag(t));
                }
            }
            "address" | "article" | "aside" | "blockquote" | "button" | "center" | "details"
            | "dialog" | "dir" | "div" | "dl" | "fieldset" | "figcaption" | "figure" | "footer"
            | "header" | "hgroup" | "listing" | "main" | "menu" | "nav" | "ol" | "pre"
            | "search" | "section" | "summary" | "ul" => {
                if !self.in_scope(name, Scope::Default) {
                    self.err("unexpected-end-tag", name);
                    return Step::Done;
                }
                self.generate_implied_end_tags(None);
                if !self.current_is(name) {
                    self.err("end-tag-closes-open-elements", name);
                }
                self.pop_until(&[name]);
            }
            "form" => {
                if self.has_template_on_stack() {
                    if !self.in_scope("form", Scope::Default) {
                        self.err("unexpected-end-tag", "form");
                        return Step::Done;
                    }
                    self.generate_implied_end_tags(None);
                    if !self.current_is("form") {
                        self.err("end-tag-closes-open-elements", "form");
                    }
                    self.pop_until(&["form"]);
                } else {
                    let node = self.form.take();
                    match node {
                        Some(n) if self.node_in_scope(n) => {
                            self.generate_implied_end_tags(None);
                            if self.current() != Some(n) {
                                self.err("end-tag-closes-open-elements", "form");
                            }
                            self.remove_from_stack(n);
                        }
                        _ => {
                            self.err("unexpected-end-tag", "form");
                        }
                    }
                }
            }
            "p" => {
                if !self.in_scope("p", Scope::Button) {
                    self.err("unexpected-end-tag", "p");
                    self.insert_html(tag_named("p"));
                }
                if self.in_scope("p", Scope::Button) {
                    self.close_p();
                }
            }
            "li" => {
                if !self.in_scope("li", Scope::ListItem) {
                    self.err("unexpected-end-tag", "li");
                    return Step::Done;
                }
                self.generate_implied_end_tags(Some("li"));
                if !self.current_is("li") {
                    self.err("end-tag-closes-open-elements", "li");
                }
                self.pop_until(&["li"]);
            }
            "dd" | "dt" => {
                if !self.in_scope(name, Scope::Default) {
                    self.err("unexpected-end-tag", name);
                    return Step::Done;
                }
                self.generate_implied_end_tags(Some(name));
                if !self.current_is(name) {
                    self.err("end-tag-closes-open-elements", name);
                }
                self.pop_until(&[name]);
            }
            n if is_h(n) => {
                if !self.in_scope_any(&["h1", "h2", "h3", "h4", "h5", "h6"], Scope::Default) {
                    self.err("unexpected-end-tag", n);
                    return Step::Done;
                }
                self.generate_implied_end_tags(None);
                if !self.current_is(n) {
                    self.err("end-tag-closes-open-elements", n);
                }
                self.pop_until(&["h1", "h2", "h3", "h4", "h5", "h6"]);
            }
            n if tags::is_formatting(n) => {
                if !self.adoption_agency(n) {
                    self.any_other_end_tag(n);
                }
            }
            "applet" | "marquee" | "object" => {
                if !self.in_scope(name, Scope::Default) {
                    self.err("unexpected-end-tag", name);
                    return Step::Done;
                }
                self.generate_implied_end_tags(None);
                if !self.current_is(name) {
                    self.err("end-tag-closes-open-elements", name);
                }
                self.pop_until(&[name]);
                self.clear_afe_to_marker();
            }
            "br" => {
                self.err("unexpected-end-tag", "br");
                return Step::Again(Token::StartTag(tag_named("br")));
            }
            _ => {
                let n = t.name.clone();
                self.any_other_end_tag(&n);
            }
        }
        Step::Done
    }

    fn report_unclosed_at_eof_like(&mut self, _name: &str) {
        // Same rule as EOF: report elements that may not stay open.
        self.report_unclosed_at_eof();
    }

    fn text(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(mut s) => {
                if self.ignore_lf {
                    self.ignore_lf = false;
                    if s.starts_with('\n') {
                        s.remove(0);
                    }
                }
                self.insert_text(&s);
                Step::Done
            }
            Token::Eof => {
                let name = self
                    .current()
                    .map(|c| self.el(c).name.clone())
                    .unwrap_or_default();
                self.err("eof-in-element-text", &name);
                self.end_text();
                Step::Again(Token::Eof)
            }
            Token::EndTag(_) => {
                self.end_text();
                Step::Done
            }
            other => {
                self.end_text();
                Step::Again(other)
            }
        }
    }

    fn end_text(&mut self) {
        self.ignore_lf = false;
        if self.discard_text {
            self.discard_text = false;
        } else {
            self.pop();
        }
        self.mode = self.original_mode;
    }

    // ----- tables ---------------------------------------------------------

    fn clear_stack_to(&mut self, names: &[&str]) {
        while let Some(c) = self.current() {
            let e = self.el(c);
            if e.namespace == Namespace::Html
                && (names.contains(&e.name.as_str()) || e.name == "html" || e.name == "template")
            {
                break;
            }
            self.pop();
        }
    }

    fn in_table(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(s)
                if self.current_is_any(&["table", "tbody", "template", "tfoot", "thead", "tr"]) =>
            {
                self.table_text.clear();
                self.table_text_non_ws = false;
                self.original_mode = self.mode;
                self.mode = Mode::InTableText;
                Step::Again(Token::Characters(s))
            }
            Token::Comment(c) => {
                self.insert_comment(c, None);
                Step::Done
            }
            Token::Doctype(_) => {
                self.err("unexpected-doctype", "");
                Step::Done
            }
            Token::StartTag(t) => match t.name.as_str() {
                "caption" => {
                    self.clear_stack_to(&["table"]);
                    self.afe.push(Afe::Marker);
                    if self.insert_html(t).is_some() {
                        self.mode = Mode::InCaption;
                    } else {
                        self.afe.pop();
                    }
                    Step::Done
                }
                "colgroup" => {
                    self.clear_stack_to(&["table"]);
                    if self.insert_html(t).is_some() {
                        self.mode = Mode::InColumnGroup;
                    }
                    Step::Done
                }
                "col" => {
                    self.clear_stack_to(&["table"]);
                    if self.insert_html(tag_named("colgroup")).is_none() {
                        return Step::Done;
                    }
                    self.mode = Mode::InColumnGroup;
                    Step::Again(Token::StartTag(t))
                }
                "tbody" | "tfoot" | "thead" => {
                    self.clear_stack_to(&["table"]);
                    if self.insert_html(t).is_some() {
                        self.mode = Mode::InTableBody;
                    }
                    Step::Done
                }
                "td" | "th" | "tr" => {
                    self.clear_stack_to(&["table"]);
                    if self.insert_html(tag_named("tbody")).is_none() {
                        return Step::Done;
                    }
                    self.mode = Mode::InTableBody;
                    Step::Again(Token::StartTag(t))
                }
                "table" => {
                    self.err("unexpected-start-tag", "table");
                    if !self.in_scope("table", Scope::Table) {
                        return Step::Done;
                    }
                    self.pop_until(&["table"]);
                    self.reset_insertion_mode();
                    Step::Again(Token::StartTag(t))
                }
                "style" | "script" | "template" => self.in_head(Token::StartTag(t)),
                "input"
                    if t.attr("type")
                        .is_some_and(|v| v.eq_ignore_ascii_case("hidden")) =>
                {
                    self.err("unexpected-start-tag", "input");
                    self.insert_void(t);
                    Step::Done
                }
                "form" => {
                    self.err("unexpected-start-tag", "form");
                    if self.has_template_on_stack() || self.form.is_some() {
                        return Step::Done;
                    }
                    let node = self.insert_html(t);
                    self.form = node;
                    if node.is_some() {
                        self.pop();
                    }
                    Step::Done
                }
                _ => self.in_table_anything_else(Token::StartTag(t)),
            },
            Token::EndTag(t) => match t.name.as_str() {
                "table" => {
                    if !self.in_scope("table", Scope::Table) {
                        self.err("unexpected-end-tag", "table");
                        return Step::Done;
                    }
                    self.pop_until(&["table"]);
                    self.reset_insertion_mode();
                    Step::Done
                }
                "body" | "caption" | "col" | "colgroup" | "html" | "tbody" | "td" | "tfoot"
                | "th" | "thead" | "tr" => {
                    self.err("unexpected-end-tag", &t.name);
                    Step::Done
                }
                "template" => self.in_head(Token::EndTag(t)),
                _ => self.in_table_anything_else(Token::EndTag(t)),
            },
            Token::Eof => self.in_body(Token::Eof),
            other => self.in_table_anything_else(other),
        }
    }

    fn in_table_anything_else(&mut self, token: Token) -> Step {
        if let Token::StartTag(t) | Token::EndTag(t) = &token {
            self.err("foster-parented", &t.name);
        }
        self.foster = true;
        let r = self.in_body(token);
        self.foster = false;
        r
    }

    fn in_table_text(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(s) => {
                for c in s.chars() {
                    if c == '\0' {
                        self.err("unexpected-null-character", "");
                        continue;
                    }
                    if !is_html_ws(c) {
                        self.table_text_non_ws = true;
                    }
                    self.table_text.push(c);
                }
                Step::Done
            }
            other => {
                let text = std::mem::take(&mut self.table_text);
                if self.table_text_non_ws {
                    self.err("unexpected-text", "in table");
                    self.foster = true;
                    self.in_body(Token::Characters(text));
                    self.foster = false;
                } else {
                    self.insert_text(&text);
                }
                self.table_text_non_ws = false;
                self.mode = self.original_mode;
                Step::Again(other)
            }
        }
    }

    fn close_caption(&mut self) -> bool {
        if !self.in_scope("caption", Scope::Table) {
            self.err("unexpected-end-tag", "caption");
            return false;
        }
        self.generate_implied_end_tags(None);
        if !self.current_is("caption") {
            self.err("end-tag-closes-open-elements", "caption");
        }
        self.pop_until(&["caption"]);
        self.clear_afe_to_marker();
        self.mode = Mode::InTable;
        true
    }

    fn in_caption(&mut self, token: Token) -> Step {
        match token {
            Token::EndTag(t) if t.name == "caption" => {
                self.close_caption();
                Step::Done
            }
            Token::StartTag(t)
                if matches!(
                    t.name.as_str(),
                    "caption"
                        | "col"
                        | "colgroup"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) =>
            {
                if self.close_caption() {
                    Step::Again(Token::StartTag(t))
                } else {
                    Step::Done
                }
            }
            Token::EndTag(t) if t.name == "table" => {
                if self.close_caption() {
                    Step::Again(Token::EndTag(t))
                } else {
                    Step::Done
                }
            }
            Token::EndTag(t)
                if matches!(
                    t.name.as_str(),
                    "body"
                        | "col"
                        | "colgroup"
                        | "html"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) =>
            {
                self.err("unexpected-end-tag", &t.name);
                Step::Done
            }
            other => self.in_body(other),
        }
    }

    fn in_column_group(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(s) => {
                let (ws, rest) = split_leading_ws(s);
                self.insert_text(&ws);
                if rest.is_empty() {
                    return Step::Done;
                }
                self.column_group_anything_else(Token::Characters(rest))
            }
            Token::Comment(c) => {
                self.insert_comment(c, None);
                Step::Done
            }
            Token::Doctype(_) => {
                self.err("unexpected-doctype", "");
                Step::Done
            }
            Token::StartTag(t) if t.name == "html" => self.in_body(Token::StartTag(t)),
            Token::StartTag(t) if t.name == "col" => {
                self.insert_void(t);
                Step::Done
            }
            Token::EndTag(t) if t.name == "colgroup" => {
                if !self.current_is("colgroup") {
                    self.err("unexpected-end-tag", "colgroup");
                    return Step::Done;
                }
                self.pop();
                self.mode = Mode::InTable;
                Step::Done
            }
            Token::EndTag(t) if t.name == "col" => {
                self.err("unexpected-end-tag", "col");
                Step::Done
            }
            Token::StartTag(t) if t.name == "template" => self.in_head(Token::StartTag(t)),
            Token::EndTag(t) if t.name == "template" => self.in_head(Token::EndTag(t)),
            Token::Eof => self.in_body(Token::Eof),
            other => self.column_group_anything_else(other),
        }
    }

    fn column_group_anything_else(&mut self, token: Token) -> Step {
        if !self.current_is("colgroup") {
            self.err("unexpected-token-in-column-group", "");
            return Step::Done;
        }
        self.pop();
        self.mode = Mode::InTable;
        Step::Again(token)
    }

    fn in_table_body(&mut self, token: Token) -> Step {
        match token {
            Token::StartTag(t) if t.name == "tr" => {
                self.clear_stack_to(&["tbody", "tfoot", "thead"]);
                if self.insert_html(t).is_some() {
                    self.mode = Mode::InRow;
                }
                Step::Done
            }
            Token::StartTag(t) if matches!(t.name.as_str(), "th" | "td") => {
                self.err("unexpected-start-tag", &t.name);
                self.clear_stack_to(&["tbody", "tfoot", "thead"]);
                if self.insert_html(tag_named("tr")).is_none() {
                    return Step::Done;
                }
                self.mode = Mode::InRow;
                Step::Again(Token::StartTag(t))
            }
            Token::EndTag(t) if matches!(t.name.as_str(), "tbody" | "tfoot" | "thead") => {
                if !self.in_scope(&t.name, Scope::Table) {
                    self.err("unexpected-end-tag", &t.name);
                    return Step::Done;
                }
                self.clear_stack_to(&["tbody", "tfoot", "thead"]);
                self.pop();
                self.mode = Mode::InTable;
                Step::Done
            }
            Token::StartTag(Tag { ref name, .. })
                if matches!(
                    name.as_str(),
                    "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead"
                ) =>
            {
                self.leave_table_body(token)
            }
            Token::EndTag(Tag { ref name, .. }) if name == "table" => self.leave_table_body(token),
            Token::EndTag(t)
                if matches!(
                    t.name.as_str(),
                    "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" | "tr"
                ) =>
            {
                self.err("unexpected-end-tag", &t.name);
                Step::Done
            }
            other => self.in_table(other),
        }
    }

    fn leave_table_body(&mut self, token: Token) -> Step {
        if !self.in_scope_any(&["tbody", "thead", "tfoot"], Scope::Table) {
            self.err("unexpected-token-in-table-body", "");
            return Step::Done;
        }
        self.clear_stack_to(&["tbody", "tfoot", "thead"]);
        self.pop();
        self.mode = Mode::InTable;
        Step::Again(token)
    }

    fn close_row(&mut self) -> bool {
        if !self.in_scope("tr", Scope::Table) {
            self.err("unexpected-end-tag", "tr");
            return false;
        }
        self.clear_stack_to(&["tr"]);
        self.pop();
        self.mode = Mode::InTableBody;
        true
    }

    fn in_row(&mut self, token: Token) -> Step {
        match token {
            Token::StartTag(t) if matches!(t.name.as_str(), "th" | "td") => {
                self.clear_stack_to(&["tr"]);
                if self.insert_html(t).is_some() {
                    self.mode = Mode::InCell;
                    self.afe.push(Afe::Marker);
                }
                Step::Done
            }
            Token::EndTag(t) if t.name == "tr" => {
                self.close_row();
                Step::Done
            }
            Token::StartTag(Tag { ref name, .. })
                if matches!(
                    name.as_str(),
                    "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr"
                ) =>
            {
                if self.close_row() {
                    Step::Again(token)
                } else {
                    Step::Done
                }
            }
            Token::EndTag(Tag { ref name, .. }) if name == "table" => {
                if self.close_row() {
                    Step::Again(token)
                } else {
                    Step::Done
                }
            }
            Token::EndTag(t) if matches!(t.name.as_str(), "tbody" | "tfoot" | "thead") => {
                if !self.in_scope(&t.name, Scope::Table) {
                    self.err("unexpected-end-tag", &t.name);
                    return Step::Done;
                }
                if !self.close_row() {
                    return Step::Done;
                }
                Step::Again(Token::EndTag(t))
            }
            Token::EndTag(t)
                if matches!(
                    t.name.as_str(),
                    "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th"
                ) =>
            {
                self.err("unexpected-end-tag", &t.name);
                Step::Done
            }
            other => self.in_table(other),
        }
    }

    fn close_cell(&mut self) {
        self.generate_implied_end_tags(None);
        if !self.current_is_any(&["td", "th"]) {
            self.err("end-tag-closes-open-elements", "td");
        }
        self.pop_until(&["td", "th"]);
        self.clear_afe_to_marker();
        self.mode = Mode::InRow;
    }

    fn in_cell(&mut self, token: Token) -> Step {
        match token {
            Token::EndTag(t) if matches!(t.name.as_str(), "td" | "th") => {
                if !self.in_scope(&t.name, Scope::Table) {
                    self.err("unexpected-end-tag", &t.name);
                    return Step::Done;
                }
                self.generate_implied_end_tags(None);
                if !self.current_is(&t.name) {
                    self.err("end-tag-closes-open-elements", &t.name);
                }
                self.pop_until(&[t.name.as_str()]);
                self.clear_afe_to_marker();
                self.mode = Mode::InRow;
                Step::Done
            }
            Token::StartTag(Tag { ref name, .. })
                if matches!(
                    name.as_str(),
                    "caption"
                        | "col"
                        | "colgroup"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) =>
            {
                if !self.in_scope("td", Scope::Table) && !self.in_scope("th", Scope::Table) {
                    self.err("unexpected-start-tag", name);
                    return Step::Done;
                }
                self.close_cell();
                Step::Again(token)
            }
            Token::EndTag(t)
                if matches!(
                    t.name.as_str(),
                    "body" | "caption" | "col" | "colgroup" | "html"
                ) =>
            {
                self.err("unexpected-end-tag", &t.name);
                Step::Done
            }
            Token::EndTag(t)
                if matches!(
                    t.name.as_str(),
                    "table" | "tbody" | "tfoot" | "thead" | "tr"
                ) =>
            {
                if !self.in_scope(&t.name, Scope::Table) {
                    self.err("unexpected-end-tag", &t.name);
                    return Step::Done;
                }
                self.close_cell();
                Step::Again(Token::EndTag(t))
            }
            other => self.in_body(other),
        }
    }

    fn in_select(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(mut s) => {
                s.retain(|c| c != '\0');
                self.insert_text(&s);
                Step::Done
            }
            Token::Comment(c) => {
                self.insert_comment(c, None);
                Step::Done
            }
            Token::Doctype(_) => {
                self.err("unexpected-doctype", "");
                Step::Done
            }
            Token::StartTag(t) => match t.name.as_str() {
                "html" => self.in_body(Token::StartTag(t)),
                "option" => {
                    if self.current_is("option") {
                        self.pop();
                    }
                    self.insert_html(t);
                    Step::Done
                }
                "optgroup" => {
                    if self.current_is("option") {
                        self.pop();
                    }
                    if self.current_is("optgroup") {
                        self.pop();
                    }
                    self.insert_html(t);
                    Step::Done
                }
                "hr" => {
                    if self.current_is("option") {
                        self.pop();
                    }
                    if self.current_is("optgroup") {
                        self.pop();
                    }
                    self.insert_void(t);
                    Step::Done
                }
                "select" => {
                    self.err("unexpected-start-tag", "select");
                    if self.in_scope("select", Scope::Select) {
                        self.pop_until(&["select"]);
                        self.reset_insertion_mode();
                    }
                    Step::Done
                }
                "input" | "keygen" | "textarea" => {
                    self.err("unexpected-start-tag", &t.name);
                    if !self.in_scope("select", Scope::Select) {
                        return Step::Done;
                    }
                    self.pop_until(&["select"]);
                    self.reset_insertion_mode();
                    Step::Again(Token::StartTag(t))
                }
                "script" | "template" => self.in_head(Token::StartTag(t)),
                _ => {
                    self.err("unexpected-start-tag", &t.name);
                    Step::Done
                }
            },
            Token::EndTag(t) => match t.name.as_str() {
                "optgroup" => {
                    if self.current_is("option")
                        && self.stack.len() >= 2
                        && self.is_html(self.stack[self.stack.len() - 2], "optgroup")
                    {
                        self.pop();
                    }
                    if self.current_is("optgroup") {
                        self.pop();
                    } else {
                        self.err("unexpected-end-tag", "optgroup");
                    }
                    Step::Done
                }
                "option" => {
                    if self.current_is("option") {
                        self.pop();
                    } else {
                        self.err("unexpected-end-tag", "option");
                    }
                    Step::Done
                }
                "select" => {
                    if !self.in_scope("select", Scope::Select) {
                        self.err("unexpected-end-tag", "select");
                        return Step::Done;
                    }
                    self.pop_until(&["select"]);
                    self.reset_insertion_mode();
                    Step::Done
                }
                "template" => self.in_head(Token::EndTag(t)),
                _ => {
                    self.err("unexpected-end-tag", &t.name);
                    Step::Done
                }
            },
            Token::Eof => self.in_body(Token::Eof),
        }
    }

    fn after_body(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(s) => {
                let (ws, rest) = split_leading_ws(s);
                if !ws.is_empty() {
                    self.in_body(Token::Characters(ws));
                }
                if rest.is_empty() {
                    return Step::Done;
                }
                self.err("unexpected-text", "after body");
                self.mode = Mode::InBody;
                Step::Again(Token::Characters(rest))
            }
            Token::Comment(c) => {
                let html = self.stack.first().copied();
                self.insert_comment(c, html);
                Step::Done
            }
            Token::Doctype(_) => {
                self.err("unexpected-doctype", "");
                Step::Done
            }
            Token::StartTag(t) if t.name == "html" => self.in_body(Token::StartTag(t)),
            Token::EndTag(t) if t.name == "html" => {
                self.mode = Mode::AfterAfterBody;
                Step::Done
            }
            Token::Eof => Step::Done,
            other => {
                if let Token::StartTag(t) | Token::EndTag(t) = &other {
                    self.err("unexpected-token-after-body", &t.name);
                }
                self.mode = Mode::InBody;
                Step::Again(other)
            }
        }
    }

    fn after_after_body(&mut self, token: Token) -> Step {
        match token {
            Token::Comment(c) => {
                self.insert_comment(c, Some(Idx::new(0)));
                Step::Done
            }
            Token::Characters(s) => {
                let (ws, rest) = split_leading_ws(s);
                if !ws.is_empty() {
                    self.in_body(Token::Characters(ws));
                }
                if rest.is_empty() {
                    return Step::Done;
                }
                self.err("unexpected-text", "after html");
                self.mode = Mode::InBody;
                Step::Again(Token::Characters(rest))
            }
            Token::Doctype(_) => self.in_body(token),
            Token::StartTag(t) if t.name == "html" => self.in_body(Token::StartTag(t)),
            Token::Eof => Step::Done,
            other => {
                if let Token::StartTag(t) | Token::EndTag(t) = &other {
                    self.err("unexpected-token-after-html", &t.name);
                }
                self.mode = Mode::InBody;
                Step::Again(other)
            }
        }
    }

    // ----- foreign content ------------------------------------------------

    /// Pop until the current node is an HTML element, a MathML text
    /// integration point or an HTML integration point.
    fn pop_to_html_or_integration_point(&mut self) {
        while let Some(c) = self.current() {
            let e = self.el(c);
            let mathml_text_ip = e.namespace == Namespace::MathMl
                && matches!(e.name.as_str(), "mi" | "mo" | "mn" | "ms" | "mtext");
            if e.namespace == Namespace::Html || mathml_text_ip || self.is_html_integration_point(e)
            {
                break;
            }
            self.pop();
        }
    }

    fn foreign(&mut self, token: Token) -> Step {
        match token {
            Token::Characters(mut s) => {
                // "In foreign content": U+0000 becomes U+FFFD (this includes
                // NUL from CDATA sections). At integration points the token
                // goes to the HTML rules instead, which drop it.
                // (The tokenizer has already reported the NUL.)
                if s.contains('\0') {
                    s = s.replace('\0', "\u{FFFD}");
                }
                self.insert_text(&s);
                Step::Done
            }
            Token::Comment(c) => {
                self.insert_comment(c, None);
                Step::Done
            }
            Token::Doctype(_) => {
                self.err("unexpected-doctype", "");
                Step::Done
            }
            Token::StartTag(t)
                if tags::is_foreign_breakout(&t.name)
                    || (t.name == "font"
                        && t.attrs
                            .iter()
                            .any(|a| matches!(a.name.as_str(), "color" | "face" | "size"))) =>
            {
                self.err("html-start-tag-in-foreign-content", &t.name);
                self.pop_to_html_or_integration_point();
                Step::Html(Token::StartTag(t))
            }
            Token::StartTag(t) => {
                let ns = self
                    .current()
                    .map(|c| self.el(c).namespace)
                    .unwrap_or(Namespace::Html);
                self.insert_foreign(t, ns);
                Step::Done
            }
            Token::EndTag(t) if t.name == "br" || t.name == "p" => {
                // An end tag named "br" or "p" breaks out of foreign content
                // like an HTML start tag does, then is reprocessed.
                self.err("html-end-tag-in-foreign-content", &t.name);
                self.pop_to_html_or_integration_point();
                Step::Html(Token::EndTag(t))
            }
            Token::EndTag(t) => {
                let Some(mut i) = self.stack.len().checked_sub(1) else {
                    return Step::Done;
                };
                if !self.el(self.stack[i]).name.eq_ignore_ascii_case(&t.name) {
                    self.err("unexpected-end-tag", &t.name);
                }
                loop {
                    if i == 0 {
                        return Step::Done;
                    }
                    let e = self.el(self.stack[i]);
                    if e.name.eq_ignore_ascii_case(&t.name) {
                        while self.stack.len() > i {
                            self.pop();
                        }
                        return Step::Done;
                    }
                    i -= 1;
                    if self.el(self.stack[i]).namespace == Namespace::Html {
                        return Step::Html(Token::EndTag(t));
                    }
                }
            }
            Token::Eof => Step::Html(Token::Eof),
        }
    }
}
