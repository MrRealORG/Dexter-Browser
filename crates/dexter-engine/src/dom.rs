//! Document-owned node tree.
//!
//! Every node lives in a single `Vec` owned by its [`Document`]. Links between
//! nodes are compact 32-bit indices (`Option<NonZeroU32>` is four bytes), so a
//! document can be dropped in one step with no reference cycles and no
//! recursion. Slots are never reused inside a document.
//!
//! Public handles are [`NodeId`] values. A `NodeId` carries the identity of the
//! document that created it, so a handle from one document never resolves in
//! another document, even after the first one has been dropped and its memory
//! reused (regression case R26).

use std::fmt;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use crate::diagnostics::Diagnostic;
use crate::limits::ParseLimits;

static NEXT_DOCUMENT_ID: AtomicU64 = AtomicU64::new(1);
static LIVE_DOCUMENTS: AtomicUsize = AtomicUsize::new(0);

/// Number of [`Document`] values currently alive in this process.
///
/// This is a lifetime counter for teardown tests: parse and drop documents,
/// then check that the count returns to its previous value. The parser is
/// synchronous and owns no background work, so nothing can keep a dropped
/// document alive.
pub fn live_documents() -> usize {
    LIVE_DOCUMENTS.load(Ordering::SeqCst)
}

/// Identity of one parsed document. Unique within a process run.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct DocumentId(u64);

impl DocumentId {
    fn fresh() -> DocumentId {
        DocumentId(NEXT_DOCUMENT_ID.fetch_add(1, Ordering::Relaxed))
    }

    /// The raw number. Only meaningful within one process run.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// A handle to a node in one specific [`Document`].
///
/// Resolve it with [`Document::get`]. A handle from another document, or one
/// that was never valid, resolves to `None` instead of naming a different node.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NodeId {
    doc: DocumentId,
    index: u32,
}

impl NodeId {
    /// Position of the node in its document's arena. Index 0 is the document
    /// node. Indices follow creation order and are stable for the document's
    /// lifetime; they are what [`Document::debug_dump_with`] prints as `#n`.
    pub fn index(self) -> u32 {
        self.index
    }

    /// The document this handle belongs to.
    pub fn document(self) -> DocumentId {
        self.doc
    }

    pub(crate) fn from_parts(doc: DocumentId, index: u32) -> NodeId {
        NodeId { doc, index }
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.index)
    }
}

/// Internal compact link: arena index + 1 stored in a `NonZeroU32`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) struct Idx(NonZeroU32);

impl Idx {
    pub(crate) fn new(index: usize) -> Idx {
        let raw = u32::try_from(index)
            .ok()
            .and_then(|i| i.checked_add(1))
            .and_then(NonZeroU32::new)
            .expect("node index exceeds u32 range; max_nodes is clamped below this");
        Idx(raw)
    }

    pub(crate) fn get(self) -> usize {
        (self.0.get() - 1) as usize
    }
}

/// XML namespace of an element.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Namespace {
    /// The HTML namespace.
    Html,
    /// SVG content (inside `<svg>`).
    Svg,
    /// MathML content (inside `<math>`).
    MathMl,
}

impl Namespace {
    /// Short prefix used by the debug dump (`svg`, `math`), empty for HTML.
    pub fn dump_prefix(self) -> &'static str {
        match self {
            Namespace::Html => "",
            Namespace::Svg => "svg ",
            Namespace::MathMl => "math ",
        }
    }
}

/// Document compatibility mode, decided from the doctype (or its absence)
/// following the HTML specification.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum QuirksMode {
    /// Standards ("no-quirks") mode, e.g. `<!doctype html>`.
    NoQuirks,
    /// Limited-quirks ("almost standards") mode.
    LimitedQuirks,
    /// Quirks (legacy) mode, e.g. a missing doctype.
    Quirks,
}

impl QuirksMode {
    /// Stable label used in dumps and reports.
    pub fn label(self) -> &'static str {
        match self {
            QuirksMode::NoQuirks => "standards",
            QuirksMode::LimitedQuirks => "limited-quirks",
            QuirksMode::Quirks => "quirks",
        }
    }
}

/// A `<!DOCTYPE>` node.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Doctype {
    /// Lowercased doctype name (`html`), empty when missing.
    pub name: String,
    /// Public identifier, if present.
    pub public_id: Option<String>,
    /// System identifier, if present.
    pub system_id: Option<String>,
}

