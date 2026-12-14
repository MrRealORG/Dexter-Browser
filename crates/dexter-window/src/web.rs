//! Opt-in public HTTPS reader. One document per request. No subresources.
use dexter_engine::{Document, LU_PER_PX, NodeRef, Page, ParseOptions};
use std::{
    io::Read,
    net::IpAddr,
    time::{Duration, Instant},
};
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};
use url::Url;
pub const MAX: usize = 3 * 1024 * 1024;

pub fn address(input: &str) -> Result<Url, String> {
    let s = input.trim();
    if s.is_empty() || s.len() > 4096 || s.contains(['\\', '\r', '\n', '\t']) {
        return Err("Enter an HTTPS address.".into());
    }
    let url = if s.contains("://") {
        Url::parse(s)
    } else {
        Url::parse(&format!("https://{s}"))
    };
    checked(url.map_err(|_| "Invalid address")?)
}
/// Parse an address, unwrap redirect shims, strip tracking parameters and
/// refuse known tracker hosts before any request is made.
pub fn navigate(input: &str) -> Result<(Url, crate::privacy::Report), String> {
    let (url, report) = crate::privacy::sanitize(address(input)?);
    Ok((guard(url)?, report))
}
// Re-check a sanitized URL, including every redirect hop.
fn guard(url: Url) -> Result<Url, String> {
    let url = checked(url)?;
    if crate::privacy::blocked(&url) {
        return Err(format!(
            "Blocked {}: a known tracking or advertising host. Dexter never contacts it.",
            url.host_str().unwrap_or("")
        ));
    }
    Ok(url)
}
fn checked(mut u: Url) -> Result<Url, String> {
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port_or_known_default() != Some(443)
        || u.as_str().len() > 4096
        || !u.domain().is_some_and(|d| {
            d.contains('.')
                && !d.ends_with('.')
                && !d.ends_with(".local")
                && !d.ends_with(".localhost")
        })
    {
        return Err("Use a public HTTPS hostname with no credentials or custom port.".into());
    }
    u.set_fragment(None);
    Ok(u)
}
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, _, _] = v.octets();
            !(v.is_loopback()
                || v.is_private()
                || v.is_link_local()
                || v.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && (64..128).contains(&b))
                || (a == 198 && (18..=19).contains(&b))
                || (a == 192 && (b == 0 || b == 88)))
        }
        IpAddr::V6(v) => {
            let [a, b, ..] = v.segments();
            a & 0xe000 == 0x2000
                && a != 0x2002
                && !(a == 0x2001 && (b < 0x200 || b == 0xdb8))
                && a != 0x3fff
        }
    }
}
#[derive(Debug)]
struct PublicDns;
impl Resolver for PublicDns {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addrs = DefaultResolver::default().resolve(uri, config, timeout)?;
        let mut result = self.empty();
        for addr in addrs.iter().filter(|a| a.port() == 443 && public(a.ip())) {
            result.push(*addr);
        }
        if result.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(result)
    }
}

// Ring is selected for the small cross-platform preview. Its provider
// supports classical TLS, not the optional post-quantum groups.
#[allow(deprecated)]
fn client(budget: Duration, roots: ureq::tls::RootCerts, dns: impl Resolver) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .proxy(None)
        .https_only(true)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("DexterReader/0.2")
        .timeout_global(Some(budget))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(roots)
                .unversioned_rustls_crypto_provider(std::sync::Arc::new(
                    rustls::crypto::ring::default_provider(),
                ))
                .build(),
        )
        .build();
    ureq::Agent::with_parts(config, DefaultConnector::default(), dns)
}
pub fn fetch(url: Url) -> Result<(Url, String), String> {
    request(url, |budget| {
        client(budget, ureq::tls::RootCerts::WebPki, PublicDns)
    })
}

