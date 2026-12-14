//! Layout (D05): block and inline formatting with deterministic metrics.
//!
//! Layout runs in two steps:
//!
//! 1. [`BoxTree::build`] turns the styled document into block boxes and,
//!    for each block that holds inline content, a list of *atoms*: words,
//!    spaces, tabs, forced breaks and inline-box edges, after white-space
//!    processing and measurement. None of this depends on the viewport, so a
//!    resize reuses it.
//! 2. [`BoxTree::layout`] computes block widths and positions (CSS 2.1
//!    §10.3.3 widths with min/max, vertical margin collapsing between
//!    siblings, parents and children, and through empty blocks), breaks
//!    lines greedily at spaces only, aligns them and records text fragments
//!    in page coordinates.
//!
//! All geometry is in layout units ([`Lu`], 1/64 CSS px) with saturating
//! arithmetic. See `engine/README.md` for the supported subset and the
//! documented simplifications.

use std::ops::Range;

use crate::diagnostics::{Diagnostic, Severity};
use crate::dom::{Document, Namespace, NodeData, NodeId, NodeRef};
use crate::style::{
    BoxSizing, ComputedStyle, Display, LU_PER_PX, LineHeight, Lu, Rgba, Size, Styles, TextAlign,
    is_unrendered_replaced,
};
use crate::text::FontMetrics;

const NONE: u32 = u32::MAX;

/// Limits for layout. Exceeding the viewport limit is an error; the others
/// drop content with a diagnostic.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LayoutLimits {
    /// Largest viewport width or height accepted, in CSS px.
    pub max_viewport_px: u32,
    /// Deepest element nesting laid out (the document element is depth 1).
    /// Deeper elements and their content are not laid out
    /// (`layout-depth-limit`).
    pub max_depth: usize,
    /// Atoms (words, spaces, breaks, inline edges) kept for the whole
    /// document. Text beyond it is dropped (`layout-atom-limit`).
    pub max_atoms: usize,
}

impl Default for LayoutLimits {
    fn default() -> Self {
        LayoutLimits {
            max_viewport_px: 1_000_000,
            max_depth: 512,
            max_atoms: 16_000_000,
        }
    }
}

/// A layout request that cannot be satisfied.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LayoutError {
    /// The viewport is larger than [`LayoutLimits::max_viewport_px`].
    ViewportTooLarge {
        /// Requested width in CSS px.
        width: u64,
        /// Requested height in CSS px.
        height: u64,
        /// The limit.
        limit: u32,
    },
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LayoutError::ViewportTooLarge {
                width,
                height,
                limit,
            } => write!(
                f,
                "viewport {width}x{height} exceeds the layout limit of {limit} CSS px per side"
            ),
        }
    }
}

impl std::error::Error for LayoutError {}

/// A rectangle in layout units, top-left origin.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub struct Rect {
    /// Left edge.
    pub x: Lu,
    /// Top edge.
    pub y: Lu,
    /// Width (never negative).
    pub w: Lu,
    /// Height (never negative).
    pub h: Lu,
}

impl Rect {
    /// Right edge (exclusive), saturating.
    pub fn right(&self) -> Lu {
        self.x.saturating_add(self.w)
    }
    /// Bottom edge (exclusive), saturating.
    pub fn bottom(&self) -> Lu {
        self.y.saturating_add(self.h)
    }
    /// The rectangle in CSS px (rounded to nearest) as left, top, right,
    /// bottom.
    pub fn to_px(&self) -> (i32, i32, i32, i32) {
        (
            lu_to_px_round(self.x),
            lu_to_px_round(self.y),
            lu_to_px_round(self.right()),
            lu_to_px_round(self.bottom()),
        )
    }
    /// Intersection, or an empty rectangle.
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = self.right().min(o.right());
        let y1 = self.bottom().min(o.bottom());
        Rect {
            x: x0,
            y: y0,
            w: x1.saturating_sub(x0).max(0),
            h: y1.saturating_sub(y0).max(0),
        }
    }
}

/// Layout units to whole CSS px, rounding half up.
pub fn lu_to_px_round(v: Lu) -> i32 {
    (i64::from(v) + i64::from(LU_PER_PX / 2)).div_euclid(i64::from(LU_PER_PX)) as i32
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AtomKind {
    Word,
    /// A space. `wrap`: a line may break after it. `collapsible`: removed at
    /// the start and end of a line.
    Space {
        wrap: bool,
        collapsible: bool,
    },
    Tab,
    Break,
    Open,
    Close,
}

#[derive(Clone, Copy, Debug)]
struct Atom {
    kind: AtomKind,
    /// Style of the text, or of the inline box for Open/Close.
    style: u32,
    /// Innermost inline box containing the atom (the box itself for
    /// Open/Close), or NONE.
    ib: u32,
    /// DOM node index (text node, `br` or inline element).
    node: u32,
    text_start: u32,
    text_end: u32,
    width: Lu,
}

#[derive(Clone, Debug)]
struct InlineBox {
    node: u32,
    style: u32,
    parent: u32,
    /// Nearest decorated ancestor-or-self, or NONE.
    decorated: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BoxKind {
    Block,
    Anonymous,
}

#[derive(Clone, Debug)]
struct BoxNode {
    kind: BoxKind,
    /// DOM node index (NONE for anonymous boxes).
    node: u32,
    style: u32,
    subtree_end: u32,
    atoms: Range<u32>,
    /// Establishes a block formatting context (margins do not collapse
    /// through it).
    bfc: bool,
}

/// The viewport-independent part of layout: block boxes and measured
/// inline atoms. Build it once per document and lay it out at any width.
pub struct BoxTree {
    boxes: Vec<BoxNode>,
    atoms: Vec<Atom>,
    inline_boxes: Vec<InlineBox>,
    text: String,
    doc_id: crate::dom::DocumentId,
    diagnostics: Vec<Diagnostic>,
    diagnostic_total: usize,
}

impl std::fmt::Debug for BoxTree {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoxTree")
            .field("boxes", &self.boxes.len())
            .field("atoms", &self.atoms.len())
            .finish()
    }
}

/// How an element participates in layout.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Skip,
    Block,
    Inline,
    Contents,
    Break,
}

struct Builder<'a> {
    doc: &'a Document,
    styles: &'a Styles,
    metrics: &'a dyn FontMetrics,
    limits: LayoutLimits,
    has_block: Vec<bool>,
    out: BoxTree,
    /// For collapsing spaces across inline boundaries.
    prev_collapsible_space: bool,
    reported: Vec<&'static str>,
    reported_display: Vec<Display>,
    max_diagnostics: usize,
}

fn style_of(styles: &Styles, s: u32) -> &ComputedStyle {
    styles.by_index(s)
}

fn is_block_display(d: Display) -> bool {
    !matches!(
        d,
        Display::Inline
            | Display::InlineBlock
            | Display::InlineFlex
            | Display::InlineGrid
            | Display::InlineTable
            | Display::None
            | Display::Contents
            | Display::TableColumn
            | Display::TableColumnGroup
    )
}

impl<'a> Builder<'a> {
    fn diag(&mut self, severity: Severity, code: &'static str, detail: String) {
        self.out.diagnostic_total += 1;
        if self.out.diagnostics.len() < self.max_diagnostics {
            self.out.diagnostics.push(Diagnostic {
                severity,
                code,
                offset: 0,
                line: 0,
                column: 0,
                detail,
            });
        }
    }