/// One attribute of an element, in source order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Attribute {
    /// Attribute name. ASCII-lowercased for HTML; SVG/MathML names that the
    /// specification case-adjusts (`viewBox`) keep their adjusted case.
    pub name: String,
    /// Attribute value after character references are decoded.
    pub value: String,
}

/// An element node's data.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Element {
    pub(crate) name: String,
    pub(crate) namespace: Namespace,
    pub(crate) attrs: Box<[Attribute]>,
}

impl Element {
    /// Local name: ASCII-lowercased for HTML, case-adjusted for SVG.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The element's namespace.
    pub fn namespace(&self) -> Namespace {
        self.namespace
    }

    /// All attributes in source order. Duplicate names never appear: the first
    /// occurrence wins, as in the HTML specification.
    pub fn attributes(&self) -> &[Attribute] {
        &self.attrs
    }

    /// Value of the attribute with this exact name, if present.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.value.as_str())
    }

    /// True for an HTML-namespace element with this local name.
    pub fn is_html(&self, name: &str) -> bool {
        self.namespace == Namespace::Html && self.name == name
    }
}

/// What a node is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum NodeData {
    /// The document root. Always at index 0.
    Document,
    /// A doctype declaration. Never part of visible text. Boxed: there is at
    /// most one per document, and keeping it out of line makes every node
    /// smaller.
    Doctype(Box<Doctype>),
    /// An element.
    Element(Element),
    /// A text node with whitespace preserved exactly (after newline
    /// normalization).
    Text(String),
    /// A comment.
    Comment(String),
}

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub(crate) parent: Option<Idx>,
    pub(crate) first_child: Option<Idx>,
    pub(crate) last_child: Option<Idx>,
    pub(crate) prev_sibling: Option<Idx>,
    pub(crate) next_sibling: Option<Idx>,
    pub(crate) data: NodeData,
}

/// Approximate memory held by a document, for retention tests (R27).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MemoryReport {
    /// Nodes in the arena (including detached ones).
    pub nodes: usize,
    /// Arena capacity in nodes.
    pub node_capacity: usize,
    /// Bytes reserved by the arena itself (`capacity * size_of::<Node>()`).
    pub arena_bytes: usize,
    /// Bytes reserved by strings and attribute vectors owned by nodes.
    pub string_bytes: usize,
    /// Size of one arena slot in bytes.
    pub node_size: usize,
}

/// A parsed HTML document.
///
/// Created by [`crate::parse`] and friends. The document owns all of its nodes,
/// diagnostics and statistics; dropping it frees everything at once.
pub struct Document {
    pub(crate) id: DocumentId,
    pub(crate) nodes: Vec<Node>,
    pub(crate) mode: QuirksMode,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) diagnostic_total: usize,
    pub(crate) limits: ParseLimits,
    pub(crate) input_bytes: usize,
    pub(crate) node_limit_reached: bool,
    pub(crate) depth_limit_reached: bool,
    pub(crate) max_open_depth: usize,
}

impl Drop for Document {
    fn drop(&mut self) {
        LIVE_DOCUMENTS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("id", &self.id)
            .field("mode", &self.mode)
            .field("nodes", &self.nodes.len())
            .field("diagnostics", &self.diagnostic_total)
            .finish()
    }
}

impl Document {
    pub(crate) fn new_empty(limits: ParseLimits, input_bytes: usize) -> Document {
        LIVE_DOCUMENTS.fetch_add(1, Ordering::SeqCst);
        Document {
            id: DocumentId::fresh(),
            nodes: vec![Node {
                parent: None,
                first_child: None,
                last_child: None,
                prev_sibling: None,
                next_sibling: None,
                data: NodeData::Document,
            }],
            mode: QuirksMode::NoQuirks,
            diagnostics: Vec::new(),
            diagnostic_total: 0,
            limits,
            input_bytes,
            node_limit_reached: false,
            depth_limit_reached: false,
            max_open_depth: 0,
        }
    }

    // ----- identity and summary -------------------------------------------

    /// This document's identity.
    pub fn id(&self) -> DocumentId {
        self.id
    }

    /// The document node.
    pub fn root(&self) -> NodeId {
        self.handle(0)
    }

    /// Compatibility mode decided by the doctype.
    pub fn mode(&self) -> QuirksMode {
        self.mode
    }

    /// The doctype node's data, if the document has one.
    pub fn doctype(&self) -> Option<&Doctype> {
        self.children(self.root()).find_map(|n| match n.data() {
            NodeData::Doctype(d) => Some(&**d),
            _ => None,
        })
    }

