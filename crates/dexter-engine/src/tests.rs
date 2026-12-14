//! Unit tests for crate-internal pieces (tokenizer, entity table, doctype
//! modes, compact links). Public behaviour is tested in `tests/`.

use crate::QuirksMode;
use crate::diagnostics::Sink;
use crate::dom::{Attribute, Idx};
use crate::entities::{self, COUNT, MAX_NAME_LEN, MAX_VALUE_LEN, longest_match, lookup};
use crate::tokenizer::{DoctypeToken, State, Tag, Token, Tokenizer};
use crate::tree_builder::doctype_mode;

fn tokens_in(
    input: &str,
    state: State,
    last_start: Option<&str>,
) -> (Vec<Token>, Vec<&'static str>) {
    // Prime the "last start tag" by tokenizing that start tag first, then
    // switch state the way the tree builder would.
    let primed = match last_start {
        Some(tag) => format!("<{tag}>{input}"),
        None => input.to_string(),
    };
    let mut t = Tokenizer::new(&primed, 256, Sink::new(1000));
    if last_start.is_some() {
        let (first, _) = t.next_token();
        assert!(matches!(first, Token::StartTag(_)));
    }
    t.set_state(state);
    drain(t)
}

fn drain(mut t: Tokenizer<'_>) -> (Vec<Token>, Vec<&'static str>) {
    let mut out = Vec::new();
    loop {
        let (tok, _) = t.next_token();
        let eof = tok == Token::Eof;
        out.push(tok);
        if eof {
            break;
        }
        assert!(out.len() < 10_000, "tokenizer did not terminate");
    }
    let codes = t.sink.items.iter().map(|d| d.code).collect();
    (out, codes)
}

fn tokens(input: &str) -> (Vec<Token>, Vec<&'static str>) {
    tokens_in(input, State::Data, None)
}

fn chars(s: &str) -> Token {
    Token::Characters(s.to_string())
}

fn start(name: &str, attrs: &[(&str, &str)], self_closing: bool) -> Token {
    Token::StartTag(Tag {
        name: name.to_string(),
        attrs: attrs
            .iter()
            .map(|(n, v)| Attribute {
                name: n.to_string(),
                value: v.to_string(),
            })
            .collect(),
        self_closing,
    })
}

fn end(name: &str) -> Token {
    Token::EndTag(Tag {
        name: name.to_string(),
        attrs: vec![],
        self_closing: false,
    })
}

#[test]
#[cfg(target_pointer_width = "64")]
fn nodes_stay_compact() {
    // A-001 nodes were 96 bytes; boxing the doctype and the attribute list
    // brought them to 72 (Dexter-A-002, memory observation in the review).
    assert!(std::mem::size_of::<crate::dom::Node>() <= 72);
}

#[test]
fn compact_links_are_four_bytes() {
    assert_eq!(std::mem::size_of::<Option<Idx>>(), 4);
    assert_eq!(Idx::new(0).get(), 0);
    assert_eq!(Idx::new(12345).get(), 12345);
}

