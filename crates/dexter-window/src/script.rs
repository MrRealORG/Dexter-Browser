//! Opt-in local scripting. The HTTPS reader has no entry point to this runtime.
use super::{Host, fonts};
use dexter_engine::{Document, DomEdit, LU_PER_PX, Namespace, NodeId, Page, Viewport};
use dexter_js::Runtime;
use std::collections::BTreeMap;
const DEMO: &str = include_str!("../../../fixtures/orbit.html");
#[cfg(test)]
const METEOR: &str = include_str!("../../../fixtures/meteor.html");

pub(super) struct Session {
    epoch: std::time::Instant,
    runtime: Runtime,
    targets: BTreeMap<String, NodeId>,
}
#[derive(Default)]
struct Changes {
    text: Option<String>,
    class: Option<String>,
}
impl Session {
    fn start(view: &mut Viewport) -> Result<Self, String> {
        let doc = view.page().document();
        if doc.input_bytes() > 512 * 1024
            || doc.node_count() > 8192
            || doc.node_limit_reached()
            || doc.depth_limit_reached()
        {
            return Err("Run JS requires a local document up to 512 KiB and 8192 nodes without parse limit errors.".into());
        }
        let mut runtime = Runtime::default();
        let mut targets = BTreeMap::new();
        let mut scripts = vec![];
        let mut walk = doc.descendants(doc.root());
        while let Some(n) = walk.next() {
            let Some(el) = n.element() else { continue };
            if el.namespace() != Namespace::Html
                || matches!(
                    el.name(),
                    "template" | "noscript" | "style" | "iframe" | "object"
                )
            {
                walk.skip_subtree();
                continue;
            }
            if el.name() == "script" {
                let ty = n.attr("type").unwrap_or("").trim().to_ascii_lowercase();
                if n.attr("src").is_none()
                    && n.attr("nomodule").is_none()
                    && matches!(
                        ty.as_str(),
                        "" | "text/javascript" | "application/javascript"
                    )
                {
                    if scripts.len() >= 16 {
                        return Err("Too many inline scripts".into());
                    }
                    scripts.push(doc.text_content(n.id()));
                }
                continue;
            }
            if let Some(id) = n.attr("id").filter(|v| !v.is_empty()) {
                let text = match n.first_child() {
                    None => Some(""),
                    Some(t) if t.next_sibling().is_none() => t.text(),
                    _ => None,
                };
                runtime.register(id, text, n.attr("class").unwrap_or(""))?;
                targets.insert(id.to_owned(), n.id());
            }
        }
        if scripts.is_empty() {
            return Err("No supported inline classic script in this document.".into());
        }
        let mut changes = BTreeMap::new();
        for (i, src) in scripts.iter().enumerate() {
            runtime
                .run(src)
                .map_err(|e| format!("Inline script {}: {e}", i + 1))?;
            stage(&runtime, &mut changes);
        }
        let s = Self {
            epoch: std::time::Instant::now(),
            runtime,
            targets,
        };
        s.commit(view, &changes)?;
        Ok(s)
    }
    fn commit(
        &self,
        view: &mut Viewport,
        changes: &BTreeMap<String, Changes>,
    ) -> Result<bool, String> {
        if changes.is_empty() {
            return Ok(false);
        }
        let edits: Vec<_> = changes
            .iter()
            .map(|(k, c)| DomEdit {
                node: self.targets[k],
                text: c.text.as_deref(),
                class: c.class.as_deref(),
            })
            .collect();
        view.edit(&edits).map_err(str::to_owned)
    }
    fn handler<'a>(&'a self, doc: &Document, id: NodeId) -> Option<&'a str> {
        let mut n = doc.get(id)?;
        loop {
            if n.is_html_element("button") && n.attr("disabled").is_some() {
                return None;
            }
            if let Some(name) = n.attr("id")
                && self.runtime.listens(name)
                && let Some((key, target)) = self.targets.get_key_value(name)
                && *target == n.id()
            {
                return Some(key);
            }
            n = n.parent()?;
        }
    }
    fn pick<'a>(&'a self, page: &Page, x: i32, y: i32, scroll: u32) -> Option<&'a str> {
        let layout = page.current_layout()?;
        let x = x.saturating_mul(LU_PER_PX);
        let y = y.saturating_add(scroll as i32).saturating_mul(LU_PER_PX);
        for line in layout.lines().iter().rev() {
            if y < line.rect.y || y >= line.rect.bottom() {
                continue;
            }
            for f in &layout.fragments()[line.fragments.start as usize..line.fragments.end as usize]
            {
                if x >= f.x && x < f.x.saturating_add(f.width) {
                    return self.handler(page.document(), f.node);
                }
            }
        }
        for b in layout.boxes().iter().rev() {
            let r = b.border_box;
            if r.x <= x
                && x < r.right()
                && r.y <= y
                && y < r.bottom()
                && let Some(node) = b.node
            {
                return self.handler(page.document(), node);
            }
        }
        None
    }
}
fn stage(rt: &Runtime, changes: &mut BTreeMap<String, Changes>) {
    for edit in rt.edits() {
        let c = changes.entry(edit.id.to_owned()).or_default();
        if let Some(text) = edit.text {
            c.text = Some(text.into())
        }
        if let Some(class) = edit.class {
            c.class = Some(class.into())
        }
    }
}
impl Host {
    pub(super) fn demo(&mut self) -> Result<(), String> {
        let doc = dexter_engine::parse(DEMO).map_err(|e| e.to_string())?;
        let mut view = Viewport::new(fonts::page(doc));
        let session = Session::start(&mut view)?;
        view.resize(self.width, self.height);
        self.view = view;
        self.js = Some(session);
        self.path = None;
        self.pixels.clear();
        self.error = None;
        Ok(())
    }
    pub(super) fn enable_local(&mut self) -> Result<(), String> {
        if self.path.is_none() {
            return Err("Open your own trusted local HTML file first.".into());
        }
        if self.js.is_some() {
            return Err("Already running. Reload to return to the original document.".into());
        }
        let session = Session::start(&mut self.view)?;
        self.js = Some(session);
        Ok(())
    }
    pub(super) fn click(&mut self, x: i32, y: i32) -> Result<bool, String> {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return Ok(false);
        }
        let Some(s) = &mut self.js else {
            return Ok(false);
        };
        let Some(name) = s
            .pick(self.view.page(), x, y, self.view.scroll_y())
            .map(str::to_owned)
        else {
            return Ok(false);
        };
        s.runtime.advance(s.epoch.elapsed().as_millis() as u64);
        Self::dispatch(s, &mut self.view, Some(&name))
    }
    pub(super) fn delay(&self) -> Option<u32> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        let s = self.js.as_ref()?;
        let due = s.runtime.deadline()?;
        Some(
            due.saturating_sub(s.epoch.elapsed().as_millis() as u64)
                .clamp(1, u32::MAX as u64) as u32,
        )
    }
    pub(super) fn timer(&mut self, at: Option<u64>) -> Result<bool, String> {
        if self.width == 0 || self.height == 0 {
            return Ok(false);
        }
        let Some(s) = &mut self.js else {
            return Ok(false);
        };
        s.runtime
            .advance(at.unwrap_or_else(|| s.epoch.elapsed().as_millis() as u64));
        Self::dispatch(s, &mut self.view, None)
    }
    fn dispatch(s: &mut Session, view: &mut Viewport, name: Option<&str>) -> Result<bool, String> {
        let previous = s.runtime.clone();
        if let Some(name) = name {
            s.runtime.click(name)?
        } else if !s.runtime.fire()? {
            return Ok(false);
        }
        let mut changes = BTreeMap::new();
        stage(&s.runtime, &mut changes);
        match s.commit(view, &changes) {
            Ok(changed) => Ok(changed),
            Err(e) => {
                s.runtime = previous;
                // Cancel the failed timer without retrying the same DOM write.
                if name.is_none() {
                    s.runtime.cancel_due();
                }
                Err(e)
            }
        }
    }
    pub(super) fn console(&self) -> &str {
        self.js
            .as_ref()
            .map_or("JavaScript off", |s| s.runtime.log())
    }
    pub(super) fn center(&self, name: &str) -> Result<(i32, i32), String> {
        let page = self.view.page();
        let id = page
            .document()
            .element_by_id(name)
            .ok_or("Element missing")?;
        let r = page
            .current_layout()
            .and_then(|t| t.box_of(id))
            .ok_or("Missing layout box")?
            .border_box;
        Ok((
            (r.x + r.w / 2) / LU_PER_PX,
            (r.y + r.h / 2) / LU_PER_PX - self.view.scroll_y() as i32,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web;
    fn local(html: &str) -> Host {
        let mut h = Host::new(None).unwrap();
        h.view
            .replace(fonts::page(dexter_engine::parse(html).unwrap()));
        h.path = Some("test.html".into());
        h.resize(760, 630);
        h.paint().unwrap();
        h
    }
    fn press(h: &mut Host, name: &str) -> bool {
        let (x, y) = h.center(name).unwrap();
        let result = h.click(x, y).unwrap();
        h.paint().unwrap();
        result
    }
    fn text(h: &Host, name: &str) -> String {
        let doc = h.view.page().document();
        doc.text_content(doc.element_by_id(name).unwrap())
    }
    #[test]
    fn orbit_demo() {
        let mut h = Host::new(None).unwrap();
        h.resize(760, 540);
        h.demo().unwrap();
        h.paint().unwrap();
        let first = h.pixels.clone();
        assert_eq!(text(&h, "mass"), "0 / 8 kg");
        assert!(press(&mut h, "radio"));
        assert_eq!(text(&h, "mass"), "3 / 8 kg");
        assert!(press(&mut h, "sensor"));
        assert_eq!(text(&h, "mass"), "8 / 8 kg");
        assert_eq!(h.console(), "Payload 8 kg Radio beacon + Dust sensor");
        assert!(text(&h, "manifest").contains("Ready for flight"));
        assert!(press(&mut h, "camera"));
        assert!(text(&h, "manifest").contains("Over by 4 kg"));
        assert!(press(&mut h, "camera"));
        assert!(press(&mut h, "reset"));
        assert_eq!(first, h.pixels);
        assert!(!press(&mut h, "reset"));
        h.open(None).unwrap();
        assert!(h.js.is_none());
    }
    #[test]
    fn interactive_repaint() {
        let mut h = local(METEOR);
        h.enable_local().unwrap();
        h.paint().unwrap();
        let first = h.pixels.clone();
        assert!(!h.click(0, 0).unwrap());
        for i in 1..=5 {
            assert!(press(&mut h, "record"));
            assert_eq!(text(&h, "count"), format!("{i} / 5"));
            assert_eq!(h.console(), format!("Meteors recorded: {i}"));
            assert_ne!(h.pixels, first);
        }
        let doc = h.view.page().document();
        assert_eq!(
            doc.node(doc.element_by_id("panel").unwrap()).attr("class"),
            Some("complete")
        );
        let renders = h.renders;
        assert!(!press(&mut h, "record"));
        assert_eq!(h.renders, renders);
        assert!(press(&mut h, "undo"));
        assert_eq!(text(&h, "status"), "1 meteor to go");
        assert!(press(&mut h, "reset"));
        assert_eq!(h.pixels, first);
        h.open(None).unwrap();
        assert!(h.js.is_none());
        assert!(h.enable_local().is_err());
    }
    #[test]
    fn local_opt_in_and_scroll() {
        let mut h = local(METEOR);
        assert!(!press(&mut h, "record"));
        h.enable_local().unwrap();
        h.resize(490, 275);
        h.paint().unwrap();
        h.view.scroll_to(180);
        h.paint().unwrap();
        let y = h.view.scroll_y();
        assert!(y > 0);
        assert!(press(&mut h, "record"));
        assert_eq!(text(&h, "count"), "1 / 5");
        assert_eq!(h.view.scroll_y(), y);
        assert!(h.enable_local().is_err());
    }
    #[test]
    fn separate_scripts_literal_text_and_inert_types() {
        let mut h = local(
            r#"<div id="dst"></div><script type="application/json">{}</script>
        <script type="module">fail()</script><script src="bad.js">fail()</script>
        <template><script>fail()</script></template>
        <script>const d=document.getElementById('dst'); d.textContent='<b>literal</b>';</script>
        <script>console.log(d.textContent);d.className='result';</script>"#,
        );
        h.enable_local().unwrap();
        h.paint().unwrap();
        assert_eq!(h.console(), "<b>literal</b>");
        assert_eq!(text(&h, "dst"), h.console());
        assert!(h.view.page().document().elements_by_name("b").is_empty());
    }
    #[test]
    fn rollback_on_script_error() {
        let mut h = local(
            "<p id=q>original</p><script>document.getElementById('q').textContent='changed';</script><script>while(true){}</script>",
        );
        assert!(h.enable_local().is_err());
        assert_eq!(text(&h, "q"), "original");
        assert!(h.js.is_none());
    }
    #[test]
    fn reader_has_no_local_capability() {
        let mut h = Host::new(None).unwrap();
        let html = web::reader(b"<h1>Public</h1><script>console.log(1)</script>").unwrap();
        h.view.replace(fonts::page(web::display(&html).unwrap()));
        assert!(h.view.page().document().scripts().is_empty());
        assert!(h.enable_local().is_err());
        assert!(h.js.is_none());
    }
    #[test]
    fn disabled_and_click_padding() {
        let mut h = local(
            "<button disabled id=a>stop</button><button id=b>go</button><script>const a=document.getElementById('a');const b=document.getElementById('b');a.onclick=()=>a.textContent='bad';b.onclick=()=>b.textContent='ok';</script>",
        );
        h.enable_local().unwrap();
        h.paint().unwrap();
        assert!(!press(&mut h, "a"));
        let (_, y) = h.center("b").unwrap();
        assert!(h.click(12, y).unwrap());
        assert_eq!(text(&h, "b"), "ok");
    }
    #[test]
    fn stale_handle_rejected_before_edit() {
        let mut h = local("<div id=a>initial</div>");
        let other = dexter_engine::parse("<p id=b>old</p>").unwrap();
        let a = h.view.page().document().element_by_id("a").unwrap();
        let b = other.element_by_id("b").unwrap();
        assert!(
            h.view
                .edit(&[a, b].map(|node| DomEdit {
                    node,
                    text: Some("mutated"),
                    class: None
                }))
                .is_err()
        );
        assert_eq!(text(&h, "a"), "initial");
    }

    #[test]
    fn timer_lifecycle() {
        let mut h = local(include_str!("../../../fixtures/timer.html"));
        h.enable_local().unwrap();
        h.paint().unwrap();
        assert!(h.delay().is_none());
        press(&mut h, "toggle");
        assert!(h.delay().is_some());
        h.resize(0, 0);
        assert!(h.delay().is_none());
        assert!(!h.timer(Some(2000)).unwrap());
        h.resize(760, 630);
        h.paint().unwrap();
        for i in 1..=10 {
            assert!(h.timer(Some(i * 10000)).unwrap());
            h.paint().unwrap();
            assert_eq!(h.console(), format!("Seconds left: {}", 10 - i));
        }
        assert_eq!(text(&h, "clock"), "Complete");
        assert!(h.delay().is_none());
        press(&mut h, "toggle");
        press(&mut h, "toggle");
        assert!(h.delay().is_none());
        press(&mut h, "toggle");
        assert!(h.delay().is_some());
        h.demo().unwrap();
        assert!(h.delay().is_none());
        assert!(!h.timer(Some(500000)).unwrap());
    }
}