    fn diag_once(&mut self, severity: Severity, code: &'static str, detail: String) {
        if self.reported.contains(&code) {
            self.out.diagnostic_total += 1;
            return;
        }
        self.reported.push(code);
        self.diag(severity, code, detail);
    }

    fn style_idx(&self, n: NodeRef<'_>) -> u32 {
        self.styles.index(n.id()).unwrap_or(NONE)
    }

    fn role(&mut self, n: NodeRef<'_>) -> Role {
        match n.data() {
            NodeData::Text(_) => return Role::Inline,
            NodeData::Element(_) => {}
            _ => return Role::Skip,
        }
        let e = n.element().expect("element");
        if e.namespace() != Namespace::Html {
            self.diag_once(
                Severity::Unsupported,
                "foreign-content-not-rendered",
                format!("<{}> (SVG and MathML are not laid out)", e.name()),
            );
            return Role::Skip;
        }
        let Some(si) = self.styles.index(n.id()) else {
            return Role::Skip;
        };
        let d = style_of(self.styles, si).display;
        if d == Display::None {
            return Role::Skip;
        }
        if is_unrendered_replaced(e.name()) {
            self.diag(
                Severity::Unsupported,
                "replaced-element-unsupported",
                format!("<{}> is not rendered", e.name()),
            );
            return Role::Skip;
        }
        if e.name() == "br" {
            return Role::Break;
        }
        match d {
            Display::Contents => Role::Contents,
            Display::TableColumn | Display::TableColumnGroup => Role::Skip,
            Display::InlineBlock
            | Display::InlineFlex
            | Display::InlineGrid
            | Display::InlineTable => {
                if !self.reported_display.contains(&d) {
                    self.reported_display.push(d);
                    self.diag(
                        Severity::Unsupported,
                        "display-unsupported",
                        format!("{d:?} is laid out as inline"),
                    );
                }
                if self.has_block[n.id().index() as usize] {
                    Role::Block
                } else {
                    Role::Inline
                }
            }
            Display::Inline => {
                if self.has_block[n.id().index() as usize] {
                    self.diag_once(
                        Severity::Unsupported,
                        "block-in-inline-simplified",
                        format!("<{}> contains blocks and is laid out as a block", e.name()),
                    );
                    Role::Block
                } else {
                    Role::Inline
                }
            }
            Display::Block | Display::ListItem | Display::FlowRoot => Role::Block,
            other => {
                if !self.reported_display.contains(&other) {
                    self.reported_display.push(other);
                    self.diag(
                        Severity::Unsupported,
                        "display-unsupported",
                        format!("{other:?} is laid out as a block"),
                    );
                }
                Role::Block
            }
        }
    }

