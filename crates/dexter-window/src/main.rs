//! Dexter's single-document desktop host. Only native.rs calls Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod find;
mod fonts;
// Portable session logic for the Windows adapter, tested on every platform.
#[cfg_attr(not(windows), allow(dead_code))]
mod history;
#[cfg(windows)]
mod native;
#[cfg_attr(not(windows), allow(dead_code))]
mod privacy;
mod script;
mod web;

use dexter_engine::{Page, Update, Viewport};
use std::path::{Path, PathBuf};

const ARTICLE: &str = include_str!("../../../fixtures/reader.html");
const LINE: u32 = 16;

fn read(path: Option<&Path>) -> Result<Page, String> {
    match path {
        None => dexter_engine::parse(ARTICLE)
            .map(fonts::page)
            .map_err(|e| e.to_string()),
        Some(p) => {
            if !p.is_file() {
                return Err("Choose an existing local HTML file.".into());
            }
            dexter_engine::parse_file(p, &Default::default())
                .map(fonts::page)
                .map_err(|e| e.to_string())
        }
    }
}

struct Host {
    view: Viewport,
    path: Option<PathBuf>,
    pixels: Vec<u8>,
    width: u32,
    js: Option<script::Session>,
    height: u32,
    paints: u64,
    renders: u64,
    /// Rows changed by the last paint: None for the whole frame,
    /// Some((top, 0)) when nothing changed.
    dirty: Option<(u32, u32)>,
    /// Active find-in-page search.
    search: Option<find::Find>,
    /// Highlights changed, so the whole frame must be presented again.
    overlay_dirty: bool,
    error: Option<String>,
}

impl Host {
    fn new(path: Option<PathBuf>) -> Result<Self, String> {
        let view = Viewport::new(read(path.as_deref())?);
        Ok(Self {
            view,
            path,
            pixels: Vec::new(),
            width: 0,
            js: None,
            height: 0,
            paints: 0,
            renders: 0,
            dirty: None,
            search: None,
            overlay_dirty: false,
            error: None,
        })
    }

    fn open(&mut self, path: Option<PathBuf>) -> Result<(), String> {
        // A failed load must leave the previous page and scroll position intact.
        let page = read(path.as_deref())?;
        self.view.replace(page);
        self.path = path;
        self.js = None;
        self.search = None;
        self.pixels.clear();
        self.error = None;
        Ok(())
    }

    fn resize(&mut self, w: u32, h: u32) {
        self.view.resize(w, h);
        self.width = w;
        self.height = h;
        if w == 0 || h == 0 {
            self.pixels = Vec::new();
            self.error = None;
        }
    }

    fn wheel(&mut self, delta: i16, lines: u32) {
        let step = if lines == u32::MAX {
            self.height.saturating_sub(LINE).max(1)
        } else {
            lines.saturating_mul(LINE)
        };
        self.view.wheel(i32::from(delta), step);
    }

