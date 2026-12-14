//! D05 / D06: the acceptance page against `fixtures/acceptance/expected.txt`.
//!
//! The expectations are read from the hand-written file (never computed by
//! the engine) and compared with layout and paint output at 240, 128, 247
//! and 248 CSS px, including the one-pixel wrap change, resize sequences
//! and the long page's scroll range.

use std::collections::BTreeMap;
use std::path::PathBuf;

use dexter_engine::{Frame, LU_PER_PX, Page};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

type Expected = BTreeMap<String, Vec<(String, String)>>;

/// Same format rules as `d02_fixtures.rs` (kept separate on purpose so each
/// test file stands alone).
fn expected() -> Expected {
    let mut out: Expected = BTreeMap::new();
    let mut section = None::<String>;
    for line in read("fixtures/acceptance/expected.txt").lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            out.insert(name.to_string(), Vec::new());
            section = Some(name.to_string());
            continue;
        }
        let (k, v) = line.split_once(": ").expect("key: value");
        out.get_mut(section.as_ref().expect("section"))
            .expect("section")
            .push((k.to_string(), v.to_string()));
    }
    out
}

fn get<'a>(e: &'a Expected, sec: &str, key: &str) -> &'a str {
    e[sec]
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
        .unwrap_or_else(|| panic!("[{sec}] {key}"))
}

fn nums(s: &str) -> Vec<i32> {
    s.split(',').map(|x| x.trim().parse().unwrap()).collect()
}

fn page(rel: &str) -> Page {
    Page::parse(&read(rel)).expect("parse")
}

fn lines(p: &mut Page, w: u32, h: u32) -> Vec<String> {
    p.layout(w, h)
        .unwrap()
        .line_infos()
        .into_iter()
        .map(|l| l.text)
        .collect()
}

fn frame(p: &mut Page, w: u32, h: u32, scroll: i64) -> Frame {
    let mut f = Frame::new();
    p.render(w, h, scroll, &mut f).expect("render");
    f
}