    /// Children of `n`, expanding `display: contents`.
    fn flat_children(&mut self, n: NodeRef<'a>, depth: usize, out: &mut Vec<(NodeRef<'a>, Role)>) {
        for c in n.children() {
            let r = self.role(c);
            if r == Role::Contents {
                if depth + 1 > self.limits.max_depth {
                    self.depth_limit();
                    continue;
                }
                self.flat_children(c, depth + 1, out);
            } else if r != Role::Skip {
                out.push((c, r));
            }
        }
    }

    fn depth_limit(&mut self) {
        let d = self.limits.max_depth;
        self.diag_once(
            Severity::Limit,
            "layout-depth-limit",
            format!("elements nested deeper than {d} are not laid out"),
        );
    }

    fn push_box(&mut self, kind: BoxKind, node: u32, style: u32, bfc: bool) -> u32 {
        let i = u32::try_from(self.out.boxes.len()).unwrap_or(NONE);
        self.out.boxes.push(BoxNode {
            kind,
            node,
            style,
            subtree_end: i + 1,
            atoms: 0..0,
            bfc,
        });
        i
    }

    fn block(&mut self, n: NodeRef<'a>, depth: usize) {
        let si = self.style_idx(n);
        let st = style_of(self.styles, si);
        let bfc = depth == 1
            || st.overflow.clips()
            || !matches!(
                st.display,
                Display::Block | Display::ListItem | Display::Inline
            );
        let bi = self.push_box(BoxKind::Block, n.id().index(), si, bfc);
        if depth < self.limits.max_depth {
            let mut kids = Vec::new();
            self.flat_children(n, depth, &mut kids);
            let any_block = kids.iter().any(|(_, r)| *r == Role::Block);
            if !any_block {
                let start = self.out.atoms.len();
                self.prev_collapsible_space = false;
                for (c, r) in kids {
                    self.inline(c, r, NONE, depth + 1);
                }
                if self.meaningful(start) {
                    self.out.boxes[bi as usize].atoms = start as u32..self.out.atoms.len() as u32;
                } else {
                    self.out.atoms.truncate(start);
                }
            } else {
                let mut run: Vec<(NodeRef<'a>, Role)> = Vec::new();
                for (c, r) in kids {
                    if r == Role::Block {
                        self.anonymous(si, &mut run, depth);
                        self.block(c, depth + 1);
                    } else {
                        run.push((c, r));
                    }
                }
                self.anonymous(si, &mut run, depth);
            }
        } else if n.children().next().is_some() {
            self.depth_limit();
        }
        let end = u32::try_from(self.out.boxes.len()).unwrap_or(NONE);
        self.out.boxes[bi as usize].subtree_end = end;
    }

    fn anonymous(&mut self, parent_style: u32, run: &mut Vec<(NodeRef<'a>, Role)>, depth: usize) {
        if run.is_empty() {
            return;
        }
        let start = self.out.atoms.len();
        self.prev_collapsible_space = false;
        for (c, r) in run.drain(..) {
            self.inline(c, r, NONE, depth + 1);
        }
        if !self.meaningful(start) {
            self.out.atoms.truncate(start);
            return;
        }
        let bi = self.push_box(BoxKind::Anonymous, NONE, parent_style, false);
        self.out.boxes[bi as usize].atoms = start as u32..self.out.atoms.len() as u32;
    }

    /// Does the atom list from `start` contain anything besides collapsible
    /// spaces?
    fn meaningful(&self, start: usize) -> bool {
        self.out.atoms[start..].iter().any(|a| {
            !matches!(
                a.kind,
                AtomKind::Space {
                    collapsible: true,
                    ..
                }
            )
        })
    }

    fn push_atom(&mut self, a: Atom) -> bool {
        if self.out.atoms.len() >= self.limits.max_atoms {
            let m = self.limits.max_atoms;
            self.diag_once(
                Severity::Limit,
                "layout-atom-limit",
                format!("more than {m} words, spaces and edges; the rest is not laid out"),
            );
            return false;
        }
        self.out.atoms.push(a);
        true
    }

    fn push_text_atom(
        &mut self,
        kind: AtomKind,
        style: u32,
        ib: u32,
        node: u32,
        s: &str,
        width: Lu,
    ) -> bool {
        let start = u32::try_from(self.out.text.len()).unwrap_or(NONE);
        self.out.text.push_str(s);
        let end = u32::try_from(self.out.text.len()).unwrap_or(NONE);
        self.push_atom(Atom {
            kind,
            style,
            ib,
            node,
            text_start: start,
            text_end: end,
            width,
        })
    }

    fn inline(&mut self, n: NodeRef<'a>, role: Role, ib: u32, depth: usize) {
        if depth > self.limits.max_depth {
            self.depth_limit();
            return;
        }
        match role {
            Role::Break => {
                let si = self.style_idx(n);
                self.push_atom(Atom {
                    kind: AtomKind::Break,
                    style: si,
                    ib,
                    node: n.id().index(),
                    text_start: 0,
                    text_end: 0,
                    width: 0,
                });
                self.prev_collapsible_space = false;
            }
            Role::Inline if n.is_text() => self.text(n, ib),
            Role::Inline | Role::Block => {
                // Block can only reach here through a forced inline path;
                // treat it as inline content.
                let si = self.style_idx(n);
                let st = style_of(self.styles, si);
                let decorated = st.background_color.a > 0 || st.border_width.iter().any(|&w| w > 0);
                let idx = u32::try_from(self.out.inline_boxes.len()).unwrap_or(NONE);
                let parent_dec = if ib == NONE {
                    NONE
                } else {
                    self.out.inline_boxes[ib as usize].decorated
                };
                self.out.inline_boxes.push(InlineBox {
                    node: n.id().index(),
                    style: si,
                    parent: ib,
                    decorated: if decorated { idx } else { parent_dec },
                });
                let node = n.id().index();
                self.push_atom(Atom {
                    kind: AtomKind::Open,
                    style: si,
                    ib: idx,
                    node,
                    text_start: 0,
                    text_end: 0,
                    width: 0,
                });
                let mut kids = Vec::new();
                self.flat_children(n, depth, &mut kids);
                for (c, r) in kids {
                    self.inline(c, r, idx, depth + 1);
                }
                self.push_atom(Atom {
                    kind: AtomKind::Close,
                    style: si,
                    ib: idx,
                    node,
                    text_start: 0,
                    text_end: 0,
                    width: 0,
                });
            }
            _ => {}
        }
    }

    fn text(&mut self, n: NodeRef<'a>, ib: u32) {
        let Some(t) = n.text() else {
            return;
        };
        let Some(si) = self.styles.index(n.id()) else {
            return;
        };
        let st = style_of(self.styles, si);
        let ws = st.white_space;
        let fs = st.font_size;
        let bold = st.is_bold();
        let node = n.id().index();
        let space_w = self.metrics.measure(" ", fs, bold, st.family);
        let collapse = ws.collapses_spaces();
        let newlines = ws.keeps_newlines();
        let wrap = ws.wraps();
        let mut word = String::new();
        let mut spaces = 0usize;
        let mut chars = t.chars().peekable();
        loop {
            let c = chars.next();
            let is_space = matches!(c, Some(' ' | '\t' | '\x0C')) || (c == Some('\n') && !newlines);
            let boundary = c.is_none() || is_space || c == Some('\n');
            if boundary && !word.is_empty() {
                let w = self.metrics.measure(&word, fs, bold, st.family);
                if !self.push_text_atom(AtomKind::Word, si, ib, node, &word, w) {
                    return;
                }
                word.clear();
                self.prev_collapsible_space = false;
            }
            let Some(c) = c else {
                break;
            };
            if c == '\n' && newlines {
                // Pre-line removes spaces before the newline.
                if collapse
                    && let Some(last) = self.out.atoms.last()
                    && matches!(
                        last.kind,
                        AtomKind::Space {
                            collapsible: true,
                            ..
                        }
                    )
                    && last.node == node
                {
                    self.out.atoms.pop();
                }
                self.push_atom(Atom {
                    kind: AtomKind::Break,
                    style: si,
                    ib,
                    node,
                    text_start: 0,
                    text_end: 0,
                    width: 0,
                });
                // Pre-line also removes spaces after it.
                self.prev_collapsible_space = collapse;
                continue;
            }
            if is_space {
                if collapse {
                    if !self.prev_collapsible_space {
                        if !self.push_text_atom(
                            AtomKind::Space {
                                wrap,
                                collapsible: true,
                            },
                            si,
                            ib,
                            node,
                            " ",
                            space_w,
                        ) {
                            return;
                        }
                        self.prev_collapsible_space = true;
                    }
                } else if c == '\t' {
                    if !self.push_text_atom(AtomKind::Tab, si, ib, node, "\t", 0) {
                        return;
                    }
                } else {
                    spaces += 1;
                    if !matches!(chars.peek(), Some(' ' | '\x0C')) {
                        let s = " ".repeat(spaces);
                        let w = self.metrics.measure(&s, fs, bold, st.family);
                        if !self.push_text_atom(
                            AtomKind::Space {
                                wrap,
                                collapsible: false,
                            },
                            si,
                            ib,
                            node,
                            &s,
                            w,
                        ) {
                            return;
                        }
                        spaces = 0;
                    }
                }
                continue;
            }
            word.push(c);
        }
    }
}

impl BoxTree {
    /// Builds boxes and measured atoms for a styled document with default
    /// limits.
    pub fn build(doc: &Document, styles: &Styles, metrics: &dyn FontMetrics) -> BoxTree {
        BoxTree::build_with(doc, styles, metrics, &LayoutLimits::default())
    }

    /// Builds boxes and measured atoms for a styled document.
    pub fn build_with(
        doc: &Document,
        styles: &Styles,
        metrics: &dyn FontMetrics,
        limits: &LayoutLimits,
    ) -> BoxTree {
        // Which nodes contain block-level descendants (reverse document
        // order visits children before parents).
        let order: Vec<NodeId> = doc.descendants(doc.root()).map(|n| n.id()).collect();
        let mut has_block = vec![false; doc.node_count()];
        for &id in order.iter().rev() {
            let n = doc.node(id);
            let Some(p) = n.parent() else {
                continue;
            };
            let Some(st) = styles.get(id) else {
                continue;
            };
            if n.element().is_none() || st.display == Display::None {
                continue;
            }
            let i = id.index() as usize;
            let contributes = has_block[i] || is_block_display(st.display);
            if contributes {
                has_block[p.id().index() as usize] = true;
            }
        }
        let mut b = Builder {
            doc,
            styles,
            metrics,
            limits: *limits,
            has_block,
            out: BoxTree {
                boxes: Vec::new(),
                atoms: Vec::new(),
                inline_boxes: Vec::new(),
                text: String::new(),
                doc_id: doc.id(),
                diagnostics: Vec::new(),
                diagnostic_total: 0,
            },
            prev_collapsible_space: false,
            reported: Vec::new(),
            reported_display: Vec::new(),
            max_diagnostics: 1000,
        };
        if let Some(root) = doc.document_element() {
            let r = doc.node(root);
            if styles.get(root).is_some_and(|s| s.display != Display::None) {
                b.block(r, 1);
            }
        }
        let _ = b.doc;
        let mut out = b.out;
        out.boxes.shrink_to_fit();
        out.atoms.shrink_to_fit();
        out.text.shrink_to_fit();
        out
    }

    /// Number of block boxes (including anonymous ones).
    pub fn box_count(&self) -> usize {
        self.boxes.len()
    }

    /// Number of inline atoms.
    pub fn atom_count(&self) -> usize {
        self.atoms.len()
    }

    /// Bytes reserved by the box tree (capacity based).
    pub fn memory_bytes(&self) -> usize {
        self.boxes.capacity() * std::mem::size_of::<BoxNode>()
            + self.atoms.capacity() * std::mem::size_of::<Atom>()
            + self.inline_boxes.capacity() * std::mem::size_of::<InlineBox>()
            + self.text.capacity()
    }

    /// Diagnostics from building (unsupported content, limits).
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Lays the tree out in a viewport of `width` × `height` CSS px.
    /// Use the same metrics as for [`BoxTree::build`].
    pub fn layout(
        &self,
        styles: &Styles,
        metrics: &dyn FontMetrics,
        width: u32,
        height: u32,
        limits: &LayoutLimits,
    ) -> Result<LayoutTree, LayoutError> {
        if width > limits.max_viewport_px || height > limits.max_viewport_px {
            return Err(LayoutError::ViewportTooLarge {
                width: u64::from(width),
                height: u64::from(height),
                limit: limits.max_viewport_px,
            });
        }
        let vw = (width as Lu).saturating_mul(LU_PER_PX);
        let vh = (height as Lu).saturating_mul(LU_PER_PX);
        let mut l = Layouter {
            tree: self,
            styles,
            metrics,
            geo: vec![Geo::default(); self.boxes.len()],
            out: LayoutTree {
                boxes: Vec::with_capacity(self.boxes.len()),
                lines: Vec::new(),
                fragments: Vec::new(),
                decorations: Vec::new(),
                text: String::new(),
                viewport: (width, height),
                document_height: 0,
                document_width: 0,
                doc_id: self.doc_id,
                block_layouts: 0,
            },
            line_geo: Vec::new(),
        };
        if !self.boxes.is_empty() {
            let r = l.layout_block(0, vw, Some(vh), true);
            let g = &mut l.geo[0];
            g.x = g.margin[3];
            g.y = g.margin[0];
            let _ = r;
            l.finish();
        }
        Ok(l.out)
    }
}

/// Collapsing margins: the largest positive and the most negative.
#[derive(Clone, Copy, Debug, Default)]
struct Strut {
    pos: Lu,
    neg: Lu,
}

impl Strut {
    fn of(m: Lu) -> Strut {
        let mut s = Strut::default();
        s.add(m);
        s
    }
    fn add(&mut self, m: Lu) {
        if m > 0 {
            self.pos = self.pos.max(m);
        } else {
            self.neg = self.neg.min(m);
        }
    }
    fn merge(&mut self, o: Strut) {
        self.pos = self.pos.max(o.pos);
        self.neg = self.neg.min(o.neg);
    }
    fn value(&self) -> Lu {
        self.pos.saturating_add(self.neg)
    }
}

#[derive(Clone, Debug, Default)]
struct Geo {
    /// Border-box position relative to the parent's content box.
    x: Lu,
    y: Lu,
    w: Lu,
    h: Lu,
    margin: [Lu; 4],
    border: [Lu; 4],
    padding: [Lu; 4],
    /// Lines of this box (indices into `line_geo`).
    lines: Range<u32>,
}

struct BlockOut {
    mt: Strut,
    mb: Strut,
    self_collapsing: bool,
}

/// A line before conversion to page coordinates.
struct LineGeo {
    /// Top relative to the block's content box.
    y: Lu,
    height: Lu,
    baseline: Lu,
    width: Lu,
    frags: Range<u32>,
    decos: Range<u32>,
}

struct Layouter<'a> {
    tree: &'a BoxTree,
    styles: &'a Styles,
    metrics: &'a dyn FontMetrics,
    geo: Vec<Geo>,
    out: LayoutTree,
    line_geo: Vec<LineGeo>,
}

