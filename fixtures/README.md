# Fixtures

Local test inputs. They contain no network references and no executable content.

| Path | Purpose |
| --- | --- |
| [acceptance/standards.html](acceptance/standards.html) | The D02–D08 acceptance page. Byte-for-byte the `html` block in [testing/README.md](../testing/README.md), plus a final newline. `tests/d02_fixtures.rs` checks this |
| [acceptance/no-doctype.html](acceptance/no-doctype.html) | The same page without its first line, `<!doctype html>`. Expected mode: quirks (legacy). Dexter reports `quirks-mode-layout-unsupported` |
| [acceptance/long.html](acceptance/long.html) | Same head. The body holds the band, the paragraph repeated 40 times and a final `<p>End of page</p>`. There is no whitespace between body elements, so there are no text nodes between paragraphs. The only one is the newline after `</html>`, which the HTML rules move into `body` |
| [acceptance/expected.txt](acceptance/expected.txt) | Hand-written expected values (line breaks at 128, 240, 247 and 248 CSS px, rectangles, samples, long-page behaviour). Independent of engine output; the format is described in the file |
| [reader.html](reader.html) | Local scrolling article with a print-only rule and inline spacing. Try 760 × 630 |
| [events.html](events.html) | E-003 launch checklist for Run JS: delegated click handling, keyboard events, a form submit event, exceptions and damage repaint. Tested by script.rs `events_fixture` |
| [article.html](article.html) | A general page for the inspect example: headings, implied end tags, entities, a table, Urdu text, comments, an inert script and a stylesheet |

Expected values marked "derived" in `expected.txt` are builder arithmetic (document height and maximum scroll of the long page). `testing/README.md` implies these values but does not print them.
