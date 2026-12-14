# Dexter Engine · Research before the first build

[Research index](../README.md) · [Current task board](../../roadmap/README.md)

> Archived review of f0b6d62. Companion material is in `research-kits/Dexter-Research-Kit.zip` in the offline handoff. Measurements here concern separate experiments.

**Engineering review · 14 December 2026**

For the maintainers of [Dexter Browser at f0b6d62](https://github.com/MrRealORG/Dexter-Browser/tree/f0b6d627d1bf534af3099a3971dc48823132063a). The repository at this revision contains plans and Git configuration. All proposed changes below are for review.

## Recommendation

Start D01 after tightening the definition of a correct frame. Keep the engine independent, the first host small and the first input local. Make it possible to find out **why** a page is wrong or slow before writing a faster path. This is the cheapest change we can make now.

For the first milestone, success means showing an article on a Windows x64 PC, changing the window width without corrupting lines, scrolling a long document without allocating an image of the entire page, and leaving the CPU quiet after the page settles. The reference PC is a third-generation i3 with 6 GB RAM and no dedicated GPU. Nobody has measured Dexter on it yet.

**Three decisions to make now**

1. Keep a simple, repeatable full-render path as a reference. Later optimizations must agree with it. Also compare both paths to independent expectations.
2. Give every render stage a name, a way to inspect its output and a bounded amount of work. Track the number of times each stage runs.
3. Keep fixed-width test text, but make the font interface accept a run of text and return positioned glyphs and source ranges. One character at a time will fail on real writing systems.

## 1. Ladybird's most useful evidence

Ladybird [announced its macOS and Linux alpha](https://ladybird.org/posts/alpha/) on 23 November 2026. Its team describes a working browser with unfinished compatibility. It already supports automated testing through WebDriver. For Dexter, a small test interface deserves a place in the first engineering plan even though a full automation protocol can wait.

In its [November engineering report](https://ladybird.org/newsletter/2026-11-30/), Ladybird counted **3,762 feedback reports in eight days**. Of those, 2,315 concerned broken sites across nearly 1,200 sites. Another 1,447 crash reports grouped into about 420 distinct signatures. These are user submissions. Without exposure counts, they cannot tell us the probability that a page fails.

| What happened in Ladybird | What Dexter should test |
| --- | --- |
| One first visit lost styles because a server allowed 10 concurrent HTTP/2 streams while the client assumed 100. | Later, serve a controlled page with many stylesheets under different stream limits. Confirm every permitted sheet completes and errors are attributed to the loader. |
| Sites detected a service worker interface even though workers could not run. With the interface hidden, sites took their fallback path. | Do not advertise an incomplete web API. Test both the absent path and a working end-to-end implementation before enabling the feature. |
| Drawing many thin sections from one image uploaded the whole resource repeatedly. The team reports compositor memory falling from 13 GB to 0.3 GB on that page. | Count decoded image allocations, upload bytes and distinct backing resources separately. Draw many slices with one unchanged source. |
| Offscreen autoplay players on a Vimeo page consumed almost 9 GB at load. Deferring work reduced initial use to about 0.5 GB, but scrolling still grew memory. | Measure a full scroll down and back, then close the tab. A low initial peak can hide later growth. |
| Same-origin process sharing saved memory at the cost of more tabs failing together. Some background tabs could be discarded, with exceptions for audio and typed text. | Measure memory, crash impact and recoverable state together. Test unsaved text and playing audio before allowing discard. |

Source for the five cases above and the reported numbers is the [November report](https://ladybird.org/newsletter/2026-11-30/). The figures describe those workloads only.

### Two techniques worth adopting

- **Replay a failure.** The [August report](https://ladybird.org/newsletter/2026-08-31/) describes a simple style evaluator to check fast paths, plus replayable input. It also describes a deeply nested layout where a single leaf could be measured 29 times. A bug report for Dexter should include a small local page, its viewport, the sequence of events and the first differing stage.
- **Compare outputs during a rewrite.** Ladybird's [Rust migration account](https://ladybird.org/posts/adopting-rust/) describes comparing syntax trees and bytecode with the previous implementation. Its [May report](https://ladybird.org/newsletter/2026-05-31/) covers the HTML parser migration. Zero regressions on a selected suite means the change preserved tested behavior. An existing bug can survive both versions. Dexter starts without a mature reference, so independently authored expected results are essential.

## 2. What the other projects teach us

The projects solve different problems. This table records specific engineering evidence and a proposed response, without ranking their speed.

| Project and evidence | Decision for Dexter |
| --- | --- |
| [Servo geometry](https://servo.org/blog/2024/01/26/two-months-in-servo/) moved layout geometry away from 32-bit floating point after large offsets caused rendering failures. | Put CSS coordinates behind a small type. Test deep scroll positions and fractional movement before freezing the representation. |
| [Servo incremental layout](https://servo.org/blog/2025/07/17/this-month-in-servo/) avoided unnecessary display-list reconstruction. [Later accounting](https://servo.org/blog/2026/03/31/february-in-servo/) covered memory outside the main layout path. | Count style, layout, display-list and paint work separately. Track auxiliary costs as the engine grows. |
| [Blink LayoutNG](https://developer.chrome.com/docs/chromium/layoutng) describes stale geometry changing output based on previous frames and repeated layout expanding rapidly with nesting. | Load directly at the final size and also arrive there through several resizes. Compare output. Track visits per node as nesting grows. |
| [Firefox Stylo](https://hacks.mozilla.org/2017/08/inside-a-super-fast-css-engine-quantum-css-aka-stylo/) uses work stealing and style reuse. A selector like `:first-child` complicates sharing between similar siblings. | Delay parallel style work until profiling warrants it. When implementing reuse, test sibling position, ancestor changes and inheritance. |
| [WebKit](https://webkit.org/blog/6425/memory-debugging-with-web-inspector/) distinguishes decoded images and layers from JavaScript memory. | Track resident surfaces separately from encoded downloads, DOM and script allocations. Also measure the whole process tree. |
| [Dillo 3.2.0](https://dillo-browser.org/release/3.2.0/) added a stop to a layout loop that could hang. | Detect repeated states or lack of progress. On exhaustion return a clear diagnostic, then render the next valid document successfully. Determine limits from fixtures. |
| [NetSurf](https://www.netsurf-browser.org/about/) pursued a small footprint, separable components and a framebuffer port. | Keep a display-independent CPU renderer. Maintain one thin Windows host until there is evidence to support a second platform. |
| [Blitz](https://github.com/DioxusLabs/blitz/blob/main/README.md) separates HTML and CSS rendering from many browser services. | Keep loaders, profiles and browser controls outside the layout core. Count rendering and browser capability separately. |
| [Gosub](https://github.com/gosub-io/gosub-engine) documents a test-only JavaScript binding and a separate path for page scripting that was still unfinished at review. | Label test-only behavior. A DOM test driven by a harness cannot establish that a downloaded page runs scripts. |
| [Boa 0.21](https://boajs.dev/blog/2025/10/22/boa-release-21) reports ECMAScript conformance separately from browser behavior. | Treat a custom Rust JavaScript engine as its own project. Use [Test262](https://github.com/tc39/test262/blob/main/README.md) for the language, then add browser tests for events, DOM, timers, promises and navigation. |

## 3. Findings in Dexter's current test plan

Reviewed the actual [acceptance page](https://github.com/MrRealORG/Dexter-Browser/blob/f0b6d627d1bf534af3099a3971dc48823132063a/testing/README.md) and [engine plan](https://github.com/MrRealORG/Dexter-Browser/blob/f0b6d627d1bf534af3099a3971dc48823132063a/engine/README.md). The checks below used arithmetic, text wrapping and font measurements. There is no Dexter renderer to run yet.

### The HTML fixture needs a document mode

The test starts with `<html>`. Put `<!doctype html>` first in the standards-mode version. Keep a second case without it and label that case explicitly. When Dexter lacks legacy layout, report the limitation. D03 should recognize the declaration without showing it as text. This matters when comparing against real engines, even if the two pages happen to look alike. See [MDN on document modes](https://developer.mozilla.org/en-US/docs/Web/HTML/Guides/Quirks_mode_and_standards_mode) and the [HTML parsing rules](https://html.spec.whatwg.org/multipage/parsing.html).

### One extra pixel exposes a layout boundary

The two published examples are correct under their stated fixed metrics. Add two adjacent widths. With 16 px padding per side and 8 px per character, the first six words require 216 px of content width.

| Viewport width | Available width | Expected first line | Total lines |
| --- | --- | --- | --- |
| 128 | 96 | one two | 4 |
| 240 | 208 | one two three four five | 2 |
| 247 | 215 | one two three four five | 2 |
| 248 | 216 | one two three four five six | 2 |

A line-count assertion passes at both 247 and 248 even if the wrap is wrong. Assert which words occupy each line. Run 247 → 248 → 247 and compare the last frame with a fresh render at 247.

### Why real text needs a different measurement path

I measured right-to-left Urdu using Noto Nastaliq Urdu Regular at 32 px. The table shows horizontal advance in pixels. The same font and language settings were used for both columns.

| Text | Whole word, shaped together | Sum of isolated letter advances |
| --- | ---: | ---: |
| پاکستان | 87.56 | 196.56 |
| سلام | 56.48 | 94.53 |
| اردو | 46.64 | 46.64 |

The third case is important. An engine could accidentally pass one word while failing the other two. Retain a synthetic monospace provider for deterministic tests. Add an integration fixture covering Urdu, Latin words and digits in one paragraph, wrapping and caret positions. Use the [Unicode bidirectional algorithm](https://www.unicode.org/reports/tr9/tr9-51.html) for ordering and a [shaping implementation](https://harfbuzz.github.io/shaping-concepts.html) for glyph placement. [DirectWrite](https://learn.microsoft.com/en-us/windows/win32/directwrite/introducing-directwrite) is a Windows candidate behind an adapter. The choice of backend remains open.

### Buffer size can swamp a small executable

Assuming tightly packed RGBA8, bytes equal width × height × 4. These are pixel payloads, excluding row padding, other buffers, driver overhead and all browser data.

| Allocation | MiB |
| --- | ---: |
| One 1366 × 768 frame | 4.00 |
| One 1920 × 1080 frame | 7.91 |
| One 1920 × 100,000 page-sized surface | 732.42 |
| One decoded 4096 × 4096 image | 64.00 |
| One 256 × 256 tile | 0.25 |

For D06, allocate a viewport-sized target and clip offscreen paint. A taller page can require more document and layout memory. It should not force an equally tall pixel buffer. Introduce a bounded tile cache only if scrolling profiles justify its cost. A 64 MiB uncompressed image can exceed an ambitious whole-browser download budget all by itself.

### Coordinate precision is observable

At 1,048,576 CSS px, adding 1/64 px and storing both positions as 32-bit floats produced a difference of zero in the offline check. A scaled integer retained the difference. Prototype checked fixed-point units and compare with double precision. Include overflow, negative offsets, zoom and pixel snapping before selecting a representation. The experiment alone does not establish which implementation will be faster.

## 4. Changes proposed for D01–D08

Keep the [existing order](https://github.com/MrRealORG/Dexter-Browser/blob/f0b6d627d1bf534af3099a3971dc48823132063a/roadmap/README.md). No Rust implementation, live browsing or repository change is part of this review.

| Task | Add to the definition of done |
| --- | --- |
| D01 · Workspace | One offline smoke test without a display. Record build identity, test case, viewport, font mode and outcome. Link the first meaningful render test to that identity when D06 exists. |
| D02 · Fixtures | Explicit standards-mode page, legacy-mode case, a changed color, the two boundary widths and an independently written expected result. Start a list of unsupported features. |
| D03 · HTML | Separate tokenization and tree construction. Test nested inline content, omitted closing tags, literal style text, malformed input, EOF in a tag and an explicit depth limit. Keep scripts inert. |
| D04 · CSS | Test selector order, a parent color change, an invalid middle declaration and a same-class sibling with a different parent. Retain a simple evaluator. |
| D05 · Layout | Verify exact words per line, deep offsets, bounded nesting, measured runs and changed viewport history. Count visits to each node in diagnostic builds. |
| D06 · CPU paint | Test surface size, clipping, background samples, deterministic glyph presence and a tall-page run. Add an independent reference page that paints the expected green band by another route. |
| D07 · Windows | Record real CPU, OS, scale and font backend. Test resize, minimize, restore, scrolling and idle. Verify the baseline without requiring optional vector instructions. |
| D08 · Baseline | Publish raw observations including skipped cases. Compare cold and warm starts separately, resize correctness, first visible content, frame times, quiet CPU and memory after repeated close. |

**Keep changes small.** D01 only needs the workspace and test boundary. Add each later counter when the relevant stage exists. Prefer the portable build first. Use [runtime feature checks](https://doc.rust-lang.org/std_detect/macro.is_x86_feature_detected.html) for optional optimized paths and exercise the fallback even on newer CI machines.

### Triage a wrong frame in order

1. **Input** — Did the expected document and resources arrive? Is the document mode correct?
2. **Document** — Compare node order, visible text and attributes. A missing node cannot be fixed by the painter.
3. **Style** — Record the winning declaration and its source for the first differing property.
4. **Layout** — Compare box positions, glyph advances and break positions against the expectation.
5. **Paint** — Compare the display commands, clip rectangles, pixel samples and reference image.
6. **Presentation** — If the pixels are correct in memory, inspect scaling, window updates and input coordinates.

For performance work, record the number of calls, total work and bytes retained at each stage. Diagnose the first unexpected change before optimizing later stages. Use small local reproductions, preserve expected failures and record the revision where behavior changed.

## 5. Testing 100,000 sites without misleading ourselves

The expensive mistake would be automating an unreliable verdict. A successful response, a nonblank screenshot and a working interaction answer three different questions. A blocked page can be colorful and still tell us nothing about rendering the intended site.

| Test layer | Evidence | What the result actually means |
| --- | --- | --- |
| Local deterministic cases | Document, styles, boxes, text and pixels | The specified behavior works on the tested inputs |
| [WPT reftests](https://web-platform-tests.org/writing-tests/reftests.html) | Test and reference pages designed to match or differ | One rendering rule agrees or disagrees with the reference |
| Script and DOM suites | Test262, then applicable WPT harness tests | Language conformance and exposed browser behavior, reported separately |
| Replayed local scenarios | Resize, scroll, navigate, switch tabs, close | Reproducible correctness and resource use under a known sequence |
| Allowed live pages | Access, intended content, layout, read-only interaction and crash outcome | Behavior on the stated sample, date and environment |
| [Speedometer](https://www.browserbench.org/Speedometer3.1/) and physical PC tests | App interactions on supported workloads plus a real desktop session | Responsiveness on that hardware for work that actually completed |

Follow [Servo's WPT reporting practice](https://servo.org/blog/2023/07/20/servo-web-platform-tests/) by tracking areas separately. Publish suite revision, selected tests, unsupported cases, failures, timeouts and unstable results. Never convert a WPT subtest percentage into a share of websites.

### Sampling, cost and stopping rules

- **First 100.** Select a balanced set across static articles, multilingual pages, image grids, forms and script-heavy apps. Define the grouping rule for unique sites and record redirects. Review every result manually, including apparent passes. Use two sets over time, a fixed regression set and a fresh sample.
- **1,000.** Compare automatic classifications with a hand-labeled sample. Check false passes, false failures, timeout attribution, restart behavior and duplicate handling. If classifications disagree systematically, fix the test before scaling it.
- **10,000.** Cluster failures by stage, signature and first differing behavior. Reduce recurring problems to local examples. Report blocked, denied and untested outcomes separately from engine failures.
- **100,000+.** Proceed only after worker isolation, permission, time, storage and transfer budgets are reviewed. Record results per attempt and summarize per distinct site. Keep separate counts for sites attempted, accessible sites, intended content rendered and interactions attempted and passed.

**Illustrative capacity calculation.** At an assumed 10 seconds of worker time and 2 MB of transfer per site, 100,000 sites would consume about 278 worker-hours and 200 GB in decimal units. Eight continuously busy workers would need at least 34.7 hours under those assumptions, before retries, queues, additional reference runs and rate limits. Measure a pilot before choosing a VPS. Summaries should stream to disk. Retain only approved, redacted failure evidence.

**Guardrails.** Test locally until networking and process isolation have been reviewed. Keep untrusted content away from privileged desktop functions, credentials and private networks. Respect permissions, site terms, [robots rules](https://www.rfc-editor.org/rfc/rfc9309.html) and rate limits. A robots policy does not grant access. Stop at challenges. No logins, purchases or form submissions in a live sampling run. Avoid weakening [site isolation](https://www.chromium.org/Home/chromium-security/site-isolation/) to improve a memory score. Use the physical i3 for claims about desktop performance.

## 6. Decisions to revisit when evidence arrives

| Open choice | Evidence that would justify the next step |
| --- | --- |
| Parallel style or layout | A profile shows repeated, independent work that dominates latency on the reference PC. Compare serial and parallel results and total CPU time. |
| CPU tiling or GPU | Correct software frames, measured repaint cost, capped retained surfaces, and successful fallback to CPU after a simulated device loss. |
| JavaScript and browser bindings | Clear ownership of object lifetimes, a language test runner and a minimal click → event → DOM → repaint scenario. |
| Background tab policy | A recovery test for editing, audio and downloads. Measure the number of tabs lost when a renderer exits. |
| Public performance claim | An equivalent workload, visible correctness, hardware and build details, distributions, failures and an independent reproduction. |

**What can wait.** Do not start a JIT, browser extension store, large parallel scheduler or live 100,000-site run before the engine produces a correct local frame. Keep those goals on the roadmap. Revisit research when the next design decision has a concrete question.

## Evidence and reproduction

This is a targeted review of public engineering reports, specifications and the Dexter repository. Project-reported measurements are attributed in place. I did not build, profile or rank the other browsers. I did not run a live site campaign or measure a Windows machine.

The companion archive contains this document, a proposed regression matrix, the offline calculation script and its saved JSON output. In the extracted directory, `python checks.py` runs the wrapping, memory, coordinate and capacity calculations with the Python standard library. For the word measurements, run `python checks.py --font /path/to/NotoNastaliqUrdu-Regular.ttf` with Pillow and RAQM available. The font is not redistributed. The saved output records the font hash, shaping-library versions and the Python version. Font-dependent measurements are examples, not universal pixel values. The offline script is a research aid outside Dexter's Rust runtime.