fn used_line_height(m: &dyn FontMetrics, s: &ComputedStyle) -> Lu {
    match s.line_height {
        LineHeight::Normal => m.normal_line_height(s.font_size),
        LineHeight::Number(n) => {
            (i64::from(s.font_size) * i64::from(n) / 1024).clamp(0, i64::from(Lu::MAX)) as Lu
        }
        LineHeight::Length(l) => l.max(0),
    }
}

/// Above-baseline and below-baseline extents of an inline box's line box
/// contribution (CSS 2.1 §10.8.1, half-leading).
fn line_extent(m: &dyn FontMetrics, s: &ComputedStyle) -> (Lu, Lu) {
    let lh = used_line_height(m, s);
    let a = m.ascent(s.font_size);
    let d = m.descent(s.font_size);
    let half = lh.saturating_sub(a.saturating_add(d)).div_euclid(2);
    let top = a.saturating_add(half);
    (top, lh.saturating_sub(top))
}

fn sides(sizes: &[Size; 4], base: Lu) -> [Lu; 4] {
    let mut out = [0; 4];
    for i in 0..4 {
        out[i] = sizes[i].resolve(Some(base)).unwrap_or(0);
    }
    out
}

impl Layouter<'_> {
    fn style(&self, i: u32) -> &ComputedStyle {
        self.styles.by_index(i)
    }

    /// Lays out block `bi` in a containing block of width `cb_w` (and height
    /// `cb_h` when definite). Sets the box's size and edges; the caller sets
    /// its position.
    fn layout_block(&mut self, bi: u32, cb_w: Lu, cb_h: Option<Lu>, is_root: bool) -> BlockOut {
        self.out.block_layouts += 1;
        let node = self.tree.boxes[bi as usize].clone();
        let anon = node.kind == BoxKind::Anonymous;
        let st = self.style(node.style).clone();
        let (margin_spec, padding, border) = if anon {
            ([Size::Length(0); 4], [0; 4], [0; 4])
        } else {
            (st.margin, sides(&st.padding, cb_w), st.border_width)
        };
        let edges_h = padding[1]
            .saturating_add(padding[3])
            .saturating_add(border[1])
            .saturating_add(border[3]);
        let edges_v = padding[0]
            .saturating_add(padding[2])
            .saturating_add(border[0])
            .saturating_add(border[2]);
        let ml_spec = margin_spec[3].resolve(Some(cb_w));
        let mr_spec = margin_spec[1].resolve(Some(cb_w));
        let content_adjust = |w: Lu, sizing: BoxSizing| -> Lu {
            if sizing == BoxSizing::BorderBox {
                (w - edges_h).max(0)
            } else {
                w.max(0)
            }
        };
        let (width_spec, min_w, max_w) = if anon {
            (None, 0, None)
        } else {
            (
                st.width
                    .resolve(Some(cb_w))
                    .map(|w| content_adjust(w, st.box_sizing)),
                st.min_width
                    .resolve(Some(cb_w))
                    .map(|w| content_adjust(w, st.box_sizing))
                    .unwrap_or(0),
                st.max_width
                    .resolve(Some(cb_w))
                    .map(|w| content_adjust(w, st.box_sizing)),
            )
        };
        let solve = |w: Option<Lu>| -> (Lu, Lu, Lu) {
            match w {
                None => {
                    let ml = ml_spec.unwrap_or(0);
                    let mr = mr_spec.unwrap_or(0);
                    let w = cb_w
                        .saturating_sub(edges_h)
                        .saturating_sub(ml)
                        .saturating_sub(mr);
                    if w < 0 {
                        (ml, 0, cb_w.saturating_sub(edges_h).saturating_sub(ml))
                    } else {
                        (ml, w, mr)
                    }
                }
                Some(w) => {
                    let rest = cb_w.saturating_sub(edges_h).saturating_sub(w);
                    match (ml_spec, mr_spec) {
                        (None, None) => {
                            if rest >= 0 {
                                (rest / 2, w, rest - rest / 2)
                            } else {
                                (0, w, rest)
                            }
                        }
                        (None, Some(mr)) => (rest.saturating_sub(mr), w, mr),
                        (Some(ml), _) => (ml, w, rest.saturating_sub(ml)),
                    }
                }
            }
        };
        let mut used = solve(width_spec);
        if let Some(mx) = max_w
            && used.1 > mx
        {
            used = solve(Some(mx));
        }
        if used.1 < min_w {
            used = solve(Some(min_w));
        }
        let (ml, content_w, mr) = used;
        let mt = margin_spec[0].resolve(Some(cb_w)).unwrap_or(0);
        let mb = margin_spec[2].resolve(Some(cb_w)).unwrap_or(0);

        // Definite height for percentages of children.
        let spec_h = if anon {
            None
        } else {
            st.height.resolve(cb_h).map(|h| {
                if st.box_sizing == BoxSizing::BorderBox {
                    (h - edges_v).max(0)
                } else {
                    h.max(0)
                }
            })
        };
        let min_h = if anon {
            0
        } else {
            st.min_height
                .resolve(cb_h)
                .map(|h| {
                    if st.box_sizing == BoxSizing::BorderBox {
                        (h - edges_v).max(0)
                    } else {
                        h
                    }
                })
                .unwrap_or(0)
        };
        let max_h = if anon {
            None
        } else {
            st.max_height.resolve(cb_h).map(|h| {
                if st.box_sizing == BoxSizing::BorderBox {
                    (h - edges_v).max(0)
                } else {
                    h
                }
            })
        };
        let child_cb_h = spec_h.map(|h| {
            let h = max_h.map_or(h, |m| h.min(m));
            h.max(min_h)
        });

        let collapse_top = !is_root && !node.bfc && padding[0] == 0 && border[0] == 0;
        let collapse_bottom = !is_root
            && !node.bfc
            && padding[2] == 0
            && border[2] == 0
            && matches!(st.height, Size::Auto);

        let mut top_strut = Strut::of(mt);
        let mut bottom_strut = Strut::of(mb);
        let content_h: Lu;
        let mut self_collapsing = false;
        let has_atoms = !node.atoms.is_empty();
        if has_atoms {
            let lines = self.layout_lines(bi, content_w);
            content_h = lines;
            if self.geo[bi as usize].lines.is_empty() {
                // No line boxes: behaves like an empty block.
                self_collapsing =
                    collapse_top && collapse_bottom && spec_h.unwrap_or(0) == 0 && min_h == 0;
            }
        } else {
            let mut strut = Strut::default();
            let mut at_top = collapse_top;
            let mut cursor: Lu = 0;
            let mut c = bi + 1;
            let end = node.subtree_end;
            while c < end {
                let next = self.tree.boxes[c as usize].subtree_end;
                let r = self.layout_block(c, content_w, child_cb_h, false);
                let cm_left = self.geo[c as usize].margin[3];
                strut.merge(r.mt);
                if r.self_collapsing {
                    strut.merge(r.mb);
                    let y = if at_top {
                        0
                    } else {
                        cursor.saturating_add(strut.value())
                    };
                    let g = &mut self.geo[c as usize];
                    g.x = cm_left;
                    g.y = y;
                    c = next;
                    continue;
                }
                let y = if at_top {
                    top_strut.merge(strut);
                    at_top = false;
                    0
                } else {
                    cursor.saturating_add(strut.value())
                };
                let g = &mut self.geo[c as usize];
                g.x = cm_left;
                g.y = y;
                cursor = y.saturating_add(g.h);
                strut = r.mb;
                c = next;
            }
            if at_top {
                // Only self-collapsing children (or none): their margins
                // pass through the top.
                if collapse_bottom && spec_h.unwrap_or(0) == 0 && min_h == 0 {
                    self_collapsing = true;
                    top_strut.merge(strut);
                } else {
                    top_strut.merge(strut);
                }
                content_h = 0;
            } else if collapse_bottom {
                bottom_strut.merge(strut);
                content_h = cursor;
            } else {
                content_h = cursor.saturating_add(strut.value()).max(0);
            }
        }
        let mut h = spec_h.unwrap_or(content_h);
        if let Some(m) = max_h {
            h = h.min(m);
        }
        h = h.max(min_h).max(0);
        if self_collapsing {
            top_strut.merge(bottom_strut);
            bottom_strut = top_strut;
        }
        let g = &mut self.geo[bi as usize];
        g.w = content_w.saturating_add(edges_h);
        g.h = h.saturating_add(edges_v);
        g.margin = [mt, mr, mb, ml];
        g.border = border;
        g.padding = padding;
        BlockOut {
            mt: top_strut,
            mb: bottom_strut,
            self_collapsing,
        }
    }

    /// Breaks the block's atoms into lines of width `avail`. Returns the
    /// total line height.
    fn layout_lines(&mut self, bi: u32, avail: Lu) -> Lu {
        let b = &self.tree.boxes[bi as usize];
        let atoms = &self.tree.atoms[b.atoms.start as usize..b.atoms.end as usize];
        let block_style = self.styles.by_index(b.style).clone();
        let strut = line_extent(self.metrics, &block_style);
        let first_line = u32::try_from(self.line_geo.len()).unwrap_or(NONE);
        let mut y: Lu = 0;
        let n = atoms.len();
        // Resolved inline edges for Open/Close atoms.
        let edge = |a: &Atom, s: &ComputedStyle| -> (Lu, Lu, Lu) {
            let side = if a.kind == AtomKind::Open { 3 } else { 1 };
            let m = s.margin[side].resolve(Some(avail)).unwrap_or(0);
            let p = s.padding[side].resolve(Some(avail)).unwrap_or(0);
            (m, s.border_width[side], p)
        };
        let width_of = |a: &Atom, x: Lu, styles: &Styles, metrics: &dyn FontMetrics| -> Lu {
            match a.kind {
                AtomKind::Open | AtomKind::Close => {
                    let (m, b, p) = edge(a, styles.by_index(a.style));
                    m.saturating_add(b).saturating_add(p)
                }
                AtomKind::Tab => {
                    let s = styles.by_index(a.style);
                    let stop = metrics
                        .measure(" ", s.font_size, s.is_bold(), s.family)
                        .saturating_mul(8)
                        .max(1);
                    let next = (x.div_euclid(stop) + 1).saturating_mul(stop);
                    next.saturating_sub(x)
                }
                _ => a.width,
            }
        };
        let mut i = 0;
        let mut items: Vec<(usize, Lu)> = Vec::new();
        while i < n {
            // Skip collapsible spaces at the line start.
            while i < n
                && matches!(
                    atoms[i].kind,
                    AtomKind::Space {
                        collapsible: true,
                        ..
                    }
                )
            {
                i += 1;
            }
            if i >= n {
                break;
            }
            items.clear();
            let mut w: Lu = 0;
            let mut last_break: Option<(usize, usize, Lu)> = None;
            let mut forced = false;
            let mut j = i;
            while j < n {
                let a = &atoms[j];
                match a.kind {
                    AtomKind::Break => {
                        forced = true;
                        j += 1;
                        break;
                    }
                    AtomKind::Space { wrap, .. } => {
                        let aw = a.width;
                        items.push((j, aw));
                        w = w.saturating_add(aw);
                        if wrap {
                            last_break = Some((items.len(), j + 1, w));
                        }
                        j += 1;
                    }
                    _ => {
                        let aw = width_of(a, w, self.styles, self.metrics);
                        let nw = w.saturating_add(aw);
                        let visible = !matches!(a.kind, AtomKind::Open | AtomKind::Close) || aw > 0;
                        if visible
                            && nw > avail
                            && let Some((count, next, _)) = last_break
                        {
                            items.truncate(count);
                            j = next;
                            break;
                        }
                        items.push((j, aw));
                        w = nw;
                        j += 1;
                    }
                }
            }
            if j >= n && !forced && last_break.is_some() && w <= avail {
                // Everything fit.
            }
            // Trim trailing collapsible spaces.
            while let Some(&(k, _)) = items.last() {
                if matches!(
                    atoms[k].kind,
                    AtomKind::Space {
                        collapsible: true,
                        ..
                    }
                ) {
                    items.pop();
                } else {
                    break;
                }
            }
            let has_content = items.iter().any(|&(k, aw)| {
                !matches!(atoms[k].kind, AtomKind::Open | AtomKind::Close) || aw > 0
            });
            if has_content || forced {
                let lh = self.emit_line(
                    atoms,
                    &items,
                    y,
                    avail,
                    strut,
                    &block_style,
                    forced || j >= n,
                );
                y = y.saturating_add(lh);
            }
            i = j;
        }
        let last_line = u32::try_from(self.line_geo.len()).unwrap_or(NONE);
        self.geo[bi as usize].lines = first_line..last_line;
        y
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_line(
        &mut self,
        atoms: &[Atom],
        items: &[(usize, Lu)],
        y: Lu,
        avail: Lu,
        strut: (Lu, Lu),
        block_style: &ComputedStyle,
        last: bool,
    ) -> Lu {
        let (mut top, mut bottom) = strut;
        let mut last_style = NONE;
        for &(k, _) in items {
            let a = &atoms[k];
            if a.style != last_style && a.style != NONE {
                last_style = a.style;
                let (t, b) = line_extent(self.metrics, self.styles.by_index(a.style));
                top = top.max(t);
                bottom = bottom.max(b);
            }
        }
        let height = top.saturating_add(bottom);
        let baseline = y.saturating_add(top);
        let content: Lu = items.iter().fold(0, |s: Lu, &(_, w)| s.saturating_add(w));
        let extra = avail.saturating_sub(content).max(0);
        let mut offset = match block_style.text_align {
            TextAlign::Left | TextAlign::Justify => 0,
            TextAlign::Right => extra,
            TextAlign::Center => extra / 2,
        };
        if content > avail {
            offset = 0;
        }
        // Justification: spread the extra space over the spaces of every
        // line except the last one of the paragraph.
        let mut justify_spaces = 0i64;
        if block_style.text_align == TextAlign::Justify && !last && extra > 0 {
            justify_spaces = items
                .iter()
                .filter(|&&(k, _)| matches!(atoms[k].kind, AtomKind::Space { .. }))
                .count() as i64;
        }
        let frag_start = u32::try_from(self.out.fragments.len()).unwrap_or(NONE);
        let deco_start = u32::try_from(self.out.decorations.len()).unwrap_or(NONE);
        let mut x = offset;
        let mut space_seen = 0i64;
        // Open text fragment: (node, style, x, width, text start).
        let mut open: Option<(u32, u32, Lu, Lu, u32)> = None;
        // Decorated inline boxes on this line: (ib, start, end, has_open, has_close).
        let mut decos: Vec<(u32, Lu, Lu, bool, bool)> = Vec::new();
        let flush = |open: &mut Option<(u32, u32, Lu, Lu, u32)>, out: &mut LayoutTree| {
            if let Some((node, style, fx, fw, ts)) = open.take() {
                out.fragments.push(Fragment {
                    node: out.handle(node),
                    style,
                    x: fx,
                    y: baseline,
                    width: fw,
                    text: ts..u32::try_from(out.text.len()).unwrap_or(NONE),
                });
            }
        };
        for &(k, aw) in items {
            let a = &atoms[k];
            let mut aw = aw;
            if justify_spaces > 0 && matches!(a.kind, AtomKind::Space { .. }) {
                let e = i64::from(extra);
                let share = e / justify_spaces + i64::from(space_seen < e % justify_spaces);
                aw = aw.saturating_add(share as Lu);
                space_seen += 1;
            }
            // Decorations of every decorated inline box around this atom.
            let mut d = if a.ib == NONE {
                NONE
            } else {
                self.tree.inline_boxes[a.ib as usize].decorated
            };
            while d != NONE {
                let (sx, ex) = match a.kind {
                    AtomKind::Open if a.ib == d => {
                        let s = self.styles.by_index(a.style);
                        let m = s.margin[3].resolve(Some(avail)).unwrap_or(0);
                        (x.saturating_add(m), x.saturating_add(aw))
                    }
                    AtomKind::Close if a.ib == d => {
                        let s = self.styles.by_index(a.style);
                        let m = s.margin[1].resolve(Some(avail)).unwrap_or(0);
                        (x, x.saturating_add(aw).saturating_sub(m))
                    }
                    _ => (x, x.saturating_add(aw)),
                };
                let is_open = a.kind == AtomKind::Open && a.ib == d;
                let is_close = a.kind == AtomKind::Close && a.ib == d;
                match decos.iter_mut().find(|e| e.0 == d) {
                    Some(e) => {
                        e.2 = e.2.max(ex);
                        e.4 |= is_close;
                    }
                    None => decos.push((d, sx, ex, is_open, is_close)),
                }
                let parent = self.tree.inline_boxes[d as usize].parent;
                d = if parent == NONE {
                    NONE
                } else {
                    self.tree.inline_boxes[parent as usize].decorated
                };
            }
            match a.kind {
                AtomKind::Open | AtomKind::Close | AtomKind::Break => {
                    flush(&mut open, &mut self.out);
                }
                _ => {
                    let txt = &self.tree.text[a.text_start as usize..a.text_end as usize];
                    let same = open.is_some_and(|(n, s, _, _, _)| n == a.node && s == a.style);
                    if !same {
                        flush(&mut open, &mut self.out);
                        let ts = u32::try_from(self.out.text.len()).unwrap_or(NONE);
                        open = Some((a.node, a.style, x, 0, ts));
                    }
                    if a.kind == AtomKind::Tab {
                        self.out.text.push(' ');
                    } else {
                        self.out.text.push_str(txt);
                    }
                    if let Some(o) = open.as_mut() {
                        o.3 = o.3.saturating_add(aw);
                    }
                }
            }
            x = x.saturating_add(aw);
        }
        flush(&mut open, &mut self.out);
        for (ib, sx, ex, has_open, has_close) in decos {
            let ibx = &self.tree.inline_boxes[ib as usize];
            let s = self.styles.by_index(ibx.style);
            let a = self.metrics.ascent(s.font_size);
            let dsc = self.metrics.descent(s.font_size);
            let pt = s.padding[0].resolve(Some(avail)).unwrap_or(0);
            let pb = s.padding[2].resolve(Some(avail)).unwrap_or(0);
            let top_y = baseline
                .saturating_sub(a)
                .saturating_sub(pt)
                .saturating_sub(s.border_width[0]);
            let bot_y = baseline
                .saturating_add(dsc)
                .saturating_add(pb)
                .saturating_add(s.border_width[2]);
            let mut border = s.border_width;
            if !has_open {
                border[3] = 0;
            }
            if !has_close {
                border[1] = 0;
            }
            self.out.decorations.push(Decoration {
                node: self.out.handle(ibx.node),
                style: ibx.style,
                rect: Rect {
                    x: sx,
                    y: top_y,
                    w: ex.saturating_sub(sx).max(0),
                    h: bot_y.saturating_sub(top_y).max(0),
                },
                border,
            });
        }
        let frag_end = u32::try_from(self.out.fragments.len()).unwrap_or(NONE);
        let deco_end = u32::try_from(self.out.decorations.len()).unwrap_or(NONE);
        self.line_geo.push(LineGeo {
            y,
            height,
            baseline,
            width: content,
            frags: frag_start..frag_end,
            decos: deco_start..deco_end,
        });
        let _ = x;
        height
    }

    /// Converts relative geometry to page coordinates and records boxes,
    /// lines and the document extent.
    fn finish(&mut self) {
        let n = self.tree.boxes.len();
        // Content-box origin of each box, computed top-down.
        let mut origin: Vec<(Lu, Lu)> = vec![(0, 0); n];
        let mut parent_of: Vec<u32> = vec![NONE; n];
        let mut stack: Vec<u32> = Vec::new();
        let mut doc_bottom: Lu = 0;
        let mut doc_right: Lu = 0;
        // Clip rectangle of the nearest clipping ancestor (for the extent).
        let mut clip_stack: Vec<(u32, Rect)> = Vec::new();
        for i in 0..n {
            while let Some(&top) = stack.last() {
                if (i as u32) < self.tree.boxes[top as usize].subtree_end {
                    break;
                }
                stack.pop();
            }
            while let Some(&(owner, _)) = clip_stack.last() {
                if (i as u32) < self.tree.boxes[owner as usize].subtree_end {
                    break;
                }
                clip_stack.pop();
            }
            let parent = stack.last().copied().unwrap_or(NONE);
            parent_of[i] = parent;
            let (px, py) = if parent == NONE {
                (0, 0)
            } else {
                origin[parent as usize]
            };
            let g = &self.geo[i];
            let bx = px.saturating_add(g.x);
            let by = py.saturating_add(g.y);
            let border_box = Rect {
                x: bx,
                y: by,
                w: g.w.max(0),
                h: g.h.max(0),
            };
            origin[i] = (
                bx.saturating_add(g.border[3]).saturating_add(g.padding[3]),
                by.saturating_add(g.border[0]).saturating_add(g.padding[0]),
            );
            let node = &self.tree.boxes[i];
            let clips = node.kind == BoxKind::Block && self.style(node.style).overflow.clips();
            let visible = clip_stack.last().map(|(_, c)| border_box.intersect(c));
            let extent = visible.unwrap_or(border_box);
            if extent.h > 0 || extent.w > 0 {
                doc_bottom = doc_bottom.max(extent.bottom());
                doc_right = doc_right.max(extent.right());
            }
            // Lines.
            let line_start = u32::try_from(self.out.lines.len()).unwrap_or(NONE);
            let (cx, cy) = origin[i];
            let content_w =
                g.w.saturating_sub(g.border[1])
                    .saturating_sub(g.border[3])
                    .saturating_sub(g.padding[1])
                    .saturating_sub(g.padding[3]);
            for li in g.lines.clone() {
                let lg = &self.line_geo[li as usize];
                let rect = Rect {
                    x: cx,
                    y: cy.saturating_add(lg.y),
                    w: content_w.max(0),
                    h: lg.height,
                };
                for f in &mut self.out.fragments[lg.frags.start as usize..lg.frags.end as usize] {
                    f.x = f.x.saturating_add(cx);
                    f.y = f.y.saturating_add(cy);
                    let fr = Rect {
                        x: f.x,
                        y: rect.y,
                        w: f.width,
                        h: rect.h,
                    };
                    let fr = clip_stack.last().map_or(fr, |(_, c)| fr.intersect(c));
                    if fr.w > 0 && fr.h > 0 {
                        doc_right = doc_right.max(fr.right());
                        doc_bottom = doc_bottom.max(fr.bottom());
                    }
                }
                for d in &mut self.out.decorations[lg.decos.start as usize..lg.decos.end as usize] {
                    d.rect.x = d.rect.x.saturating_add(cx);
                    d.rect.y = d.rect.y.saturating_add(cy);
                }
                let lr = clip_stack.last().map_or(rect, |(_, c)| rect.intersect(c));
                if lr.h > 0 {
                    doc_bottom = doc_bottom.max(lr.bottom());
                }
                self.out.lines.push(LineBox {
                    block: i as u32,
                    rect,
                    baseline: cy.saturating_add(lg.baseline),
                    content_width: lg.width,
                    fragments: lg.frags.clone(),
                    decorations: lg.decos.clone(),
                });
            }
            let line_end = u32::try_from(self.out.lines.len()).unwrap_or(NONE);
            self.out.boxes.push(LaidBox {
                node: if node.node == NONE {
                    None
                } else {
                    Some(self.out.handle(node.node))
                },
                style: node.style,
                anonymous: node.kind == BoxKind::Anonymous,
                parent: if parent == NONE { None } else { Some(parent) },
                border_box,
                margin: g.margin,
                border: g.border,
                padding: g.padding,
                clips,
                lines: line_start..line_end,
                subtree_end: node.subtree_end,
            });
            if clips {
                let pad = Rect {
                    x: bx.saturating_add(g.border[3]),
                    y: by.saturating_add(g.border[0]),
                    w: g.w
                        .saturating_sub(g.border[1])
                        .saturating_sub(g.border[3])
                        .max(0),
                    h: g.h
                        .saturating_sub(g.border[0])
                        .saturating_sub(g.border[2])
                        .max(0),
                };
                let c = clip_stack.last().map_or(pad, |(_, p)| pad.intersect(p));
                clip_stack.push((i as u32, c));
            }
            stack.push(i as u32);
        }
        // The root's margin box bottom always counts.
        if let Some(r) = self.out.boxes.first() {
            doc_bottom = doc_bottom.max(r.border_box.bottom().saturating_add(r.margin[2].max(0)));
            doc_right = doc_right.max(r.border_box.right().saturating_add(r.margin[1].max(0)));
        }
        let _ = parent_of;
        self.out.document_height = doc_bottom.max(0);
        self.out.document_width = doc_right.max(0);
    }
}

