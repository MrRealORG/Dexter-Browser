//! Document lifetime (memory study workload for D01-D03, related to R25).
//!
//! The parser is synchronous and creates no background jobs, so R25's "queued
//! work" cannot exist; this test checks the part that does apply: parsing and
//! dropping documents leaves no live document behind.
//!
//! This file holds a single test so the process-wide counter is not disturbed
//! by other tests running in parallel.

use dexter_engine::{live_documents, parse};

fn page(nodes: usize) -> String {
    // each <p>x</p> adds an element and a text node
    "<p>x</p>".repeat(nodes / 2)
}

#[test]
fn parse_and_drop_100_documents_of_1000_then_10000_nodes() {
    let baseline = live_documents();
    for size in [1_000usize, 10_000] {
        let src = page(size);
        let mut keep = Vec::new();
        for i in 0..100 {
            let doc = parse(&src).expect("accepted");
            assert!(doc.node_count() >= size);
            if i % 10 == 0 {
                keep.push(doc); // retained owners
            }
        }
        assert_eq!(live_documents(), baseline + keep.len());
        drop(keep);
        assert_eq!(live_documents(), baseline, "no document outlives its owner");
    }
    // a refused parse creates no document
    let mut o = dexter_engine::ParseOptions::default();
    o.limits.max_input_bytes = 4;
    assert!(dexter_engine::parse_with("<p>too big</p>", &o).is_err());
    assert_eq!(live_documents(), baseline);
}
