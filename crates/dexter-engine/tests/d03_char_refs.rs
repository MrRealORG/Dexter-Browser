//! D03: named character references against an independent oracle
//! (regression for QA-A-001-01, partial decoding such as `&notinva;`).
//!
//! The oracle is `tests/data/entities.json`, a byte-for-byte copy of
//! <https://html.spec.whatwg.org/entities.json> (SHA-256 in engine/README),
//! read here by a small JSON reader that shares no code with the generated
//! table in `src/entities.rs` or with `tools/gen_entities.py`. Expected text
//! is computed by a brute-force longest-prefix scan over that data, written
//! independently of the engine's range-narrowing search.

use dexter_engine::parse;
use std::collections::BTreeMap;

// ----- tiny JSON reader (objects, arrays, strings, integers) ---------------

#[derive(Debug)]
enum Json {
    Object(Vec<(String, Json)>),
    Array(Vec<Json>),
    Str(String),
    Num(u64),
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) {
        self.ws();
        assert_eq!(
            self.b[self.i], c,
            "expected {} at byte {}",
            c as char, self.i
        );
        self.i += 1;
    }
    fn value(&mut self) -> Json {
        self.ws();
        match self.b[self.i] {
            b'{' => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.b[self.i] == b'}' {
                    self.i += 1;
                    return Json::Object(v);
                }
                loop {
                    self.ws();
                    let Json::Str(k) = self.value() else {
                        panic!("object key must be a string")
                    };
                    self.eat(b':');
                    v.push((k, self.value()));
                    self.ws();
                    let c = self.b[self.i];
                    self.i += 1;
                    match c {
                        b',' => {}
                        b'}' => return Json::Object(v),
                        _ => panic!("bad object at byte {}", self.i),
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.b[self.i] == b']' {
                    self.i += 1;
                    return Json::Array(v);
                }
                loop {
                    v.push(self.value());
                    self.ws();
                    let c = self.b[self.i];
                    self.i += 1;
                    match c {
                        b',' => {}
                        b']' => return Json::Array(v),
                        _ => panic!("bad array at byte {}", self.i),
                    }
                }
            }
            b'"' => {
                self.i += 1;
                let mut units: Vec<u16> = Vec::new();
                let mut s = String::new();
                loop {
                    let c = self.b[self.i];
                    self.i += 1;
                    match c {
                        b'"' => break,
                        b'\\' => {
                            let e = self.b[self.i];
                            self.i += 1;
                            let ch = match e {
                                b'u' => {
                                    let hex = std::str::from_utf8(&self.b[self.i..self.i + 4])
                                        .expect("hex");
                                    self.i += 4;
                                    units.push(u16::from_str_radix(hex, 16).expect("hex"));
                                    continue;
                                }
                                b'n' => '\n',
                                b't' => '\t',
                                b'r' => '\r',
                                b'b' => '\u{8}',
                                b'f' => '\u{c}',
                                b'/' => '/',
                                b'\\' => '\\',
                                b'"' => '"',
                                _ => panic!("bad escape"),
                            };
                            s.push_str(&String::from_utf16(&units).expect("utf16"));
                            units.clear();
                            s.push(ch);
                        }
                        _ => {
                            s.push_str(&String::from_utf16(&units).expect("utf16"));
                            units.clear();
                            // Re-read a whole UTF-8 sequence.
                            let start = self.i - 1;
                            let mut end = self.i;
                            while end < self.b.len() && (self.b[end] & 0xC0) == 0x80 {
                                end += 1;
                            }
                            s.push_str(std::str::from_utf8(&self.b[start..end]).expect("utf8"));
                            self.i = end;
                        }
                    }
                }
                s.push_str(&String::from_utf16(&units).expect("utf16"));
                Json::Str(s)
            }
            b'0'..=b'9' => {
                let start = self.i;
                while self.b[self.i].is_ascii_digit() {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.b[start..self.i]).expect("digits");
                Json::Num(t.parse().expect("number"))
            }
            c => panic!("unexpected {} at byte {}", c as char, self.i),
        }
    }
}

/// name (without `&`) -> replacement text, from the fixture.
fn oracle() -> BTreeMap<String, String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/entities.json");
    let bytes = std::fs::read(path).expect("fixture tests/data/entities.json");
    let mut r = Reader { b: &bytes, i: 0 };
    let Json::Object(entries) = r.value() else {
        panic!("top level must be an object")
    };
    r.ws();
    assert_eq!(r.i, bytes.len(), "trailing data");
    let mut map = BTreeMap::new();
    for (key, entry) in entries {
        let Json::Object(fields) = entry else {
            panic!("{key}")
        };
        let mut cps = None;
        let mut chars = None;
        for (f, v) in fields {
            match (f.as_str(), v) {
                ("codepoints", Json::Array(a)) => {
                    cps = Some(
                        a.iter()
                            .map(|n| match n {
                                Json::Num(n) => {
                                    char::from_u32(u32::try_from(*n).expect("u32")).expect("char")
                                }
                                _ => panic!("{key}"),
                            })
                            .collect::<String>(),
                    );
                }
                ("characters", Json::Str(s)) => chars = Some(s),
                _ => panic!("{key}: unexpected field {f}"),
            }
        }
        let (cps, chars) = (cps.expect("codepoints"), chars.expect("characters"));
        assert_eq!(cps, chars, "{key}: codepoints and characters disagree");
        let name = key.strip_prefix('&').expect("leading &").to_string();
        assert!(map.insert(name, cps).is_none(), "duplicate {key}");
    }
    map
}