/// A laid-out block box in page coordinates.
#[derive(Clone, Debug)]
pub struct LaidBox {
    /// The element, or `None` for an anonymous block.
    pub node: Option<NodeId>,
    /// Index of the computed style ([`Styles::by_index`]). Anonymous boxes
    /// carry their parent's style but paint nothing of it.
    pub style: u32,
    /// Anonymous block wrapping inline content.
    pub anonymous: bool,
    /// Index of the parent box.
    pub parent: Option<u32>,
    /// Border box.
    pub border_box: Rect,
    /// Used margins: top, right, bottom, left.
    pub margin: [Lu; 4],
    /// Used border widths: top, right, bottom, left.
    pub border: [Lu; 4],
    /// Used padding: top, right, bottom, left.
    pub padding: [Lu; 4],
    /// Clips descendants to its padding box (`overflow` other than visible).
    pub clips: bool,
    /// Its line boxes ([`LayoutTree::lines`]).
    pub lines: Range<u32>,
    /// One past the last box of its subtree (boxes are in tree order).
    pub subtree_end: u32,
}

impl LaidBox {
    /// Padding box.
    pub fn padding_box(&self) -> Rect {
        let b = &self.border_box;
        Rect {
            x: b.x.saturating_add(self.border[3]),
            y: b.y.saturating_add(self.border[0]),
            w: b.w
                .saturating_sub(self.border[1])
                .saturating_sub(self.border[3])
                .max(0),
            h: b.h
                .saturating_sub(self.border[0])
                .saturating_sub(self.border[2])
                .max(0),
        }
    }