fn request(mut url: Url, make: impl Fn(Duration) -> ureq::Agent) -> Result<(Url, String), String> {
    let deadline = Instant::now() + Duration::from_secs(20);
    for _ in 0..5 {
        let budget = deadline
            .checked_duration_since(Instant::now())
            .ok_or("Request timed out")?;
        let agent = make(budget);
        let mut res = agent
            .get(url.as_str())
            .header("Accept", "text/html,application/xhtml+xml")
            .call()
            .map_err(|e| format!("HTTPS request failed: {e}"))?;
        if matches!(res.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            let loc = res
                .headers()
                .get("Location")
                .and_then(|s| s.to_str().ok())
                .ok_or("Missing redirect destination")?;
            let next = checked(url.join(loc).map_err(|_| "Invalid redirect")?)?;
            url = guard(crate::privacy::sanitize(next).0)?;
            continue;
        }
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status()));
        }
        let kind = res
            .headers()
            .get("Content-Type")
            .and_then(|s| s.to_str().ok())
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !matches!(kind.as_str(), "text/html" | "application/xhtml+xml") {
            return Err("This preview only opens HTML pages.".into());
        }
        let mut data = Vec::new();
        res.body_mut()
            .as_reader()
            .take((MAX + 1) as u64)
            .read_to_end(&mut data)
            .map_err(|_| "Could not read page")?;
        return Ok((url, reader(&data)?));
    }
    Err("Too many redirects".into())
}
fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}
fn inert(n: NodeRef<'_>) -> bool {
    n.attr("hidden").is_some()
        || n.attr("aria-hidden")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
        || matches!(
            n.element_name(),
            Some(
                "script"
                    | "style"
                    | "template"
                    | "svg"
                    | "canvas"
                    | "iframe"
                    | "object"
                    | "video"
                    | "audio"
                    | "select"
                    | "textarea"
                    | "button"
                    | "head"
                    | "noscript"
                    | "noembed"
                    | "noframes"
            )
        )
}

// Only promote a landmark reachable through visible ancestors. Keep all
// other readable content available after it, including site navigation.
fn focus(doc: &Document, root: dexter_engine::NodeId) -> Option<NodeRef<'_>> {
    let mut it = doc.descendants(root);
    let mut article = None;
    let mut count = 0;
    while let Some(n) = it.next() {
        if n.element().is_none() {
            continue;
        }
        if inert(n) {
            it.skip_subtree();
            continue;
        }
        if n.is_html_element("main") || n.attr("role") == Some("main") {
            return Some(n);
        }
        if n.is_html_element("article") {
            article = Some(n);
            count += 1
        }
    }
    if count == 1 { article } else { None }
}

