# Dexter Engine

[Project home](../README.md) · [Tasks D01–D08](../roadmap/README.md) · [Test page](../testing/README.md)

Dexter Engine renders local HTML without a desktop dependency. The [viewport](../crates/dexter-engine/src/viewport.rs) is the boundary for desktop presentation.

## E-001 desktop integration

Parsing stays inert. A separate [interpreter](../crates/dexter-js/README.md) in the host can submit literal text and class changes through Viewport::edit. Button content now renders as a basic block. There are no native form actions. The viewport checks document identity, invalidates stale derived state and preserves the requested scroll position.

## Implemented in B-001-Core

- D04 parses embedded style blocks and inline styles, matches a selector subset, resolves inheritance and the cascade, and shares computed styles. Screen selection accepts omitted or empty types and text/css. Basic comma lists support screen, all, print and speech with optional only or not. Unsupported media conditions are diagnosed and skipped. Complex syntax, escaping and comments can cause a whole list to be skipped. No general media-query evaluator.
- D05 builds reusable measured boxes, wraps words and constructs a layout in 1/64 px units. Block and inline layout only. No Flexbox, Grid, general bidirectional shaping or native font fallback.
- D06 generates ordered drawing operations and a bounded opaque RGBA8 surface. The bitmap font covers printable ASCII. Other visible characters may be boxes. The renderer now leaves whitespace blank while preserving advances. It can export PNG or PPM.
- Viewport owns one Page and one CPU frame. Only an immutable layout and unchanged size qualify for scrolling reuse. An overlapping scroll moves pixels in place, clears the new rows and replays clipped operations over those rows. An index of eight bytes per group of 64 operations conservatively skips distant groups. Groups containing clip state changes always run. Full paint bypasses the index and remains the reference implementation. Keep this invariant when adding fixed-position or animated content.
- E-003 adds damage repaint after Viewport::edit. The previous display list survives the edit when the retained frame matches it. The next update compares old and new operations in order, takes the union of each changed operation's old and new ink bounds, clears those rows and replays the new list over them. Changed clips, a changed canvas, a pending scroll, a resize or a scroll position that the new layout clamps fall back to full paint. Update::Damage reports the rows, which may be zero for an offscreen change. Tests in e03_incremental.rs compare every damaged frame with a full raster.
- Layout is reused on scroll. A jump of at least the viewport height triggers full paint. A zero size drops the frame but retains the document and layout. Full repaint on restore prevents reuse of stale pixels. The host must request a fresh frame after replacing a document.
- See [tests](../crates/dexter-engine/tests/viewport.rs) and [Windows guide](../handoff/WINDOWS.md).

## First interface

For 0.1.0, give the engine a UTF-8 document, a viewport in CSS pixels, a scroll offset and a source of font metrics. Expect a frame plus diagnostics for unsupported input or resource limits. Let tests inspect the document, computed styles and box geometry separately so a pixel mismatch can be traced to the first wrong stage.

Use one Rust library with internal modules initially. Split crates when ownership, compilation or reuse warrants it. The future window host owns the event loop and presentation. No platform window handle belongs in the parser or layout code.

| Stage | Responsibility | First check |
| --- | --- | --- |
| HTML | Tokenize a limited subset, build an ordered document tree and preserve text and attributes | Nested nodes retain document order |
| Style | Read style blocks and inline declarations, match selectors and compute inherited values | A class rule beats a later type rule |
| Layout | Compute content widths, positions, line breaks and document extent | Narrowing the viewport increases the line count |
| Display list | Convert laid-out boxes into ordered rectangle, clip and text operations | Backgrounds precede their text |
| CPU paint | Rasterize visible operations into a bounded pixel buffer | Interior samples match expected colors |
| Presentation | Transfer the frame to a native window and respond to events | An idle static page stops requesting frames |

## First review boundary · D03

Provide a documented library API and a small headless example that reads a supplied local file. Show document mode or an explicit unsupported-mode diagnostic, ordered nodes, tag names, quoted attributes, text and parse diagnostics. Preserve meaningful whitespace in the tree. Let tests inspect styles and script content separately from visible text. Specify handling for malformed markup, invalid UTF-8 and input limits. A rejected page must leave the next parse usable. See [first delivery checks](../testing/README.md).

Start with document-owned data. If using compact node indices, prevent stale identifiers from resolving into the next document. Measure reserved capacity after a large input and subsequent small loads. The [Rust study](../research/rust/README.md) presents storage options to compare. It does not prescribe the implementation.

