//! Display list and CPU rasterizer (D06).
//!
//! [`DisplayList::build`] turns a [`LayoutTree`] into ordered rectangle,
//! text and clip operations in page coordinates. [`paint`] rasterizes the
//! operations that intersect the visible part of the page into a
//! [`Frame`]: an RGBA8 buffer with a top-left origin whose size is the
//! viewport, never the page. Scrolling only changes which page rows map to
//! the frame, so a tall document needs no page-sized bitmap.
//!
//! Paint order follows CSS 2.1 Appendix E for in-flow, non-positioned
//! content: the canvas, then the backgrounds and borders of all block
//! boxes in tree order, then inline content (inline backgrounds and
//! borders, then text) in tree order. `overflow` other than `visible` clips
//! descendants to the padding box.
//!
//! Full paint initializes all pixels. A retained viewport may reuse rows of
//! the same static layout when scrolling by an integral number of pixels.

use std::ops::Range;

use crate::dom::Document;
use crate::layout::{LayoutTree, Rect};
use crate::style::{LU_PER_PX, Lu, Rgba, Styles};
use crate::text::{
    FontMetrics, GLYPH_ASCENT_ROWS, GLYPH_ROWS, GLYPH_WIDTH, glyph_rows, is_zero_width,
};

/// One glyph placed on the page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Glyph {
    /// The character.
    pub ch: char,
    /// Left edge of its advance (layout units, page coordinates).
    pub x: Lu,
    /// Its advance.
    pub advance: Lu,
}

/// A paint operation in page coordinates.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DisplayItem {
    /// Fill a rectangle.
    Rect {
        /// Area.
        rect: Rect,
        /// Colour (blended source-over when not opaque).
        color: Rgba,
    },
    /// Draw a run of glyphs on a baseline.
    Text {
        /// Resolved generic font family.
        family: crate::Family,
        /// Baseline.
        baseline: Lu,
        /// Font size.
        font_size: Lu,
        /// Faux bold.
        bold: bool,
        /// Colour.
        color: Rgba,
        /// Glyphs in [`DisplayList::glyphs`].
        glyphs: Range<u32>,
        /// Bounding box used for culling.
        bounds: Rect,
    },
    /// Intersect the clip with a rectangle until the matching `PopClip`.
    PushClip(Rect),
    /// Restore the clip.
    PopClip,
}

/// Ordered paint operations for one layout.
#[derive(Clone, Debug)]
pub struct DisplayList {
    /// Canvas colour (opaque).
    pub background: Rgba,
    raster: Option<std::rc::Rc<dyn crate::Raster>>,
    items: Vec<DisplayItem>,
    // Conservative device-pixel ranges, independent of scroll. Used only
    // for incremental paint, so the full raster stays an independent oracle.
    bands: Vec<(i32, i32)>,
    glyphs: Vec<Glyph>,
    /// Document height (layout units), for scroll bounds.
    pub document_height: Lu,
}

const BAND_SIZE: usize = 64;

// Clip commands change state. Never skip a chunk containing one, even
// when all its visible items are offscreen. No ordering assumption is
// made about siblings, negative margins or overlapping backgrounds.
fn band(items: &[DisplayItem]) -> (i32, i32) {
    let mut top = i32::MAX;
    let mut bottom = i32::MIN;
    for item in items {
        let rect = match item {
            DisplayItem::Rect { rect, .. } => DevRect::of(rect, 0),
            DisplayItem::Text {
                bounds, baseline, ..
            } => ink_bounds(bounds, *baseline, 0),
            _ => return (i32::MIN, i32::MAX),
        };
        // Layout units are signed 32-bit sixty-fourths of one pixel.
        top = top.min(rect.y0 as i32);
        bottom = bottom.max(rect.y1 as i32);
    }
    (top, bottom)
}

fn blend_over_white(c: Rgba) -> Rgba {
    if c.a == 255 {
        return c;
    }
    let a = u32::from(c.a);
    let mix = |v: u8| ((u32::from(v) * a + 255 * (255 - a) + 127) / 255) as u8;
    Rgba {
        r: mix(c.r),
        g: mix(c.g),
        b: mix(c.b),
        a: 255,
    }
}

