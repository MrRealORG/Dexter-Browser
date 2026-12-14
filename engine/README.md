# Dexter Engine

[Project home](../README.md) · [Tasks D01–D08](../roadmap/README.md) · [Test page](../testing/README.md)

Dexter Engine will turn web content into pixels. Its first client is a small test program. Dexter Browser will be a separate client once the engine can support it. Everything here describes a proposed design.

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
