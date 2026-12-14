//! Privacy by default for every navigation. Runs before any network
//! request and for every redirect hop. No list download, no telemetry and
//! no per-user state: the rules are compiled into the executable.
//!
//! 1. Known redirect wrappers (search result and social link shims) are
//!    unwrapped to their HTTPS destination, so the wrapper host never sees
//!    the click.
//! 2. Tracking query parameters are removed. Other parameters keep their
//!    order and values.
//! 3. Hosts that exist to track or advertise are refused outright.
use url::Url;

/// Query parameters that only identify a click, campaign or visitor.
/// Prefix rules end in an underscore.
const TRACKING: &[&str] = &[
    "utm_",
    "fbclid",
    "gclid",
    "gclsrc",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "twclid",
    "ttclid",
    "li_fat_id",
    "igshid",
    "igsh",
    "yclid",
    "ymclid",
    "mc_cid",
    "mc_eid",
    "_hsenc",
    "_hsmi",
    "__hssc",
    "__hstc",
    "__hsfp",
    "hsctatracking",
    "mkt_tok",
    "oly_anon_id",
    "oly_enc_id",
    "vero_id",
    "vero_conv",
    "_openstat",
    "wickedid",
    "rb_clickid",
    "s_cid",
    "srsltid",
    "ga_",
    "pk_",
    "piwik_",
    "matomo_",
    "mtm_",
    "_ga",
    "_gl",
    "spm",
    "scm",
    "ref_src",
    "ref_url",
];

/// Hosts refused by suffix match on whole labels.
const BLOCKED: &[&str] = &[
    "doubleclick.net",
    "googleadservices.com",
    "googlesyndication.com",
    "google-analytics.com",
    "googletagmanager.com",
    "googletagservices.com",
    "adservice.google.com",
    "app-measurement.com",
    "connect.facebook.net",
    "pixel.facebook.com",
    "an.facebook.com",
    "analytics.twitter.com",
    "ads-twitter.com",
    "ads.linkedin.com",
    "px.ads.linkedin.com",
    "analytics.tiktok.com",
    "ads.tiktok.com",
    "bat.bing.com",
    "clarity.ms",
    "scorecardresearch.com",
    "quantserve.com",
    "quantcount.com",
    "hotjar.com",
    "hotjar.io",
    "mouseflow.com",
    "fullstory.com",
    "crazyegg.com",
    "segment.io",
    "segment.com",
    "mixpanel.com",
    "amplitude.com",
    "heap.io",
    "heapanalytics.com",
    "newrelic.com",
    "nr-data.net",
    "criteo.com",
    "criteo.net",
    "taboola.com",
    "outbrain.com",
    "adnxs.com",
    "adsrvr.org",
    "amazon-adsystem.com",
    "rubiconproject.com",
    "pubmatic.com",
    "openx.net",
    "casalemedia.com",
    "moatads.com",
    "adform.net",
    "bidswitch.net",
    "smartadserver.com",
    "yieldmo.com",
    "chartbeat.com",
    "chartbeat.net",
    "branch.io",
    "app.link",
    "adjust.com",
    "appsflyer.com",
    "kochava.com",
    "omtrdc.net",
    "demdex.net",
    "everesttech.net",
    "2o7.net",
    "krxd.net",
    "bluekai.com",
    "exelator.com",
    "rlcdn.com",
    "tapad.com",
    "mathtag.com",
    "zemanta.com",
    "media.net",
    "yandex.ru/clck",
];

/// What sanitizing changed, for the privacy counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Tracking parameters removed.
    pub params: u32,
    /// Redirect wrappers unwrapped.
    pub unwrapped: u32,
}