impl DisplayList {
    /// Builds the display list for a layout.
    pub fn build(
        doc: &Document,
        styles: &Styles,
        layout: &LayoutTree,
        metrics: &dyn FontMetrics,
    ) -> DisplayList {
        let (canvas, canvas_box) = layout.canvas_background(doc, styles);
        let mut items = Vec::new();
        let mut glyphs = Vec::new();
        let boxes = layout.boxes();
        // Pass 1: block backgrounds and borders.
        let mut clips: Vec<u32> = Vec::new();
        for (i, b) in boxes.iter().enumerate() {
            while clips
                .last()
                .is_some_and(|&o| i as u32 >= boxes[o as usize].subtree_end)
            {
                clips.pop();
                items.push(DisplayItem::PopClip);
            }
            if !b.anonymous {
                let s = styles.by_index(b.style);
                if s.background_color.a > 0 && canvas_box != Some(i) {
                    items.push(DisplayItem::Rect {
                        rect: b.border_box,
                        color: s.background_color,
                    });
                }
                push_borders(&mut items, b.border_box, b.border, s.border_color);
            }
            if b.clips {
                clips.push(i as u32);
                items.push(DisplayItem::PushClip(b.padding_box()));
            }
        }
        for _ in clips.drain(..) {
            items.push(DisplayItem::PopClip);
        }
        // Pass 2: inline content.
        for (i, b) in boxes.iter().enumerate() {
            while clips
                .last()
                .is_some_and(|&o| i as u32 >= boxes[o as usize].subtree_end)
            {
                clips.pop();
                items.push(DisplayItem::PopClip);
            }
            if b.clips {
                clips.push(i as u32);
                items.push(DisplayItem::PushClip(b.padding_box()));
            }
            for line in &layout.lines()[b.lines.start as usize..b.lines.end as usize] {
                for d in &layout.decorations()
                    [line.decorations.start as usize..line.decorations.end as usize]
                {
                    let s = styles.by_index(d.style);
                    if s.background_color.a > 0 {
                        items.push(DisplayItem::Rect {
                            rect: d.rect,
                            color: s.background_color,
                        });
                    }
                    push_borders(&mut items, d.rect, d.border, s.border_color);
                }
                for f in
                    &layout.fragments()[line.fragments.start as usize..line.fragments.end as usize]
                {
                    let s = styles.by_index(f.style);
                    let text = layout.fragment_text(f);
                    let start = u32::try_from(glyphs.len()).unwrap_or(u32::MAX);
                    let bold = s.is_bold();
                    let natural: Lu = metrics.measure(text, s.font_size, bold, s.family);
                    let extra = f.width.saturating_sub(natural).max(0);
                    let spaces = text.chars().filter(|&c| c == ' ').count() as i64;
                    let mut x = f.x;
                    let mut seen = 0i64;
                    let mut buf = [0u8; 4];
                    for ch in text.chars() {
                        let mut adv =
                            metrics.measure(ch.encode_utf8(&mut buf), s.font_size, bold, s.family);
                        if ch == ' ' && spaces > 0 && extra > 0 {
                            let e = i64::from(extra);
                            adv = adv
                                .saturating_add((e / spaces + i64::from(seen < e % spaces)) as Lu);
                            seen += 1;
                        }
                        // Preserve spacing advances, including nonbreaking
                        // spaces, without painting the missing-glyph box.
                        if !ch.is_whitespace() && adv > 0 {
                            glyphs.push(Glyph {
                                ch,
                                x,
                                advance: adv,
                            });
                        }
                        x = x.saturating_add(adv);
                    }
                    let end = u32::try_from(glyphs.len()).unwrap_or(u32::MAX);
                    if s.color.a > 0 && end > start {
                        let fs = s.font_size;
                        items.push(DisplayItem::Text {
                            family: s.family,
                            baseline: f.y,
                            font_size: fs,
                            bold,
                            color: s.color,
                            glyphs: start..end,
                            bounds: Rect {
                                x: f.x,
                                y: f.y.saturating_sub(fs),
                                w: f.width.saturating_add(LU_PER_PX * 2),
                                h: fs.saturating_mul(2),
                            },
                        });
                    }
                }
            }
        }
        for _ in clips.drain(..) {
            items.push(DisplayItem::PopClip);
        }
        items.shrink_to_fit();
        glyphs.shrink_to_fit();
        DisplayList {
            raster: metrics.raster(),
            background: blend_over_white(canvas),
            bands: if items.len() >= BAND_SIZE {
                items.chunks(BAND_SIZE).map(band).collect()
            } else {
                Vec::new()
            },
            items,
            glyphs,
            document_height: layout.document_height(),
        }
    }