    /// Diagnostics in the order they were produced (at most
    /// [`ParseLimits::max_diagnostics`] are stored; see
    /// [`Document::diagnostic_total`]).
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Total diagnostics produced, including any not stored because of the
    /// diagnostics limit.
    pub fn diagnostic_total(&self) -> usize {
        self.diagnostic_total
    }

    /// The limits this document was parsed with.
    pub fn limits(&self) -> &ParseLimits {
        &self.limits
    }

    /// Size of the input in bytes (before newline normalization).
    pub fn input_bytes(&self) -> usize {
        self.input_bytes
    }

    /// True when parsing stopped early because the node limit was reached.
    pub fn node_limit_reached(&self) -> bool {
        self.node_limit_reached
    }

    /// True when at least one element was suppressed by the nesting limit.
    pub fn depth_limit_reached(&self) -> bool {
        self.depth_limit_reached
    }

    /// Deepest stack of open elements reached while parsing (html = 1).
    pub fn max_open_depth(&self) -> usize {
        self.max_open_depth
    }

    /// Number of nodes in the arena, including the document node and any
    /// node detached during tree construction.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Approximate retained memory, for capacity tests.
    pub fn memory_report(&self) -> MemoryReport {
        let node_size = std::mem::size_of::<Node>();
        let mut string_bytes = 0usize;
        for n in &self.nodes {
            string_bytes += match &n.data {
                NodeData::Document => 0,
                NodeData::Doctype(d) => {
                    std::mem::size_of::<Doctype>()
                        + d.name.capacity()
                        + d.public_id.as_ref().map_or(0, String::capacity)
                        + d.system_id.as_ref().map_or(0, String::capacity)
                }
                NodeData::Element(e) => {
                    e.name.capacity()
                        + std::mem::size_of_val::<[Attribute]>(&e.attrs)
                        + e.attrs
                            .iter()
                            .map(|a| a.name.capacity() + a.value.capacity())
                            .sum::<usize>()
                }
                NodeData::Text(t) | NodeData::Comment(t) => t.capacity(),
            };
        }
        MemoryReport {
            nodes: self.nodes.len(),
            node_capacity: self.nodes.capacity(),
            arena_bytes: self.nodes.capacity() * node_size,
            string_bytes,
            node_size,
        }
    }

    // ----- handles ---------------------------------------------------------

    pub(crate) fn handle(&self, index: usize) -> NodeId {
        NodeId {
            doc: self.id,
            // Arena size is capped below u32::MAX (see limits::HARD_NODE_CAP).
            index: u32::try_from(index).unwrap_or(u32::MAX),
        }
    }

    fn resolve(&self, id: NodeId) -> Option<usize> {
        if id.doc != self.id {
            return None;
        }
        let i = id.index as usize;
        (i < self.nodes.len()).then_some(i)
    }