/// Session totals shown in the F12 panel. Never written to disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub params: u32,
    pub unwrapped: u32,
    pub blocked: u32,
    pub documents: u32,
}
impl Totals {
    pub fn add(&mut self, r: Report) {
        self.params = self.params.saturating_add(r.params);
        self.unwrapped = self.unwrapped.saturating_add(r.unwrapped);
    }
    pub fn summary(&self) -> String {
        format!(
            "Privacy  {} documents, 0 third-party requests, {} trackers blocked, {} tracking parameters removed, {} redirect wrappers skipped. No cookies, no storage, no telemetry.",
            self.documents, self.blocked, self.params, self.unwrapped
        )
    }
}

fn tracking(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    TRACKING.iter().any(|t| {
        if t.ends_with('_') {
            n.starts_with(t)
        } else {
            n == *t
        }
    })
}

/// True when the host or one of its parent domains is a known tracker.
pub fn blocked(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    BLOCKED.iter().any(|rule| {
        let (domain, path) = rule.split_once('/').unwrap_or((rule, ""));
        let host_match = host == domain || host.ends_with(&format!(".{domain}"));
        host_match && (path.is_empty() || url.path().trim_start_matches('/').starts_with(path))
    })
}

// The destination of a known redirect wrapper, if it is an HTTPS URL.
fn wrapped(url: &Url) -> Option<Url> {
    let host = url.host_str()?.to_ascii_lowercase();
    let path = url.path();
    let key = match (host.as_str(), path) {
        (h, "/url")
            if h == "google.com" || h.starts_with("www.google.") || h.starts_with("google.") =>
        {
            ["q", "url"].as_slice()
        }
        ("l.facebook.com" | "lm.facebook.com" | "l.messenger.com", "/l.php") => ["u"].as_slice(),
        ("l.instagram.com", "/") => ["u"].as_slice(),
        ("out.reddit.com", _) => ["url"].as_slice(),
        ("www.youtube.com" | "youtube.com" | "m.youtube.com", "/redirect") => ["q"].as_slice(),
        ("steamcommunity.com", "/linkfilter/") => ["url", "u"].as_slice(),
        ("www.bing.com" | "bing.com", "/ck/a") => return None,
        ("href.li", _) => {
            let rest = url.query()?;
            return Url::parse(rest).ok().filter(|u| u.scheme() == "https");
        }
        ("t.umblr.com", "/redirect") => ["z"].as_slice(),
        ("away.vk.com", "/away.php") => ["to"].as_slice(),
        ("slack-redir.net", "/link") => ["url"].as_slice(),
        ("www.linkedin.com" | "linkedin.com", "/redir/redirect") => ["url"].as_slice(),
        _ => return None,
    };
    let target = url
        .query_pairs()
        .find(|(k, _)| key.contains(&k.as_ref()))?
        .1
        .into_owned();
    Url::parse(&target).ok().filter(|u| u.scheme() == "https")
}