## Implemented · D01–D03

Delivery `Dexter-A-002` (status Review; revises `Dexter-A-001` for findings QA-A-001-01 and HQ-A001-01 to HQ-A001-07). Source in [crates/dexter-engine](../crates/dexter-engine), package `dexter-engine`, library `dexter_engine`. Behaviour below is what the tests check; see [handoff/BUILD.md](../handoff/BUILD.md) for commands and results.

### Workspace, toolchain and dependencies

- Cargo workspace at the project root (`Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` selecting stable with rustfmt and Clippy). Edition 2024, declared minimum Rust 1.88 (let-chains). The older A-002 parser was tested with 1.100.1 and 1.88.0 on Linux aarch64. See the current build notes for B.
- **No dependencies.** The engine uses only `std`. No build script, no native code, no network access, no `unsafe` (`unsafe_code = "forbid"` in the workspace lints).
- The named character reference table in `src/entities.rs` is generated by the optional `tools/gen_entities.py` (Python standard library only; never run by the build, no network at build time). Its input is a pinned copy of the official [WHATWG `entities.json`](https://html.spec.whatwg.org/entities.json) in `tools/data/entities.json`, downloaded 2026-12-14 (HTTP `Last-Modified: Wed, 12 Nov 2025 00:20:03 GMT`, 145,897 bytes, SHA-256 `d741d877ac77c4194c4ad526b5b4a19aef8dfe411ab840a466891cdbb9f362e6`). The generator refuses any other file, and `python3 tools/gen_entities.py --check` confirms the committed table is current. A byte-identical copy in `crates/dexter-engine/tests/data/entities.json` is the independent test oracle.

### Public API

| Item | Purpose |
| --- | --- |
| `parse(&str)`, `parse_with(&str, &ParseOptions)` | Parse UTF-8 text. One leading U+FEFF is removed; a second one is content. Only an oversized input is refused (`ParseError::InputTooLarge`). |
| `parse_bytes(&[u8], &ParseOptions)` | Strip one UTF-8 BOM (a second one is content, as in the Encoding standard), replace invalid UTF-8 with U+FFFD and report one `invalid-utf8` diagnostic. Valid UTF-8 is parsed in place without a copy. No other encoding is detected. |
| `parse_file(&Path, &ParseOptions)` | Read one local file, at most `max_input_bytes + 1` bytes. Never follows paths or URLs inside the document. |
| `Document` | Owns all nodes. `root`, `document_element`, `head`, `body`, `doctype`, `mode`, `get`/`node`, `children`, `descendants`, `elements_by_name`, `element_by_id`, `text_content`, `visible_text`, `style_sheets`, `scripts`, `diagnostics`, `diagnostic_total`, `node_count`, `tree_depth`, `max_open_depth`, `node_limit_reached`, `depth_limit_reached`, `memory_report`, `debug_dump`, `debug_dump_with`, `dump_subtree`, `to_html`, `outer_html`. |
| `NodeId`, `NodeRef`, `NodeData`, `Element`, `Attribute`, `Doctype`, `Namespace`, `QuirksMode` | Handles and node views. `NodeRef` gives parent, children, siblings, element name, attributes in source order, text. `NodeData::Doctype` holds a `Box<Doctype>` since A-002 (field access is unchanged). |
| `ParseLimits`, `ParseOptions` | Limits below. |
| `Diagnostic`, `Severity` | `parse-error`, `limit`, `unsupported`, `input`; line and column are 1-based (columns count Unicode scalar values). |
| `live_documents()` | Process-wide count of live documents, for teardown tests. |

**Node storage.** One `Vec` per document with 32-bit links (`Option<NonZeroU32>`, 4 bytes). A node is 72 bytes on 64-bit targets (96 in A-001): the doctype and each element's attribute list are stored out of line (`Box<Doctype>`, `Box<[Attribute]>`). Peak resident memory for the review's generated pages, release build, `inspect --no-tree`: 15.7 MB page 81 MiB (A-001: 121 MiB); 50 MB page with 4.32 million nodes 603 MiB (A-001: 874 MiB), about 12× the input. One sample each on the builder machine, not a benchmark. Slots are never reused within a document. A `NodeId` also carries a process-unique document id, so a handle from a dropped or different document resolves to `None` (R26). The arena is shrunk to fit after parsing, so a large page does not leave a worst-case reservation in later small documents (R27). The parser keeps no state between parses. All tree walks (dump, serializer, text, depth) are iterative.

**Visible text.** `visible_text` concatenates text nodes but skips the subtrees of HTML `head`, `title`, `style`, `script`, `template`, `iframe`, `noembed` and `noframes`, and of SVG `script` and `style`. Whitespace is preserved exactly; collapsing belongs to layout. Doctypes and comments never contribute. Stylesheet text is available verbatim through `style_sheets` (HTML and SVG `style` elements in document order; check `Element::namespace` to tell them apart); script text through `scripts` (HTML and SVG).

### Parser behaviour

The tokenizer and tree builder follow the [WHATWG parsing algorithm](https://html.spec.whatwg.org/multipage/parsing.html) for the supported subset:

- **Input.** CR LF and lone CR become LF. One leading BOM is removed. U+0000 in the data state reaches the tree builder, which drops it in HTML content and at HTML or MathML text integration points (`foreignObject`, `desc`, `title`, `mi`, `mo`, `mn`, `ms`, `mtext`, `annotation-xml` with an HTML encoding) and replaces it with U+FFFD elsewhere in foreign content, including CDATA sections. A U+0000 before the doctype is not whitespace, so that document has no doctype. In attributes, comments and raw text U+0000 becomes U+FFFD.
- **Tokenizer.** All states for data, RCDATA, RAWTEXT, script data including the escaped and double-escaped states, PLAINTEXT, tags, attribute names and values (double, single and unquoted), self-closing flag, comments (including `--!>`, nested `<!--` and abrupt endings), bogus comments, full DOCTYPE parsing with public and system identifiers, and CDATA sections in foreign content. Tag and attribute names are ASCII-lowercased. **Duplicate attributes:** the first wins, later ones are dropped with `duplicate-attribute`. End tags never carry attributes.
- **Character references.** Numeric references with the specification's replacements (NUL, surrogates and out-of-range values become U+FFFD; 0x80–0x9F use the Windows-1252 table). Named references: **the complete WHATWG table**, 2,231 names (2,125 that end in `;` and the 106 legacy names accepted without it; 93 expand to two code points, for example `&NotEqualTilde;` → U+2242 U+0338). Matching follows the specification exactly: the longest name in the table that the input continues with wins (`&notinva;` → ∉, `&notin;` → ∉, `&notit;` → ¬ followed by `it;`, `&parallel;` → ∥, `&parallel` → ¶ followed by `llel`). A match that does not end in `;` reports `missing-semicolon-after-character-reference` naming the reference, except in an attribute value when the next character is `=` or alphanumeric, where the text stays as written (`&copy=`, `&ampx`). When no name matches and the alphanumerics after `&` are followed by `;`, the text stays literal with `unknown-named-character-reference`. The table is about 32 KB of read-only data (names and UTF-8 replacements concatenated, with 16-bit end offsets); a lookup narrows the sorted range one input byte at a time with binary search and reads at most 32 bytes.
- **Document mode.** `<!doctype html>` gives standards mode. The specification's quirks and limited-quirks rules apply to legacy public and system identifiers. A missing doctype gives quirks mode with `missing-doctype`. Any non-standards mode also adds `quirks-mode-layout-unsupported` (severity `unsupported`): Dexter 0.1 has no legacy layout. A doctype never becomes text.
- **Tree construction.** Insertion modes initial, before html, before head, in head, in head noscript, after head, in body, text, in table, in table text, in caption, in column group, in table body, in row, in cell, in select, after body and after after body. This includes implied `html`/`head`/`body`, implied end tags (`p`, `li`, `dd`, `dt`, `option`, `optgroup`, ruby), headings that do not nest, void elements, `</p>` and `</br>` recovery (including breaking out of SVG and MathML, `html-end-tag-in-foreign-content`), the list of active formatting elements with reconstruction, the Noah's Ark clause and the adoption agency algorithm, table recovery with implied `tbody`/`tr` and foster parenting, SVG/MathML namespaces with tag and attribute case adjustment, self-closing foreign elements and breakout. Scripting is disabled, so `<noscript>` content is parsed as markup.
- **Inert scripts.** The HTML parser stores script text without executing it. There is no script nesting level, `document.write` or parser pause.
- **Documented simplifications.** `<template>` content becomes ordinary children (parsed with in-body rules, excluded from visible text, `template-contents-inline` diagnostic). `<frameset>` is ignored (`frameset-unsupported`). `<select>` inside a table uses the plain in-select rules, and the 2025 customizable-select content model is not implemented. No fragment (`innerHTML`) parsing.

**Recovery rule summary.** Malformed markup follows the specification's recovery. Input that ends inside a tag drops the partial tag (`eof-in-tag`). Text and comments that are cut off are kept. Unclosed elements are closed at the end (`eof-with-open-elements`). An unterminated `script`, `style`, `title` or `textarea` keeps the rest of the input as its text (`eof-in-element-text`).

### Limits

| Limit | Default | Outcome |
| --- | --- | --- |
| `max_input_bytes` | 16 MiB | Refused before parsing with `ParseError::InputTooLarge`. The next parse is unaffected. |
| `max_depth` | 512 | Raising it is safe: tree construction stays linear in the input (1,000,000 nested `div`s parse in about 0.7 s in release on the builder machine). Depth counts both the stack of open elements and the element ancestors at the insertion point (`html` = 1, `body` = 2, a `div` in `body` = 3). An element deeper than the limit is not created. Its text attaches to the deepest open element and its end tag is consumed, so the rest of the page keeps its structure. A suppressed raw-text element still consumes its content as raw text and drops it. Diagnostics: `nesting-limit-reached` once, plus `nesting-limit-summary` with the count. |
| `max_nodes` | 500,000 | Parsing stops as if the input ended (`node-limit-reached`, `parsing-stopped`). The tree stays valid. The document node, implied `html`/`head`/`body` and a doctype reached before parsing stops are always created, so `mode()` and `doctype()` always agree. |
| `max_attributes` | 256 per tag | Later attributes are dropped, with one `attribute-limit-reached` per tag. |
| `max_diagnostics` | 1,000 | Further diagnostics are counted (`diagnostic_total`) but not stored. |

Implied `html`, `head` and `body` ignore the depth and node limits. A depth limit below 3 therefore still yields those elements. In builder fuzzing (2 million random markup documents with default and small limits), the tree depth never exceeded the limit. Adoption-agency reparenting is not separately bounded, so consumers must stay iterative.

**Cost of tree construction (HQ-A001-05).** The stack of open elements carries an index (HTML element positions by tag name, and the positions of the elements that bound each scope), so "has an element in scope", "is on the stack" and the template check are O(1) instead of a walk of the whole stack. The depth check walks at most 64 ancestors; deeper insertion points use a per-node depth cache that the adoption agency invalidates for the nodes it moves. Edits in the middle of the stack (adoption agency, removing a node) cost O(distinct tag names open + elements above the edit). Remaining walks that can be long, all bounded by the stack depth and none on the common path: `<li>`/`<dd>`/`<dt>` start tags inside deep `address`/`div`/`p` nesting, unmatched end tags inside deep foreign content and `any other end tag` searches. Measured in release on the builder machine (aarch64, 2 CPUs): 40,000 nested `div`s 25 ms (A-001: 5.3 s), 200,000 0.13 s (A-001: did not finish in 110 s), `<a><div>`×100,000 + `</a>`×100 0.17 s (A-001: did not finish), `<b><div>`×40,000 + `</b>`×40,000 50 ms.

### Diagnostic codes

Tokenizer parse errors use the specification's names, for example `eof-in-tag`, `duplicate-attribute`, `missing-semicolon-after-character-reference` and `unexpected-null-character`. Dexter codes:

- **Tree construction:** `missing-doctype`, `non-conforming-doctype`, `unexpected-doctype`, `unexpected-start-tag`, `unexpected-end-tag`, `end-tag-closes-open-elements`, `misnested-formatting-element`, `foster-parented`, `unexpected-text`, `unexpected-token-after-body`, `unexpected-token-after-html`, `unexpected-token-in-column-group`, `unexpected-token-in-table-body`, `html-start-tag-in-foreign-content`, `html-end-tag-in-foreign-content`, `non-void-html-element-start-tag-with-trailing-solidus`, `eof-with-open-elements`, `eof-in-element-text`, `eof-in-template`, and `internal-reprocess-limit` (a defensive bound that is never expected).
- **Limits:** `nesting-limit-reached`, `nesting-limit-summary`, `node-limit-reached`, `parsing-stopped`, `attribute-limit-reached`.
- **Unsupported:** `quirks-mode-layout-unsupported`, `template-contents-inline`, `frameset-unsupported`.
- **Input:** `invalid-utf8`.

### Debug dump format

The format is one line per node, similar to the html5lib tree-construction format. The root is `#document`. Each deeper node starts with `| ` plus two spaces per level. Elements are `<name>`, with `<svg name>` and `<math name>` for foreign elements, and their attributes follow on their own lines as `name="value"` in source order. Text is `"..."`, comments are `<!-- ... -->`, and doctypes are `<!DOCTYPE name>` (with `"public" "system"` when present). Inside quotes, `\\`, `\"`, `\n`, `\t`, `\r`, other control characters, bidi override/isolate characters and invisible format characters (U+200B–U+200F, U+2028, U+2029, U+061C, U+FEFF) are escaped as `\u{XXXX}`. Other characters, including Urdu, print as is. `DumpOptions { node_ids: true }` appends `#n`, the arena index, which is stable for identical input and limits. Output is deterministic across processes.

### Inspect example

`cargo run --offline --locked -p dexter-engine --example inspect -- [--ids] [--text] [--styles] [--scripts] [--html] [--no-tree] [--max-depth N] [--max-nodes N] [--max-attributes N] [--max-input-bytes N] [--max-diagnostics N] [--] <FILE|->`

`--` ends the options, so `inspect -- --name.html` reads a file whose name starts with `--`.

It prints the mode, the limits in effect, counts, every stored diagnostic and the tree. Exit status is 0 when parsed (diagnostics may be present), 1 when a limit refused the input and 2 on a usage or I/O error.

## Scope of the first implementation

- **Markup.** Start with html, head, style, body, div, p, span and br. Support text nodes, quoted class, id and style attributes, matching end tags and a documented recovery rule for malformed fragments. Keep style text out of visible flow. Script content stays inert and invisible.
- **Style.** Type, class and ID selectors, plus inline declarations. Resolve normal author declarations by specificity and then source order. Inherit text color and font properties. Start with hex colors, block and inline flow, pixel spacing, width, height, line height and one monospace font. Ignore unsupported declarations without discarding valid neighbors.
- **Layout.** Start at device scale one. Use normal block flow, collapsed whitespace in ordinary text, simple inline runs, wrapping at spaces and explicit breaks. For the acceptance page, use a zero-margin body and content-box sizing. No floats, complex positioning or full HTML error recovery yet.
- **Text.** Inject deterministic metrics for automated tests. Use a readable font for the native demo and record its name and size. Check font redistribution terms before including assets. Complex shaping, bidirectional text, fallback and zoom need their own fixtures.
- **Paint.** Use a documented RGBA8 test surface with a top-left origin. Clip geometry before indexing, check allocation arithmetic and return a controlled error on impossible dimensions. Limit work to the viewport whenever practical.

## What should cause work

| Event | Expected behavior |
| --- | --- |
| Load a different document | Replace old state, then parse, style, lay out and paint |
| Change viewport width | Keep the document, recompute affected geometry and repaint |
| Scroll with unchanged layout | Reuse geometry, adjust the clip and draw the visible region |
| Expose the same window again | Present the retained frame when valid |
| No input or content change | Wait for an event, with no continuous redraw loop |

Keep text runs distinct from character counts so later shaping can map several characters to one glyph. At D05 test the one-pixel wrap boundary. At D06 check that long pages require only bounded raster storage. First make full recomputation correct. Before optimizing a stage, measure it and compare the optimized output to the full path. Caches require an invalidation rule and a memory limit. Add parallel work only if it helps the reference machine.

## Later systems

- **Networking** will deliver responses through a cancellable loader with explicit origin and permission checks. Keep cookie, storage and download policy outside the parser.
- **JavaScript** is a separate Rust runtime project. Start with language tests, then DOM bindings, events, timers and asynchronous tasks. Keep page scripts away from unrestricted host APIs.
- **Graphics** will share display commands between CPU and GPU backends. Test renderer loss, fallback and visual agreement before enabling automatic selection.
- **Developer tools** will consume versioned snapshots and events. Expensive traces should be off until requested.
- **Accessibility** needs semantic structure, focus, keyboard navigation and platform integration. Preserve document order and text boundaries from the start.

The [browser plan](../browser/README.md) owns user-facing settings. The [security plan](../security/README.md) defines the boundary before remote content is enabled.