    /// Content box.
    pub fn content_box(&self) -> Rect {
        let p = self.padding_box();
        Rect {
            x: p.x.saturating_add(self.padding[3]),
            y: p.y.saturating_add(self.padding[0]),
            w: p.w
                .saturating_sub(self.padding[1])
                .saturating_sub(self.padding[3])
                .max(0),
            h: p.h
                .saturating_sub(self.padding[0])
                .saturating_sub(self.padding[2])
                .max(0),
        }
    }
}

/// A line box in page coordinates.
#[derive(Clone, Debug)]
pub struct LineBox {
    /// Index of the block box that owns the line.
    pub block: u32,
    /// The line box: the block's content width and the line's height.
    pub rect: Rect,
    /// Baseline position.
    pub baseline: Lu,
    /// Width of the content placed on the line (after trimming spaces).
    pub content_width: Lu,
    /// Its text fragments ([`LayoutTree::fragments`]).
    pub fragments: Range<u32>,
    /// Its inline-box decorations ([`LayoutTree::decorations`]).
    pub decorations: Range<u32>,
}

/// A run of text from one text node with one style, on one line.
#[derive(Clone, Debug)]
pub struct Fragment {
    /// The text node.
    pub node: NodeId,
    /// Computed style index.
    pub style: u32,
    /// Left edge.
    pub x: Lu,
    /// Baseline.
    pub y: Lu,
    /// Advance width (including justification).
    pub width: Lu,
    /// Byte range of its text (read it with [`LayoutTree::fragment_text`]).
    pub text: Range<u32>,
}