    /// The operations in paint order.
    /// Find painted text containing `query`, ignoring case. Runs on one
    /// baseline are joined with a single space where they are separated, so
    /// phrases match across words. Each match is a rectangle in page layout
    /// units, in paint order. At most `limit` results are returned.
    pub fn find(&self, query: &str, limit: usize) -> Vec<Rect> {
        let needle: Vec<char> = query
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .flat_map(char::to_lowercase)
            .collect();
        let mut out = vec![];
        if needle.is_empty() {
            return out;
        }
        // One searchable line: characters with their glyph, or None for a
        // separator between runs.
        let mut line: Vec<(char, Option<(Glyph, Rect)>)> = vec![];
        let mut baseline = None;
        let flush = |line: &mut Vec<(char, Option<(Glyph, Rect)>)>, out: &mut Vec<Rect>| {
            let mut i = 0;
            while i + needle.len() <= line.len() && out.len() < limit {
                if line[i..i + needle.len()]
                    .iter()
                    .map(|c| c.0)
                    .eq(needle.iter().copied())
                {
                    let glyphs = line[i..i + needle.len()].iter().filter_map(|c| c.1);
                    let (mut x0, mut x1, mut y0, mut y1) = (Lu::MAX, Lu::MIN, Lu::MAX, Lu::MIN);
                    for (g, b) in glyphs {
                        x0 = x0.min(g.x);
                        x1 = x1.max(g.x.saturating_add(g.advance));
                        y0 = y0.min(b.y);
                        y1 = y1.max(b.bottom());
                    }
                    if x0 < x1 {
                        out.push(Rect {
                            x: x0,
                            y: y0,
                            w: x1 - x0,
                            h: y1 - y0,
                        });
                    }
                    i += needle.len();
                } else {
                    i += 1;
                }
            }
            line.clear();
        };
        for item in &self.items {
            let DisplayItem::Text {
                glyphs,
                bounds,
                baseline: base,
                ..
            } = item
            else {
                continue;
            };
            let run = &self.glyphs[glyphs.start as usize..glyphs.end as usize];
            if baseline != Some(*base) {
                flush(&mut line, &mut out);
                baseline = Some(*base);
            }
            for g in run {
                // Layout drops collapsible spaces, leaving a gap in x.
                if let Some((_, Some((prev, _)))) = line.last()
                    && g.x > prev.x.saturating_add(prev.advance)
                {
                    line.push((' ', None));
                }
                let c = if g.ch.is_whitespace() {
                    ' '
                } else {
                    g.ch.to_lowercase().next().unwrap_or(g.ch)
                };
                if c == ' ' && line.last().is_some_and(|l| l.0 == ' ') {
                    continue;
                }
                line.push((c, Some((*g, *bounds))));
            }
            if out.len() >= limit {
                return out;
            }
        }
        flush(&mut line, &mut out);
        out
    }

    /// Operations in paint order.
    pub fn items(&self) -> &[DisplayItem] {
        &self.items
    }

    /// Glyphs referenced by text items.
    pub fn glyphs(&self) -> &[Glyph] {
        &self.glyphs
    }

    /// Bytes reserved by the list (capacity based).
    pub fn memory_bytes(&self) -> usize {
        self.bands.capacity() * std::mem::size_of::<(i32, i32)>()
            + self.items.capacity() * std::mem::size_of::<DisplayItem>()
            + self.glyphs.capacity() * std::mem::size_of::<Glyph>()
    }
}

fn push_borders(items: &mut Vec<DisplayItem>, r: Rect, w: [Lu; 4], c: [Rgba; 4]) {
    let [t, rr, b, l] = w;
    let mut push = |rect: Rect, color: Rgba| {
        if rect.w > 0 && rect.h > 0 && color.a > 0 {
            items.push(DisplayItem::Rect { rect, color });
        }
    };
    push(
        Rect {
            x: r.x,
            y: r.y,
            w: r.w,
            h: t.min(r.h),
        },
        c[0],
    );
    push(
        Rect {
            x: r.x,
            y: r.bottom() - b.min(r.h),
            w: r.w,
            h: b.min(r.h),
        },
        c[2],
    );
    let inner_y = r.y.saturating_add(t);
    let inner_h = (r.h - t - b).max(0);
    push(
        Rect {
            x: r.x,
            y: inner_y,
            w: l.min(r.w),
            h: inner_h,
        },
        c[3],
    );
    push(
        Rect {
            x: r.right() - rr.min(r.w),
            y: inner_y,
            w: rr.min(r.w),
            h: inner_h,
        },
        c[1],
    );
}

