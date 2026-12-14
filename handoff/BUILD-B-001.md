# Dexter-B-001-Core · Builder evidence

15 December 2026. Base Dexter-B-001-WIP.zip, SHA-256 f93c7333f662d8659dd323f95c9c52afafd3b7accdf289f5a0b79790178d396b. This is a separate source snapshot for review. The original WIP is unchanged. No repository publication. Previous parser review passed on Linux. This delivery requires its own independent review.

## Changes

- QA-B-WIP-01. Embedded sheets now check type and screen applicability before entering the cascade. Regression checks cover print, text/plain, positive cases, simple negation, alternatives and unsupported conditions. Full media queries remain deferred.
- QA-B-WIP-02. Formatting corrected in layout, paint and robustness tests. Updated board and contribution notes.
- Desktop integration. Added src/viewport.rs, tests/viewport.rs and examples/scroll.rs under crates/dexter-engine. Viewport manages event coalescing, scroll and page commands, high-resolution wheel input, minimization, page replacement, error recovery and copying into a checked BGRA surface.
- Paint. Overlapping scroll moves retained pixels and repaints only uncovered rows. It skips distant operation groups without crossing clip boundaries. Full raster remains available through Page::render. Fixed ink bounds for small glyphs and whitespace artifacts found on fixtures/reader.html.
- Dependencies and safety. No new crates, network access, build scripts or unsafe code. No native host yet. Read [the integration guide](WINDOWS.md).

## Reproduction

Linux x86-64, rustc 1.100.1, Cargo offline, default CPU bitmap font. Run in the extracted project root. Stable Rust with a linker, Clippy and rustfmt is required.

    cargo fmt --all -- --check
    cargo clippy --offline --locked --all-targets --workspace -- -D warnings
    cargo doc --workspace --offline --locked --no-deps
    cargo build --release --examples --offline --locked
    cargo test --workspace --release --offline --locked
    cargo test --workspace --offline --locked
    cargo run --offline --locked --release --example scroll
    cargo run --offline --locked --release --example render -- --width 760 --height 630 --out reader.png fixtures/reader.html

All commands passed. Rustdoc also passed with warnings denied. Both test profiles ran 228 checks each including doctests, no failures or ignored tests. A fresh build passed the release suite. The viewport comparison covers 950 deterministic positions across two documents and five size sequences, including tiny viewports, fractional edges, alpha and clipping. The reused QA scripts checked 2,231 names in text and attributes, the previous parser repros, screen styles, PNG pixels, resize, scroll and allocation limits. Tests run by this builder do not count as independent sign-off.

Optional QA replay after the release examples build, using the default Cargo target directory and Python 3.12 with Pillow. Copy the two scripts in handoff/evidence to a temporary directory. Run them from the project root by absolute path. The probes write local files alongside the script. The scripts use Linux binary names.

## Scrolling comparison

Five runs of the release scroll example. Each uses two already laid-out pages, 10,000 paragraphs, 1024 × 640 pixels, 60 steps down and 60 back up at 13 pixels each. Order alternates. Each frame is compared byte for byte outside the timed region. All 600 comparisons passed. Times below are medians within each run, in nanoseconds.

| Run | Full repaint | Retained |
| --- | ---: | ---: |
| 1 | 672584 | 60499 |
| 2 | 648439 | 59298 |
| 3 | 678393 | 60009 |
| 4 | 699554 | 60870 |
| 5 | 720996 | 60650 |

Median of the five medians was 678393 ns full and 60499 ns retained, approximately 11.2 times faster on this workload. Both paths use the current build. This excludes parsing, first layout, color conversion, native presentation and GPU work. It does not predict total browsing speed on a physical target PC. Test logs and scripts are under handoff/evidence.

## Outstanding checks

No Windows, target PC, GPU, WPT campaign, minimum compiler or live website run was performed for this revision. The scope remains local HTML with a CSS subset and a bitmap test font. Non-ASCII glyph coverage and real shaping are still open. No JavaScript runtime, networking, sandbox or native window. Next step is independent review followed by the Windows adapter.