/// Background and borders of one inline element on one line.
#[derive(Clone, Debug)]
pub struct Decoration {
    /// The inline element.
    pub node: NodeId,
    /// Its computed style index.
    pub style: u32,
    /// Border box of this piece.
    pub rect: Rect,
    /// Border widths drawn on this piece (left and right only on the first
    /// and last piece).
    pub border: [Lu; 4],
}

/// The result of layout at one viewport size.
pub struct LayoutTree {
    boxes: Vec<LaidBox>,
    lines: Vec<LineBox>,
    fragments: Vec<Fragment>,
    decorations: Vec<Decoration>,
    text: String,
    viewport: (u32, u32),
    document_height: Lu,
    document_width: Lu,
    doc_id: crate::dom::DocumentId,
    block_layouts: usize,
}

impl std::fmt::Debug for LayoutTree {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LayoutTree")
            .field("viewport", &self.viewport)
            .field("boxes", &self.boxes.len())
            .field("lines", &self.lines.len())
            .field("document_height", &self.document_height)
            .finish()
    }
}

/// One line as text, for tests and the `--lines` output.
#[derive(Clone, PartialEq, Debug)]
pub struct LineInfo {
    /// Top of the line box in CSS px (exact when the layout is whole px).
    pub top_px: f64,
    /// Line box height in CSS px.
    pub height_px: f64,
    /// Left edge of the first fragment in CSS px.
    pub left_px: f64,
    /// Content width in CSS px.
    pub width_px: f64,
    /// The rendered text: words separated by the spaces kept on the line.
    pub text: String,
}