/// Limits on raster surfaces, checked before allocation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PaintLimits {
    /// Largest frame width in device pixels.
    pub max_width: u32,
    /// Largest frame height in device pixels.
    pub max_height: u32,
    /// Largest frame buffer in bytes (4 per pixel).
    pub max_surface_bytes: usize,
}

impl Default for PaintLimits {
    fn default() -> Self {
        PaintLimits {
            max_width: 16_384,
            max_height: 16_384,
            max_surface_bytes: 64 * 1024 * 1024,
        }
    }
}

/// Why a frame could not be produced. Nothing is allocated in these cases
/// and the frame passed in is left empty.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PaintError {
    /// Width or height is zero.
    EmptySurface {
        /// Requested width.
        width: u64,
        /// Requested height.
        height: u64,
    },
    /// A side or the byte size exceeds [`PaintLimits`].
    SurfaceTooLarge {
        /// Requested width.
        width: u64,
        /// Requested height.
        height: u64,
        /// Bytes the buffer would need.
        bytes: u128,
        /// The byte limit.
        limit: usize,
    },
}

impl std::fmt::Display for PaintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PaintError::EmptySurface { width, height } => {
                write!(f, "surface {width}x{height} has no pixels")
            }
            PaintError::SurfaceTooLarge {
                width,
                height,
                bytes,
                limit,
            } => write!(
                f,
                "surface {width}x{height} needs {bytes} bytes, over the limit ({limit} bytes, sides up to the configured maximum)"
            ),
        }
    }
}

impl std::error::Error for PaintError {}

/// Checks a surface size against the limits; returns its byte size.
pub fn check_surface(width: u64, height: u64, limits: &PaintLimits) -> Result<usize, PaintError> {
    if width == 0 || height == 0 {
        return Err(PaintError::EmptySurface { width, height });
    }
    let bytes = u128::from(width) * u128::from(height) * 4;
    if width > u64::from(limits.max_width)
        || height > u64::from(limits.max_height)
        || bytes > limits.max_surface_bytes as u128
    {
        return Err(PaintError::SurfaceTooLarge {
            width,
            height,
            bytes,
            limit: limits.max_surface_bytes,
        });
    }
    Ok(bytes as usize)
}

/// An RGBA8 frame, top-left origin, rows top to bottom, 4 bytes per pixel,
/// straight alpha (frames are always opaque).
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Frame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("digest", &format_args!("{:016x}", self.digest()))
            .finish()
    }
}

impl Frame {
    /// An empty frame (no allocation).
    pub fn new() -> Frame {
        Frame::default()
    }

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixel bytes.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Bytes reserved for pixels (capacity).
    pub fn capacity_bytes(&self) -> usize {
        self.pixels.capacity()
    }

    /// One pixel as `[r, g, b, a]`, or `None` outside the frame.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        let p = &self.pixels[i..i + 4];
        Some([p[0], p[1], p[2], p[3]])
    }

    /// 64-bit FNV-1a digest of the size and pixels, for comparing frames.
    /// Not a cryptographic hash.
    pub fn digest(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |b: u8| {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for b in self
            .width
            .to_le_bytes()
            .into_iter()
            .chain(self.height.to_le_bytes())
        {
            eat(b);
        }
        for &b in &self.pixels {
            eat(b);
        }
        h
    }

    fn reset(&mut self, width: u32, height: u32, bytes: usize, fill: Rgba) {
        // Keep the allocation when it is close to the needed size; drop a
        // much larger one so a big frame does not pin memory.
        if self.pixels.capacity() > bytes.saturating_mul(2) {
            self.pixels = Vec::new();
        }
        self.pixels.clear();
        self.pixels.reserve_exact(bytes);
        let px = [fill.r, fill.g, fill.b, 255];
        for _ in 0..bytes / 4 {
            self.pixels.extend_from_slice(&px);
        }
        self.width = width;
        self.height = height;
    }

    fn clear_to_empty(&mut self) {
        self.width = 0;
        self.height = 0;
        self.pixels.clear();
    }

    /// Encodes the frame as a binary PPM (P6, RGB).
    pub fn to_ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        out.reserve(self.pixels.len() / 4 * 3);
        for p in self.pixels.as_chunks::<4>().0 {
            out.extend_from_slice(&p[..3]);
        }
        out
    }

    /// Encodes the frame as a PNG (RGBA8, zlib stored blocks, no
    /// compression). See [`crate::png`].
    pub fn to_png(&self) -> Vec<u8> {
        crate::png::encode_rgba(self.width, self.height, &self.pixels)
    }
}

