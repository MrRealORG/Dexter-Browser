//! Resource limits for one parse.

/// Bounds applied while parsing one document.
///
/// Every limit has a controlled outcome (see the field docs and
/// `engine/README.md`). None of them panics, and none of them leaves state
/// behind: the next parse starts from scratch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ParseLimits {
    /// Largest accepted input in bytes. Larger input is rejected before any
    /// parsing work with [`crate::ParseError::InputTooLarge`].
    pub max_input_bytes: usize,
    /// Deepest allowed element nesting. Depth is counted on the stack of open
    /// elements (`html` is depth 1, `body` depth 2, a `div` directly in `body`
    /// depth 3) and, separately, as the number of element ancestors at the
    /// insertion point, which differs only after spec recovery steps such as
    /// `</form>` or foster parenting. An element whose depth would exceed this
    /// value by either count is not created; its text is attached to the
    /// deepest open element and its matching end tag is consumed, so the rest
    /// of the document nests as written. Suppressed `script`, `style`,
    /// `textarea`, `title` and other raw-text elements still consume their
    /// content as raw text, which is then dropped (never shown, never
    /// parsed as markup). The implied `html`, `head` and `body` elements are
    /// always created.
    pub max_depth: usize,
    /// Largest number of nodes (document node included). When the next node
    /// would exceed the limit, parsing stops as if the input had ended there.
    /// The document node, the `html`, `head` and `body` elements and a
    /// doctype that is reached before parsing stops are always created, so
    /// a tree may exceed a tiny limit by those few nodes. (The doctype is
    /// kept so that [`crate::Document::mode`] always agrees with
    /// [`crate::Document::doctype`].)
    pub max_nodes: usize,
    /// Most attributes kept per tag. Further attributes are dropped with one
    /// diagnostic per tag.
    pub max_attributes: usize,
    /// Most diagnostics stored. The total count is still tracked.
    pub max_diagnostics: usize,
}

/// Arena indices are 32-bit; keep a margin below `u32::MAX`.
pub(crate) const HARD_NODE_CAP: usize = (u32::MAX - 16) as usize;

impl ParseLimits {
    /// Default limits, chosen for local documents on a low-memory PC.
    pub const DEFAULT: ParseLimits = ParseLimits {
        max_input_bytes: 16 * 1024 * 1024,
        max_depth: 512,
        max_nodes: 500_000,
        max_attributes: 256,
        max_diagnostics: 1_000,
    };

    pub(crate) fn effective_max_nodes(&self) -> usize {
        self.max_nodes.min(HARD_NODE_CAP)
    }
}

impl Default for ParseLimits {
    fn default() -> Self {
        ParseLimits::DEFAULT
    }
}

/// Options for one parse.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ParseOptions {
    /// Resource limits.
    pub limits: ParseLimits,
}
