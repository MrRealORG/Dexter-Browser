//! Stable text forms of a document: the debug dump and HTML serialization.
//!
//! Both walk the tree iteratively, so very deep documents cannot overflow the
//! call stack.

use std::fmt::Write as _;

use crate::dom::{Document, Namespace, NodeData, NodeId};

/// Options for [`Document::debug_dump_with`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct DumpOptions {
    /// Append each node's arena index (`#n`, see [`NodeId::index`]).
    pub node_ids: bool,
}

/// Escape a string for the debug dump: backslash, double quote, control
/// characters, bidirectional override/isolate characters and invisible format
/// characters (zero-width space/joiners, LRM/RLM/ALM, line/paragraph
/// separators, U+FEFF) are written as escapes so that a dump is always one line per node and safe to print in a
/// terminal. All other characters (including non-Latin scripts) are kept.
pub fn escape_debug(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20
                || (0x7F..=0x9F).contains(&(c as u32))
                || matches!(
                    c,
                    '\u{202A}'..='\u{202E}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{200B}'..='\u{200F}'
                        | '\u{2028}'
                        | '\u{2029}'
                        | '\u{061C}'
                        | '\u{FEFF}'
                ) =>
            {
                let _ = write!(out, "\\u{{{:04X}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn escape_html(s: &str, attr: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\u{A0}' => out.push_str("&nbsp;"),
            '"' if attr => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

impl Document {
    /// The tree in a stable, line-oriented debug format (see
    /// `engine/README.md`). Identical input and limits always give identical
    /// output, in any process.
    pub fn debug_dump(&self) -> String {
        self.debug_dump_with(&DumpOptions::default())
    }

    /// [`Document::debug_dump`] with options.
    pub fn debug_dump_with(&self, opts: &DumpOptions) -> String {
        self.dump_subtree(self.root(), opts)
    }

    /// Debug dump of one subtree. Empty for a foreign handle.
    pub fn dump_subtree(&self, id: NodeId, opts: &DumpOptions) -> String {
        let mut out = String::new();
        if self.get(id).is_none() {
            return out;
        }
        let mut stack: Vec<(NodeId, usize)> = vec![(id, 0)];
        while let Some((nid, depth)) = stack.pop() {
            let n = self.node(nid);
            let mut line = String::new();
            if depth > 0 {
                line.push_str("| ");
                for _ in 1..depth {
                    line.push_str("  ");
                }
            }
            match n.data() {
                NodeData::Document => line.push_str("#document"),
                NodeData::Doctype(d) => {
                    let _ = write!(line, "<!DOCTYPE {}", escape_debug(&d.name));
                    if d.public_id.is_some() || d.system_id.is_some() {
                        let _ = write!(
                            line,
                            " \"{}\" \"{}\"",
                            escape_debug(d.public_id.as_deref().unwrap_or("")),
                            escape_debug(d.system_id.as_deref().unwrap_or(""))
                        );
                    }
                    line.push('>');
                }
                NodeData::Element(e) => {
                    let _ = write!(line, "<{}{}>", e.namespace.dump_prefix(), e.name);
                }
                NodeData::Text(t) => {
                    let _ = write!(line, "\"{}\"", escape_debug(t));
                }
                NodeData::Comment(c) => {
                    let _ = write!(line, "<!-- {} -->", escape_debug(c));
                }
            }
            if opts.node_ids {
                let _ = write!(line, " {nid}");
            }
            out.push_str(&line);
            out.push('\n');
            if let NodeData::Element(e) = n.data() {
                let mut pad = String::from("| ");
                for _ in 0..depth {
                    pad.push_str("  ");
                }
                for a in &e.attrs {
                    let _ = writeln!(out, "{pad}{}=\"{}\"", a.name, escape_debug(&a.value));
                }
            }
            let children: Vec<NodeId> = n.children().map(|c| c.id()).collect();
            for c in children.into_iter().rev() {
                stack.push((c, depth + 1));
            }
        }
        out
    }

    /// Serialize the whole document as HTML (WHATWG serialization algorithm;
    /// attribute values also escape `<` and `>`).
    pub fn to_html(&self) -> String {
        let mut out = String::new();
        for c in self.children(self.root()) {
            self.serialize_into(c.id(), &mut out);
        }
        out
    }

    /// Serialize one node and its subtree as HTML. Empty for a foreign handle.
    pub fn outer_html(&self, id: NodeId) -> String {
        let mut out = String::new();
        if self.get(id).is_some() {
            self.serialize_into(id, &mut out);
        }
        out
    }

    fn serialize_into(&self, id: NodeId, out: &mut String) {
        enum Ev {
            Enter(NodeId),
            Exit(NodeId),
        }
        let mut stack = vec![Ev::Enter(id)];
        while let Some(ev) = stack.pop() {
            match ev {
                Ev::Exit(nid) => {
                    if let Some(e) = self.node(nid).element() {
                        let _ = write!(out, "</{}>", e.name);
                    }
                }
                Ev::Enter(nid) => {
                    let n = self.node(nid);
                    match n.data() {
                        NodeData::Document => {
                            for c in n.children().collect::<Vec<_>>().into_iter().rev() {
                                stack.push(Ev::Enter(c.id()));
                            }
                        }
                        NodeData::Doctype(d) => {
                            let _ = write!(out, "<!DOCTYPE {}>", d.name);
                        }
                        NodeData::Comment(c) => {
                            let _ = write!(out, "<!--{c}-->");
                        }
                        NodeData::Text(t) => {
                            let raw = n.parent().and_then(|p| p.element()).is_some_and(|e| {
                                e.namespace == Namespace::Html
                                    && matches!(
                                        e.name.as_str(),
                                        "style"
                                            | "script"
                                            | "xmp"
                                            | "iframe"
                                            | "noembed"
                                            | "noframes"
                                            | "plaintext"
                                    )
                            });
                            if raw {
                                out.push_str(t);
                            } else {
                                out.push_str(&escape_html(t, false));
                            }
                        }
                        NodeData::Element(e) => {
                            let _ = write!(out, "<{}", e.name);
                            for a in &e.attrs {
                                let _ =
                                    write!(out, " {}=\"{}\"", a.name, escape_html(&a.value, true));
                            }
                            out.push('>');
                            let void =
                                e.namespace == Namespace::Html && crate::tags::is_void(&e.name);
                            if void {
                                continue;
                            }
                            // The parser drops one newline right after <pre>,
                            // <textarea> and <listing>; emit an extra one so a
                            // leading newline survives a round trip.
                            if e.namespace == Namespace::Html
                                && matches!(e.name.as_str(), "pre" | "textarea" | "listing")
                                && n.first_child()
                                    .and_then(|c| c.text().filter(|_| c.is_text()))
                                    .is_some_and(|t| t.starts_with('\n'))
                            {
                                out.push('\n');
                            }
                            stack.push(Ev::Exit(nid));
                            for c in n.children().collect::<Vec<_>>().into_iter().rev() {
                                stack.push(Ev::Enter(c.id()));
                            }
                        }
                    }
                }
            }
        }
    }
}
