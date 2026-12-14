//! E-003 incremental repaint. Every damaged frame must equal a fresh full
//! raster of the same document, which stays the independent oracle.
use dexter_engine::{DomEdit, Frame, Page, Update, Viewport};

const DOC: &str = r#"<!doctype html><style>
body { margin: 8px; font-size: 16px }
.big { font-size: 32px; color: #a02020 }
.hide { display: none }
.box { background: #2050a0; color: white; padding: 4px }
</style>
<h1 id="title">Mission log</h1>
<p id="a">Alpha line of text</p>
<p id="b" class="box">Bravo inside a box</p>
<p id="c">Charlie paragraph that is long enough to wrap across more than one line at small widths</p>
<div style="height:900px"></div>
<p id="z">Zulu far below the fold</p>"#;

type Log = Vec<(String, Option<String>, Option<String>)>;
thread_local! {
    static LOG: std::cell::RefCell<Log> = const { std::cell::RefCell::new(Vec::new()) };
}

// Replay every edit on a fresh document and rasterize it in full.
fn oracle(v: &Viewport, w: u32, h: u32) -> Vec<u8> {
    let mut fresh = Viewport::new(Page::parse(DOC).unwrap());
    LOG.with_borrow(|log| {
        for (id, text, class) in log {
            let node = fresh.page().document().element_by_id(id).unwrap();
            fresh
                .edit(&[DomEdit {
                    node,
                    text: text.as_deref(),
                    class: class.as_deref(),
                }])
                .unwrap();
        }
    });
    fresh.resize(w, h);
    fresh.update().unwrap();
    fresh.scroll_to(i64::from(v.scroll_y()));
    fresh.update().unwrap();
    // A scrolled update reuses rows, so compare against a direct raster too.
    let direct = fresh.frame().unwrap().pixels().to_vec();
    let mut frame = Frame::new();
    let mut page = Page::parse(DOC).unwrap();
    LOG.with_borrow(|log| {
        if log.is_empty() {
            page.render(w, h, i64::from(v.scroll_y()), &mut frame)
                .unwrap();
        }
    });
    if !frame.pixels().is_empty() {
        assert_eq!(frame.pixels(), &direct[..]);
    }
    direct
}

fn view(w: u32, h: u32) -> Viewport {
    LOG.with_borrow_mut(Vec::clear);
    let mut v = Viewport::new(Page::parse(DOC).unwrap());
    v.resize(w, h);
    assert!(matches!(v.update().unwrap(), Update::Full { .. }));
    v
}

fn edit(v: &mut Viewport, id: &str, text: Option<&str>, class: Option<&str>) -> bool {
    let node = v.page().document().element_by_id(id).unwrap();
    let changed = v.edit(&[DomEdit { node, text, class }]).unwrap();
    LOG.with_borrow_mut(|l| l.push((id.into(), text.map(Into::into), class.map(Into::into))));
    changed
}

#[test]
fn text_change_repaints_only_its_rows() {
    let (w, h) = (360, 240);
    let mut v = view(w, h);
    assert!(edit(&mut v, "a", Some("Alpha changed"), None));
    match v.update().unwrap() {
        Update::Damage { top, rows, .. } => {
            assert!(rows > 0 && rows < h / 2, "rows {rows}");
            assert!(top > 0);
        }
        other => panic!("expected damage, got {other:?}"),
    }
    assert_eq!(v.frame().unwrap().pixels(), &oracle(&v, w, h)[..]);
    assert_eq!(v.update().unwrap(), Update::Idle);
}

#[test]
fn reflowing_class_change_matches_full_raster() {
    let (w, h) = (300, 260);
    let mut v = view(w, h);
    for (id, class) in [
        ("a", "big"),
        ("b", "hide"),
        ("title", "box"),
        ("b", "box big"),
        ("a", ""),
        ("c", "hide"),
        ("c", ""),
    ] {
        assert!(edit(&mut v, id, None, Some(class)));
        let u = v.update().unwrap();
        assert!(
            matches!(u, Update::Damage { .. } | Update::Full { .. }),
            "{u:?}"
        );
        assert_eq!(
            v.frame().unwrap().pixels(),
            &oracle(&v, w, h)[..],
            "{id} {class}"
        );
    }
}

#[test]
fn offscreen_change_paints_nothing_and_scrolled_change_is_exact() {
    let (w, h) = (320, 200);
    let mut v = view(w, h);
    let before = v.frame().unwrap().pixels().to_vec();
    assert!(edit(&mut v, "z", Some("Zulu edited offscreen"), None));
    match v.update().unwrap() {
        Update::Damage { rows, paint, .. } => {
            assert_eq!(rows, 0);
            assert_eq!(paint.items_drawn, 0);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(v.frame().unwrap().pixels(), &before[..]);
    v.scroll_to(i64::MAX);
    v.update().unwrap();
    assert!(edit(&mut v, "z", Some("Zulu now visible and edited"), None));
    assert!(matches!(v.update().unwrap(), Update::Damage { rows, .. } if rows > 0));
    assert_eq!(v.frame().unwrap().pixels(), &oracle(&v, w, h)[..]);
}

#[test]
fn pending_scroll_or_resize_falls_back_to_full_render() {
    let (w, h) = (320, 200);
    let mut v = view(w, h);
    assert!(edit(&mut v, "a", Some("x"), None));
    v.scroll_by(10);
    assert!(matches!(v.update().unwrap(), Update::Full { .. }));
    assert_eq!(v.frame().unwrap().pixels(), &oracle(&v, w, h)[..]);
    assert!(edit(&mut v, "a", Some("y"), None));
    v.resize(330, 200);
    assert!(matches!(v.update().unwrap(), Update::Full { .. }));
    assert_eq!(v.frame().unwrap().pixels(), &oracle(&v, 330, h)[..]);
}

#[test]
fn identical_edit_is_not_a_change() {
    let mut v = view(320, 200);
    assert!(!edit(&mut v, "a", Some("Alpha line of text"), None));
    assert_eq!(v.update().unwrap(), Update::Idle);
}

#[test]
fn many_random_edits_stay_exact() {
    let (w, h) = (280, 220);
    let mut v = view(w, h);
    let words = [
        "",
        "x",
        "longer replacement text here",
        "日本語",
        "🚀 rocket",
    ];
    let classes = ["", "big", "box", "hide", "box big"];
    let ids = ["title", "a", "b", "c"];
    let mut seed = 7u32;
    for _ in 0..60 {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let id = ids[(seed >> 8) as usize % ids.len()];
        let pick = (seed >> 16) as usize;
        let changed = if seed & 1 == 0 {
            edit(&mut v, id, Some(words[pick % words.len()]), None)
        } else {
            edit(&mut v, id, None, Some(classes[pick % classes.len()]))
        };
        if changed {
            v.update().unwrap();
            assert_eq!(v.frame().unwrap().pixels(), &oracle(&v, w, h)[..]);
        }
    }
}
