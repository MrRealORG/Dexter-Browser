# Dexter E-003 · Builder handoff

E-003 extends the E-002 local scripting track. It is cross-compiled and needs independent Windows QA. Start with the packaged Check-Dexter.cmd, then samples/events.html, Orbit kit, the older samples and public HTTPS navigation. Keep remote scripts disabled. [Previous build](BUILD-E-002.md) · [Test log](evidence/E-003.log).

## Changes

- **Language.** crates/dexter-js/src/syntax.rs is a new parser: template literals, automatic semicolon insertion, destructuring, spread and rest, default parameters, classes with inheritance and fields, try/catch/finally, labels, switch, for-of and for-in, optional chaining, nullish and logical assignment, bitwise operators and number literal forms. lib.rs evaluates with statement completions instead of return values only. builtins.rs adds JavaScript number formatting, Math, strings, JSON, Map, Set, error types, `new Promise` and the Promise combinators. heap.rs adds 30 array methods, a stable sort, collections, promise settlement rules and a collector that tolerates released scopes.
- **Exceptions and budgets.** Thrown values are catchable. Interpreter type errors become catchable TypeError or ReferenceError objects. Step, depth, heap, scope and size limits contain the word limit and are never catchable. A native stack budget of 512 KiB backs the 320 frame depth guard, so debug builds and 1 MiB Windows threads stop with an error instead of a stack overflow. Call and block frames without closures are released on exit.
- **DOM events.** Registered elements record their nearest registered ancestor. Dispatch runs capture, target and bubble phases to the document, with once, capture, removal, stopPropagation, stopImmediatePropagation and preventDefault. The host targets the nearest registered element of a click, remembers it as the keyboard focus and sends keydown to it or the document. A submit button inside a registered form dispatches submit after an unprevented click. Windows maps named keys from WM_KEYDOWN and printable characters from WM_CHAR. Script can prevent scrolling keys. The address field never reaches script.
- **Damage repaint.** Viewport::edit keeps the previous display list when the retained frame matches it. The next update repaints only rows whose paint operations changed and reports Update::Damage. Clip changes, canvas changes, pending scroll, resize and clamped scroll positions fall back to full paint. The host converts only damaged rows to BGRA and the Windows adapter invalidates only those rows. tests/e03_incremental.rs compares every damaged frame with a full raster, including 60 seeded random edits.
- **Comparison corpus.** tools/data/js-corpus.txt holds 207 reviewed programs. tools/compare_js.py now runs the E-002 cases and the corpus through Node and check_scripts, comparing the last console line of each program with newlines escaped. Node is a development reference only.
- **Samples and CI.** fixtures/events.html is a launch checklist using delegation, a Set, templates, exceptions, keyboard and submit events. .github/workflows/windows.yml runs format, Clippy, release tests, the Node comparison, the portable build and the window self-test on windows-latest. DEXTER_NO_DIALOGS keeps unattended self-test failures from opening a modal dialog.

No new runtime dependencies. Vendor tree and Cargo.lock unchanged. No custom GitHub handling. Remote scripts stay disabled and the HTTPS reader still has no script entry point.

## Results

Linux aarch64 builder (rustc 1.100.1, Node 22.23.5) results: 297 default tests pass, the separate loopback TLS test passes through tools/test_https.py, 311 of 311 compared scripts match Node (E-002: 104), and both host and Windows target Clippy checks pass. The 760 by 630 Orbit kit run reset to identical pixels after 1,000 simulated clicks with 15,740 KiB child peak RSS (E-002: 16,316 KiB on x86-64, not directly comparable). The unsigned Windows x64 executable is 3,859,968 bytes with SHA-256 3c804b215710036bce44e2fbd1e5c8b41ac8b6798235d19268e12cedeec51f97.

    cargo fetch --locked
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --offline --locked -- -D warnings
    cargo clippy --workspace --all-targets --offline --locked --target x86_64-pc-windows-gnu -- -D warnings
    cargo test --workspace --release --offline --locked
    python3 tools/test_https.py
    python3 tools/compare_js.py
    cargo build --release --offline --locked -p dexter-window
    python3 tools/repeat_orbit.py target/release/dexter-window
    cargo build --profile desktop --offline --locked -p dexter-window --target x86_64-pc-windows-gnu

## Native Windows CI

GitHub Actions run 49419815991 on windows-latest (image windows-2025-vs2026 20261207.335.1, MSVC, rustc 1.100.1) at commit a1db072 passed every step: format, Clippy, 297 release tests with the loopback TLS test ignored, 311 of 311 scripts matching Node, the portable desktop build and the window self-test with exit code 0. The MSVC executable was 4,087,808 bytes with SHA-256 8061574a0c06955dbbfbd12ecfb520dd75fef5df906df7effede67045b03cc74. This build differs from the packaged GNU cross build. The first CI runs found two real portability defects, now fixed: HTML and text fixtures were checked out with CRLF on Windows, and the Node comparison wrote cp1252 pipes.

## Not verified on a physical Windows PC

Keyboard delivery through WM_KEYDOWN and WM_CHAR, partial InvalidateRect presentation, focus after clicks and the events sample have only builder tests and the windows-latest CI run, which has no human at the keyboard. Check-Dexter.cmd exercises resize, scroll, minimize, restore and a demo click, not keyboard events. Fonts, DPI scaling and timing on the owner's PC remain unobserved. D07 native review and D08 measurements remain open.

## Known gaps

Regular expressions, getters and setters, private members, generators, async functions, modules, Symbol, Date and sparse arrays are absent. querySelector accepts #id only and window is undefined. Escape is reserved by the address bar. Damage is computed per row band, not per rectangle, and a reflow that shifts content repaints everything below it. Native Windows input checks come next, then broader selectors and form controls.