    fn paint(&mut self) -> Result<(), String> {
        self.paints += 1;
        let update = self.view.update().map_err(|e| e.to_string())?;
        if matches!(update, Update::Idle | Update::Suspended) {
            self.dirty = Some((0, 0));
            if std::mem::take(&mut self.overlay_dirty)
                && let Some(frame) = self.view.frame()
                && self.pixels.len() == frame.pixels().len()
            {
                frame.copy_bgra(&mut self.pixels, frame.width() as usize * 4);
                self.draw_highlights();
                self.dirty = None;
            }
            return Ok(());
        }
        self.renders += 1;
        let frame = self.view.frame().ok_or("Missing frame")?;
        // Convert only the repainted rows of an incremental update.
        if let Update::Damage { top, rows, .. } = update
            && self.pixels.len() == frame.pixels().len()
            && self.search.is_none()
        {
            let stride = frame.width() as usize * 4;
            let range = top as usize * stride..(top + rows) as usize * stride;
            for (rgba, bgra) in frame.pixels()[range.clone()]
                .as_chunks::<4>()
                .0
                .iter()
                .zip(self.pixels[range].as_chunks_mut::<4>().0)
            {
                *bgra = [rgba[2], rgba[1], rgba[0], rgba[3]];
            }
            self.dirty = Some((top, rows));
            self.error = None;
            return Ok(());
        }
        self.dirty = None;
        let len = frame.pixels().len();
        if self.pixels.capacity() > len.saturating_mul(2) {
            self.pixels = Vec::new();
        }
        self.pixels.clear();
        self.pixels
            .try_reserve_exact(len)
            .map_err(|e| e.to_string())?;
        self.pixels.resize(len, 0);
        if !frame.copy_bgra(&mut self.pixels, frame.width() as usize * 4) {
            return Err("Invalid presentation stride".into());
        }
        self.overlay_dirty = false;
        self.refresh_matches();
        self.draw_highlights();
        self.error = None;
        Ok(())
    }

    fn present(&mut self) {
        if let Err(e) = self.paint() {
            self.pixels = Vec::new();
            self.error = Some(e);
        }
    }
}

// A portable rehearsal for the host state machine. The Windows self-test
// additionally opens a real window and samples its client DC.
fn rehearsal() -> Result<(), String> {
    let mut h = Host::new(None)?;
    h.resize(760, 630);
    h.present();
    let first = h.pixels.clone();
    if first.len() != 760 * 630 * 4 || first[..4] != [57, 38, 20, 255] {
        return Err("First paint failed".into());
    }
    h.wheel(-120, 3);
    h.present();
    if h.view.scroll_y() != 48 || first == h.pixels {
        return Err("Wheel test failed".into());
    }
    h.resize(0, 0);
    h.present();
    if h.pixels.capacity() != 0 || h.view.frame().is_some() {
        return Err("Minimize failed".into());
    }
    h.resize(760, 630);
    h.view.scroll_to(0);
    h.present();
    h.present();
    if h.renders != 3 || first != h.pixels {
        return Err("Restore or expose failed".into());
    }
    h.open(None)?;
    h.present();
    if h.path.is_some() || first != h.pixels {
        return Err("Reload failed".into());
    }
    Ok(())
}