#[derive(Default)]
struct Writer {
    html: String,
    last: Option<char>,
    boundary: bool,
    skip: Option<dexter_engine::NodeId>,
}
impl Writer {
    fn text(&mut self, s: &str, pre: bool) -> bool {
        if s.is_empty() {
            return false;
        }
        if self.boundary
            && !pre
            && self
                .last
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | '!' | '?' | ')' | ':'))
            && s.starts_with(char::is_alphanumeric)
        {
            self.html.push(' ')
        }
        self.last = s.chars().next_back();
        self.boundary = false;
        escape(s, &mut self.html);
        !s.trim().is_empty()
    }
    fn copy(&mut self, n: NodeRef<'_>, depth: usize, pre: bool) -> Result<bool, String> {
        if self.html.len() > MAX || depth > 128 {
            return Err("Page too large or deep for reader mode".into());
        }
        if self.skip == Some(n.id()) || inert(n) {
            return Ok(false);
        }
        if let Some(s) = n.text() {
            return Ok(self.text(s, pre));
        }
        let name = n.element_name().unwrap_or("");
        let boundary = matches!(name, "a" | "span" | "img" | "td" | "th" | "summary");
        let block = matches!(
            name,
            "p" | "div"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "section"
                | "header"
                | "footer"
                | "main"
                | "nav"
                | "article"
                | "li"
                | "tr"
                | "pre"
                | "blockquote"
                | "ul"
                | "ol"
        );
        let old = (self.html.len(), self.last, self.boundary);
        if block {
            self.last = None
        }
        self.boundary |= boundary;
        let tag = match name {
            "img" => {
                let shown = self.text(n.attr("alt").unwrap_or(""), pre);
                self.boundary = true;
                return Ok(shown);
            }
            "br" | "hr" => {
                self.html.push_str("<br>");
                self.last = None;
                return Ok(false);
            }
            "a" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "strong" | "b" | "blockquote"
            | "code" | "pre" | "ul" | "ol" | "li" | "div" | "article" | "section" | "header"
            | "footer" | "main" | "nav" => name,
            "tr" | "dl" | "dt" | "dd" | "aside" | "summary" => "div",
            _ => "",
        };
        if tag == "a" && !pre && self.html.ends_with("</a>") {
            self.html.push_str("  /  ");
            self.last = None;
        }
        if !tag.is_empty() {
            self.html.push('<');
            self.html.push_str(tag);
            if tag == "a"
                && let Some(href) = n.attr("href").map(str::trim)
                && href.len() <= 4096
                && !href.is_empty()
                && !href.starts_with('#')
                && let Some(href) = crate::privacy::clean_href(href)
            {
                self.html.push_str(" href=\"");
                escape(&href, &mut self.html);
                self.html.push('"');
            }
            self.html.push('>');
        }
        let mut visible = false;
        for child in n.children() {
            visible |= self.copy(child, depth + 1, pre || name == "pre")?;
        }
        if !visible && (block || tag == "a") {
            self.html.truncate(old.0);
            self.last = old.1;
            self.boundary = old.2;
            return Ok(false);
        }
        if !tag.is_empty() {
            self.html.push_str("</");
            self.html.push_str(tag);
            self.html.push('>')
        }
        if block {
            self.last = None
        }
        self.boundary |= boundary;
        Ok(visible)
    }
}
pub fn reader(bytes: &[u8]) -> Result<String, String> {
    let mut opts = ParseOptions::default();
    opts.limits.max_input_bytes = MAX;
    opts.limits.max_depth = 128;
    opts.limits.max_nodes = 60000;
    opts.limits.max_attributes = 64;
    opts.limits.max_diagnostics = 64;
    let doc = dexter_engine::parse_bytes(bytes, &opts).map_err(|e| e.to_string())?;
    if doc.node_limit_reached() {
        return Err("The document exceeds the reader node budget.".into());
    }
    let root = doc.body().ok_or("Missing page body")?;
    let mut page = Writer {
        html: String::from(
            "<!doctype html><style>body{font-family:serif;background:#fcfcfa;color:#142639;max-width:752px;margin:0 auto;padding:22px 28px;font-size:18px;line-height:1.48}a[href]{color:#095ab6}pre,code{font-family:monospace;font-size:15px}ul,ol{padding-left:16px;margin:8px 0}li{margin:4px 0}h1,h2,h3{line-height:1.18;margin:16px 0 10px}h1{font-size:36px}p{margin:8px 0 14px}nav,footer{font-size:16px;color:#405071}.more{border-top:2px solid #c9d6df;color:#426172;padding:12px 0 4px;margin-top:24px;font-weight:bold;font-size:13px;font-family:Arial,sans-serif}</style><body>",
        ),
        ..Writer::default()
    };
    let original = page.html.len();
    if !inert(doc.node(root))
        && let Some(main) = focus(&doc, root)
    {
        if page.copy(main, 0, false)? {
            page.skip = Some(main.id())
        } else {
            page.html.truncate(original)
        }
    }
    let end = page.html.len();
    if page.skip.is_some() {
        page.html
            .push_str("<div class=more>MORE FROM THIS PAGE</div>");
        page.last = None;
    }
    if !page.copy(doc.node(root), 0, false)? {
        page.html.truncate(end)
    }
    let html = page.html;
    if html.len() > MAX {
        return Err("Reader output too large".into());
    }
    Ok(html)
}
pub fn link(page: &Page, x: i32, y: i32, scroll: u32) -> Option<&str> {
    let tree = page.current_layout()?;
    let x = x.saturating_mul(LU_PER_PX);
    let y = y.saturating_add(scroll as i32).saturating_mul(LU_PER_PX);
    for line in tree.lines().iter().rev() {
        if y < line.rect.y || y >= line.rect.bottom() {
            continue;
        }
        for f in &tree.fragments()[line.fragments.start as usize..line.fragments.end as usize] {
            if x >= f.x && x < f.x.saturating_add(f.width) {
                let mut n = page.document().node(f.node);
                while let Some(parent) = n.parent() {
                    if parent.is_html_element("a") {
                        return parent.attr("href");
                    }
                    n = parent;
                }
            }
        }
    }
    None
}
pub fn display(html: &str) -> Result<Document, String> {
    let doc = dexter_engine::parse(html).map_err(|e| e.to_string())?;
    if doc.visible_text(doc.root()).trim().is_empty() {
        return Err("No readable text. This site may require JavaScript.".into());
    }
    Ok(doc)
}