    /// Resolve a handle. Returns `None` for a handle from another document or
    /// an index outside this document.
    pub fn get(&self, id: NodeId) -> Option<NodeRef<'_>> {
        self.resolve(id).map(|index| NodeRef { doc: self, index })
    }

    /// Like [`Document::get`] for handles known to come from this document.
    ///
    /// # Panics
    ///
    /// Panics on a handle from another document or an invalid index.
    pub fn node(&self, id: NodeId) -> NodeRef<'_> {
        self.get(id)
            .expect("NodeId does not belong to this document")
    }

    pub(crate) fn node_ref(&self, index: usize) -> NodeRef<'_> {
        NodeRef { doc: self, index }
    }

    // ----- navigation ------------------------------------------------------

    /// Children of `id` in document order. Empty for a foreign handle.
    pub fn children(&self, id: NodeId) -> Children<'_> {
        let next = self
            .resolve(id)
            .and_then(|i| self.nodes[i].first_child)
            .map(Idx::get);
        Children { doc: self, next }
    }

    /// `id` and all of its descendants in document (pre-)order. Iterative, so
    /// arbitrarily deep trees are safe to walk.
    pub fn descendants(&self, id: NodeId) -> Descendants<'_> {
        let start = self.resolve(id);
        Descendants {
            doc: self,
            root: start.unwrap_or(0),
            next: start,
        }
    }

    /// The `html` element.
    pub fn document_element(&self) -> Option<NodeId> {
        self.children(self.root())
            .find(|n| n.element().is_some())
            .map(|n| n.id())
    }

    /// The `head` element (first `head` child of `html`).
    pub fn head(&self) -> Option<NodeId> {
        let html = self.document_element()?;
        self.children(html)
            .find(|n| n.is_html_element("head"))
            .map(|n| n.id())
    }

    /// The `body` element (first `body` child of `html`).
    pub fn body(&self) -> Option<NodeId> {
        let html = self.document_element()?;
        self.children(html)
            .find(|n| n.is_html_element("body"))
            .map(|n| n.id())
    }

    /// All HTML elements with this local name, in document order.
    pub fn elements_by_name(&self, name: &str) -> Vec<NodeId> {
        self.descendants(self.root())
            .filter(|n| n.is_html_element(name))
            .map(|n| n.id())
            .collect()
    }

    /// First element whose `id` attribute equals `value`.
    pub fn element_by_id(&self, value: &str) -> Option<NodeId> {
        self.descendants(self.root())
            .find(|n| n.attr("id") == Some(value))
            .map(|n| n.id())
    }

    /// Concatenated text of every text node under `id` (like DOM
    /// `textContent`), including style and script text.
    pub fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        for n in self.descendants(id) {
            if let NodeData::Text(t) = n.data() {
                out.push_str(t);
            }
        }
        out
    }

    /// Text that belongs to the visible flow under `id`: text nodes, skipping
    /// the subtrees of elements whose content is never rendered as flow text
    /// (HTML `head`, `title`, `style`, `script`, `template`, `iframe`,
    /// `noembed`, `noframes`, and SVG `script` and `style`). Whitespace is preserved exactly; collapsing is a layout
    /// concern. Comments and doctypes never contribute.
    pub fn visible_text(&self, id: NodeId) -> String {
        let mut out = String::new();
        let mut it = self.descendants(id);
        while let Some(n) = it.next() {
            match n.data() {
                NodeData::Text(t) => out.push_str(t),
                NodeData::Element(e) if never_flow_text(e) => {
                    it.skip_subtree();
                }
                _ => {}
            }
        }
        out
    }

    /// Text of every HTML and SVG `style` element in document order,
    /// verbatim. This is the input for the style stage (D04). Use
    /// [`NodeRef::element`] to tell the namespaces apart.
    pub fn style_sheets(&self) -> Vec<(NodeId, String)> {
        self.descendants(self.root())
            .filter(|n| {
                n.element()
                    .is_some_and(|e| e.name == "style" && e.namespace != Namespace::MathMl)
            })
            .map(|n| (n.id(), self.text_content(n.id())))
            .collect()
    }

    /// Script source in document order. Parsing never executes it.
    pub fn scripts(&self) -> Vec<(NodeId, String)> {
        self.descendants(self.root())
            .filter(|n| {
                n.element()
                    .is_some_and(|e| e.name == "script" && e.namespace != Namespace::MathMl)
            })
            .map(|n| (n.id(), self.text_content(n.id())))
            .collect()
    }

    /// Greatest element depth in the tree (html = 1), computed iteratively.
    pub fn tree_depth(&self) -> usize {
        let mut depth = vec![0u32; self.nodes.len()];
        let mut max = 0u32;
        for n in self.descendants(self.root()) {
            let i = n.index;
            let parent_depth = self.nodes[i].parent.map_or(0, |p| depth[p.get()]);
            let own = parent_depth + u32::from(n.element().is_some());
            depth[i] = own;
            max = max.max(own);
        }
        max as usize
    }

    // ----- crate-internal mutation ----------------------------------------

    pub(crate) fn push_node(&mut self, data: NodeData) -> Idx {
        let idx = Idx::new(self.nodes.len());
        self.nodes.push(Node {
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            data,
        });
        idx
    }

    pub(crate) fn n(&self, i: Idx) -> &Node {
        &self.nodes[i.get()]
    }

    pub(crate) fn n_mut(&mut self, i: Idx) -> &mut Node {
        &mut self.nodes[i.get()]
    }

    pub(crate) fn element_of(&self, i: Idx) -> Option<&Element> {
        match &self.nodes[i.get()].data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    pub(crate) fn detach(&mut self, child: Idx) {
        let (parent, prev, next) = {
            let n = self.n(child);
            (n.parent, n.prev_sibling, n.next_sibling)
        };
        let Some(parent) = parent else { return };
        match prev {
            Some(p) => self.n_mut(p).next_sibling = next,
            None => self.n_mut(parent).first_child = next,
        }
        match next {
            Some(nx) => self.n_mut(nx).prev_sibling = prev,
            None => self.n_mut(parent).last_child = prev,
        }
        let n = self.n_mut(child);
        n.parent = None;
        n.prev_sibling = None;
        n.next_sibling = None;
    }

    pub(crate) fn append(&mut self, parent: Idx, child: Idx) {
        self.detach(child);
        let last = self.n(parent).last_child;
        {
            let c = self.n_mut(child);
            c.parent = Some(parent);
            c.prev_sibling = last;
            c.next_sibling = None;
        }
        match last {
            Some(l) => self.n_mut(l).next_sibling = Some(child),
            None => self.n_mut(parent).first_child = Some(child),
        }
        self.n_mut(parent).last_child = Some(child);
    }

    pub(crate) fn insert_before(&mut self, parent: Idx, child: Idx, before: Idx) {
        self.detach(child);
        let prev = self.n(before).prev_sibling;
        {
            let c = self.n_mut(child);
            c.parent = Some(parent);
            c.prev_sibling = prev;
            c.next_sibling = Some(before);
        }
        self.n_mut(before).prev_sibling = Some(child);
        match prev {
            Some(p) => self.n_mut(p).next_sibling = Some(child),
            None => self.n_mut(parent).first_child = Some(child),
        }
    }

    pub(crate) fn move_children(&mut self, from: Idx, to: Idx) {
        while let Some(c) = self.n(from).first_child {
            self.append(to, c);
        }
    }
}

