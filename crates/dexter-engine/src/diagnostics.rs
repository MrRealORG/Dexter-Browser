//! Parse diagnostics.

use std::fmt;

/// How a diagnostic should be read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Severity {
    /// A parse error defined by the HTML specification. Parsing recovered
    /// using the specification's (or Dexter's documented) recovery rule.
    ParseError,
    /// A resource limit from [`crate::ParseLimits`] changed the result.
    Limit,
    /// The input used something this milestone does not support; the
    /// diagnostic names the fallback that was used.
    Unsupported,
    /// The input bytes were not clean UTF-8 (replacement characters were used).
    Input,
}

impl Severity {
    /// Stable lowercase label.
    pub fn label(self) -> &'static str {
        match self {
            Severity::ParseError => "parse-error",
            Severity::Limit => "limit",
            Severity::Unsupported => "unsupported",
            Severity::Input => "input",
        }
    }
}

/// One diagnostic produced while parsing.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Diagnostic {
    /// Category.
    pub severity: Severity,
    /// Stable kebab-case code. Parse errors use the HTML specification's error
    /// names where one exists (for example `eof-in-tag`); tree-construction
    /// errors, limits and unsupported features use Dexter codes listed in
    /// `engine/README.md`.
    pub code: &'static str,
    /// Byte offset in the newline-normalized input where it was detected.
    pub offset: usize,
    /// 1-based line.
    pub line: u32,
    /// 1-based column, counted in Unicode scalar values.
    pub column: u32,
    /// Extra context such as a tag name. May be empty.
    pub detail: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{} {} {}",
            self.line,
            self.column,
            self.severity.label(),
            self.code
        )?;
        if !self.detail.is_empty() {
            write!(f, " ({})", self.detail)?;
        }
        Ok(())
    }
}

/// Collects diagnostics with a storage cap.
#[derive(Debug)]
pub(crate) struct Sink {
    pub(crate) items: Vec<Diagnostic>,
    pub(crate) total: usize,
    cap: usize,
}

impl Sink {
    pub(crate) fn new(cap: usize) -> Sink {
        Sink {
            items: Vec::new(),
            total: 0,
            cap,
        }
    }

    pub(crate) fn push(
        &mut self,
        severity: Severity,
        code: &'static str,
        offset: usize,
        detail: impl Into<String>,
    ) {
        self.total += 1;
        if self.items.len() < self.cap {
            self.items.push(Diagnostic {
                severity,
                code,
                offset,
                line: 0,
                column: 0,
                detail: detail.into(),
            });
        }
    }

    /// Fill in line and column numbers from byte offsets.
    pub(crate) fn resolve_positions(&mut self, input: &str) {
        if self.items.is_empty() {
            return;
        }
        // Offsets are non-decreasing within each source but tokenizer and tree
        // builder interleave, so sort a list of (offset, item index).
        let mut order: Vec<usize> = (0..self.items.len()).collect();
        order.sort_by_key(|&i| self.items[i].offset);
        let mut line = 1u32;
        let mut col = 1u32;
        let mut byte = 0usize;
        let mut chars = input.char_indices().peekable();
        for i in order {
            let target = self.items[i].offset.min(input.len());
            while byte < target {
                match chars.next() {
                    Some((b, c)) => {
                        byte = b + c.len_utf8();
                        if c == '\n' {
                            line += 1;
                            col = 1;
                        } else {
                            col += 1;
                        }
                    }
                    None => {
                        byte = input.len();
                        break;
                    }
                }
            }
            self.items[i].line = line;
            self.items[i].column = col;
        }
    }
}
