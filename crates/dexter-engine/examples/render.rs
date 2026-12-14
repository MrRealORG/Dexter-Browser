//! Render any local HTML file headlessly (D04–D06).
//!
//! ```text
//! cargo run --offline --locked -p dexter-engine --example render -- [OPTIONS] <FILE|->
//! ```
//!
//! Options:
//!
//! * `--width N`, `--height N`  viewport in CSS px (default 800 x 600; device scale 1)
//! * `--scroll N` or `--scroll max`  vertical scroll offset, clamped to the page
//! * `--out FILE`               write the frame as PNG (`.png`) or binary PPM (any other name)
//! * `--lines`                  print every line box: top, height, left, width and text
//! * `--boxes`                  print every block box (border box in CSS px)
//! * `--styles`                 print selected computed values per element
//! * `--sample X,Y`             print the frame pixel at (X, Y); may repeat
//! * `--digest`                 print the frame's FNV-1a digest
//! * `--resize-check W`         render at --width, then W, then --width again
//!   and report whether lines and frames are identical
//! * `--stats`                  print allocation sizes per stage and peak RSS
//! * `--diagnostics`            print all diagnostics (parse, style, layout)
//! * `--max-surface-bytes N`    paint limit (default 67108864)
//! * `--`                       end of options
//!
//! The frame is only painted when an option needs pixels (`--out`,
//! `--sample`, `--digest`, `--resize-check`, `--stats`). Exit status: 0
//! rendered, 1 refused by a limit (input size, viewport, surface), 2 usage
//! or I/O error.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use dexter_engine::{
    Frame, LoadError, MemoryStats, Page, ParseOptions, RenderError, RenderLimits, escape_debug,
};

const USAGE: &str = "usage: render [--width N] [--height N] [--scroll N|max] [--out FILE]\n\
\x20             [--lines] [--boxes] [--styles] [--sample X,Y]... [--digest]\n\
\x20             [--resize-check W] [--stats] [--diagnostics]\n\
\x20             [--max-surface-bytes N] [--] <FILE|->";

#[derive(Debug, PartialEq, Eq)]
enum Scroll {
    Px(i64),
    Max,
}

#[derive(Debug, PartialEq, Eq)]
struct Config {
    width: u64,
    height: u64,
    scroll: Scroll,
    out: Option<String>,
    lines: bool,
    boxes: bool,
    styles: bool,
    samples: Vec<(u32, u32)>,
    digest: bool,
    resize_check: Option<u64>,
    stats: bool,
    diagnostics: bool,
    max_surface_bytes: Option<usize>,
    input: String,
}

#[derive(Debug, PartialEq, Eq)]
enum ArgsError {
    Help,
    Usage(String),
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Config, ArgsError> {
    let mut c = Config {
        width: 800,
        height: 600,
        scroll: Scroll::Px(0),
        out: None,
        lines: false,
        boxes: false,
        styles: false,
        samples: Vec::new(),
        digest: false,
        resize_check: None,
        stats: false,
        diagnostics: false,
        max_surface_bytes: None,
        input: String::new(),
    };
    let mut input = None;
    let mut done = false;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if done || (!a.starts_with("--") && a != "-h") {
            if input.replace(a).is_some() {
                return Err(ArgsError::Usage("only one input file is accepted".into()));
            }
            continue;
        }
        let mut value = |name: &str| {
            it.next()
                .ok_or_else(|| ArgsError::Usage(format!("{name} expects a value")))
        };
        let dim = |name: &str, v: String| -> Result<u64, ArgsError> {
            if v.starts_with('-') {
                return Err(ArgsError::Usage(format!(
                    "{name} must not be negative, got {v:?} (impossible dimension)"
                )));
            }
            v.parse::<u64>().map_err(|_| {
                ArgsError::Usage(format!("{name} expects a non-negative integer, got {v:?}"))
            })
        };
        match a.as_str() {
            "--" => done = true,
            "--width" => c.width = dim("--width", value("--width")?)?,
            "--height" => c.height = dim("--height", value("--height")?)?,
            "--scroll" => {
                let v = value("--scroll")?;
                c.scroll = if v == "max" {
                    Scroll::Max
                } else {
                    Scroll::Px(v.parse::<i64>().map_err(|_| {
                        ArgsError::Usage(format!("--scroll expects an integer or max, got {v:?}"))
                    })?)
                };
            }
            "--out" => c.out = Some(value("--out")?),
            "--lines" => c.lines = true,
            "--boxes" => c.boxes = true,
            "--styles" => c.styles = true,
            "--digest" => c.digest = true,
            "--stats" => c.stats = true,
            "--diagnostics" => c.diagnostics = true,
            "--sample" => {
                let v = value("--sample")?;
                let p = v
                    .split_once(',')
                    .and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)))
                    .ok_or_else(|| ArgsError::Usage(format!("--sample expects X,Y, got {v:?}")))?;
                c.samples.push(p);
            }
            "--resize-check" => {
                c.resize_check = Some(dim("--resize-check", value("--resize-check")?)?)
            }
            "--max-surface-bytes" => {
                let v = value("--max-surface-bytes")?;
                c.max_surface_bytes = Some(v.parse().map_err(|_| {
                    ArgsError::Usage(format!("--max-surface-bytes expects an integer, got {v:?}"))
                })?);
            }
            "-h" | "--help" => return Err(ArgsError::Help),
            s => return Err(ArgsError::Usage(format!("unknown option {s}"))),
        }
    }
    c.input = input.ok_or_else(|| ArgsError::Usage("missing input file".into()))?;
    Ok(c)
}

