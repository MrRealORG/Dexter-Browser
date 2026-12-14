//! D01 / R01: headless offline smoke test.
//!
//! Needs no display, GPU, font, network or file access. Run it with
//! `cargo test --offline --locked -p dexter-engine --test d01_smoke`.

use dexter_engine::{QuirksMode, VERSION, parse};

const PAGE: &str = "<!doctype html><title>Dexter</title><p class=intro>Hello, <b>engine</b>.</p>";

const EXPECTED_DUMP: &str = "\
#document
| <!DOCTYPE html>
| <html>
|   <head>
|     <title>
|       \"Dexter\"
|   <body>
|     <p>
|       class=\"intro\"
|       \"Hello, \"
|       <b>
|         \"engine\"
|       \".\"
";

#[test]
fn r01_headless_offline_smoke() {
    assert!(!VERSION.is_empty());
    let doc = parse(PAGE).expect("small page is accepted");
    assert_eq!(doc.mode(), QuirksMode::NoQuirks);
    assert_eq!(doc.debug_dump(), EXPECTED_DUMP);
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    let body = doc.body().expect("body exists");
    assert_eq!(doc.visible_text(body), "Hello, engine.");
}

#[test]
fn r01_smoke_result_is_repeatable_within_one_process() {
    let first = parse(PAGE).expect("accepted").debug_dump();
    for _ in 0..10 {
        assert_eq!(parse(PAGE).expect("accepted").debug_dump(), first);
    }
}
