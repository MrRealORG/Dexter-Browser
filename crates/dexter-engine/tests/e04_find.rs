//! E-004 find in page over painted text runs.
use dexter_engine::{LU_PER_PX, Page};

#[test]
fn finds_case_insensitive_matches_in_paint_order() {
    let mut page = Page::parse(
        "<h1>Dexter Find</h1><p>find me, FIND me again</p><p style='display:none'>find hidden</p><p>ﬁnd ligature stays literal</p>",
    )
    .unwrap();
    let list = page.display_list(400, 300).unwrap();
    let hits = list.find("find", 100);
    assert_eq!(hits.len(), 3, "hidden text is not painted");
    assert!(hits[0].y < hits[1].y, "heading first");
    assert_eq!(hits[1].y, hits[2].y, "same line");
    assert!(hits[1].x < hits[2].x);
    for r in &hits {
        assert!(r.w > 0 && r.h > 0);
        assert!(r.w / LU_PER_PX < 100);
    }
    assert!(list.find("", 10).is_empty());
    assert!(list.find("absent", 10).is_empty());
    assert_eq!(list.find("e", 2).len(), 2, "limit applies");
    assert_eq!(
        list.find("me again", 10).len(),
        1,
        "spaces inside a run match"
    );
}