/// Brute force: longest key of `table` that is a prefix of `s`.
fn brute_longest<'t>(table: &'t BTreeMap<String, String>, s: &str) -> Option<(&'t str, &'t str)> {
    table
        .iter()
        .filter(|(k, _)| s.starts_with(k.as_str()))
        .max_by_key(|(k, _)| k.len())
        .map(|(k, v)| (k.as_str(), v.as_str()))
}

/// Spec result for `&` + `after` in text, before any following markup.
fn expected_text(table: &BTreeMap<String, String>, after: &str) -> String {
    match brute_longest(table, after) {
        Some((k, v)) => format!("{v}{}", &after[k.len()..]),
        None => format!("&{after}"),
    }
}

fn expected_attr(table: &BTreeMap<String, String>, after: &str) -> String {
    match brute_longest(table, after) {
        Some((k, v)) => {
            let next = after[k.len()..].bytes().next();
            if !k.ends_with(';') && next.is_some_and(|n| n == b'=' || n.is_ascii_alphanumeric()) {
                format!("&{after}")
            } else {
                format!("{v}{}", &after[k.len()..])
            }
        }
        None => format!("&{after}"),
    }
}

/// Every helper parses a standards-mode document so only reference
/// diagnostics remain.
fn doc(src: &str) -> dexter_engine::Document {
    parse(&format!("<!doctype html>{src}")).expect("accepted")
}

fn body_text(src: &str) -> String {
    let doc = doc(src);
    doc.text_content(doc.body().expect("body"))
}

fn title_attr(src: &str) -> String {
    let doc = doc(src);
    let p = doc.elements_by_name("p")[0];
    doc.node(p).attr("title").expect("title").to_string()
}

fn codes(src: &str) -> Vec<(&'static str, String)> {
    doc(src)
        .diagnostics()
        .iter()
        .map(|d| (d.code, d.detail.clone()))
        .collect()
}

// ----- the QA repro and the 39 names from independent.txt -------------------

const QA_39: [&str; 39] = [
    "centerdot",
    "copysr",
    "divideontimes",
    "gtcc",
    "gtcir",
    "gtdot",
    "gtlPar",
    "gtquest",
    "gtrapprox",
    "gtrarr",
    "gtrdot",
    "gtreqless",
    "gtreqqless",
    "gtrless",
    "gtrsim",
    "ltcc",
    "ltcir",
    "ltdot",
    "lthree",
    "ltimes",
    "ltlarr",
    "ltquest",
    "ltrPar",
    "ltri",
    "ltrie",
    "ltrif",
    "notinE",
    "notindot",
    "notinva",
    "notinvb",
    "notinvc",
    "notni",
    "notniva",
    "notnivb",
    "notnivc",
    "parallel",
    "timesb",
    "timesbar",
    "timesd",
];

#[test]
fn qa_a_001_01_repro_decodes_fully_in_text_and_attribute() {
    let doc = parse("<!doctype html><p title='&notinva; &parallel;'>&notinva; &parallel;</p>")
        .expect("accepted");
    let p = doc.elements_by_name("p")[0];
    assert_eq!(doc.visible_text(doc.root()), "\u{2209} \u{2225}");
    assert_eq!(doc.node(p).attr("title"), Some("\u{2209} \u{2225}"));
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
}

#[test]
fn qa_a_001_01_all_39_reported_names_decode_in_text_and_attributes() {
    let table = oracle();
    for name in QA_39 {
        let key = format!("{name};");
        let want = table.get(&key).unwrap_or_else(|| panic!("{key} in oracle"));
        let src = format!("<p title=\"&{key}\">&{key}</p>");
        assert_eq!(body_text(&src), *want, "text {key}");
        assert_eq!(title_attr(&src), *want, "attribute {key}");
        assert!(codes(&src).is_empty(), "{key}: {:?}", codes(&src));
    }
}

#[test]
fn neighbours_of_the_fixed_names_are_unaffected() {
    let cases: [(&str, &str, usize); 10] = [
        ("&not;", "\u{AC}", 0),
        ("&notin;", "\u{2209}", 0),
        ("&not x", "\u{AC} x", 1),
        ("&notit;", "\u{AC}it;", 1),
        ("&para;", "\u{B6}", 0),
        ("&parallel", "\u{B6}llel", 1),
        ("&lt;", "<", 0),
        ("&ltx", "<x", 1),
        ("&times;", "\u{D7}", 0),
        ("&centerdot", "\u{A2}erdot", 1),
    ];
    for (src, want, errs) in cases {
        let html = format!("<p>{src}</p>");
        assert_eq!(body_text(&html), want, "{src}");
        let c = codes(&html);
        assert_eq!(c.len(), errs, "{src}: {c:?}");
        assert!(
            c.iter()
                .all(|(code, _)| *code == "missing-semicolon-after-character-reference"),
            "{src}: {c:?}"
        );
    }
    // The diagnostic names the legacy reference that was used.
    assert_eq!(
        codes("<p>&notit;"),
        vec![(
            "missing-semicolon-after-character-reference",
            "not".to_string()
        )]
    );
}