#[cfg(windows)]
fn main() {
    if web::worker_mode() {
        return;
    }
    if let Err(e) = native::run() {
        native::message(std::ptr::null_mut(), &e);
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() -> Result<(), String> {
    if web::worker_mode() {
        return Ok(());
    }
    let mut args = std::env::args().skip(1);
    if let Some(path) = args.next() {
        if path == "--demo" || path == "--local-js" {
            let mut h = Host::new(if path == "--local-js" {
                Some(args.next().ok_or("Specify local HTML path")?.into())
            } else {
                None
            })?;
            h.resize(760, 630);
            if path == "--demo" {
                h.demo()?
            } else {
                h.enable_local()?
            }
            h.paint()?;
            let out = args.next().ok_or("Specify PNG output path")?;
            for name in args {
                if let Some(ms) = name.strip_prefix("@") {
                    if h.delay().is_some() {
                        h.timer(Some(ms.parse().map_err(|_| "Invalid timer value")?))?;
                        h.paint()?;
                    }
                    continue;
                }
                if let Some(key) = name.strip_prefix("key:") {
                    h.key("keydown", key)?;
                    h.paint()?;
                    continue;
                }
                let (x, y) = h.center(&name)?;
                h.click(x, y)?;
                h.paint()?;
            }
            println!("{}", h.console());
            return std::fs::write(out, h.view.frame().ok_or("Missing frame")?.to_png())
                .map_err(|e| e.to_string());
        }
        if path == "--find" {
            // Render a local page with find highlights, stepping to a match.
            let query = args.next().ok_or("Specify the text to find")?;
            let file = args.next().ok_or("Specify local HTML path")?;
            let out = args.next().ok_or("Specify PNG output path")?;
            let mut h = Host::new(Some(file.into()))?;
            h.resize(760, 630);
            h.paint()?;
            let count = h.find(&query);
            let step: usize = args
                .next()
                .map_or(Ok(1), |s| s.parse())
                .map_err(|_| "Invalid match number")?;
            for _ in 1..step {
                h.find_next(true);
            }
            h.paint()?;
            match h.find_status() {
                Some((i, n, _)) if n > 0 => println!("{count} matches, showing {i} of {n}"),
                _ => println!("No matches"),
            }
            return write_presented(&h, &out);
        }
        let mut page = if path == "--reader-preview" {
            let data = std::fs::read(args.next().ok_or("Specify local reader fixture")?)
                .map_err(|e| e.to_string())?;
            fonts::page(web::display(&web::reader(&data)?)?)
        } else if path.starts_with("https://") {
            let (target, report) = web::navigate(&path)?;
            if report != privacy::Report::default() {
                println!(
                    "Removed {} tracking parameters, skipped {} redirect wrappers",
                    report.params, report.unwrapped
                );
            }
            let (u, html) = web::isolated(&target)?;
            println!("Read {}", u.domain().unwrap_or(""));
            fonts::page(web::display(&html)?)
        } else {
            read(Some(Path::new(&path)))?
        };
        let mut frame = dexter_engine::Frame::new();
        page.render(760, 630, 0, &mut frame)
            .map_err(|e| e.to_string())?;
        let _ = web::link(&page, 0, 0, 0);
        std::fs::write(
            args.next().ok_or("Specify PNG output path")?,
            frame.to_png(),
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }
    rehearsal()?;
    println!("Portable host checks passed. The graphical window requires Windows.");
    Ok(())
}

// Write the presented pixels, including find highlights, as a PNG.
#[cfg(not(windows))]
fn write_presented(h: &Host, out: &str) -> Result<(), String> {
    let mut rgba = h.pixels.clone();
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let png = dexter_engine::png::encode_rgba(h.width, h.height, &rgba);
    std::fs::write(out, png).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle() {
        rehearsal().unwrap();
    }

    #[test]
    fn coalescing_failed_open_and_bounds() {
        let mut h = Host::new(None).unwrap();
        for w in 1..=320 {
            h.resize(w, 180);
        }
        h.present();
        for _ in 0..5 {
            h.present();
        }
        assert_eq!(
            (h.paints, h.renders, h.view.page().layout_count()),
            (6, 1, 1)
        );
        h.wheel(-120, 0);
        h.present();
        assert_eq!(h.view.scroll_y(), 0);
        h.wheel(-120, u32::MAX);
        h.present();
        assert_eq!(h.view.scroll_y(), 164);
        let before = h.pixels.clone();
        assert!(
            h.open(Some(PathBuf::from("missing-test-folder/unavailable.html")))
                .is_err()
        );
        assert_eq!(h.pixels, before);
        h.resize(u32::MAX, u32::MAX);
        h.present();
        assert!(h.error.is_some() && h.pixels.is_empty());
        h.resize(320, 180);
        h.present();
        assert!(h.error.is_none());
        assert_eq!(h.pixels, before);
    }

    #[test]
    fn local_replacement_and_orientation() {
        let mut h = Host::new(None).unwrap();
        h.resize(240, 120);
        h.present();
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/acceptance/standards.html");
        h.open(Some(path.clone())).unwrap();
        h.present();
        assert_eq!(h.path, Some(path));
        let i = (20 * 240 + 20) * 4;
        assert_eq!(&h.pixels[i..i + 4], &[85, 106, 16, 255]);
        assert_eq!(&h.pixels[..4], &[255; 4]);
        assert_eq!(&h.pixels[h.pixels.len() - 4..], &[255; 4]);
    }
}
