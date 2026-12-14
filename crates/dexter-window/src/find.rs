//! Find in page. Searches the painted text runs of the current layout and
//! draws highlights over the presented pixels only. The document, layout
//! and engine frame are never modified, so find works in the reader and in
//! local pages with or without scripting.
use super::Host;
use dexter_engine::{LU_PER_PX, Rect};

const MAX_MATCHES: usize = 1000;
// BGRA highlight colours: amber for matches, orange for the current one.
const MATCH: [u8; 3] = [0x40, 0xd8, 0xff];
const CURRENT: [u8; 3] = [0x00, 0x8c, 0xff];

#[derive(Default)]
pub(super) struct Find {
    pub query: String,
    pub matches: Vec<Rect>,
    pub index: usize,
}

impl Host {
    /// Search for `query`, scroll to the first match and return the count.
    /// An empty query clears the search.
    pub(super) fn find(&mut self, query: &str) -> usize {
        self.overlay_dirty = true;
        if query.is_empty() {
            self.search = None;
            return 0;
        }
        // Make sure the current layout and display list exist.
        if self.width != 0 && self.height != 0 && self.view.page().current_display_list().is_none()
        {
            let _ = self.paint();
        }
        let matches = self
            .view
            .page()
            .current_display_list()
            .map(|l| l.find(query, MAX_MATCHES))
            .unwrap_or_default();
        let count = matches.len();
        self.search = Some(Find {
            query: query.chars().take(256).collect(),
            matches,
            index: 0,
        });
        self.reveal();
        count
    }
    /// Move to the next or previous match, wrapping around.
    pub(super) fn find_next(&mut self, forward: bool) -> Option<(usize, usize)> {
        let s = self.search.as_mut()?;
        let n = s.matches.len();
        if n == 0 {
            return Some((0, 0));
        }
        s.index = if forward {
            (s.index + 1) % n
        } else {
            (s.index + n - 1) % n
        };
        self.overlay_dirty = true;
        self.reveal();
        let s = self.search.as_ref()?;
        Some((s.index + 1, n))
    }
    /// Current match number and total, for the title bar.
    pub(super) fn find_status(&self) -> Option<(usize, usize, &str)> {
        let s = self.search.as_ref()?;
        Some((
            if s.matches.is_empty() { 0 } else { s.index + 1 },
            s.matches.len(),
            &s.query,
        ))
    }
    // Scroll so the current match sits in the upper third of the viewport.
    fn reveal(&mut self) {
        let Some(r) = self.search.as_ref().and_then(|s| s.matches.get(s.index)) else {
            return;
        };
        let top = i64::from(r.y / LU_PER_PX);
        let bottom = i64::from((r.y + r.h) / LU_PER_PX);
        let scroll = i64::from(self.view.scroll_y());
        let h = i64::from(self.height);
        if top < scroll || bottom > scroll + h {
            self.view.scroll_to((top - h / 3).max(0));
        }
    }
    // Script edits move text. Search the new layout again, keeping the
    // current match number where possible.
    pub(super) fn refresh_matches(&mut self) {
        let Some(s) = &self.search else { return };
        let Some(list) = self.view.page().current_display_list() else {
            return;
        };
        let matches = list.find(&s.query, MAX_MATCHES);
        let s = self.search.as_mut().unwrap();
        s.index = s.index.min(matches.len().saturating_sub(1));
        s.matches = matches;
    }
    /// Blend highlights into the presented BGRA pixels.
    pub(super) fn draw_highlights(&mut self) {
        let Some(s) = &self.search else { return };
        let (w, h) = (self.width as i64, self.height as i64);
        if self.pixels.len() as i64 != w * h * 4 {
            return;
        }
        let scroll = i64::from(self.view.scroll_y());
        for (i, r) in s.matches.iter().enumerate() {
            let y0 = i64::from(r.y / LU_PER_PX) - scroll;
            let y1 = i64::from((r.y + r.h + LU_PER_PX - 1) / LU_PER_PX) - scroll;
            if y1 <= 0 || y0 >= h {
                continue;
            }
            let x0 = i64::from(r.x / LU_PER_PX).clamp(0, w);
            let x1 = i64::from((r.x + r.w + LU_PER_PX - 1) / LU_PER_PX).clamp(0, w);
            let color = if i == s.index { CURRENT } else { MATCH };
            for y in y0.max(0)..y1.min(h) {
                let row = (y * w * 4) as usize;
                for x in x0..x1 {
                    let p = &mut self.pixels[row + x as usize * 4..row + x as usize * 4 + 3];
                    // Multiply keeps dark text readable on the highlight.
                    for (c, k) in p.iter_mut().zip(color) {
                        *c = ((u16::from(*c) * u16::from(k)) / 255) as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Host, fonts};
    fn host(html: &str) -> Host {
        let mut h = Host::new(None).unwrap();
        h.view
            .replace(fonts::page(dexter_engine::parse(html).unwrap()));
        h.resize(400, 200);
        h.paint().unwrap();
        h
    }
    #[test]
    fn finds_scrolls_highlights_and_clears() {
        let mut body = String::from("<p>Needle near the top.</p>");
        for i in 0..60 {
            body.push_str(&format!("<p>Filler paragraph {i}</p>"));
        }
        body.push_str("<p>Another NEEDLE at the bottom, and needle again.</p>");
        let mut h = host(&body);
        let clean = h.pixels.clone();
        assert_eq!(h.find("needle"), 3);
        h.paint().unwrap();
        assert_eq!(h.view.scroll_y(), 0);
        assert!(h.pixels != clean, "first match is highlighted");
        assert_eq!(h.find_next(true), Some((2, 3)));
        h.paint().unwrap();
        assert!(h.view.scroll_y() > 0, "scrolled to the second match");
        assert_eq!(h.find_status(), Some((2, 3, "needle")));
        assert_eq!(h.find_next(true), Some((3, 3)));
        assert_eq!(h.find_next(true), Some((1, 3)));
        assert_eq!(h.find_next(false), Some((3, 3)));
        assert_eq!(h.find("absent"), 0);
        assert_eq!(h.find_next(true), Some((0, 0)));
        h.find("");
        assert!(h.find_status().is_none());
        h.view.scroll_to(0);
        h.paint().unwrap();
        assert!(h.pixels == clean, "highlights removed");
    }
    #[test]
    fn find_is_cleared_by_navigation() {
        let mut h = host("<p id=t>alpha beta</p>");
        assert_eq!(h.find("beta"), 1);
        h.open(None).unwrap();
        assert!(h.find_status().is_none());
    }
}
