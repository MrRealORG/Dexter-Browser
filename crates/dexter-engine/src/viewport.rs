//! Event-driven presentation for a native host. The page has no mutable
//! public access here, so retained pixels always belong to one layout.
use crate::{
    DisplayList, Frame, Page, PaintStats, RenderError,
    paint::{Damage, damage, repaint_rows, scroll_rows},
};

/// Work performed by one call to [Viewport::update].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    /// No change. A window expose may still present the retained frame.
    Idle,
    /// At least one dimension is zero. No surface is held.
    Suspended,
    /// The entire viewport was rasterized, possibly reusing layout.
    Full {
        /// True if this call performed layout.
        relayout: bool,
        /// Work performed by paint.
        paint: PaintStats,
    },
    /// A document edit changed only some rows. They were cleared and
    /// repainted in the retained frame. Present at least rows
    /// `top..top + rows`.
    Damage {
        /// First repainted viewport row.
        top: u32,
        /// Number of repainted rows. Zero when the change is offscreen.
        rows: u32,
        /// Work performed by paint.
        paint: PaintStats,
    },
    /// Retained pixels were moved and only the exposed strip was painted.
    /// Present the whole frame unless the host also moves its own pixels.
    Scroll {
        /// Previous absolute scroll position in CSS pixels.
        from: u32,
        /// Number of newly painted rows.
        rows: u32,
        /// Statistics for the strip, including the new scroll position.
        paint: PaintStats,
    },
}

/// A single page, its pending window events and one reusable CPU surface.
/// Collect events first, then update once before presentation. No timer or
/// background thread is needed. All dimensions use CSS pixels at scale one.
///
/// ```
/// use dexter_engine::{Page, Viewport, Update};
/// let mut view = Viewport::new(Page::parse("<div style='height:500px'>Hi</div>").unwrap());
/// view.resize(320, 160);
/// assert!(matches!(view.update().unwrap(), Update::Full { .. }));
/// view.scroll_by(8);
/// assert!(matches!(view.update().unwrap(), Update::Scroll { rows: 8, .. }));
/// assert_eq!(view.update().unwrap(), Update::Idle);
/// ```
#[derive(Debug)]
pub struct Viewport {
    page: Page,
    frame: Frame,
    size: (u32, u32),
    offset: u32,
    requested: i64,
    pending: bool,
    wheel_remainder: i64,
    // Display list painted into the retained frame before an edit.
    previous: Option<DisplayList>,
}

impl Viewport {
    /// Start suspended. Supply the client size with [Self::resize].
    pub fn new(page: Page) -> Self {
        Self {
            page,
            frame: Frame::new(),
            size: (0, 0),
            offset: 0,
            requested: 0,
            pending: false,
            wheel_remainder: 0,
            previous: None,
        }
    }

    /// Read the current document or inspect its last layout.
    pub fn page(&self) -> &Page {
        &self.page
    }

    /// Discard the old document and pixels, retaining the client size.
    pub fn replace(&mut self, page: Page) {
        self.page = page;
        self.frame = Frame::new();
        self.previous = None;
        self.offset = 0;
        self.requested = 0;
        self.wheel_remainder = 0;
        self.pending = self.active();
    }

    fn active(&self) -> bool {
        self.size.0 != 0 && self.size.1 != 0
    }