fn lu_px(v: Lu) -> f64 {
    f64::from(v) / f64::from(LU_PER_PX)
}

impl LayoutTree {
    fn handle(&self, index: u32) -> NodeId {
        NodeId::from_parts(self.doc_id, index)
    }

    /// Block boxes in tree order.
    pub fn boxes(&self) -> &[LaidBox] {
        &self.boxes
    }

    /// Line boxes in document order.
    pub fn lines(&self) -> &[LineBox] {
        &self.lines
    }

    /// Text fragments in document order.
    pub fn fragments(&self) -> &[Fragment] {
        &self.fragments
    }

    /// Inline-box decorations.
    pub fn decorations(&self) -> &[Decoration] {
        &self.decorations
    }

    /// Text of a fragment.
    pub fn fragment_text(&self, f: &Fragment) -> &str {
        &self.text[f.text.start as usize..f.text.end as usize]
    }

    /// Text of a line (its fragments in order).
    pub fn line_text(&self, l: &LineBox) -> String {
        let mut s = String::new();
        for f in &self.fragments[l.fragments.start as usize..l.fragments.end as usize] {
            s.push_str(self.fragment_text(f));
        }
        s
    }

    /// Every line as [`LineInfo`].
    pub fn line_infos(&self) -> Vec<LineInfo> {
        self.lines
            .iter()
            .map(|l| {
                let frags = &self.fragments[l.fragments.start as usize..l.fragments.end as usize];
                LineInfo {
                    top_px: lu_px(l.rect.y),
                    height_px: lu_px(l.rect.h),
                    left_px: lu_px(frags.first().map_or(l.rect.x, |f| f.x)),
                    width_px: lu_px(l.content_width),
                    text: self.line_text(l),
                }
            })
            .collect()
    }

    /// How many times a block box was laid out. Layout is a single pass,
    /// so this equals the number of block boxes (regression R09).
    pub fn block_layout_count(&self) -> usize {
        self.block_layouts
    }

    /// Viewport size in CSS px.
    pub fn viewport(&self) -> (u32, u32) {
        self.viewport
    }

    /// Height of the scrollable document (layout units): the root's margin
    /// box and any visible overflow.
    pub fn document_height(&self) -> Lu {
        self.document_height
    }

    /// Width of the document including visible overflow (layout units).
    pub fn document_width(&self) -> Lu {
        self.document_width
    }

    /// Largest vertical scroll offset in whole CSS px:
    /// `max(0, ceil(document height) - viewport height)`.
    pub fn max_scroll_y(&self) -> u32 {
        let doc_px =
            (i64::from(self.document_height) + i64::from(LU_PER_PX) - 1) / i64::from(LU_PER_PX);
        (doc_px - i64::from(self.viewport.1)).clamp(0, i64::from(u32::MAX)) as u32
    }

    /// Clamps a requested scroll offset (which may be negative or too
    /// large) to `0..=max_scroll_y()`.
    pub fn clamp_scroll_y(&self, requested: i64) -> u32 {
        requested.clamp(0, i64::from(self.max_scroll_y())) as u32
    }

    /// The box generated by an element, if any.
    pub fn box_of(&self, node: NodeId) -> Option<&LaidBox> {
        self.boxes.iter().find(|b| b.node == Some(node))
    }

    /// Bytes reserved by the layout result (capacity based).
    pub fn memory_bytes(&self) -> usize {
        self.boxes.capacity() * std::mem::size_of::<LaidBox>()
            + self.lines.capacity() * std::mem::size_of::<LineBox>()
            + self.fragments.capacity() * std::mem::size_of::<Fragment>()
            + self.decorations.capacity() * std::mem::size_of::<Decoration>()
            + self.text.capacity()
    }

    /// Background colour of the canvas: the root element's background, or
    /// the body's when the root has none (CSS 2.1 §14.2), else white.
    /// Returns the colour and the box index whose background was used.
    pub fn canvas_background(&self, doc: &Document, styles: &Styles) -> (Rgba, Option<usize>) {
        let Some(root) = self.boxes.first() else {
            return (Rgba::WHITE, None);
        };
        let rs = styles.by_index(root.style);
        if rs.background_color.a > 0 {
            return (rs.background_color, Some(0));
        }
        if let Some(body) = doc.body()
            && let Some(i) = self
                .boxes
                .iter()
                .position(|b| b.node == Some(body) && b.parent == Some(0))
        {
            let bs = styles.by_index(self.boxes[i].style);
            if bs.background_color.a > 0 {
                return (bs.background_color, Some(i));
            }
        }
        (Rgba::WHITE, None)
    }
}