/// Peak resident set size of this process (Linux `VmHWM`), if available.
fn peak_rss_kib() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

fn px(v: i32) -> String {
    let p = f64::from(v) / 64.0;
    if p.fract() == 0.0 {
        format!("{p:.0}")
    } else {
        format!("{p}")
    }
}

fn main() -> ExitCode {
    let cfg = match parse_args(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(ArgsError::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(ArgsError::Usage(m)) => {
            eprintln!("{m}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let opts = ParseOptions::default();
    let parsed = if cfg.input == "-" {
        let mut buf = Vec::new();
        let cap = (opts.limits.max_input_bytes as u64).saturating_add(1);
        if let Err(e) = std::io::stdin().take(cap).read_to_end(&mut buf) {
            eprintln!("io-error: {e}");
            return ExitCode::from(2);
        }
        dexter_engine::parse_bytes(&buf, &opts).map_err(LoadError::Parse)
    } else {
        dexter_engine::parse_file(&PathBuf::from(&cfg.input), &opts)
    };
    let doc = match parsed {
        Ok(d) => d,
        Err(LoadError::Io(e)) => {
            eprintln!("io-error: {}: {e}", cfg.input);
            return ExitCode::from(2);
        }
        Err(LoadError::Parse(e)) => {
            println!("status: refused\nerror: {e}");
            return ExitCode::from(1);
        }
    };
    let mut limits = RenderLimits::default();
    if let Some(b) = cfg.max_surface_bytes {
        limits.paint.max_surface_bytes = b;
    }
    // Dimensions beyond u32 can never be laid out or painted.
    let too_big = |v: u64| v > u64::from(u32::MAX);
    if too_big(cfg.width) || too_big(cfg.height) || cfg.resize_check.is_some_and(too_big) {
        println!(
            "status: refused\nerror: viewport {}x{} exceeds every limit",
            cfg.width, cfg.height
        );
        return ExitCode::from(1);
    }
    let (w, h) = (cfg.width as u32, cfg.height as u32);
    let mut page = Page::with(doc, Box::new(dexter_engine::MonoMetrics), limits);
    println!("dexter-engine {} render", dexter_engine::VERSION);
    println!("input: {}", cfg.input);
    println!("mode: {}", page.document().mode().label());
    if let Err(e) = page.layout(w, h) {
        println!("status: refused\nerror: {e}");
        return ExitCode::from(1);
    }
    let layout = page.current_layout().expect("laid out");
    let scroll = match cfg.scroll {
        Scroll::Max => i64::from(layout.max_scroll_y()),
        Scroll::Px(p) => p,
    };
    println!(
        "viewport: {w}x{h}  document: {}x{} px  max_scroll_y: {}  scroll_y: {} (requested {scroll})",
        px(layout.document_width()),
        px(layout.document_height()),
        layout.max_scroll_y(),
        layout.clamp_scroll_y(scroll)
    );
    let line_texts: Vec<String> = layout.line_infos().into_iter().map(|l| l.text).collect();
    if cfg.lines {
        println!("lines: {}", layout.lines().len());
        for (i, l) in layout.line_infos().iter().enumerate() {
            println!(
                "  line {:>3} top={} height={} left={} width={} text=\"{}\"",
                i + 1,
                l.top_px,
                l.height_px,
                l.left_px,
                l.width_px,
                escape_debug(&l.text)
            );
        }
        println!("lines-joined: {}", line_texts.join(" / "));
    }
    if cfg.boxes {
        println!("boxes: {}", layout.boxes().len());
        for (i, b) in layout.boxes().iter().enumerate() {
            let name = match b.node {
                Some(n) => page_name(&page, n),
                None => "(anonymous)".into(),
            };
            let (l, t, r, bt) = b.border_box.to_px();
            println!(
                "  box {i:>3} {name} border_box=({l},{t})-({r},{bt}) lines={}{}",
                b.lines.len(),
                if b.clips { " clips" } else { "" }
            );
        }
    }
    if cfg.styles {
        let doc = page.document();
        for n in doc.descendants(doc.root()) {
            if n.element().is_none() {
                continue;
            }
            if let Some(s) = page.styles().get(n.id()) {
                println!(
                    "  style {} <{}> display={:?} color={} background={} font_size={} line_height={:?} margin=[{}]",
                    n.id(),
                    n.element_name().unwrap_or(""),
                    s.display,
                    s.color.to_hex(),
                    s.background_color.to_hex(),
                    px(s.font_size),
                    s.line_height,
                    s.margin
                        .iter()
                        .map(|m| format!("{m:?}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
        }
    }
    if cfg.diagnostics {
        let d = page.diagnostics();
        println!("diagnostics: {}", d.len());
        for x in d {
            println!("  {x}");
        }
    } else {
        println!(
            "diagnostics: {} (use --diagnostics to list)",
            page.diagnostics().len()
        );
    }
    let needs_frame = cfg.out.is_some()
        || !cfg.samples.is_empty()
        || cfg.digest
        || cfg.resize_check.is_some()
        || cfg.stats;
    if !needs_frame {
        return ExitCode::SUCCESS;
    }
    let mut frame = Frame::new();
    let stats = match page.render(w, h, scroll, &mut frame) {
        Ok(s) => s,
        Err(e) => {
            println!("status: refused\nerror: {e}");
            return ExitCode::from(1);
        }
    };
    println!(
        "frame: {}x{} rgba8, {} bytes",
        frame.width(),
        frame.height(),
        stats.paint.surface_bytes
    );
    if cfg.digest {
        println!("digest: {:016x}", frame.digest());
    }
    for (x, y) in &cfg.samples {
        match frame.pixel(*x, *y) {
            Some([r, g, b, a]) => println!("sample {x},{y}: #{r:02x}{g:02x}{b:02x} alpha {a}"),
            None => println!("sample {x},{y}: outside the frame"),
        }
    }
    if let Some(path) = &cfg.out {
        let bytes = if path.to_ascii_lowercase().ends_with(".png") {
            frame.to_png()
        } else {
            frame.to_ppm()
        };
        if let Err(e) = std::fs::File::create(path).and_then(|mut f| f.write_all(&bytes)) {
            eprintln!("io-error: {path}: {e}");
            return ExitCode::from(2);
        }
        println!("wrote: {path} ({} bytes)", bytes.len());
    }
    if let Some(w2) = cfg.resize_check {
        let first = frame.digest();
        let mut f2 = Frame::new();
        let r = page.render(w2 as u32, h, scroll, &mut f2).and_then(|_| {
            let lines2: Vec<String> = page
                .layout(w2 as u32, h)
                .map_err(RenderError::Layout)?
                .line_infos()
                .into_iter()
                .map(|l| l.text)
                .collect();
            Ok(lines2)
        });
        let lines2 = match r {
            Ok(l) => l,
            Err(e) => {
                println!("status: refused\nerror: {e}");
                return ExitCode::from(1);
            }
        };
        let mid = f2.digest();
        let mut f3 = Frame::new();
        if let Err(e) = page.render(w, h, scroll, &mut f3) {
            println!("status: refused\nerror: {e}");
            return ExitCode::from(1);
        }
        let lines3: Vec<String> = match page.layout(w, h) {
            Ok(l) => l.line_infos().into_iter().map(|l| l.text).collect(),
            Err(e) => {
                println!("status: refused\nerror: {e}");
                return ExitCode::from(1);
            }
        };
        println!("resize-check: {w} -> {w2} -> {w}");
        println!("  lines at {w2}: {}", lines2.join(" / "));
        println!(
            "  lines restored: {}",
            if lines3 == line_texts {
                "identical"
            } else {
                "DIFFERENT"
            }
        );
        println!(
            "  digests: {first:016x} -> {mid:016x} -> {:016x}",
            f3.digest()
        );
        println!(
            "  frame restored: {}",
            if f3 == frame {
                "byte-identical"
            } else {
                "DIFFERENT"
            }
        );
    }
    if cfg.stats {
        let MemoryStats {
            styles,
            box_tree,
            layout,
            display_list,
        } = stats.memory;
        println!("allocation (bytes reserved, capacity based):");
        println!(
            "  frame buffer: {} ({}x{}x4)",
            stats.paint.surface_bytes, w, h
        );
        println!(
            "  display list: {display_list} ({} items)",
            stats.paint.items_total
        );
        println!("  layout: {layout}");
        println!("  box tree: {box_tree}");
        println!("  styles: {styles}");
        let page_bitmap = u128::from(w)
            * u128::from(
                (page.layout(w, h).map(|l| l.document_height()).unwrap_or(0) as u32).div_ceil(64),
            )
            * 4;
        println!("  page-sized bitmap would be: {page_bitmap} (not allocated)");
        println!(
            "  drawn: {} items, {} glyphs",
            stats.paint.items_drawn, stats.paint.glyphs_drawn
        );
        match peak_rss_kib() {
            Some(k) => println!("  peak RSS (VmHWM): {k} KiB"),
            None => println!("  peak RSS: unavailable on this platform"),
        }
    }
    ExitCode::SUCCESS
}

fn page_name(page: &Page, n: dexter_engine::NodeId) -> String {
    let doc = page.document();
    let node = doc.node(n);
    let mut s = format!("<{}>", node.element_name().unwrap_or("?"));
    if let Some(id) = node.attr("id") {
        s.push_str(&format!("#{id}"));
    }
    if let Some(c) = node.attr("class") {
        s.push_str(&format!(
            ".{}",
            c.split_whitespace().collect::<Vec<_>>().join(".")
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::{ArgsError, Scroll, parse_args};

    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_options() {
        let c = parse_args(a(&[
            "--width",
            "247",
            "--height",
            "120",
            "--scroll",
            "max",
            "--lines",
            "--sample",
            "20,20",
            "--resize-check",
            "248",
            "--",
            "--x.html",
        ]))
        .unwrap();
        assert_eq!((c.width, c.height), (247, 120));
        assert_eq!(c.scroll, Scroll::Max);
        assert!(c.lines);
        assert_eq!(c.samples, vec![(20, 20)]);
        assert_eq!(c.resize_check, Some(248));
        assert_eq!(c.input, "--x.html");
        let c = parse_args(a(&["--scroll", "-50", "f"])).unwrap();
        assert_eq!(c.scroll, Scroll::Px(-50));
    }

    #[test]
    fn rejects_impossible_dimensions_and_bad_usage() {
        assert!(matches!(
            parse_args(a(&["--width", "-1", "f"])),
            Err(ArgsError::Usage(_))
        ));
        assert!(matches!(
            parse_args(a(&["--height", "x", "f"])),
            Err(ArgsError::Usage(_))
        ));
        assert!(matches!(
            parse_args(a(&["--sample", "1", "f"])),
            Err(ArgsError::Usage(_))
        ));
        assert!(matches!(parse_args(a(&[])), Err(ArgsError::Usage(_))));
        assert_eq!(parse_args(a(&["-h"])), Err(ArgsError::Help));
        // Huge values parse; the program refuses them with exit status 1.
        assert_eq!(
            parse_args(a(&["--width", "99999999999", "f"]))
                .unwrap()
                .width,
            99_999_999_999
        );
    }
}
