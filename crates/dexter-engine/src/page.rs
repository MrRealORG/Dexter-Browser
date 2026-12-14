//! The headless pipeline: parse, style, lay out, paint (D04–D06).
//!
//! A [`Page`] owns one document and its computed styles and box tree. It
//! lays out again only when the viewport size changes and rebuilds the
//! display list only after a new layout; scrolling reuses both and only
//! repaints the visible rows.

use crate::dom::Document;
use crate::layout::{BoxTree, LayoutError, LayoutLimits, LayoutTree};
use crate::paint::{DisplayList, Frame, PaintError, PaintLimits, PaintStats, paint};
use crate::style::{StyleLimits, Styles, compute_styles_with};
use crate::text::{FontMetrics, MonoMetrics};
use crate::{Diagnostic, ParseError};

/// Why a frame could not be rendered.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RenderError {
    /// The viewport was rejected by layout.
    Layout(LayoutError),
    /// The surface was rejected by paint.
    Paint(PaintError),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::Layout(e) => write!(f, "layout: {e}"),
            RenderError::Paint(e) => write!(f, "paint: {e}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// Limits for every stage after parsing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct RenderLimits {
    /// Style stage.
    pub style: StyleLimits,
    /// Layout stage.
    pub layout: LayoutLimits,
    /// Paint stage.
    pub paint: PaintLimits,
}

/// Bytes held by each stage (capacity based, excluding the document).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct MemoryStats {
    /// Computed style tables.
    pub styles: usize,
    /// Box tree and measured atoms.
    pub box_tree: usize,
    /// Current layout result.
    pub layout: usize,
    /// Current display list.
    pub display_list: usize,
}

/// What [`Page::render`] did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RenderStats {
    /// Paint statistics (includes the frame buffer size).
    pub paint: PaintStats,
    /// Whether this call ran layout (viewport size changed).
    pub relayout: bool,
    /// Bytes held by the other stages.
    pub memory: MemoryStats,
}

/// A document ready to render.
pub struct Page {
    doc: Document,
    styles: Styles,
    boxes: BoxTree,
    metrics: Box<dyn FontMetrics>,
    limits: RenderLimits,
    current: Option<(u32, u32, LayoutTree, DisplayList)>,
    layouts: usize,
}

impl std::fmt::Debug for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Page")
            .field("doc", &self.doc)
            .field("boxes", &self.boxes)
            .field("layouts", &self.layouts)
            .finish()
    }
}

impl Page {
    /// Parses HTML and prepares it with the deterministic metrics and
    /// default limits.
    pub fn parse(html: &str) -> Result<Page, ParseError> {
        Ok(Page::new(crate::parse(html)?))
    }

    /// Prepares a parsed document with the deterministic metrics.
    pub fn new(doc: Document) -> Page {
        Page::with(doc, Box::new(MonoMetrics), RenderLimits::default())
    }

    /// Prepares a parsed document with custom metrics and limits.
    pub fn with(doc: Document, metrics: Box<dyn FontMetrics>, limits: RenderLimits) -> Page {
        let styles = compute_styles_with(&doc, &limits.style);
        let boxes = BoxTree::build_with(&doc, &styles, metrics.as_ref(), &limits.layout);
        Page {
            doc,
            styles,
            boxes,
            metrics,
            limits,
            current: None,
            layouts: 0,
        }
    }

    /// The document.
    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// Computed styles.
    pub fn styles(&self) -> &Styles {
        &self.styles
    }

    /// The box tree.
    pub fn box_tree(&self) -> &BoxTree {
        &self.boxes
    }

    /// The metrics in use.
    pub fn metrics(&self) -> &dyn FontMetrics {
        self.metrics.as_ref()
    }

    /// How many times layout has run.
    pub fn layout_count(&self) -> usize {
        self.layouts
    }

    /// Lays out at `width` × `height` CSS px (reusing the last layout when
    /// the size is unchanged).
    pub fn layout(&mut self, width: u32, height: u32) -> Result<&LayoutTree, LayoutError> {
        self.ensure(width, height)?;
        Ok(&self.current.as_ref().expect("layout present").2)
    }

    /// The most recent layout, if any.
    pub fn current_layout(&self) -> Option<&LayoutTree> {
        self.current.as_ref().map(|c| &c.2)
    }

    /// The display list of the most recent layout, without laying out.
    pub fn current_display_list(&self) -> Option<&DisplayList> {
        self.current.as_ref().map(|c| &c.3)
    }

    /// The display list for the current layout.
    pub fn display_list(&mut self, width: u32, height: u32) -> Result<&DisplayList, LayoutError> {
        self.ensure(width, height)?;
        Ok(&self.current.as_ref().expect("layout present").3)
    }

    fn ensure(&mut self, width: u32, height: u32) -> Result<bool, LayoutError> {
        if let Some((w, h, _, _)) = &self.current
            && *w == width
            && *h == height
        {
            return Ok(false);
        }
        // Drop the old layout first so two never coexist.
        self.current = None;
        let layout = self.boxes.layout(
            &self.styles,
            self.metrics.as_ref(),
            width,
            height,
            &self.limits.layout,
        )?;
        let list = DisplayList::build(&self.doc, &self.styles, &layout, self.metrics.as_ref());
        self.current = Some((width, height, layout, list));
        self.layouts += 1;
        Ok(true)
    }

    /// Renders the viewport at `scroll_y` (clamped to the scroll range) into
    /// `frame`, reusing its buffer.
    pub fn render(
        &mut self,
        width: u32,
        height: u32,
        scroll_y: i64,
        frame: &mut Frame,
    ) -> Result<RenderStats, RenderError> {
        // Check the surface before doing layout work for it.
        if let Err(e) =
            crate::paint::check_surface(u64::from(width), u64::from(height), &self.limits.paint)
        {
            *frame = Frame::new();
            return Err(RenderError::Paint(e));
        }
        let relayout = self.ensure(width, height).map_err(RenderError::Layout)?;
        let (_, _, layout, list) = self.current.as_ref().expect("layout present");
        let paint = paint(list, frame, width, height, scroll_y, &self.limits.paint)
            .map_err(RenderError::Paint)?;
        Ok(RenderStats {
            paint,
            relayout,
            memory: MemoryStats {
                styles: self.styles.memory_bytes(),
                box_tree: self.boxes.memory_bytes(),
                layout: layout.memory_bytes(),
                display_list: list.memory_bytes(),
            },
        })
    }

    /// Diagnostics from the document, styles and box tree, in that order.
    pub fn diagnostics(&self) -> Vec<&Diagnostic> {
        self.doc
            .diagnostics()
            .iter()
            .chain(self.styles.diagnostics())
            .chain(self.boxes.diagnostics())
            .collect()
    }
}

/// A display list with the viewport size it was built for.
pub(crate) type Retained = (u32, u32, DisplayList);

impl Page {
    /// Apply edits. On change, return the previous display list and its size
    /// so a retained frame can be repainted incrementally. The previous
    /// layout tree is dropped immediately.
    pub(crate) fn edit(
        &mut self,
        changes: &[crate::DomEdit<'_>],
    ) -> Result<Option<Option<Retained>>, &'static str> {
        if !self.doc.apply(changes)? {
            return Ok(None);
        }
        let old = self.current.take().map(|(w, h, _, list)| (w, h, list));
        self.styles = compute_styles_with(&self.doc, &self.limits.style);
        self.boxes = BoxTree::build_with(
            &self.doc,
            &self.styles,
            self.metrics.as_ref(),
            &self.limits.layout,
        );
        Ok(Some(old))
    }
}