#[test]
fn entity_table_is_sorted_unique_and_complete() {
    assert_eq!(COUNT, 2231);
    for i in 1..COUNT {
        let (a, b) = (entities::name(i - 1), entities::name(i));
        assert!(a.as_bytes() < b.as_bytes(), "{a} !< {b}");
    }
    let mut legacy = 0;
    let mut two = 0;
    let mut longest = 0;
    let mut longest_value = 0;
    for i in 0..COUNT {
        let (n, v) = (entities::name(i), entities::value(i));
        let base = n.strip_suffix(';').unwrap_or(n);
        assert!(
            !base.is_empty() && base.bytes().all(|b| b.is_ascii_alphanumeric()),
            "{n}"
        );
        if !n.ends_with(';') {
            legacy += 1;
            assert_eq!(lookup(&format!("{n};")), Some(v), "{n} has a ; form");
        }
        match v.chars().count() {
            1 => {}
            2 => two += 1,
            k => panic!("{n} expands to {k} chars"),
        }
        longest = longest.max(n.len());
        longest_value = longest_value.max(v.len());
        assert_eq!(lookup(n), Some(v));
        assert_eq!(longest_match(n.as_bytes()), Some((n.len(), v)), "{n}");
    }
    assert_eq!(legacy, 106);
    assert_eq!(two, 93);
    assert_eq!(longest, MAX_NAME_LEN);
    assert_eq!(MAX_NAME_LEN, "CounterClockwiseContourIntegral;".len());
    assert_eq!(longest_value, MAX_VALUE_LEN);
    assert_eq!(lookup("amp;"), Some("&"));
    assert_eq!(lookup("amp"), Some("&"));
    assert_eq!(lookup("hellip"), None, "hellip requires a semicolon");
    assert_eq!(lookup("hellip;"), Some("\u{2026}"));
    assert_eq!(lookup("lang;"), Some("\u{27E8}"));
    assert_eq!(lookup("notinva;"), Some("\u{2209}"));
    assert_eq!(lookup("NotEqualTilde;"), Some("\u{2242}\u{338}"));
    assert_eq!(lookup("nosuch;"), None);
}

#[test]
fn longest_match_prefers_the_longest_name() {
    assert_eq!(longest_match(b"notinva; x"), Some((8, "\u{2209}")));
    assert_eq!(longest_match(b"notin; x"), Some((6, "\u{2209}")));
    assert_eq!(longest_match(b"notin x"), Some((3, "\u{AC}")));
    assert_eq!(longest_match(b"notit;"), Some((3, "\u{AC}")));
    assert_eq!(longest_match(b"parallel;"), Some((9, "\u{2225}")));
    assert_eq!(longest_match(b"parallel"), Some((4, "\u{B6}")));
    assert_eq!(longest_match(b"para;"), Some((5, "\u{B6}")));
    assert_eq!(longest_match(b"ltimes;"), Some((7, "\u{22C9}")));
    assert_eq!(longest_match(b"amp"), Some((3, "&")));
    assert_eq!(longest_match(b"am"), None);
    assert_eq!(longest_match(b"zzz;"), None);
    assert_eq!(longest_match(b""), None);
    assert_eq!(longest_match(b";"), None);
    let long = "CounterClockwiseContourIntegral;";
    assert_eq!(longest_match(long.as_bytes()), Some((32, "\u{2233}")));
    // Only MAX_NAME_LEN bytes are examined, however long the run.
    let run = "a".repeat(10_000);
    assert_eq!(longest_match(run.as_bytes()), None);
}