    /// Queue the most recent size. A zero dimension immediately releases
    /// the surface but preserves the page and last scroll offset.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.size = (width, height);
        self.pending = true;
        if !self.active() {
            self.frame = Frame::new();
            self.previous = None;
            self.pending = false;
        }
    }

    /// Queue a position. Use i64::MAX for End and zero for Home.
    pub fn scroll_to(&mut self, y: i64) {
        self.requested = match self.page.current_layout() {
            Some(tree)
                if (self.frame.width(), self.frame.height()) == self.size && self.active() =>
            {
                i64::from(tree.clamp_scroll_y(y))
            }
            _ => y.max(0),
        };
        self.pending = self.active();
    }

    /// Accumulate a signed wheel or keyboard delta. Positive means down.
    pub fn scroll_by(&mut self, delta: i64) {
        self.scroll_to(self.requested.saturating_add(delta));
    }

    /// Queue vertical wheel input in units of 1/120 of a detent.
    /// Positive wheel motion scrolls toward the top. Preserve subpixel
    /// precision across events. The host supplies its configured step.
    pub fn wheel(&mut self, units: i32, pixels_per_detent: u32) {
        if !self.active() || pixels_per_detent == 0 {
            return;
        }
        let numerator = self.wheel_remainder - i64::from(units) * i64::from(pixels_per_detent);
        self.wheel_remainder = numerator % 120;
        if numerator / 120 != 0 {
            self.scroll_by(numerator / 120);
        }
    }

    /// Move by one client height less the requested context overlap.
    pub fn page_step(&mut self, down: bool, overlap: u32) {
        if !self.active() {
            return;
        }
        let step = i64::from(self.size.1.saturating_sub(overlap).max(1));
        self.scroll_by(if down { step } else { -step });
    }

    /// True when an update is requested. Repeated events can share one wakeup.
    pub fn needs_update(&self) -> bool {
        self.pending
    }

    /// Position of the last successful presentation buffer.
    pub fn scroll_y(&self) -> u32 {
        self.offset
    }

    /// Last completed frame, including while a new event is queued.
    pub fn frame(&self) -> Option<&Frame> {
        (self.frame.height() != 0).then_some(&self.frame)
    }

    /// Consume queued work. Rejected sizes invalidate the frame and do not
    /// retry automatically. Supply a valid size to recover.
    pub fn update(&mut self) -> Result<Update, RenderError> {
        if !self.active() {
            return Ok(Update::Suspended);
        }
        if !std::mem::take(&mut self.pending) {
            return Ok(Update::Idle);
        }
        let (w, h) = self.size;
        if let Some(old) = self.previous.take() {
            let same_view = (self.frame.width(), self.frame.height()) == (w, h)
                && self.requested == i64::from(self.offset);
            match same_view.then(|| self.repair(&old)) {
                Some(Ok(Some(update))) => return Ok(update),
                Some(Err(e)) => {
                    self.frame = Frame::new();
                    return Err(e);
                }
                // The retained pixels show the old layout. Rasterize in full.
                _ => self.frame = Frame::new(),
            }
        }
        if (self.frame.width(), self.frame.height()) == (w, h) {
            let tree = self
                .page
                .current_layout()
                .expect("retained frame has a layout");
            let next = tree.clamp_scroll_y(self.requested);
            self.requested = i64::from(next);
            let rows = next.abs_diff(self.offset);
            if rows == 0 {
                return Ok(Update::Idle);
            }
            if rows < h {
                let from = self.offset;
                let list = self.page.display_list(w, h).map_err(RenderError::Layout)?;
                let paint = scroll_rows(list, &mut self.frame, from, next);
                self.offset = next;
                return Ok(Update::Scroll { from, rows, paint });
            }
        }
        match self.page.render(w, h, self.requested, &mut self.frame) {
            Ok(stats) => {
                self.offset = stats.paint.scroll_y;
                self.requested = i64::from(self.offset);
                Ok(Update::Full {
                    relayout: stats.relayout,
                    paint: stats.paint,
                })
            }
            Err(err) => {
                self.frame = Frame::new();
                self.requested = i64::from(self.offset);
                Err(err)
            }
        }
    }
}

impl Frame {
    /// Copy into a host-owned top-down BGRA8 surface, preserving row padding.
    /// Returns false without writing if stride or capacity is insufficient.
    pub fn copy_bgra(&self, dst: &mut [u8], stride: usize) -> bool {
        if self.height() == 0 {
            return true;
        }
        let width = self.width() as usize * 4;
        let Some(len) = stride.checked_mul(self.height() as usize) else {
            return false;
        };
        if stride < width || len > dst.len() {
            return false;
        }
        for (src, out) in self
            .pixels()
            .chunks_exact(width)
            .zip(dst.chunks_exact_mut(stride))
        {
            for (rgba, bgra) in src
                .as_chunks::<4>()
                .0
                .iter()
                .zip(out[..width].as_chunks_mut::<4>().0)
            {
                bgra.copy_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
            }
        }
        true
    }
}

impl Viewport {
    /// Commit a batch of literal text and class changes, preserving the
    /// requested scroll position. When the retained frame matches the old
    /// layout, the next update repaints only the rows whose paint changed.
    pub fn edit(&mut self, changes: &[crate::DomEdit<'_>]) -> Result<bool, &'static str> {
        let Some(old) = self.page.edit(changes)? else {
            return Ok(false);
        };
        let retained = self.active() && (self.frame.width(), self.frame.height()) == self.size;
        self.previous = match old {
            Some((w, h, list)) if retained && (w, h) == self.size => Some(list),
            _ => {
                self.frame = Frame::new();
                None
            }
        };
        self.pending = self.active();
        Ok(true)
    }

    // Repaint the rows that differ from the previous display list.
    // None means the caller must do a full render.
    fn repair(&mut self, old: &DisplayList) -> Result<Option<Update>, RenderError> {
        let (w, h) = self.size;
        let tree = self.page.layout(w, h).map_err(RenderError::Layout)?;
        if tree.clamp_scroll_y(i64::from(self.offset)) != self.offset {
            return Ok(None);
        }
        let list = self.page.display_list(w, h).map_err(RenderError::Layout)?;
        let (top, bottom) = match damage(old, list) {
            Damage::Full => return Ok(None),
            Damage::None => (0, 0),
            Damage::Rows(top, bottom) => {
                let scroll = i64::from(self.offset);
                (
                    (top - scroll).clamp(0, i64::from(h)) as u32,
                    (bottom - scroll).clamp(0, i64::from(h)) as u32,
                )
            }
        };
        let paint = if top < bottom {
            repaint_rows(list, &mut self.frame, self.offset, top..bottom)
        } else {
            PaintStats {
                surface_bytes: self.frame.capacity_bytes(),
                scroll_y: self.offset,
                items_total: list.items().len(),
                ..PaintStats::default()
            }
        };
        Ok(Some(Update::Damage {
            top,
            rows: bottom - top,
            paint,
        }))
    }
}
