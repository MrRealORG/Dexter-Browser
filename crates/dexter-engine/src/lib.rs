//! # Dexter Engine
//!
//! An independent Rust engine for local HTML. This crate currently covers the
//! local rendering pipeline of the 0.1.0 milestone:
//!
//! * an HTML subset parser (tokenizer + tree builder following the WHATWG
//!   parsing algorithm for the supported subset),
//! * a document-owned node tree with an inspection API,
//! * embedded CSS, block and inline layout, CPU rasterization and a retained [Viewport],
//! * resource limits with controlled recovery, and
//! * stable text output (a debug dump and HTML serialization).
//!
//! The engine performs no network access, executes no scripts and embeds no
//! other browser engine. It has no third-party dependencies and no `unsafe`
//! code.
//!
//! ```
//! let doc = dexter_engine::parse(r#"<p id="a">Hi <span class="name">there</span>!</p>"#)
//!     .expect("small input is accepted");
//! let p = doc.element_by_id("a").unwrap();
//! let kids: Vec<_> = doc.children(p).collect();
//! assert_eq!(kids.len(), 3);
//! assert_eq!(kids[0].text(), Some("Hi "));
//! assert_eq!(kids[1].attr("class"), Some("name"));
//! ```

mod css;
mod diagnostics;
mod dom;
mod entities;
mod layout;
mod limits;
mod page;
mod paint;
pub mod png;
mod properties;
mod selector;
mod serialize;
mod style;
mod tags;
mod text;
mod tokenizer;
mod tree_builder;
mod viewport;
pub use viewport::{Update, Viewport};

use std::borrow::Cow;
use std::fmt;
use std::io::Read;
use std::path::Path;

pub use diagnostics::{Diagnostic, Severity};
pub use dom::{
    Attribute, Children, Descendants, Doctype, Document, DocumentId, DomEdit, Element,
    MemoryReport, Namespace, NodeData, NodeId, NodeRef, QuirksMode, live_documents,
};
pub use layout::{
    BoxTree, Decoration, Fragment, LaidBox, LayoutError, LayoutLimits, LayoutTree, LineBox,
    LineInfo, Rect, lu_to_px_round,
};
pub use limits::{ParseLimits, ParseOptions};
pub use page::{MemoryStats, Page, RenderError, RenderLimits, RenderStats};
pub use paint::{
    DisplayItem, DisplayList, Frame, Glyph, PaintError, PaintLimits, PaintStats, check_surface,
    paint,
};
pub use serialize::{DumpOptions, escape_debug};
pub use style::{
    BorderStyle, BoxSizing, ComputedStyle, Display, LU_PER_PX, LineHeight, Lu, MAX_LENGTH_PX,
    Overflow, Rgba, Size, StyleLimits, Styles, TextAlign, UA_STYLESHEET, WhiteSpace,
    compute_styles, compute_styles_with, parse_declarations_for_test, percent_of, px_to_lu,
};
pub use text::{
    Family, FontMetrics, GLYPH_ASCENT_ROWS, GLYPH_ROWS, GLYPH_WIDTH, Mask, MonoMetrics, Raster,
    glyph_rows, is_zero_width,
};

/// Engine crate version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A parse that was refused before any tree was built.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ParseError {
    /// The input is larger than [`ParseLimits::max_input_bytes`].
    InputTooLarge {
        /// Input size in bytes (for a file: the size observed while reading,
        /// which may stop just past the limit).
        len: usize,
        /// The configured limit.
        limit: usize,
    },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::InputTooLarge { len, limit } => write!(
                f,
                "input-too-large: {len} bytes exceeds max_input_bytes={limit}"
            ),
        }
    }
}

impl std::error::Error for ParseError {}