fn hex(c: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

#[test]
fn viewports_240_and_128_match_expected() {
    let e = expected();
    for (sec, w, h) in [
        ("viewport 240x120", 240u32, 120u32),
        ("viewport 128x120", 128, 120),
    ] {
        let mut p = page("fixtures/acceptance/standards.html");
        let infos = p.layout(w, h).unwrap().line_infos();
        let want: Vec<&str> = get(&e, sec, "lines").split(" / ").collect();
        let got: Vec<&str> = infos.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(got, want, "{sec} lines");
        let tops: Vec<i32> = infos.iter().map(|i| i.top_px as i32).collect();
        assert_eq!(tops, nums(get(&e, sec, "line_tops")), "{sec} line tops");
        // Band rectangle (the div with class "band").
        let doc = p.document();
        let div = doc.elements_by_name("div")[0];
        assert_eq!(
            doc.node(div).attr("class"),
            Some(get(&e, "document", "band_class"))
        );
        let para = doc.elements_by_name("p")[0];
        let l = p.current_layout().unwrap();
        let b = l.box_of(div).expect("band box");
        let (x0, y0, x1, y1) = b.border_box.to_px();
        assert_eq!(
            vec![x0, y0, x1, y1],
            nums(get(&e, sec, "band_rect")),
            "{sec} band"
        );
        let pb = l.box_of(para).unwrap();
        assert_eq!(
            pb.border_box.h / LU_PER_PX,
            get(&e, sec, "paragraph_height").parse::<i32>().unwrap()
        );
        assert_eq!(
            pb.content_box().w / LU_PER_PX,
            get(&e, sec, "content_width").parse::<i32>().unwrap()
        );
        assert!(infos.iter().all(|i| i.height_px == 16.0));
    }
}

#[test]
fn one_pixel_change_247_248_247() {
    let e = expected();
    let mut p = page("fixtures/acceptance/standards.html");
    let w247: Vec<String> = lines(&mut p, 247, 120);
    let f247 = frame(&mut p, 247, 120, 0);
    assert_eq!(w247.join(" / "), get(&e, "width 247", "lines"));
    let para = p.document().elements_by_name("p")[0];
    let l = p.layout(247, 120).unwrap();
    let pc = l.box_of(para).unwrap();
    assert_eq!(pc.content_box().w / LU_PER_PX, 215);
    let w248 = lines(&mut p, 248, 120);
    assert_eq!(w248.join(" / "), get(&e, "width 248", "lines"));
    // The first six words are exactly 216 px wide and fill the line.
    let l = p.layout(248, 120).unwrap();
    assert_eq!(l.lines()[0].content_width, 216 * LU_PER_PX);
    assert_eq!(l.lines()[0].rect.w, 216 * LU_PER_PX);
    let _ = frame(&mut p, 248, 120, 0);
    let again = lines(&mut p, 247, 120);
    let f247b = frame(&mut p, 247, 120, 0);
    assert_eq!(again, w247, "restored 247 lines");
    assert!(f247 == f247b, "restored 247 frame is byte-identical");
    // A fresh page at 247 agrees too.
    let mut fresh = page("fixtures/acceptance/standards.html");
    assert_eq!(lines(&mut fresh, 247, 120), w247);
    assert!(frame(&mut fresh, 247, 120, 0) == f247);
}

#[test]
fn pixels_and_repeat_sequence() {
    let e = expected();
    let mut p = page("fixtures/acceptance/standards.html");
    let first = frame(&mut p, 240, 120, 0);
    for (_, v) in e["pixels 240x120"].iter().filter(|(k, _)| k == "sample") {
        let parts: Vec<&str> = v.split(' ').collect();
        let xy = nums(parts[0]);
        let px = first.pixel(xy[0] as u32, xy[1] as u32).unwrap();
        assert_eq!(hex(px), parts[1], "sample {v}");
        assert_eq!(px[3], 255, "opaque");
    }
    // 240, 128, 240: the last frame equals the first.
    let _narrow = frame(&mut p, 128, 120, 0);
    let last = frame(&mut p, 240, 120, 0);
    assert!(first == last);
    assert_eq!(p.layout_count(), 3);
}

#[test]
fn text_inherits_color_and_every_line_has_ink() {
    let e = expected();
    let ink = get(&e, "document", "text_color");
    for w in [240u32, 128, 247, 248] {
        let mut p = page("fixtures/acceptance/standards.html");
        let f = frame(&mut p, w, 120, 0);
        let l = p.current_layout().unwrap();
        for line in l.lines() {
            let (x0, y0, x1, y1) = line.rect.to_px();
            let mut count = 0;
            for y in y0..y1 {
                for x in x0..x1 {
                    let c = f.pixel(x as u32, y as u32).unwrap();
                    if hex(c) != "#ffffff" {
                        assert_eq!(hex(c), ink, "only text colour inside line boxes");
                        count += 1;
                    }
                }
            }
            assert!(count > 50, "line at {y0} has {count} ink pixels");
        }
        // No ink outside the band and line boxes.
        let text_bottom = l.lines().last().unwrap().rect.to_px().3;
        for y in (text_bottom as u32)..120 {
            for x in 0..w {
                assert_eq!(hex(f.pixel(x, y).unwrap()), "#ffffff");
            }
        }
        for y in 0..16u32 {
            assert_eq!(hex(f.pixel(10, y).unwrap()), "#ffffff");
        }
    }
}

#[test]
fn long_page_scroll_range_matches_derived_values() {
    let e = expected();
    for (sec, w) in [
        ("long 240x120 derived", 240u32),
        ("long 128x120 derived", 128),
    ] {
        let mut p = page("fixtures/acceptance/long.html");
        let l = p.layout(w, 120).unwrap();
        let dh: i32 = get(&e, sec, "document_height").parse().unwrap();
        assert_eq!(l.document_height(), dh * LU_PER_PX, "{sec}");
        let max: u32 = get(&e, sec, "max_scroll").parse().unwrap();
        assert_eq!(l.max_scroll_y(), max);
        let marker_top: f64 = get(&e, sec, "marker_line_top").parse().unwrap();
        let infos = l.line_infos();
        let last = infos.last().unwrap();
        assert_eq!(last.text, get(&e, "long", "last_paragraph_text"));
        assert_eq!(last.top_px, marker_top);
        assert_eq!(p.document().elements_by_name("p").len(), 41);
        // Clamping.
        let l = p.current_layout().unwrap();
        assert_eq!(l.clamp_scroll_y(-500), 0);
        assert_eq!(l.clamp_scroll_y(1_000_000), max);
        // Marker offscreen at the top, visible at the bottom.
        let top = frame(&mut p, w, 120, 0);
        let bottom = frame(&mut p, w, 120, i64::from(max));
        let over = frame(&mut p, w, 120, i64::from(max) + 10_000);
        let under = frame(&mut p, w, 120, -10_000);
        assert!(bottom == over, "scrolling past the end clamps");
        assert!(top == under, "scrolling before the start clamps");
        let marker_y = (marker_top as i64 - i64::from(max)) as u32;
        let ink_rows = |f: &Frame, y0: u32| {
            (y0..y0 + 16)
                .any(|y| (16..120u32).any(|x| x < w && hex(f.pixel(x, y).unwrap()) == "#142332"))
        };
        assert!(
            ink_rows(&bottom, marker_y),
            "End of page visible at max scroll"
        );
        // At max scroll the last line box is "End of page" and the frame
        // below it shows only the bottom padding.
        for y in marker_y + 16..120 {
            assert_eq!(hex(bottom.pixel(20, y).unwrap()), "#ffffff");
        }
        // Scrolling back restores the first frame.
        let back = frame(&mut p, w, 120, 0);
        assert!(back == top);
        assert_eq!(p.layout_count(), 1, "scrolling never re-runs layout");
    }
}

#[test]
fn no_doctype_variant_lays_out_like_standards_with_a_diagnostic() {
    let mut a = page("fixtures/acceptance/standards.html");
    let mut b = page("fixtures/acceptance/no-doctype.html");
    for w in [240u32, 128, 247, 248] {
        assert_eq!(lines(&mut a, w, 120), lines(&mut b, w, 120));
        assert!(frame(&mut a, w, 120, 0) == frame(&mut b, w, 120, 0));
    }
    assert!(
        b.diagnostics()
            .iter()
            .any(|d| d.code == "quirks-mode-layout-unsupported")
    );
}