/// What a paint call did, for tests and allocation reports.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PaintStats {
    /// Bytes reserved by the frame buffer after painting.
    pub surface_bytes: usize,
    /// Scroll offset used (after clamping), CSS px.
    pub scroll_y: u32,
    /// Operations in the display list.
    pub items_total: usize,
    /// Rectangle and text operations that touched the frame.
    pub items_drawn: usize,
    /// Glyphs drawn.
    pub glyphs_drawn: usize,
}

/// Converts layout units to device pixels (device scale 1), rounding half
/// up, in 64-bit to avoid overflow.
fn dev(v: Lu) -> i64 {
    (i64::from(v) + i64::from(LU_PER_PX / 2)).div_euclid(i64::from(LU_PER_PX))
}

#[derive(Clone, Copy, Debug)]
struct DevRect {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

impl DevRect {
    fn of(r: &Rect, scroll: i64) -> DevRect {
        DevRect {
            x0: dev(r.x),
            y0: dev(r.y) - scroll,
            x1: dev(r.right()),
            y1: dev(r.bottom()) - scroll,
        }
    }
    fn intersect(&self, o: &DevRect) -> DevRect {
        DevRect {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        }
    }
    fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
}

fn blend(dst: &mut [u8], c: Rgba) {
    if c.a == 255 {
        dst[0] = c.r;
        dst[1] = c.g;
        dst[2] = c.b;
        dst[3] = 255;
        return;
    }
    let a = u32::from(c.a);
    let ia = 255 - a;
    for (d, s) in dst.iter_mut().zip([c.r, c.g, c.b]) {
        *d = ((u32::from(s) * a + u32::from(*d) * ia + 127) / 255) as u8;
    }
    dst[3] = 255;
}

fn fill(frame: &mut Frame, r: DevRect, c: Rgba) {
    if r.is_empty() {
        return;
    }
    let w = frame.width as usize;
    for y in r.y0..r.y1 {
        let row = y as usize * w;
        for x in r.x0..r.x1 {
            let i = (row + x as usize) * 4;
            blend(&mut frame.pixels[i..i + 4], c);
        }
    }
}

/// Rasterizes the visible part of a display list into `frame`.
///
/// `scroll_y` is clamped to `0..=max(0, document height - height)`. The
/// frame is resized to `width` × `height`; on error it is left empty and
/// nothing is allocated.
pub fn paint(
    list: &DisplayList,
    frame: &mut Frame,
    width: u32,
    height: u32,
    scroll_y: i64,
    limits: &PaintLimits,
) -> Result<PaintStats, PaintError> {
    let bytes = match check_surface(u64::from(width), u64::from(height), limits) {
        Ok(b) => b,
        Err(e) => {
            frame.clear_to_empty();
            return Err(e);
        }
    };
    let doc_px =
        (i64::from(list.document_height) + i64::from(LU_PER_PX) - 1) / i64::from(LU_PER_PX);
    let max_scroll = (doc_px - i64::from(height)).max(0);
    let scroll = scroll_y.clamp(0, max_scroll);
    frame.reset(width, height, bytes, list.background);
    Ok(paint_rows(list, frame, scroll, 0..height))
}

// Only the viewport owns a frame with known layout identity. External callers
// of paint() always get a full raster, even for a recycled frame.
pub(crate) fn scroll_rows(list: &DisplayList, frame: &mut Frame, old: u32, new: u32) -> PaintStats {
    let rows = old.abs_diff(new);
    let h = frame.height;
    debug_assert!(rows > 0 && rows < h);
    let stride = frame.width as usize * 4;
    let shift = rows as usize * stride;
    let retained = frame.pixels.len() - shift;
    let dirty = if new > old {
        frame.pixels.copy_within(shift.., 0);
        h - rows..h
    } else {
        frame.pixels.copy_within(..retained, shift);
        0..rows
    };
    // Clear first or transparent layers will blend against stale pixels.
    let bg = list.background;
    let strip = &mut frame.pixels[dirty.start as usize * stride..dirty.end as usize * stride];
    for px in strip.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[bg.r, bg.g, bg.b, 255]);
    }
    paint_rows(list, frame, i64::from(new), dirty)
}