/// A borrowed view of one node.
#[derive(Clone, Copy)]
pub struct NodeRef<'a> {
    doc: &'a Document,
    index: usize,
}

impl fmt::Debug for NodeRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeRef")
            .field("index", &self.index)
            .field("data", self.data())
            .finish()
    }
}

impl<'a> NodeRef<'a> {
    fn raw(&self) -> &'a Node {
        &self.doc.nodes[self.index]
    }

    fn rel(&self, link: Option<Idx>) -> Option<NodeRef<'a>> {
        link.map(|i| NodeRef {
            doc: self.doc,
            index: i.get(),
        })
    }

    /// This node's handle.
    pub fn id(&self) -> NodeId {
        self.doc.handle(self.index)
    }

    /// The node's data.
    pub fn data(&self) -> &'a NodeData {
        &self.raw().data
    }

    /// Element data, if this is an element.
    pub fn element(&self) -> Option<&'a Element> {
        match &self.raw().data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    /// Element local name, if this is an element.
    pub fn element_name(&self) -> Option<&'a str> {
        self.element().map(|e| e.name.as_str())
    }

    /// True for an HTML element with this local name.
    pub fn is_html_element(&self, name: &str) -> bool {
        self.element().is_some_and(|e| e.is_html(name))
    }

    /// Attribute value by exact name (elements only).
    pub fn attr(&self, name: &str) -> Option<&'a str> {
        self.element().and_then(|e| e.attr(name))
    }

    /// Attributes in source order (empty for non-elements).
    pub fn attributes(&self) -> &'a [Attribute] {
        self.element().map_or(&[], |e| &e.attrs)
    }

    /// Text of a text node, or the data of a comment.
    pub fn text(&self) -> Option<&'a str> {
        match &self.raw().data {
            NodeData::Text(t) | NodeData::Comment(t) => Some(t),
            _ => None,
        }
    }

    /// True for a text node.
    pub fn is_text(&self) -> bool {
        matches!(self.raw().data, NodeData::Text(_))
    }

    /// Parent node.
    pub fn parent(&self) -> Option<NodeRef<'a>> {
        self.rel(self.raw().parent)
    }

    /// First child.
    pub fn first_child(&self) -> Option<NodeRef<'a>> {
        self.rel(self.raw().first_child)
    }

    /// Last child.
    pub fn last_child(&self) -> Option<NodeRef<'a>> {
        self.rel(self.raw().last_child)
    }

    /// Next sibling.
    pub fn next_sibling(&self) -> Option<NodeRef<'a>> {
        self.rel(self.raw().next_sibling)
    }

    /// Previous sibling.
    pub fn prev_sibling(&self) -> Option<NodeRef<'a>> {
        self.rel(self.raw().prev_sibling)
    }

    /// Children in document order.
    pub fn children(&self) -> Children<'a> {
        Children {
            doc: self.doc,
            next: self.raw().first_child.map(Idx::get),
        }
    }

    /// Number of children.
    pub fn child_count(&self) -> usize {
        self.children().count()
    }
}

/// Iterator over a node's children.
pub struct Children<'a> {
    doc: &'a Document,
    next: Option<usize>,
}