/// Unwrap redirect shims (at most four levels) and strip tracking
/// parameters. The result still needs the caller's HTTPS checks.
pub fn sanitize(mut url: Url) -> (Url, Report) {
    let mut report = Report::default();
    for _ in 0..4 {
        match wrapped(&url) {
            Some(next) => {
                url = next;
                report.unwrapped += 1;
            }
            None => break,
        }
    }
    if url.query().is_some() {
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let kept: Vec<_> = pairs.iter().filter(|(k, _)| !tracking(k)).collect();
        let removed = pairs.len() - kept.len();
        if removed > 0 {
            report.params += removed as u32;
            if kept.is_empty() {
                url.set_query(None);
            } else {
                url.query_pairs_mut()
                    .clear()
                    .extend_pairs(kept.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            }
        }
    }
    (url, report)
}

/// Clean a link in reader output. Absolute links lose tracking parameters
/// and redirect shims. Links to tracker hosts become plain text (None).
/// Relative links are resolved and checked again when followed.
pub fn clean_href(href: &str) -> Option<String> {
    match Url::parse(href) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => {
            let (url, _) = sanitize(url);
            (!blocked(&url)).then(|| url.to_string())
        }
        _ => Some(href.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn clean(s: &str) -> (String, Report) {
        let (u, r) = sanitize(Url::parse(s).unwrap());
        (u.to_string(), r)
    }
    #[test]
    fn strips_tracking_parameters_only() {
        assert_eq!(
            clean(
                "https://example.com/a?id=7&utm_source=x&UTM_Medium=y&fbclid=abc&q=rust+lang&gclid=1"
            ),
            (
                "https://example.com/a?id=7&q=rust+lang".into(),
                Report {
                    params: 4,
                    unwrapped: 0
                }
            )
        );
        assert_eq!(
            clean("https://example.com/?fbclid=1").0,
            "https://example.com/"
        );
        let same = "https://example.com/p?utmost=1&page=2&gclidx=3";
        assert_eq!(clean(same), (same.into(), Report::default()));
        assert_eq!(clean("https://example.com/").1, Report::default());
    }
    #[test]
    fn unwraps_redirect_shims() {
        assert_eq!(
            clean(
                "https://www.google.com/url?sa=t&url=https%3A%2F%2Fnews.example.org%2Fstory%3Futm_campaign%3Dz%26id%3D3&usg=x"
            ),
            (
                "https://news.example.org/story?id=3".into(),
                Report {
                    params: 1,
                    unwrapped: 1
                }
            )
        );
        assert_eq!(
            clean("https://l.facebook.com/l.php?u=https%3A%2F%2Fexample.com%2F&h=AT0").0,
            "https://example.com/"
        );
        assert_eq!(
            clean("https://out.reddit.com/t3_x?url=https%3A%2F%2Fexample.com%2Fx&token=1").0,
            "https://example.com/x"
        );
        assert_eq!(
            clean("https://www.youtube.com/redirect?event=video&q=https%3A%2F%2Fexample.com").0,
            "https://example.com/"
        );
        // A wrapper pointing at plain HTTP stays wrapped and later fails the
        // HTTPS check instead of being downgraded.
        assert_eq!(
            clean("https://www.google.com/url?q=http%3A%2F%2Fexample.com").1,
            Report::default()
        );
        // Ordinary pages on wrapper hosts are untouched.
        assert_eq!(
            clean("https://www.google.com/search?q=dexter").0,
            "https://www.google.com/search?q=dexter"
        );
    }
    #[test]
    fn blocks_tracker_hosts_by_label() {
        for u in [
            "https://www.google-analytics.com/collect",
            "https://stats.g.doubleclick.net/x",
            "https://connect.facebook.net/en_US/fbevents.js",
            "https://static.hotjar.com/c/hotjar.js",
            "https://GOOGLETAGMANAGER.COM./gtm.js",
            "https://yandex.ru/clck/jsredir",
        ] {
            assert!(blocked(&Url::parse(u).unwrap()), "{u}");
        }
        for u in [
            "https://example.com/",
            "https://notdoubleclick.net/",
            "https://facebook.com/",
            "https://www.google.com/",
            "https://yandex.ru/search",
            "https://media.network/",
        ] {
            assert!(!blocked(&Url::parse(u).unwrap()), "{u}");
        }
    }
    #[test]
    fn reader_links() {
        assert_eq!(
            clean_href("https://example.com/a?utm_source=rss&id=1").as_deref(),
            Some("https://example.com/a?id=1")
        );
        assert_eq!(clean_href("https://ad.doubleclick.net/click?x=1"), None);
        assert_eq!(
            clean_href("/next?utm_x=1").as_deref(),
            Some("/next?utm_x=1")
        );
        assert_eq!(
            clean_href("mailto:a@example.com").as_deref(),
            Some("mailto:a@example.com")
        );
    }
    #[test]
    fn totals_accumulate() {
        let mut t = Totals::default();
        t.add(Report {
            params: 2,
            unwrapped: 1,
        });
        t.blocked += 1;
        t.documents += 3;
        assert!(
            t.summary()
                .contains("1 trackers blocked, 2 tracking parameters removed, 1 redirect wrappers")
        );
    }
}
