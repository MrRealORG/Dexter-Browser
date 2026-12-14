//! Cross-check the retained rendering path against an independent full frame.
use dexter_engine::{Frame, Page, Update, Viewport};

const LONG: &str = include_str!("../../../fixtures/acceptance/long.html");

#[test]
fn screen_stylesheets_are_selected_before_cascading() {
    for (attr, red) in [
        ("", true),
        ("type='text/css'", true),
        ("type='TEXT/CSS'", true),
        ("type='text/plain'", false),
        ("media='print'", false),
        ("media='screen'", true),
        ("media='only SCREEN'", true),
        ("media='not screen'", false),
        ("media='print, screen'", true),
        ("media='not print'", true),
        ("media='screen and (min-width: 90px)'", false),
        ("media='(foo, screen, bar)'", false),
        ("media='screen' type='text/plain'", false),
    ] {
        let mut p=Page::parse(&format!("<!doctype html><style>body{{background:blue}}</style><style {attr}>body{{background:red}}</style><body>Hi")).unwrap();
        let mut f = Frame::new();
        p.render(48, 24, 0, &mut f).unwrap();
        assert_eq!(
            f.pixel(0, 0),
            Some(if red {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }),
            "{attr}"
        );
        if attr.contains('(') {
            assert!(
                p.diagnostics()
                    .iter()
                    .any(|d| d.code == "css-unsupported-media")
            );
        }
    }
}