impl<'a> Iterator for Children<'a> {
    type Item = NodeRef<'a>;
    fn next(&mut self) -> Option<NodeRef<'a>> {
        let i = self.next?;
        self.next = self.doc.nodes[i].next_sibling.map(Idx::get);
        Some(self.doc.node_ref(i))
    }
}

/// Pre-order iterator over a subtree (the root first).
pub struct Descendants<'a> {
    doc: &'a Document,
    root: usize,
    next: Option<usize>,
}

impl Descendants<'_> {
    /// Do not descend into the children of the node most recently returned.
    pub fn skip_subtree(&mut self) {
        // `next` currently points at the first child of the last node if it
        // had one; recompute as if it had no children.
        let Some(n) = self.next else { return };
        let Some(parent) = self.doc.nodes[n].parent.map(Idx::get) else {
            return;
        };
        if self.doc.nodes[parent].first_child.map(Idx::get) == Some(n) {
            self.next = self.after_subtree(parent);
        }
    }

    fn after_subtree(&self, mut i: usize) -> Option<usize> {
        loop {
            if i == self.root {
                return None;
            }
            if let Some(s) = self.doc.nodes[i].next_sibling {
                return Some(s.get());
            }
            i = self.doc.nodes[i].parent?.get();
        }
    }
}

impl<'a> Iterator for Descendants<'a> {
    type Item = NodeRef<'a>;
    fn next(&mut self) -> Option<NodeRef<'a>> {
        let i = self.next?;
        self.next = match self.doc.nodes[i].first_child {
            Some(c) => Some(c.get()),
            None => self.after_subtree(i),
        };
        Some(self.doc.node_ref(i))
    }
}

/// Elements whose content never takes part in the visible flow.
fn never_flow_text(e: &Element) -> bool {
    match e.namespace {
        Namespace::Html => matches!(
            e.name.as_str(),
            "head" | "title" | "style" | "script" | "template" | "iframe" | "noembed" | "noframes"
        ),
        Namespace::Svg => matches!(e.name.as_str(), "script" | "style"),
        Namespace::MathMl => false,
    }
}

/// One scoped DOM mutation. Text is literal data, never markup.
#[derive(Clone, Copy, Debug)]
pub struct DomEdit<'a> {
    /// Existing element in this document.
    pub node: NodeId,
    /// Replacement for an empty element or a single direct text child.
    pub text: Option<&'a str>,
    /// Replacement class attribute.
    pub class: Option<&'a str>,
}

impl Document {
    pub(crate) fn apply(&mut self, edits: &[DomEdit<'_>]) -> Result<bool, &'static str> {
        let mut seen = std::collections::HashSet::new();
        let mut new_nodes = 0;
        for edit in edits {
            let n = self.get(edit.node).ok_or("Stale element")?;
            let el = n.element().ok_or("Expected element")?;
            if !seen.insert(n.id()) || el.namespace() != Namespace::Html {
                return Err("Duplicate or foreign target");
            }
            if edit.text.is_some() {
                match n.first_child() {
                    Some(child) if child.is_text() && child.next_sibling().is_none() => {}
                    None => new_nodes += 1,
                    _ => return Err("Target contains nested content"),
                }
            }
            if edit.class.is_some()
                && n.attr("class").is_none()
                && el.attrs.len() >= self.limits.max_attributes
            {
                return Err("Attribute limit");
            }
        }
        if self.nodes.len().saturating_add(new_nodes) > self.limits.effective_max_nodes() {
            return Err("Node limit");
        }
        let mut changed = false;
        for edit in edits {
            let i = Idx::new(edit.node.index() as usize);
            if let Some(text) = edit.text {
                if let Some(child) = self.n(i).first_child {
                    if let NodeData::Text(current) = &mut self.n_mut(child).data
                        && current != text
                    {
                        *current = text.into();
                        changed = true;
                    }
                } else if !text.is_empty() {
                    let child = self.push_node(NodeData::Text(text.into()));
                    self.append(i, child);
                    changed = true;
                }
            }
            if let Some(class) = edit.class
                && let NodeData::Element(el) = &mut self.n_mut(i).data
                && el.attr("class") != Some(class)
            {
                if let Some(attr) = el.attrs.iter_mut().find(|a| a.name == "class") {
                    attr.value = class.into();
                } else {
                    let mut attrs = std::mem::take(&mut el.attrs).into_vec();
                    attrs.push(Attribute {
                        name: "class".into(),
                        value: class.into(),
                    });
                    el.attrs = attrs.into_boxed_slice();
                }
                changed = true;
            }
        }
        Ok(changed)
    }
}