#[test]
fn semicolonless_legacy_names_in_text_versus_attributes() {
    // Text: decoded with a diagnostic, however the name continues.
    assert_eq!(body_text("<p>&copy2 &ampx &not=</p>"), "\u{A9}2 &x \u{AC}=");
    // Attribute: kept as written when followed by `=` or an alphanumeric,
    // decoded otherwise; names with `;` always decode.
    assert_eq!(
        title_attr("<p title='&copy2 &ampx &not= &copy &not;x &notin;='>"),
        "&copy2 &ampx &not= \u{A9} \u{AC}x \u{2209}="
    );
    assert_eq!(
        codes("<p title='&copy2 &not='>"),
        Vec::<(&str, String)>::new(),
        "the historical attribute rule reports nothing"
    );
    assert_eq!(
        codes("<p title='&copy'>").first().map(|c| c.0),
        Some("missing-semicolon-after-character-reference")
    );
}

#[test]
fn multi_code_point_references() {
    let cases = [
        ("NotEqualTilde;", "\u{2242}\u{338}"),
        ("nvlt;", "<\u{20D2}"),
        ("bne;", "=\u{20E5}"),
        ("fjlig;", "fj"),
        ("ThickSpace;", "\u{205F}\u{200A}"),
        ("acE;", "\u{223E}\u{333}"),
    ];
    for (name, want) in cases {
        let src = format!("<p title='&{name}'>&{name}</p>");
        assert_eq!(body_text(&src), want, "{name}");
        assert_eq!(title_attr(&src), want, "{name}");
    }
}

#[test]
fn unknown_names_stay_literal_with_one_diagnostic() {
    let src = "<p>&zzzz; &Zeta2; &bogus x</p>";
    assert_eq!(body_text(src), "&zzzz; &Zeta2; &bogus x");
    assert_eq!(
        codes(src),
        vec![
            ("unknown-named-character-reference", "zzzz".to_string()),
            ("unknown-named-character-reference", "Zeta2".to_string()),
        ]
    );
}

// ----- full sweep against the oracle -----------------------------------------

#[test]
fn oracle_has_the_expected_shape() {
    let t = oracle();
    assert_eq!(t.len(), 2231);
    assert_eq!(t.keys().filter(|k| k.ends_with(';')).count(), 2125);
    assert_eq!(t.keys().filter(|k| !k.ends_with(';')).count(), 106);
    assert_eq!(t.values().filter(|v| v.chars().count() == 2).count(), 93);
}

#[test]
fn every_name_decodes_in_text_and_attributes() {
    const SEP: char = '\u{E000}';
    let table = oracle();
    assert!(table.values().all(|v| !v.contains(SEP)));
    let mut text = String::from("<p>");
    let mut expected = Vec::new();
    for (name, value) in &table {
        // Each reference is followed by a separator that cannot extend a
        // name and appears in no replacement text (some contain `|`).
        text.push('&');
        text.push_str(name);
        text.push(SEP);
        expected.push(value.clone());
    }
    text.push_str("</p>");
    let got = body_text(&text);
    let got: Vec<&str> = got.split(SEP).collect();
    assert_eq!(got.len(), expected.len() + 1);
    let bad: Vec<_> = table
        .keys()
        .zip(got.iter().zip(&expected))
        .filter(|(_, (g, e))| **g != e.as_str())
        .map(|(k, (g, e))| format!("{k}: got {g:?} want {e:?}"))
        .collect();
    assert!(bad.is_empty(), "{} mismatches: {bad:?}", bad.len());

    for (name, value) in &table {
        let src = format!("<p title=\"&{name} \">");
        assert_eq!(title_attr(&src), format!("{value} "), "attribute &{name}");
    }
}

#[test]
fn every_name_with_a_continuation_follows_longest_match() {
    // For each name, try it followed by an alphanumeric, by `=`, by `;` and
    // with its last byte removed: the cases where a shorter name could win.
    let table = oracle();
    for name in table.keys() {
        let base = name.strip_suffix(';').unwrap_or(name);
        for after in [
            format!("{base}x"),
            format!("{base}Q;"),
            format!("{base}="),
            format!("{base};"),
            base[..base.len() - 1].to_string(),
        ] {
            let text = format!("<p>&{after} </p>");
            assert_eq!(
                body_text(&text),
                format!("{} ", expected_text(&table, &after)),
                "text &{after}"
            );
            let attr = format!("<p title='&{after} '>");
            assert_eq!(
                title_attr(&attr),
                format!("{} ", expected_attr(&table, &after)),
                "attribute &{after}"
            );
        }
    }
}