#[test]
fn scroll_and_resize_are_bit_exact() {
    let layered = format!(
        "<!doctype html><style>
        body{{margin:0;background:#ddebfe}}div{{overflow:hidden;height:34.5px;
        background:rgba(10,20,30,0.3);border:1px solid #abba33;margin:2.5px}}
        p{{font-size:24px;color:rgba(70,20,40,0.5);margin:0;line-height:26px}}
        span{{font-size:3px}}</style>{}",
        "<div><p>Test 7<span>small</span> <b>ABC</b><br>clipped</p></div>".repeat(32)
    );
    for src in [LONG, layered.as_str()] {
        let mut v = Viewport::new(Page::parse(src).unwrap());
        let mut reference = Page::parse(src).unwrap();
        let mut f = Frame::new();
        let mut seed = 23_u32;
        for (w, h) in [(247, 120), (248, 120), (31, 11), (60, 1), (247, 120)] {
            v.resize(w, h);
            for i in 0..95 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let y = match i {
                    0 => 0,
                    1 => 1,
                    2 => i64::from(h),
                    3 => i64::MAX,
                    4 => i64::MIN,
                    _ => i64::from(v.scroll_y()) + i64::from(seed % 111) - 38,
                };
                v.scroll_to(y);
                v.update().unwrap();
                let full = reference.render(w, h, y, &mut f).unwrap();
                assert_eq!(v.scroll_y(), full.paint.scroll_y);
                assert_eq!(v.frame(), Some(&f), "{w}x{h} requested {y}, step {i}");
                assert!(!v.needs_update());
            }
        }
        assert_eq!(v.page().layout_count(), 5);
    }
}

#[test]
fn coalescing_idle_and_scroll_limits() {
    let mut v = Viewport::new(Page::parse(LONG).unwrap());
    assert_eq!(v.update().unwrap(), Update::Suspended);
    for w in 1..=240 {
        v.resize(w, 120);
    }
    assert!(v.needs_update());
    assert!(matches!(
        v.update().unwrap(),
        Update::Full { relayout: true, .. }
    ));
    let ptr = v.frame().unwrap().pixels().as_ptr();
    for _ in 0..1000 {
        assert_eq!(v.update().unwrap(), Update::Idle);
    }
    v.scroll_by(-10);
    v.scroll_by(6);
    v.scroll_by(8);
    assert!(matches!(
        v.update().unwrap(),
        Update::Scroll {
            from: 0,
            rows: 14,
            ..
        }
    ));
    assert_eq!(v.frame().unwrap().pixels().as_ptr(), ptr);
    v.scroll_to(i64::MAX);
    assert!(matches!(
        v.update().unwrap(),
        Update::Full {
            relayout: false,
            ..
        }
    ));
    let end = v.scroll_y();
    v.scroll_by(1);
    assert_eq!(v.update().unwrap(), Update::Idle);
    v.scroll_by(-3);
    assert!(matches!(
        v.update().unwrap(),
        Update::Scroll { rows: 3, .. }
    ));
    assert_eq!(v.scroll_y(), end - 3);
    assert_eq!(v.page().layout_count(), 1);
}

#[test]
fn minimize_restore_refusal_and_navigation() {
    let mut v = Viewport::new(Page::parse(LONG).unwrap());
    v.resize(240, 120);
    v.scroll_to(40);
    v.update().unwrap();
    let digest = v.frame().unwrap().digest();
    v.resize(0, 120);
    assert_eq!(v.update().unwrap(), Update::Suspended);
    assert!(v.frame().is_none());
    v.resize(240, 120);
    assert!(matches!(
        v.update().unwrap(),
        Update::Full {
            relayout: false,
            ..
        }
    ));
    assert_eq!(v.frame().unwrap().digest(), digest);
    v.resize(u32::MAX, u32::MAX);
    assert!(v.update().is_err());
    assert!(!v.needs_update() && v.frame().is_none());
    v.resize(240, 120);
    v.update().unwrap();
    assert_eq!(v.frame().unwrap().digest(), digest);
    v.replace(Page::parse("<style>body{background:#125df3}</style>").unwrap());
    assert!(v.frame().is_none());
    v.update().unwrap();
    assert_eq!(v.scroll_y(), 0);
    assert_eq!(v.frame().unwrap().pixel(0, 0), Some([18, 93, 243, 255]));
}

#[test]
fn bgra_conversion_preserves_row_padding_and_rejects_short_buffers() {
    let mut v=Viewport::new(Page::parse("<style>body{margin:0;background:#abcdef}div{height:1px;background:#112233}</style><div></div>").unwrap());
    v.resize(2, 2);
    v.update().unwrap();
    let mut dst = [7; 24];
    let f = v.frame().unwrap();
    assert!(!f.copy_bgra(&mut dst, 7));
    assert!(!f.copy_bgra(&mut dst, usize::MAX));
    assert!(!f.copy_bgra(&mut dst[..23], 12));
    assert_eq!(dst, [7; 24]);
    assert!(f.copy_bgra(&mut dst, 12));
    assert_eq!(&dst[..4], &[51, 34, 17, 255]);
    assert_eq!(&dst[8..12], &[7; 4]);
    assert_eq!(&dst[12..16], &[239, 205, 171, 255]);
}

#[test]
fn high_resolution_wheel_and_keyboard() {
    let mut v = Viewport::new(Page::parse(LONG).unwrap());
    v.resize(240, 120);
    v.update().unwrap();
    v.wheel(-1, 40);
    assert!(!v.needs_update());
    for _ in 1..120 {
        v.wheel(-1, 40);
    }
    v.update().unwrap();
    assert_eq!(v.scroll_y(), 40);
    v.page_step(true, 16);
    v.update().unwrap();
    assert_eq!(v.scroll_y(), 144);
    v.page_step(false, 16);
    v.wheel(120, 40);
    v.update().unwrap();
    assert_eq!(v.scroll_y(), 0);
    v.wheel(i32::MIN, u32::MAX);
    v.update().unwrap();
    assert_eq!(
        v.scroll_y(),
        v.page().current_layout().unwrap().max_scroll_y()
    );
}

#[test]
fn nonbreaking_space_advances_without_ink() {
    let render = |space: &str| {
        let mut page = Page::parse(&format!(
            "<!doctype html><style>body{{margin:0}}</style>A{space}B"
        ))
        .unwrap();
        let mut frame = Frame::new();
        page.render(80, 32, 0, &mut frame).unwrap();
        frame
    };
    assert_eq!(render("&nbsp;"), render(" "));
    assert_ne!(render("&nbsp;"), render(""));
}
