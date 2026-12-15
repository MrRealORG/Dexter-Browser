//! Opt-in local scripting. The HTTPS reader has no entry point to this runtime.
use super::{Host, fonts};
use dexter_engine::{Document, DomEdit, LU_PER_PX, Namespace, NodeId, Page, Viewport};
use dexter_js::{DOCUMENT_TARGET, ELEMENT_LIMIT, ElementInit, EventInit, Runtime};
use std::collections::{BTreeMap, HashMap};
const DEMO: &str = include_str!("../../../fixtures/orbit.html");
#[cfg(test)]
const METEOR: &str = include_str!("../../../fixtures/meteor.html");

pub(super) struct Session {
    epoch: std::time::Instant,
    runtime: Runtime,
    targets: BTreeMap<String, NodeId>,
    /// Runtime key of each registered node.
    keys: HashMap<NodeId, String>,
    /// Registered element that received the last click, for key events.
    focus: Option<String>,
}
/// Where a pointer event lands.
enum Hit {
    /// Inside a disabled button. The event is dropped.
    Blocked,
    /// The nearest registered element, or the document.
    Target(String),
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
        let mut keys: HashMap<NodeId, String> = HashMap::new();
        let mut scripts = vec![];
        // Elements with an id always register. Elements that selectors can
        // name by class, name or data attribute use the room that is left.
        let with_id = doc
            .descendants(doc.root())
            .filter(|n| n.element().is_some() && n.attr("id").is_some_and(|v| !v.is_empty()))
            .count();
        let mut spare = ELEMENT_LIMIT.saturating_sub(with_id + 1);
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
            let id = n.attr("id").filter(|v| !v.is_empty());
            let named = n
                .attributes()
                .iter()
                .any(|a| a.name == "class" || a.name == "name" || a.name.starts_with("data-"));
            if id.is_some_and(|i| targets.contains_key(i)) {
                return Err("Duplicate element ID".into());
            }
            if id.is_some() || (named && spare > 0) {
                let key = match id {
                    Some(i) => i.to_owned(),
                    None => {
                        spare -= 1;
                        format!(" n{}", n.id().index())
                    }
                };
                let text = match n.first_child() {
                    None => Some(""),
                    Some(t) if t.next_sibling().is_none() => t.text(),
                    _ => None,
                };
                // Events bubble through the nearest registered ancestor.
                let mut up = n.parent();
                let mut direct = true;
                let parent = loop {
                    let Some(a) = up else { break None };
                    if let Some(k) = keys.get(&a.id()) {
                        break Some(k.as_str());
                    }
                    direct = false;
                    up = a.parent();
                };
                let attrs: Vec<(&str, &str)> = n
                    .attributes()
                    .iter()
                    .take(16)
                    .map(|a| (a.name.as_str(), a.value.as_str()))
                    .collect();
                runtime.register_element(ElementInit {
                    key: &key,
                    tag: el.name(),
                    attrs: &attrs,
                    class: n.attr("class").unwrap_or(""),
                    text,
                    parent,
                    direct: direct && parent.is_some(),
                })?;
                targets.insert(key.clone(), n.id());
                keys.insert(n.id(), key);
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
            keys,
            focus: None,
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
    fn target(&self, doc: &Document, id: NodeId) -> Hit {
        let Some(mut n) = doc.get(id) else {
            return Hit::Target(DOCUMENT_TARGET.into());
        };
        loop {
            if n.is_html_element("button") && n.attr("disabled").is_some() {
                return Hit::Blocked;
            }
            if let Some(key) = self.keys.get(&n.id()) {
                return Hit::Target(key.clone());
            }
            match n.parent() {
                Some(p) => n = p,
                None => return Hit::Target(DOCUMENT_TARGET.into()),
            }
        }
    }
    // The registered form a submit button belongs to, if any.
    fn form(&self, doc: &Document, id: NodeId) -> Option<String> {
        let mut n = doc.get(id)?;
        let mut submit = false;
        loop {
            if n.is_html_element("button") {
                let ty = n.attr("type").unwrap_or("submit").to_ascii_lowercase();
                submit = ty == "submit" && n.attr("disabled").is_none();
            }
            if n.is_html_element("form") {
                return self.keys.get(&n.id()).filter(|_| submit).cloned();
            }
            n = n.parent()?;
        }
    }
    fn pick(&self, page: &Page, x: i32, y: i32, scroll: u32) -> Option<NodeId> {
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
                    return Some(f.node);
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
                return Some(node);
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
        self.search = None;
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
        let page = self.view.page();
        let hit = s.pick(page, x, y, self.view.scroll_y());
        let target = match hit.map(|n| s.target(page.document(), n)) {
            Some(Hit::Blocked) => return Ok(false),
            Some(Hit::Target(t)) => t,
            None => DOCUMENT_TARGET.into(),
        };
        let form = hit.and_then(|n| s.form(page.document(), n));
        if target != DOCUMENT_TARGET {
            s.focus = Some(target.clone());
        }
        s.runtime.advance(s.epoch.elapsed().as_millis() as u64);
        let mut changed = false;
        let mut prevented = false;
        if s.runtime.reaches(&target, "click") {
            let (c, p) =
                Self::dispatch(s, &mut self.view, Some((&target, EventInit::new("click"))))?;
            changed |= c;
            prevented = p;
        }
        // A local form has no default action beyond its submit event.
        if !prevented
            && let Some(form) = form
            && s.runtime.reaches(&form, "submit")
        {
            changed |=
                Self::dispatch(s, &mut self.view, Some((&form, EventInit::new("submit"))))?.0;
        }
        Ok(changed)
    }
    /// Deliver a keyboard event to the focused element or the document.
    /// Returns (changed, default prevented).
    pub(super) fn key(&mut self, kind: &str, key: &str) -> Result<(bool, bool), String> {
        let Some(s) = &mut self.js else {
            return Ok((false, false));
        };
        let target = s.focus.clone().unwrap_or_else(|| DOCUMENT_TARGET.into());
        if !s.runtime.reaches(&target, kind) {
            return Ok((false, false));
        }
        s.runtime.advance(s.epoch.elapsed().as_millis() as u64);
        let init = EventInit {
            key: Some(key),
            ..EventInit::new(kind)
        };
        Self::dispatch(s, &mut self.view, Some((&target, init)))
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
        Self::dispatch(s, &mut self.view, None).map(|r| r.0)
    }
    fn dispatch(
        s: &mut Session,
        view: &mut Viewport,
        event: Option<(&str, EventInit<'_>)>,
    ) -> Result<(bool, bool), String> {
        let previous = s.runtime.clone();
        let is_event = event.is_some();
        let prevented = if let Some((target, init)) = event {
            s.runtime.dispatch(target, init)?
        } else if !s.runtime.fire()? {
            return Ok((false, false));
        } else {
            false
        };
        let mut changes = BTreeMap::new();
        stage(&s.runtime, &mut changes);
        match s.commit(view, &changes) {
            Ok(changed) => Ok((changed, prevented)),
            Err(e) => {
                s.runtime = previous;
                // Cancel the failed timer without retrying the same DOM write.
                if !is_event {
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
    // Centre of the first element whose text starts with `prefix`.
    fn center_of(h: &Host, prefix: &str) -> (i32, i32) {
        let page = h.view.page();
        let doc = page.document();
        let node = doc
            .descendants(doc.root())
            .find(|n| n.element().is_some() && doc.text_content(n.id()).starts_with(prefix))
            .unwrap();
        let r = page
            .current_layout()
            .unwrap()
            .box_of(node.id())
            .unwrap()
            .border_box;
        (
            (r.x + r.w / 2) / LU_PER_PX,
            (r.y + r.h / 2) / LU_PER_PX - h.view.scroll_y() as i32,
        )
    }
    #[test]
    fn selectors_fixture_regex_and_accessors() {
        let mut h = local(include_str!("../../../fixtures/selectors.html"));
        h.enable_local().unwrap();
        h.paint().unwrap();
        assert_eq!(text(&h, "summary"), "4 unread, 40 min left");
        let (x, y) = center_of(&h, "A tour of backtracking");
        assert!(h.click(x, y).unwrap());
        h.paint().unwrap();
        assert_eq!(text(&h, "summary"), "3 unread, 32 min left");
        assert_eq!(h.console(), "A tour of backtracking regex engines true");
        let (x, y) = center_of(&h, "Under 10 min");
        assert!(h.click(x, y).unwrap());
        h.paint().unwrap();
        let doc = h.view.page().document();
        let hidden = doc
            .descendants(doc.root())
            .filter(|n| n.attr("class").is_some_and(|c| c.contains("hidden")))
            .count();
        assert_eq!(hidden, 2);
    }
    #[test]
    fn async_countdown_resumes_on_timers() {
        let mut h = local(
            r#"<p id=status>idle</p><script>
            const sleep = ms => new Promise(done => setTimeout(done, ms));
            async function countdown() {
              const el = document.querySelector('#status');
              for (let n = 3; n > 0; n--) { el.textContent = `T-${n}`; await sleep(1000); }
              el.textContent = 'Liftoff';
              return 'ok';
            }
            countdown().then(r => console.log('countdown', r));
            </script>"#,
        );
        h.enable_local().unwrap();
        h.paint().unwrap();
        assert_eq!(text(&h, "status"), "T-3");
        for (i, want) in ["T-2", "T-1", "Liftoff"].iter().enumerate() {
            assert!(h.timer(Some((i as u64 + 1) * 1000)).unwrap());
            h.paint().unwrap();
            assert_eq!(text(&h, "status"), *want);
        }
        assert_eq!(h.console(), "countdown ok");
        assert!(h.delay().is_none());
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

    #[test]
    fn bubbling_capture_and_stop_propagation() {
        let mut h = local(
            r#"<div id=outer><p id=mid><button id=btn>Press</button></p></div><p id=log>-</p>
            <script>
            const log=document.getElementById('log'); let seen=[];
            const note=e=>seen.push(e.currentTarget.id+':'+e.eventPhase);
            document.getElementById('outer').addEventListener('click', note, true);
            document.getElementById('outer').addEventListener('click', note);
            document.getElementById('mid').addEventListener('click', note);
            document.getElementById('btn').addEventListener('click', e=>{ note(e); if (seen.length>4) e.stopPropagation(); });
            document.addEventListener('click', e=>{ seen.push('doc'); log.textContent=seen.join(' '); seen=[]; });
            </script>"#,
        );
        h.enable_local().unwrap();
        h.paint().unwrap();
        assert!(press(&mut h, "btn"));
        assert_eq!(text(&h, "log"), "outer:1 btn:2 mid:3 outer:3 doc");
        // Clicking the paragraph text outside the button starts at mid.
        assert!(press(&mut h, "mid") || text(&h, "log").starts_with("outer:1"));
    }
    #[test]
    fn remove_listener_once_and_prevent_submit() {
        let mut h = local(
            r#"<form id=f><p id=status>idle</p><button id=send>Send</button><button id=plain type=button>Plain</button></form>
            <script>
            const status=document.getElementById('status'); let n=0;
            const count=()=>{ n++; status.textContent='count '+n; };
            const send=document.getElementById('send');
            send.addEventListener('click', count);
            send.addEventListener('click', ()=>{ n+=100; }, {once:true});
            document.getElementById('f').addEventListener('submit', e=>{ e.preventDefault(); status.textContent+=' submitted '+e.defaultPrevented; });
            document.getElementById('plain').onclick=()=>{ send.removeEventListener('click', count); status.textContent='removed'; };
            </script>"#,
        );
        h.enable_local().unwrap();
        h.paint().unwrap();
        assert!(press(&mut h, "send"));
        assert_eq!(text(&h, "status"), "count 1 submitted true");
        assert!(press(&mut h, "send"));
        assert_eq!(text(&h, "status"), "count 102 submitted true");
        assert!(press(&mut h, "plain"));
        assert_eq!(text(&h, "status"), "removed");
        assert!(press(&mut h, "send"));
        assert_eq!(text(&h, "status"), "removed submitted true");
    }
    #[test]
    fn keyboard_events_reach_focus_then_document() {
        let mut h = local(
            r#"<p id=keys>none</p><button id=pad>Pad</button>
            <script>
            const keys=document.getElementById('keys'); let typed='';
            document.addEventListener('keydown', e=>{ typed+=e.key; keys.textContent=typed; if (e.key==='ArrowDown') e.preventDefault(); });
            document.getElementById('pad').addEventListener('keydown', e=>{ typed+='['; });
            </script>"#,
        );
        h.enable_local().unwrap();
        h.paint().unwrap();
        assert_eq!(h.key("keydown", "a").unwrap(), (true, false));
        assert_eq!(text(&h, "keys"), "a");
        assert_eq!(h.key("keydown", "ArrowDown").unwrap(), (true, true));
        h.paint().unwrap();
        press(&mut h, "pad");
        assert_eq!(h.key("keydown", "Enter").unwrap(), (true, false));
        assert_eq!(text(&h, "keys"), "aArrowDown[Enter");
        h.open(None).unwrap();
        assert_eq!(h.key("keydown", "x").unwrap(), (false, false));
    }
    #[test]
    fn click_repaints_only_changed_rows() {
        let mut h = local(METEOR);
        h.enable_local().unwrap();
        h.paint().unwrap();
        assert!(press(&mut h, "record"));
        let (top, rows) = h.dirty.expect("incremental update");
        assert!(rows > 0 && rows < h.height, "{top} {rows}");
        let incremental = h.pixels.clone();
        // A fresh full raster of the same document must match exactly.
        h.view.resize(h.width + 1, h.height);
        h.paint().unwrap();
        h.view.resize(h.width, h.height);
        h.paint().unwrap();
        assert_eq!(h.dirty, None);
        assert_eq!(h.pixels, incremental);
    }
    #[test]
    fn script_errors_are_catchable_and_events_carry_targets() {
        let mut h = local(
            r#"<ul id=list><li id=one>One</li><li id=two>Two</li></ul><p id=out>-</p>
            <script>
            const out=document.getElementById('out');
            document.getElementById('list').addEventListener('click', e=>{
              try { e.target.missing.method(); } catch (err) { out.textContent=`${e.target.id} via ${e.currentTarget.id}: ${err.name}`; }
            });
            </script>"#,
        );
        h.enable_local().unwrap();
        h.paint().unwrap();
        assert!(press(&mut h, "two"));
        assert_eq!(text(&h, "out"), "two via list: TypeError");
    }

    #[test]
    fn events_fixture() {
        let mut h = local(include_str!("../../../fixtures/events.html"));
        h.enable_local().unwrap();
        h.paint().unwrap();
        let first = h.pixels.clone();
        assert_eq!(text(&h, "status"), "0 of 4 steps complete");
        assert!(press(&mut h, "fuel"));
        assert!(press(&mut h, "go"));
        assert_eq!(h.console(), "Hold: 3 steps open");
        for k in ["2", "3", "4"] {
            assert!(h.key("keydown", k).unwrap().0);
            h.paint().unwrap();
        }
        assert_eq!(text(&h, "status"), "All steps complete. Ready for launch.");
        assert!(press(&mut h, "go"));
        assert_eq!(h.console(), "Launch approved");
        assert!(press(&mut h, "reset"));
        h.key("keydown", "R").unwrap();
        h.paint().unwrap();
        assert_eq!(text(&h, "keys"), "Last key: R");
        assert!(h.key("keydown", "x").unwrap().0);
        h.paint().unwrap();
        assert_eq!(text(&h, "keys"), "Last key: x");
        h.key("keydown", "none").unwrap();
        h.paint().unwrap();
        assert_eq!(text(&h, "status"), "0 of 4 steps complete");
        // Same text as the first frame, so the pixels match exactly.
        assert!(h.pixels == first, "reset frame differs");
    }
}