#[test]
fn tokenizes_tags_attributes_and_text() {
    let (t, errs) = tokens(r#"<DiV Class="a" id='b' data-x=c hidden>Hi</div>"#);
    assert_eq!(
        t,
        vec![
            start(
                "div",
                &[("class", "a"), ("id", "b"), ("data-x", "c"), ("hidden", "")],
                false
            ),
            chars("Hi"),
            end("div"),
            Token::Eof
        ]
    );
    assert!(errs.is_empty(), "{errs:?}");
}

#[test]
fn duplicate_attributes_keep_the_first() {
    let (t, errs) = tokens(r#"<p id=1 ID=2 id="3">"#);
    assert_eq!(t[0], start("p", &[("id", "1")], false));
    assert_eq!(errs, vec!["duplicate-attribute", "duplicate-attribute"]);
}

#[test]
fn self_closing_flag_and_solidus_errors() {
    let (t, _) = tokens("<br/><img / src=x>");
    assert_eq!(t[0], start("br", &[], true));
    assert_eq!(t[1], start("img", &[("src", "x")], false));
    let (t, errs) = tokens("</p/>");
    assert_eq!(t[0], end("p"));
    assert_eq!(errs, vec!["end-tag-with-trailing-solidus"]);
}

#[test]
fn end_tag_attributes_are_dropped() {
    let (t, errs) = tokens("</p class=x>");
    assert_eq!(t[0], end("p"));
    assert_eq!(errs, vec!["end-tag-with-attributes"]);
}

#[test]
fn comments_including_malformed_forms() {
    let (t, errs) = tokens("<!-- a -- b --><!----><!--><!--->x<!-- <!-- n --><!--a--!>");
    assert_eq!(
        t,
        vec![
            Token::Comment(" a -- b ".into()),
            Token::Comment("".into()),
            Token::Comment("".into()),
            Token::Comment("".into()),
            chars("x"),
            Token::Comment(" <!-- n ".into()),
            Token::Comment("a".into()),
            Token::Eof
        ]
    );
    assert_eq!(
        errs,
        vec![
            "abrupt-closing-of-empty-comment",
            "abrupt-closing-of-empty-comment",
            "nested-comment",
            "incorrectly-closed-comment"
        ]
    );
}

#[test]
fn bogus_comments() {
    let (t, errs) = tokens("<?xml version=1?></ x><!x>");
    assert_eq!(
        t,
        vec![
            Token::Comment("?xml version=1?".into()),
            Token::Comment(" x".into()),
            Token::Comment("x".into()),
            Token::Eof
        ]
    );
    assert_eq!(
        errs,
        vec![
            "unexpected-question-mark-instead-of-tag-name",
            "invalid-first-character-of-tag-name",
            "incorrectly-opened-comment"
        ]
    );
}

#[test]
fn eof_inside_comment_and_tag() {
    let (t, errs) = tokens("a<!-- unterminated");
    assert_eq!(
        t,
        vec![
            chars("a"),
            Token::Comment(" unterminated".into()),
            Token::Eof
        ]
    );
    assert_eq!(errs, vec!["eof-in-comment"]);
    let (t, errs) = tokens("a<div class=\"x");
    assert_eq!(t, vec![chars("a"), Token::Eof]);
    assert_eq!(errs, vec!["eof-in-tag"]);
    let (t, errs) = tokens("a<");
    assert_eq!(t, vec![chars("a<"), Token::Eof]);
    assert_eq!(errs, vec!["eof-before-tag-name"]);
    let (t, _) = tokens("a</");
    assert_eq!(t, vec![chars("a</"), Token::Eof]);
}

#[test]
fn less_than_not_followed_by_a_name_is_text() {
    let (t, errs) = tokens("1 < 2 <3 </>");
    assert_eq!(t, vec![chars("1 < 2 <3 "), Token::Eof]);
    assert_eq!(
        errs,
        vec![
            "invalid-first-character-of-tag-name",
            "invalid-first-character-of-tag-name",
            "missing-end-tag-name"
        ]
    );
}

#[test]
fn named_character_references() {
    let (t, errs) = tokens("&amp;&lt;&gt;&quot;&apos;&nbsp;&copy;&hellip;&euro;");
    assert_eq!(t[0], chars("&<>\"'\u{A0}\u{A9}\u{2026}\u{20AC}"));
    assert!(errs.is_empty());
    // legacy names without semicolon, longest match
    let (t, errs) = tokens("&copy2 &notit; &ampx");
    assert_eq!(t[0], chars("\u{A9}2 \u{AC}it; &x"));
    assert_eq!(errs.len(), 3);
    // unknown names stay literal
    let (t, errs) = tokens("&bogus; &zzzz; & &; AT&T");
    assert_eq!(t[0], chars("&bogus; &zzzz; & &; AT&T"));
    assert_eq!(
        errs,
        vec![
            "unknown-named-character-reference",
            "unknown-named-character-reference"
        ]
    );
}

#[test]
fn character_references_in_attributes_follow_historical_rules() {
    let (t, _) = tokens(r#"<a href="?a=1&copy=2&ampb&amp;c" title='&copy;&lt' x=&gt>"#);
    assert_eq!(
        t[0],
        start(
            "a",
            &[
                ("href", "?a=1&copy=2&ampb&c"),
                ("title", "\u{A9}<"),
                ("x", ">")
            ],
            false
        )
    );
}

#[test]
fn numeric_character_references() {
    let (t, errs) = tokens(
        "&#65;&#x42;&#X43;&#0;&#x110000;&#xD800;&#128;&#x9F;&#13;&#xFFFE;&#;&#x;&#99999999999999;",
    );
    assert_eq!(
        t[0],
        chars("ABC\u{FFFD}\u{FFFD}\u{FFFD}\u{20AC}\u{178}\r\u{FFFE}&#;&#x;\u{FFFD}")
    );
    assert_eq!(
        errs,
        vec![
            "null-character-reference",
            "character-reference-outside-unicode-range",
            "surrogate-character-reference",
            "control-character-reference",
            "control-character-reference",
            "control-character-reference",
            "noncharacter-character-reference",
            "absence-of-digits-in-numeric-character-reference",
            "absence-of-digits-in-numeric-character-reference",
            "character-reference-outside-unicode-range",
        ]
    );
    let (t, errs) = tokens("&#65 x");
    assert_eq!(t[0], chars("A x"));
    assert_eq!(errs, vec!["missing-semicolon-after-character-reference"]);
}

#[test]
fn rawtext_and_rcdata_end_only_at_the_appropriate_end_tag() {
    let (t, _) = tokens_in(
        "a</b><c>&amp;</stylex></style >",
        State::Rawtext,
        Some("style"),
    );
    assert_eq!(
        t,
        vec![chars("a</b><c>&amp;</stylex>"), end("style"), Token::Eof]
    );
    let (t, _) = tokens_in("<b>&amp;</TITLE>", State::Rcdata, Some("title"));
    assert_eq!(t, vec![chars("<b>&"), end("title"), Token::Eof]);
}

#[test]
fn script_data_escape_states() {
    // inside <!-- <script> ... </script> the first </script> does not end it
    let src = "<!--<script>x</script>-->y</script>";
    let (t, _) = tokens_in(src, State::ScriptData, Some("script"));
    assert_eq!(
        t,
        vec![
            chars("<!--<script>x</script>-->y"),
            end("script"),
            Token::Eof
        ]
    );
    // plain escaped text ends at </script>
    let (t, _) = tokens_in("<!-- a --></script>", State::ScriptData, Some("script"));
    assert_eq!(t, vec![chars("<!-- a -->"), end("script"), Token::Eof]);
    // EOF in escaped text
    let (t, errs) = tokens_in("<!-- a", State::ScriptData, Some("script"));
    assert_eq!(t, vec![chars("<!-- a"), Token::Eof]);
    assert_eq!(errs, vec!["eof-in-script-html-comment-like-text"]);
}

#[test]
fn plaintext_never_ends() {
    let (t, _) = tokens_in("</plaintext><b>", State::Plaintext, None);
    assert_eq!(t, vec![chars("</plaintext><b>"), Token::Eof]);
}

#[test]
fn null_characters() {
    let (t, errs) = tokens("a\0b<p\0 x\0=\"\0\">");
    // The data state emits U+0000 as is (WHATWG); the tree builder decides
    // whether it is dropped or replaced (HQ-A001-01).
    assert_eq!(t[0], chars("a\0b"));
    assert_eq!(
        t[1],
        start("p\u{FFFD}", &[("x\u{FFFD}", "\u{FFFD}")], false)
    );
    assert_eq!(errs.len(), 4);
}

#[test]
fn cdata_is_a_bogus_comment_in_html_content() {
    let (t, errs) = tokens("<![CDATA[x]]>");
    assert_eq!(t[0], Token::Comment("[CDATA[x]]".into()));
    assert_eq!(errs, vec!["cdata-in-html-content"]);
}

fn doctype(input: &str) -> DoctypeToken {
    let (t, _) = tokens(input);
    match &t[0] {
        Token::Doctype(d) => d.clone(),
        other => panic!("expected doctype, got {other:?}"),
    }
}

#[test]
fn doctype_tokens_and_modes() {
    let d = doctype("<!DOCTYPE html>");
    assert_eq!(d.name.as_deref(), Some("html"));
    assert_eq!(doctype_mode(&d), QuirksMode::NoQuirks);
    assert_eq!(
        doctype_mode(&doctype("<!doctype HTML SYSTEM \"about:legacy-compat\">")),
        QuirksMode::NoQuirks
    );
    assert_eq!(
        doctype_mode(&doctype(
            r#"<!DOCTYPE html PUBLIC "-//W3C//DTD HTML 4.01//EN" "http://www.w3.org/TR/html4/strict.dtd">"#
        )),
        QuirksMode::NoQuirks
    );
    assert_eq!(
        doctype_mode(&doctype(
            r#"<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 4.01 Transitional//EN">"#
        )),
        QuirksMode::Quirks
    );
    assert_eq!(
        doctype_mode(&doctype(
            r#"<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 4.01 Transitional//EN" "http://www.w3.org/TR/html4/loose.dtd">"#
        )),
        QuirksMode::LimitedQuirks
    );
    assert_eq!(
        doctype_mode(&doctype(
            r#"<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN" "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd">"#
        )),
        QuirksMode::LimitedQuirks
    );
    assert_eq!(
        doctype_mode(&doctype("<!DOCTYPE html PUBLIC \"-//IETF//DTD HTML//EN\">")),
        QuirksMode::Quirks
    );
    assert_eq!(doctype_mode(&doctype("<!DOCTYPE svg>")), QuirksMode::Quirks);
    assert_eq!(doctype_mode(&doctype("<!DOCTYPE>")), QuirksMode::Quirks);
    assert_eq!(
        doctype_mode(&doctype("<!DOCTYPE html bogus>")),
        QuirksMode::Quirks
    );
    assert_eq!(doctype_mode(&doctype("<!DOCTYPE html")), QuirksMode::Quirks);
    let d = doctype("<!DOCTYPE html PUBLIC 'p' 's'>");
    assert_eq!(
        (d.public_id.as_deref(), d.system_id.as_deref()),
        (Some("p"), Some("s"))
    );
}

#[test]
fn attribute_limit_drops_extra_attributes_once_per_tag() {
    let mut t = Tokenizer::new("<p a=1 b=2 c=3 d=4><i e f g>", 2, Sink::new(100));
    let (first, _) = t.next_token();
    let (second, _) = t.next_token();
    assert_eq!(first, start("p", &[("a", "1"), ("b", "2")], false));
    assert_eq!(second, start("i", &[("e", ""), ("f", "")], false));
    let codes: Vec<_> = t.sink.items.iter().map(|d| d.code).collect();
    assert_eq!(
        codes,
        vec!["attribute-limit-reached", "attribute-limit-reached"]
    );
}

#[test]
fn diagnostics_positions_are_line_and_column() {
    let mut s = Sink::new(10);
    s.push(crate::Severity::ParseError, "x", 0, "");
    s.push(crate::Severity::ParseError, "y", 7, "");
    s.push(crate::Severity::ParseError, "z", 3, "");
    s.resolve_positions("ab\ncdé\nf");
    let pos: Vec<_> = s.items.iter().map(|d| (d.code, d.line, d.column)).collect();
    assert_eq!(pos, vec![("x", 1, 1), ("y", 2, 4), ("z", 2, 1)]);
}

#[test]
fn diagnostic_sink_caps_storage_but_counts_all() {
    let mut s = Sink::new(2);
    for _ in 0..5 {
        s.push(crate::Severity::ParseError, "x", 0, "");
    }
    assert_eq!((s.items.len(), s.total), (2, 5));
}
