# Dexter E-002 · Builder handoff

The owner confirmed E-001 on Windows. This revision is cross-compiled and needs independent Windows QA. Start with the packaged Check-Dexter.cmd and test Orbit kit, the older local samples and public HTTPS navigation. Keep remote scripts disabled. [Previous build](BUILD-E-001.md) · [Test log](evidence/E-002.log).

Changes include a Rust object heap with cycle tracing, array callbacks, object methods, explicit prototypes, for loops, classList, bounded promise reactions and microtasks. See crates/dexter-js/src/heap.rs and tests.rs. The reader promotes visible main content, preserves other links below it, removes empty menu entries and separates adjacent links. Reader tests use fixtures/reader-landmarks.html. No custom GitHub handling. No new runtime dependencies.

Linux x86-64 builder results include 277 default tests plus one separate loopback TLS test, 104 selected scripts matching Node 24.24.0 and both target Clippy checks. The 760 by 630 Linux Orbit kit run reset to identical pixels after 1,000 simulated clicks with 16,316 KiB child peak RSS. No native Windows measurements or live GitHub retest. The unsigned Windows x64 executable is 3,477,504 bytes with SHA-256 b7ce62bfb38772faa1aa52a735a68e8e3f6f1e89c2e01eb7a5419ea338bb5243.

    cargo fetch --locked
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --offline --locked -- -D warnings
    cargo test --workspace --release --offline --locked
    python3 tools/test_https.py
    python3 tools/compare_js.py
    cargo build --release --offline --locked -p dexter-window
    python3 tools/repeat_orbit.py target/release/dexter-window
    cargo build --profile desktop --offline --locked -p dexter-window --target x86_64-pc-windows-gnu

The comparison harness uses Node as a development reference only. The repetition harness requires Linux. The Git checkout downloads dependencies once with the fetch command above. The offline ZIP includes the vendor tree and Cargo configuration. After QA, prioritize more language compatibility tests, DOM events and incremental repaint. Preserve the local-only script boundary until isolation exists. Return updated source, portable build and regression evidence.