// The raw response is parsed in a short-lived helper process. It has the
// user's privileges: this is crash separation, not a security sandbox.
pub fn worker_mode() -> bool {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--reader-worker")) {
        return false;
    }
    let mut input = String::new();
    let result = std::io::stdin()
        .take(4097)
        .read_to_string(&mut input)
        .map_err(|e| e.to_string())
        .and_then(|_| address(&input))
        .and_then(fetch);
    match result {
        Ok((url, html)) => print!("{url}\n{html}"),
        Err(e) => print!("!\n{}", e.chars().take(512).collect::<String>()),
    }
    true
}

pub fn isolated(url: &Url) -> Result<(Url, String), String> {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut cmd = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    cmd.arg("--reader-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let input = child
        .stdin
        .take()
        .ok_or("Reader input unavailable")?
        .write_all(url.as_str().as_bytes());
    let mut out = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or("No reader output")?
        .take((MAX + 4098) as u64)
        .read_to_end(&mut out);
    if out.len() > MAX + 4097 || read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if input.is_err() || read.is_err() || !status.success() {
        return Err("HTTPS worker failed".into());
    }
    let s = String::from_utf8(out).map_err(|_| "Invalid response encoding")?;
    let (head, body) = s.split_once('\n').ok_or("No reader output")?;
    if head == "!" {
        return Err(body.into());
    }
    if body.len() > MAX {
        return Err("Reader response too large".into());
    }
    Ok((address(head)?, body.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries() {
        for s in [
            "file:///c:/test",
            "http://example.org",
            "https://localhost",
            "https://127.0.0.1/",
            "https://example.org:8443",
            "https://name:pass@example.org",
            "javascript:alert(1)",
            "https://[::1]",
        ] {
            assert!(address(s).is_err(), "{s}");
        }
        assert_eq!(
            address("example.org/path#id").unwrap().as_str(),
            "https://example.org/path"
        );
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "169.254.169.254",
            "192.168.1.2",
            "::1",
            "fe80::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(!public(ip.parse().unwrap()));
        }
        assert!(public("8.8.8.8".parse().unwrap()));
    }
    #[test]
    fn main_first_without_dropped_links() {
        let s = reader(include_bytes!("../../../fixtures/reader-landmarks.html")).unwrap();
        assert!(s.find("Atlas of dark").unwrap() < s.find("Explore the atlas").unwrap());
        assert_eq!(s.matches("Atlas of dark").count(), 1);
        assert!(s.contains("Places Browse every site"));
        assert_eq!(s.matches("<li>").count(), 2);
        let doc = display(&s).unwrap();
        let t = doc.text_content(doc.body().unwrap());
        assert!(
            t.contains("Site map  /  Observation log") && t.contains("Contribute  /  About us")
        );
        assert_eq!(doc.elements_by_name("a").len(), 5);
    }
    #[test]
    fn landmarks_respect_inert_ancestors_and_fallback() {
        for html in [
            "<template><main>secret</main></template><p>read</p>",
            "<div hidden><article>secret</article></div><p>read</p>",
            "<p>read</p><main><script>secret</script></main>",
        ] {
            let s = reader(html.as_bytes()).unwrap();
            assert!(s.contains("read") && !s.contains("secret") && !s.contains("MORE FROM"));
        }
        let s = reader(b"<nav>links</nav><div role=main>primary</div>").unwrap();
        assert!(s.find("primary").unwrap() < s.find("links").unwrap());
        let s = reader(b"<header>top</header><article>1</article><article>2</article>").unwrap();
        assert!(!s.contains("MORE FROM"));
    }
    #[test]
    fn readable_links() {
        let body=reader(br#"<script>not shown</script><style>p{display:none}</style><p>Hello <a href='/next?q=1&amp;x=2'><b>here</b></a><span hidden>no</span><img alt=' pic' src='foo'></p>"#).unwrap();
        assert!(
            !body.contains("not shown") && !body.contains("display:none") && !body.contains("src=")
        );
        let mut p = Page::new(display(&body).unwrap());
        let layout = p.layout(480, 240).unwrap();
        let f = layout
            .fragments()
            .iter()
            .find(|f| layout.fragment_text(f).contains("here"))
            .unwrap();
        let (x, y) = (f.x / 64 + 3, f.y / 64 - 3);
        assert_eq!(link(&p, x, y, 0), Some("/next?q=1&x=2"));
        assert!(link(&p, x, y, 1000).is_none());
        assert!(display(&reader(b"<script>a()</script>").unwrap()).is_err());
    }
    #[test]
    fn reader_links_are_private() {
        let body = reader(
            br#"<p><a href="https://news.example/s?id=4&utm_medium=social&fbclid=z">story</a>
            <a href="https://www.google.com/url?q=https%3A%2F%2Fexample.org%2F">shim</a>
            <a href="https://ad.doubleclick.net/c?x=1">ad</a></p>"#,
        )
        .unwrap();
        assert!(
            body.contains("href=\"https://news.example/s?id=4\""),
            "{body}"
        );
        assert!(body.contains("href=\"https://example.org/\""));
        assert!(!body.contains("doubleclick") && body.contains("ad"));
    }
    #[test]
    fn navigation_is_sanitized_before_any_request() {
        let (u, r) = navigate("example.com/p?utm_source=x&q=1").unwrap();
        assert_eq!(u.as_str(), "https://example.com/p?q=1");
        assert_eq!(r.params, 1);
        let e = navigate("https://www.googletagmanager.com/gtm.js?id=1").unwrap_err();
        assert!(e.starts_with("Blocked www.googletagmanager.com"), "{e}");
        // A shim cannot smuggle a non-public or plain HTTP destination.
        assert!(navigate("https://www.google.com/url?q=https%3A%2F%2Flocalhost%2F").is_err());
        let (u, _) =
            navigate("https://l.facebook.com/l.php?u=https%3A%2F%2Fexample.net%2F").unwrap();
        assert_eq!(u.as_str(), "https://example.net/");
    }
}

#[cfg(test)]
mod local_tls {
    use super::*;
    #[derive(Debug)]
    struct TestResolver(u16);
    impl Resolver for TestResolver {
        fn resolve(
            &self,
            uri: &ureq::http::Uri,
            _: &ureq::config::Config,
            _: NextTimeout,
        ) -> Result<ResolvedSocketAddrs, ureq::Error> {
            assert_eq!(uri.host(), Some("reader.test"));
            let mut list = self.empty();
            list.push(([127, 0, 0, 1], self.0).into());
            Ok(list)
        }
    }
    #[test]
    #[ignore = "run with python3 tools/test_https.py"]
    fn local_certificate_and_redirects() {
        use ureq::tls::{Certificate, RootCerts};
        let port = std::env::var("DEXTER_TEST_PORT").unwrap().parse().unwrap();
        let der = std::fs::read(std::env::var("DEXTER_TEST_CA").unwrap()).unwrap();
        let ca = RootCerts::new_with_certs(&[Certificate::from_der(der.leak())]);
        let get = |path: &str, roots: RootCerts| {
            request(address(&format!("reader.test/{path}")).unwrap(), |time| {
                client(time, roots.clone(), TestResolver(port))
            })
        };
        assert!(get("page", RootCerts::WebPki).is_err());
        let (u, body) = get("start", ca.clone()).unwrap();
        assert_eq!(u.path(), "/page");
        assert!(body.contains("Live reader test") && !body.contains("hidden code"));
        assert!(get("loop", ca.clone()).unwrap_err().contains("Too many"));
        assert!(get("downgrade", ca.clone()).unwrap_err().contains("HTTPS"));
        assert!(
            get("binary", ca.clone())
                .unwrap_err()
                .contains("only opens HTML")
        );
        assert!(get("large", ca).is_err());
    }
}