/// Visual difference between two display lists of the same document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Damage {
    /// Identical output.
    None,
    /// Page rows `top..bottom` in device pixels, independent of scroll.
    Rows(i64, i64),
    /// Clip structure or canvas changed. Repaint everything.
    Full,
}

fn item_rect(item: &DisplayItem) -> Option<DevRect> {
    match item {
        DisplayItem::Rect { rect, .. } => Some(DevRect::of(rect, 0)),
        DisplayItem::Text {
            bounds, baseline, ..
        } => Some(ink_bounds(bounds, *baseline, 0)),
        _ => None,
    }
}

fn same_item(a: &DisplayItem, ag: &[Glyph], b: &DisplayItem, bg: &[Glyph]) -> bool {
    match (a, b) {
        (
            DisplayItem::Text {
                family: f1,
                baseline: b1,
                font_size: s1,
                bold: w1,
                color: c1,
                glyphs: g1,
                bounds: r1,
            },
            DisplayItem::Text {
                family: f2,
                baseline: b2,
                font_size: s2,
                bold: w2,
                color: c2,
                glyphs: g2,
                bounds: r2,
            },
        ) => {
            f1 == f2
                && b1 == b2
                && s1 == s2
                && w1 == w2
                && c1 == c2
                && r1 == r2
                && ag[g1.start as usize..g1.end as usize] == bg[g2.start as usize..g2.end as usize]
        }
        _ => a == b,
    }
}

/// Compare paint operations in order and return the union of every changed
/// item's old and new ink bounds. Painting those rows from `new` over a frame
/// of `old` yields the same pixels as a full raster of `new`.
pub(crate) fn damage(old: &DisplayList, new: &DisplayList) -> Damage {
    if old.background != new.background || old.raster.is_some() != new.raster.is_some() {
        return Damage::Full;
    }
    let mut top = i64::MAX;
    let mut bottom = i64::MIN;
    for i in 0..old.items.len().max(new.items.len()) {
        let (a, b) = (old.items.get(i), new.items.get(i));
        if let (Some(a), Some(b)) = (a, b)
            && same_item(a, &old.glyphs, b, &new.glyphs)
        {
            continue;
        }
        for item in [a, b].into_iter().flatten() {
            let Some(r) = item_rect(item) else {
                return Damage::Full;
            };
            top = top.min(r.y0);
            bottom = bottom.max(r.y1);
        }
    }
    if top >= bottom {
        Damage::None
    } else {
        Damage::Rows(top, bottom)
    }
}

/// Clear `rows` of a retained frame to the canvas and repaint them.
pub(crate) fn repaint_rows(
    list: &DisplayList,
    frame: &mut Frame,
    scroll: u32,
    rows: Range<u32>,
) -> PaintStats {
    let stride = frame.width as usize * 4;
    let bg = list.background;
    let strip = &mut frame.pixels[rows.start as usize * stride..rows.end as usize * stride];
    for px in strip.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[bg.r, bg.g, bg.b, 255]);
    }
    paint_rows(list, frame, i64::from(scroll), rows)
}

fn ink_bounds(bounds: &Rect, baseline: Lu, scroll: i64) -> DevRect {
    // At tiny font sizes, minimum-scale bitmaps may exceed line bounds.
    let mut ink = DevRect::of(bounds, scroll);
    ink.y0 = ink
        .y0
        .min(dev(baseline) - scroll - i64::from(GLYPH_ASCENT_ROWS));
    ink.y1 = ink.y1.max(dev(baseline) - scroll + i64::from(GLYPH_ROWS));
    ink.x1 += i64::from(GLYPH_WIDTH);
    ink
}

