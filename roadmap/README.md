# Roadmap and task board

[Project home](../README.md) · [Agent handoff](../AGENTS.md) · [Acceptance case](../testing/README.md)

The next milestone is **Dexter Engine 0.1.0**. It ends when a local page renders correctly in tests and in a small Windows window. It does not include general web browsing.

The owner confirmed that C-001 opened the sample on Windows. D-001 adds outline text and an opt-in HTTPS reader on a separate experimental track. Full D07 acceptance and D08 target measurements are still outstanding. See [current review](../handoff/BUILD.md).

E-003 is in builder review. The [local interpreter](../crates/dexter-js/README.md) now covers most everyday ES2015–ES2022 syntax, a standard library subset, and DOM events with capture and bubbling for click, keydown and submit. Edits repaint only damaged rows. A 300-case Node comparison corpus runs with the builder checks. Native Windows input checks remain open. Remote JavaScript remains out of scope.

## Work queue

Use Ready, Waiting, Active, Blocked, Review or Done. Review means a builder has supplied evidence for independent testing. Done means the owner has accepted the reviewed result. When claiming a row, enter the contributor and date in the last column. When finishing, replace that entry with evidence such as a test path and revision. Change dependent rows to Ready once prerequisites pass builder checks within an assigned batch. Keep any pending independent review visible. See the [suggested batches](../handoff/README.md) and [regression cases by stage](../research/README.md).

| ID | State | Needs | Deliverable and evidence needed | Owner or evidence |
| --- | --- | --- | --- | --- |
| D01 | Review | None | Create a stable Rust workspace, engine library, lockfile and headless test entry. Document toolchain and run one offline smoke test with no display | A-002 retest passed on Linux. Headless smoke tests retained |
| D02 | Review | D01 | Add the standards-mode page, no-doctype variant, long page and expected measurements from the [test plan](../testing/README.md). Assert the inputs and expected values load | A-002 fixtures verified. Four widths checked in B |
| D03 | Review | D01 | Expose the parsed tree for arbitrary local input. Check text order, attributes, inert scripts, malformed input and recovery after a nesting limit | A-002 retest passed, including all 2,231 entity spellings. Original limitations still apply |
| D04 | Review | D03 | Parse embedded CSS, match selectors and compute style. Test inheritance, specificity, invalid values and ordering | B-001-Core · d04_style and viewport stylesheet checks |
| D05 | Review | D04, D02 | Lay out boxes and text with deterministic font metrics. Verify all four viewport widths, the 247–248 px wrap change and overflow | B-001-Core · d05_layout and d05_d06_acceptance |
| D06 | Review | D05 | Paint the display list to a CPU buffer. Check exact background samples, text presence, clipping, bounded allocation and repeated renders | B-001-Core · d06_paint, d06_robustness and retained frame comparisons |
| D07 | Review | D06 | Present the same engine output in a Windows x64 test window. Check resize, scroll, idle and close on Windows | [C-001](../handoff/BUILD-C-001.md) cross-compiled. Native Windows checks pending |
| D08 | Waiting | D07 | Repeat acceptance runs, collect the first baseline and document unsupported behavior. Record physical PC checks separately if hardware is unavailable | — |

A task may use smaller unit fixtures while the shared page is being prepared. D02 and D03 can proceed independently after D01. Agree on coordinates and font metrics before integrating D05. The first release review requires all D01–D08 evidence, with any missing hardware measurements clearly flagged.

## Later milestones

These are proposed milestones. Advance according to evidence, without promising dates or compatibility percentages.

| Stage | Work | Demonstration needed to advance |
| --- | --- | --- |
| Static pages | Links, history, images, stylesheets, text shaping, more selectors and layout, including Flexbox and Grid | Linked local documents navigate, reflow and render across a regression suite |
| Controlled networking | URL handling, HTTPS, redirects, cancellation, origins and process isolation | Controlled test origins exercise successful loading, errors and policy denials |
| Interactive pages | Rust JavaScript runtime, DOM bindings, event loop, input, forms and storage | A local page handles a click, updates content and redraws only affected regions where possible |
| Graphics and media | Optional GPU backend, automatic fallback, Canvas, media, WebGL, WebGPU and WebRTC research | Backend parity and fallback tests, plus published feature coverage |
| Browser preview | Native tabs, address bar, downloads, history, privacy controls and first F12 panels | Real navigation and recovery work across independent tabs with permission tests |
| Compatibility campaign | Expand representative testing from 100 to 100,000+ permitted sites as capacity allows | Reproducible reports distinguish defects from access failures and unsupported features |
| Dexter 1 | Review stability, security, usability, updates, accessibility and distribution | Publish tested platform support, limitations, reproducible benchmarks and recovery instructions |

Features may ship incrementally. Full extension compatibility, advanced developer tools and media support are longer-term goals. A high site count alone cannot qualify a build for release.
