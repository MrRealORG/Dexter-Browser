//! D06: display list and CPU raster frames.

use dexter_engine::{
    DisplayItem, Frame, Page, PaintError, PaintLimits, RenderError, RenderLimits, png,
};

const BASE: &str = "<style>body { margin: 0; font-size: 16px; line-height: 16px }</style>";

fn render(html: &str, w: u32, h: u32, scroll: i64) -> Frame {
    let mut p = Page::parse(html).unwrap();
    let mut f = Frame::new();
    p.render(w, h, scroll, &mut f).unwrap();
    f
}

fn hex(f: &Frame, x: u32, y: u32) -> String {
    let [r, g, b, a] = f.pixel(x, y).unwrap();
    assert_eq!(a, 255, "frames are opaque");
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[test]
fn r12_class_and_type_rules_paint_the_same_band() {
    let by_class = "<style>body{margin:0;padding:16px} .band{height:16px;background-color:#106a55}</style><div class=band></div>";
    let by_type = "<style>body{margin:0;padding:16px} div{height:16px;background-color:#106a55}</style><div class=band></div>";
    for html in [by_class, by_type] {
        let f = render(html, 240, 120, 0);
        for (x, y) in [(16, 16), (20, 20), (223, 31), (120, 24)] {
            assert_eq!(hex(&f, x, y), "#106a55", "inside at {x},{y}");
        }
        for (x, y) in [(15, 20), (224, 20), (20, 15), (20, 32), (4, 4)] {
            assert_eq!(hex(&f, x, y), "#ffffff", "outside at {x},{y}");
        }
    }
    assert!(render(by_class, 240, 120, 0) == render(by_type, 240, 120, 0));
}

#[test]
fn backgrounds_borders_alpha_and_canvas() {
    let html = format!(
        "{BASE}<div style='margin: 10px; height: 20px; border: 2px solid #0000ff; background-color: rgba(255, 0, 0, 0.5)'></div>"
    );
    let f = render(&html, 100, 60, 0);
    assert_eq!(hex(&f, 10, 10), "#0000ff", "border top-left");
    assert_eq!(hex(&f, 89, 33), "#0000ff", "border bottom-right");
    let a = 128u32;
    let g = ((255 * (255 - a) + 127) / 255) as u8;
    assert_eq!(
        hex(&f, 20, 20),
        format!("#ff{g:02x}{g:02x}"),
        "50% red over the white canvas"
    );
    assert_eq!(hex(&f, 9, 20), "#ffffff");
    assert_eq!(hex(&f, 50, 34), "#ffffff");
    // The body background fills the whole canvas (propagation).
    let f = render(
        "<style>body { background-color: #222222; margin: 0 } p { margin: 0 }</style><p>x</p>",
        50,
        100,
        0,
    );
    assert_eq!(hex(&f, 49, 99), "#222222");
    // Root background wins over body.
    let f = render(
        "<style>html { background-color: #333333 } body { background-color: #444444; margin: 10px; height: 10px }</style>",
        50,
        50,
        0,
    );
    assert_eq!(hex(&f, 0, 0), "#333333");
    assert_eq!(hex(&f, 15, 15), "#444444");
    assert_eq!(hex(&f, 15, 40), "#333333");
}

#[test]
fn overflow_clips_backgrounds_and_text() {
    let html = format!(
        "{BASE}<div style='height: 20px; overflow: hidden'><div style='height: 60px; background-color: #ff0000'>clipped text line one<br>two<br>three<br>four</div></div><p style='margin:0'>after</p>"
    );
    let f = render(&html, 200, 80, 0);
    assert_eq!(hex(&f, 100, 10), "#ff0000");
    assert_eq!(hex(&f, 100, 19), "#ff0000");
    // Below the clip only "after" text or white: never red.
    for y in 20..80 {
        for x in 0..200 {
            assert_ne!(hex(&f, x, y), "#ff0000", "red leaked at {x},{y}");
        }
    }
    // Without the clip the red box shows below 20px.
    let f = render(
        &html.replace("overflow: hidden", "overflow: visible"),
        200,
        80,
        0,
    );
    assert_eq!(hex(&f, 199, 50), "#ff0000");
}

#[test]
fn text_glyphs_bold_and_unknown_characters() {
    let ink = |f: &Frame| {
        (0..f.height())
            .flat_map(|y| (0..f.width()).map(move |x| (x, y)))
            .filter(|&(x, y)| f.pixel(x, y).unwrap() != [255, 255, 255, 255])
            .count()
    };
    let plain = render(&format!("{BASE}<p style='margin:0'>Hello</p>"), 100, 20, 0);
    let bold = render(
        &format!("{BASE}<p style='margin:0'><b>Hello</b></p>"),
        100,
        20,
        0,
    );
    assert!(ink(&bold) > ink(&plain), "faux bold adds ink");
    let other = render(&format!("{BASE}<p style='margin:0'>Hellp</p>"), 100, 20, 0);
    assert!(plain != other, "different text, different pixels");
    // A character without a bitmap is an outlined 5x7 box.
    let f = render(&format!("{BASE}<p style='margin:0'>پ</p>"), 20, 20, 0);
    assert_eq!(ink(&f), 20);
    // Baseline at 12.8 px: glyph rows 6..13 above it, columns 1..6 in the 8px cell.
    assert_eq!(hex(&f, 1, 6), "#000000");
    assert_eq!(hex(&f, 3, 9), "#ffffff");
    // Text colour.
    let f = render(
        &format!("{BASE}<p style='margin:0; color: #00aa00'>I</p>"),
        10,
        16,
        0,
    );
    assert!((0..16).any(|y| hex(&f, 3, y) == "#00aa00"));
}

#[test]
fn r11_r30_tall_article_never_allocates_a_page_bitmap() {
    // About 100,000 CSS px of text.
    let mut html = String::from(BASE);
    for i in 0..6250 {
        html.push_str(&format!(
            "<p style='margin:0'>Paragraph {i} of the tall article</p>"
        ));
    }
    let mut p = Page::parse(&html).unwrap();
    for (w, h) in [(1920u32, 1080u32), (800, 600), (240, 120)] {
        let l = p.layout(w, h).unwrap();
        let doc_px = l.document_height() / 64;
        assert!(doc_px >= 100_000, "{doc_px}");
        let max = l.max_scroll_y();
        let mut f = Frame::new();
        for scroll in [0i64, i64::from(max) / 2, i64::from(max)] {
            let s = p.render(w, h, scroll, &mut f).unwrap();
            let frame_bytes = w as usize * h as usize * 4;
            assert_eq!(f.pixels().len(), frame_bytes);
            assert_eq!(s.paint.surface_bytes, f.capacity_bytes());
            assert!(
                s.paint.surface_bytes <= frame_bytes + 64,
                "viewport-sized surface"
            );
            let page_bitmap = w as usize * doc_px as usize * 4;
            assert!(
                s.paint.surface_bytes * 50 < page_bitmap,
                "{} vs page {}",
                s.paint.surface_bytes,
                page_bitmap
            );
            assert!(
                s.paint.items_drawn < 200,
                "only visible items drawn: {}",
                s.paint.items_drawn
            );
            let other =
                s.memory.display_list + s.memory.layout + s.memory.box_tree + s.memory.styles;
            assert!(
                other < page_bitmap / 10,
                "stage memory {other} vs page bitmap {page_bitmap}"
            );
        }
        // The last line is visible at the bottom.
        let s = p.render(w, h, i64::from(max), &mut f).unwrap();
        assert_eq!(s.paint.scroll_y, max);
        let ink_near_bottom = (h.saturating_sub(20)..h)
            .any(|y| (0..w.min(300)).any(|x| f.pixel(x, y).unwrap() != [255, 255, 255, 255]));
        assert!(ink_near_bottom);
    }
}

#[test]
fn r13_impossible_surfaces_are_rejected_before_allocation() {
    let mut p = Page::parse(&format!("{BASE}<p>x</p>")).unwrap();
    let mut f = Frame::new();
    p.render(64, 32, 0, &mut f).unwrap();
    let good = f.clone();
    for (w, h) in [
        (0u32, 0u32),
        (0, 100),
        (100, 0),
        (16_385, 1),
        (1, 16_385),
        (5000, 5000),
        (u32::MAX, u32::MAX),
    ] {
        let e = p.render(w, h, 0, &mut f).unwrap_err();
        match e {
            RenderError::Paint(PaintError::EmptySurface { .. }) => assert!(w == 0 || h == 0),
            RenderError::Paint(PaintError::SurfaceTooLarge { bytes, .. }) => {
                assert_eq!(bytes, u128::from(w) * u128::from(h) * 4);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            f.capacity_bytes(),
            0,
            "nothing allocated, old pixels dropped"
        );
        assert_eq!((f.width(), f.height()), (0, 0));
    }
    p.render(64, 32, 0, &mut f).unwrap();
    assert!(f == good, "the next valid frame has no stale data");
    // Configurable byte limit.
    let doc = dexter_engine::parse("<p>x</p>").unwrap();
    let limits = RenderLimits {
        paint: PaintLimits {
            max_surface_bytes: 1000,
            ..PaintLimits::default()
        },
        ..RenderLimits::default()
    };
    let mut p = Page::with(doc, Box::new(dexter_engine::MonoMetrics), limits);
    assert!(p.render(15, 15, 0, &mut f).is_ok(), "900 bytes");
    assert!(matches!(
        p.render(16, 16, 0, &mut f),
        Err(RenderError::Paint(PaintError::SurfaceTooLarge {
            bytes: 1024,
            limit: 1000,
            ..
        }))
    ));
    // A frame much smaller than the previous one releases the old buffer.
    let mut p = Page::parse("<p>x</p>").unwrap();
    let mut f = Frame::new();
    p.render(1000, 1000, 0, &mut f).unwrap();
    p.render(10, 10, 0, &mut f).unwrap();
    assert!(f.capacity_bytes() <= 400 * 2);
}

#[test]
fn repeated_renders_are_identical_and_png_round_trips() {
    let html = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/article.html"),
    )
    .unwrap();
    let a = render(&html, 300, 200, 0);
    let b = render(&html, 300, 200, 0);
    assert!(a == b);
    assert_eq!(a.digest(), b.digest());
    let mut p = Page::parse(&html).unwrap();
    let mut f = Frame::new();
    let mut digests = Vec::new();
    for _ in 0..3 {
        p.render(300, 200, 0, &mut f).unwrap();
        digests.push(f.digest());
    }
    assert!(digests.iter().all(|d| *d == a.digest()));
    let png_bytes = a.to_png();
    let (w, h, px) = png::decode_stored_rgba(&png_bytes).unwrap();
    assert_eq!((w, h), (300, 200));
    assert_eq!(px, a.pixels());
    let ppm = a.to_ppm();
    assert!(ppm.starts_with(b"P6\n300 200\n255\n"));
    assert_eq!(ppm.len(), 15 + 300 * 200 * 3);
}

#[test]
fn changed_class_colour_and_content_change_the_frame() {
    let acc = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/acceptance/standards.html"),
    )
    .unwrap();
    let f = render(&acc.replace("#106a55", "#0000ff"), 240, 120, 0);
    assert_eq!(hex(&f, 20, 20), "#0000ff");
    // Without the class rule the type rule's red shows: the cascade trap.
    let trap = acc
        .replace(".band {", ".nomatch {")
        .replace("p { margin: 0; }", "p { margin: 0; } div { height: 16px; }");
    let f = render(&trap, 240, 120, 0);
    assert_eq!(hex(&f, 20, 20), "#ff0000");
    let base = render(&acc, 240, 120, 0);
    let changed = render(&acc.replace("seven eight", "seven nine"), 240, 120, 0);
    assert!(base != changed);
    // The first line is untouched, the second differs.
    for y in 32..48 {
        for x in 0..240 {
            assert_eq!(base.pixel(x, y), changed.pixel(x, y));
        }
    }
}

#[test]
fn display_list_order_backgrounds_before_text() {
    let mut p = Page::parse(&format!(
        "{BASE}<div style='background-color:#ff0000'>a<span style='background-color:#00ff00'>b</span></div>"
    ))
    .unwrap();
    let list = p.display_list(100, 50).unwrap();
    let kinds: Vec<&str> = list
        .items()
        .iter()
        .map(|i| match i {
            DisplayItem::Rect { .. } => "rect",
            DisplayItem::Text { .. } => "text",
            DisplayItem::PushClip(_) => "push",
            DisplayItem::PopClip => "pop",
        })
        .collect();
    assert_eq!(kinds, ["rect", "rect", "text", "text"]);
    assert_eq!(list.glyphs().len(), 2);
}