/// Failure to load and parse a local file.
#[derive(Debug)]
pub enum LoadError {
    /// The file could not be opened or read.
    Io(std::io::Error),
    /// The parser refused the input.
    Parse(ParseError),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Io(e) => write!(f, "io-error: {e}"),
            LoadError::Parse(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for LoadError {}

/// Parse a UTF-8 document with default options.
///
/// # Errors
///
/// [`ParseError::InputTooLarge`] when the input exceeds the default
/// [`ParseLimits::max_input_bytes`].
pub fn parse(input: &str) -> Result<Document, ParseError> {
    parse_with(input, &ParseOptions::default())
}

/// Parse a UTF-8 document.
///
/// Only an oversized input is refused. Everything else, including malformed
/// markup and limit hits, produces a document plus diagnostics.
///
/// # Errors
///
/// [`ParseError::InputTooLarge`] when `input.len()` exceeds
/// [`ParseLimits::max_input_bytes`]. The next parse is unaffected.
///
/// One leading U+FEFF (a byte order mark left by decoding) is removed; a
/// second one is document content.
pub fn parse_with(input: &str, options: &ParseOptions) -> Result<Document, ParseError> {
    let body = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    parse_inner(body, input.len(), options, None)
}

/// Parse bytes that should be UTF-8.
///
/// One UTF-8 byte order mark is removed, as the Encoding standard's
/// "decode" does; a second one is document content (U+FEFF). Invalid byte
/// sequences become U+FFFD
/// and produce one `invalid-utf8` diagnostic with the count and the first
/// offset. No other encoding is detected or supported in this milestone.
///
/// # Errors
///
/// [`ParseError::InputTooLarge`] when `bytes.len()` exceeds
/// [`ParseLimits::max_input_bytes`].
pub fn parse_bytes(bytes: &[u8], options: &ParseOptions) -> Result<Document, ParseError> {
    let limit = options.limits.max_input_bytes;
    if bytes.len() > limit {
        return Err(ParseError::InputTooLarge {
            len: bytes.len(),
            limit,
        });
    }
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    // Valid UTF-8 (the common case) is parsed in place, without a copy.
    if let Ok(text) = std::str::from_utf8(body) {
        return parse_inner(text, bytes.len(), options, None);
    }
    let mut invalid = 0usize;
    let mut first_bad: Option<usize> = None;
    let mut text = String::with_capacity(body.len());
    for chunk in body.utf8_chunks() {
        text.push_str(chunk.valid());
        if !chunk.invalid().is_empty() {
            invalid += 1;
            first_bad.get_or_insert(text.len());
            text.push('\u{FFFD}');
        }
    }
    let note = first_bad.map(|decoded_offset| {
        // Translate to an offset in the newline-normalized text.
        let crlf = text[..decoded_offset].matches("\r\n").count();
        (
            decoded_offset - crlf,
            format!(
                "{invalid} invalid UTF-8 sequence(s) replaced with U+FFFD; first at decoded byte {decoded_offset}"
            ),
        )
    });
    parse_inner(&text, bytes.len(), options, note)
}

/// Read and parse one local file.
///
/// Reads at most `max_input_bytes + 1` bytes, so an oversized file is refused
/// without being loaded into memory. Only the given path is read; the parser
/// never follows paths or URLs found inside the document.
///
/// # Errors
///
/// [`LoadError::Io`] when the file cannot be opened or read, and
/// [`LoadError::Parse`] when it is larger than
/// [`ParseLimits::max_input_bytes`].
pub fn parse_file(path: &Path, options: &ParseOptions) -> Result<Document, LoadError> {
    let limit = options.limits.max_input_bytes;
    let file = std::fs::File::open(path).map_err(LoadError::Io)?;
    let mut buf = Vec::new();
    let cap = (limit as u64).saturating_add(1);
    file.take(cap)
        .read_to_end(&mut buf)
        .map_err(LoadError::Io)?;
    if buf.len() > limit {
        return Err(LoadError::Parse(ParseError::InputTooLarge {
            len: buf.len(),
            limit,
        }));
    }
    parse_bytes(&buf, options).map_err(LoadError::Parse)
}

/// Input stream preprocessing: normalize CR LF and lone CR to LF. The
/// callers have already removed the one byte order mark.
fn preprocess(input: &str) -> Cow<'_, str> {
    if !input.contains('\r') {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

fn parse_inner(
    input: &str,
    original_len: usize,
    options: &ParseOptions,
    input_note: Option<(usize, String)>,
) -> Result<Document, ParseError> {
    let limits = options.limits;
    if original_len > limits.max_input_bytes {
        return Err(ParseError::InputTooLarge {
            len: original_len,
            limit: limits.max_input_bytes,
        });
    }
    let text = preprocess(input);
    let mut sink = diagnostics::Sink::new(limits.max_diagnostics);
    if let Some((offset, detail)) = input_note {
        sink.push(Severity::Input, "invalid-utf8", offset, detail);
    }
    let doc = Document::new_empty(limits, original_len);
    let tok = tokenizer::Tokenizer::new(&text, limits.max_attributes, sink);
    let builder = tree_builder::Builder::new(doc, tok, &limits);
    Ok(builder.run(&text))
}

#[cfg(test)]
mod tests;
