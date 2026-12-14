//! Replay a fixed input sequence. Report medians for warm rendering only.
//! Compare the outputs outside the timed region. No window or GPU required.
use dexter_engine::{Frame, Page, Update, Viewport};
use std::time::Instant;

fn median(samples: &mut [u128]) -> u128 {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = format!(
        "<!doctype html><style>body{{margin:0;background:#fff}}p{{font-size:16px;line-height:20px;margin:0}}</style>{}",
        (0..10000)
            .map(|i| format!("<p>Line {i} - the quick brown fox jumps over the lazy dog.</p>"))
            .collect::<String>()
    );
    let mut view = Viewport::new(Page::parse(&source)?);
    let mut page = Page::parse(&source)?;
    let mut full = Frame::new();
    let (w, h) = (1024, 640);
    view.resize(w, h);
    view.update()?;
    page.render(w, h, 0, &mut full)?;
    let mut accumulated = 0;
    let mut fast = Vec::new();
    let mut reference = Vec::new();
    for i in 0..120 {
        let delta = if i < 60 { 13 } else { -13 };
        accumulated += delta;
        // Alternate ordering to reduce bias from the previous render.
        let mut draw_full = || -> Result<(), dexter_engine::RenderError> {
            let start = Instant::now();
            page.render(w, h, accumulated, &mut full)?;
            reference.push(start.elapsed().as_nanos());
            Ok(())
        };
        if i % 2 == 0 {
            draw_full()?;
        }
        let start = Instant::now();
        view.scroll_by(delta);
        let change = view.update()?;
        fast.push(start.elapsed().as_nanos());
        if i % 2 != 0 {
            draw_full()?;
        }
        assert!(matches!(change, Update::Scroll { rows: 13, .. }));
        assert_eq!(view.frame(), Some(&full));
    }
    assert_eq!(view.page().layout_count(), 1);
    assert_eq!(view.update()?, Update::Idle);
    println!("120/120 exact frames, 1024x640, 10000 paragraphs, 13 px steps, 1 layout per path");
    println!(
        "median full {} ns, retained {} ns",
        median(&mut reference),
        median(&mut fast)
    );
    Ok(())
}
