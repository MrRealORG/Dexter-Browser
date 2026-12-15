# Dexter E-004 · Builder handoff

E-004 adds privacy by default, find in page and session history to the E-003 build. It is cross-compiled and needs independent Windows QA. Start with the packaged Check-Dexter.cmd, then Ctrl+F on samples/article.html, Back and Forward across two HTTPS pages, and F12 counters after following a search result link. Keep remote scripts disabled. [Previous build](BUILD-E-003.md) · [Test log](evidence/E-004.log).

## Changes

- **Privacy by default.** crates/dexter-window/src/privacy.rs runs before every network request and on every redirect hop. Known redirect wrappers (Google /url, Facebook l.php, Reddit out links, YouTube /redirect, LinkedIn and Tumblr redirects) are unwrapped to their HTTPS destination, so the wrapper host never sees the click. 44 tracking query parameters and prefixes (utm_, fbclid, gclid, mc_eid and similar) are stripped while other parameters keep their order. 71 tracker and advertising hosts and paths are refused outright, including when a redirect points at one. Links in reader pages are cleaned the same way. The rules are compiled in: no list download, no telemetry, no per-user state. F12 shows session counters for unwrapped redirects, stripped parameters and blocked requests.
- **Find in page.** crates/dexter-window/src/find.rs searches the painted text runs of the current layout, case-insensitively, in paint order. Highlights are drawn over the presented pixels only, so the document, layout and engine frame are never changed and find works in the reader and in local pages with or without scripts. Ctrl+F puts `find: ` in the address field; Enter searches and scrolls to the first match, F3 and Shift+F3 step through matches, Esc clears. The CLI takes `--find TEXT` for headless checks. Page::current_display_list exposes the last display list without a new layout. tests/e04_find.rs covers match order and case.
- **History.** crates/dexter-window/src/history.rs keeps an in-memory back and forward stack for HTTPS navigation, at most 32 entries each way, cleared when a local document opens. The toolbar gains a Forward button; Alt+Left and Alt+Right go back and forward.
- **Benchmark.** tools/bench.py runs the release CLI on each local sample seven times and prints median process start to written frame and peak RSS. Builder numbers only, not a comparison with another browser.

No new runtime dependencies. Vendor tree and Cargo.lock unchanged. Remote scripts stay disabled and the HTTPS reader still has no script entry point.

## Results

Linux aarch64 builder (rustc 1.100.1, Node 22.23.5): 310 default tests pass (E-003: 297) with the loopback TLS test passing separately through tools/test_https.py, 311 of 311 compared scripts match Node, and host and Windows target Clippy checks pass. Orbit kit child peak RSS 15,416 KiB (E-003: 15,740 KiB). tools/bench.py: median 13.0 to 14.1 ms from process start to written frame on the static samples, 16.0 ms for the scripted Orbit demo, 10.7 to 12.6 MiB peak RSS per page. The unsigned Windows x64 GNU executable is 3,898,880 bytes with SHA-256 968b46f7bf8cb8f76cfc5720955502b0390e6d03ce41732af36aea613918a7ae.

    cargo fetch --locked
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --offline --locked -- -D warnings
    cargo clippy --workspace --all-targets --offline --locked --target x86_64-pc-windows-gnu -- -D warnings
    cargo test --workspace --release --offline --locked
    python3 tools/test_https.py
    python3 tools/compare_js.py
    cargo build --release --offline --locked -p dexter-window
    python3 tools/repeat_orbit.py target/release/dexter-window
    python3 tools/bench.py target/release/dexter-window
    cargo build --profile desktop --offline --locked -p dexter-window --target x86_64-pc-windows-gnu

## Native Windows CI

GitHub Actions run 49422033019 (pull request #2, windows-latest, MSVC) at commit a2013e0 passed every step: format, Clippy, release tests, Node comparison, the portable desktop build and the window self-test. Push run 49421591084 at 175e1f6 also passed. Squash-merged to main as 93a6621.

## Not verified on a physical Windows PC

Ctrl+F, F3, Esc and Alt+Left/Right delivery, highlight presentation, Forward button layout and the F12 counters have builder tests and the windows-latest CI self-test only. Real-world redirect wrappers change over time; the unwrapping rules were checked against unit cases, not live sites.

## Known gaps

Regular expressions, getters and setters, generators, async functions, modules, Symbol, Date and sparse arrays are absent. querySelector accepts #id only. Find matches within one text run, so a phrase split across inline elements is not found. History is per window and in memory; there are no tabs. Tracker rules are a fixed compiled list without updates.