fn paint_rows(list: &DisplayList, frame: &mut Frame, scroll: i64, rows: Range<u32>) -> PaintStats {
    let screen = DevRect {
        x0: 0,
        y0: i64::from(rows.start),
        x1: i64::from(frame.width),
        y1: i64::from(rows.end),
    };
    let mut clip_stack: Vec<DevRect> = vec![screen];
    let mut stats = PaintStats {
        surface_bytes: 0,
        scroll_y: scroll as u32,
        items_total: list.items.len(),
        items_drawn: 0,
        glyphs_drawn: 0,
    };
    let incremental = rows.end - rows.start < frame.height;
    for (idx, chunk) in list.items.chunks(BAND_SIZE).enumerate() {
        if incremental
            && let Some(&(top, bottom)) = list.bands.get(idx)
            && (i64::from(bottom) <= screen.y0 + scroll || i64::from(top) >= screen.y1 + scroll)
        {
            continue;
        }
        for item in chunk {
            let clip = *clip_stack.last().expect("screen clip");
            match item {
                DisplayItem::PushClip(r) => {
                    clip_stack.push(clip.intersect(&DevRect::of(r, scroll)))
                }
                DisplayItem::PopClip => {
                    if clip_stack.len() > 1 {
                        clip_stack.pop();
                    }
                }
                DisplayItem::Rect { rect, color } => {
                    let r = DevRect::of(rect, scroll).intersect(&clip);
                    if !r.is_empty() {
                        fill(frame, r, *color);
                        stats.items_drawn += 1;
                    }
                }
                DisplayItem::Text {
                    family,
                    baseline,
                    font_size,
                    bold,
                    color,
                    glyphs,
                    bounds,
                } => {
                    if ink_bounds(bounds, *baseline, scroll)
                        .intersect(&clip)
                        .is_empty()
                    {
                        continue;
                    }
                    stats.items_drawn += 1;
                    let fs_px = dev(*font_size).max(1);
                    let s = ((fs_px + 8) / 16).max(1);
                    let base = dev(*baseline) - scroll;
                    for g in &list.glyphs[glyphs.start as usize..glyphs.end as usize] {
                        if is_zero_width(g.ch) {
                            continue;
                        }
                        let cell = dev(g.x);
                        if let Some(raster) = &list.raster
                            && let Some(mask) = raster.mask(*family, *bold, *font_size, g.ch)
                        {
                            if mask.width == 0 {
                                continue;
                            }
                            let left = cell + i64::from(mask.left);
                            let top = base + i64::from(mask.top);
                            let rect = DevRect {
                                x0: left,
                                y0: top,
                                x1: left.saturating_add(mask.width as i64),
                                y1: top.saturating_add((mask.pixels.len() / mask.width) as i64),
                            }
                            .intersect(&clip);
                            if !rect.is_empty() {
                                stats.glyphs_drawn += 1;
                                for y in rect.y0..rect.y1 {
                                    let offset = (y - top) as usize * mask.width;
                                    for x in rect.x0..rect.x1 {
                                        let alpha = mask.pixels[offset + (x - left) as usize];
                                        if alpha != 0 {
                                            let idx = (y as usize * frame.width as usize
                                                + x as usize)
                                                * 4;
                                            let a = ((u16::from(alpha) * u16::from(color.a) + 127)
                                                / 255)
                                                as u8;
                                            blend(
                                                &mut frame.pixels[idx..idx + 4],
                                                Rgba { a, ..*color },
                                            );
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                        let adv = dev(g.x.saturating_add(g.advance)) - cell;
                        let gw = i64::from(GLYPH_WIDTH) * s;
                        let left = cell + ((adv - gw) / 2).max(0);
                        let top = base - i64::from(GLYPH_ASCENT_ROWS) * s;
                        let gbox = DevRect {
                            x0: left,
                            y0: top,
                            x1: left + gw + 1,
                            y1: top + i64::from(GLYPH_ROWS) * s,
                        };
                        if gbox.intersect(&clip).is_empty() {
                            continue;
                        }
                        stats.glyphs_drawn += 1;
                        let rows: [u8; 9] = match glyph_rows(g.ch) {
                            Some(r) => *r,
                            // Outlined box for characters without a bitmap.
                            None => [0x1f, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1f, 0, 0],
                        };
                        for (ry, bits) in rows.iter().enumerate() {
                            if *bits == 0 {
                                continue;
                            }
                            for col in 0..GLYPH_WIDTH {
                                if bits & (0x10 >> col) == 0 {
                                    continue;
                                }
                                let px = left + i64::from(col) * s;
                                let py = top + ry as i64 * s;
                                let extra = i64::from(*bold);
                                let r = DevRect {
                                    x0: px,
                                    y0: py,
                                    x1: px + s + extra,
                                    y1: py + s,
                                }
                                .intersect(&clip);
                                fill(frame, r, *color);
                            }
                        }
                    }
                }
            }
        }
    }
    stats.surface_bytes = frame.capacity_bytes();
    stats
}
