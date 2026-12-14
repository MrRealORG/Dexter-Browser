#!/usr/bin/env python3
"""Sweep every WHATWG named character reference through the inspect example.

Independent oracle: Python's own copy of the table (html.entities.html5),
not the generated Rust table or tools/data/entities.json. Run from the
project root after:

    cargo build --offline --locked --example inspect
    python3 tools/sweep_named_refs.py [path/to/inspect]

Checks, each in text and in an attribute value:
  1. every name that ends in ';' (2,125) decodes to its full replacement;
  2. every legacy name without ';' (106) decodes when followed by a space;
  3. no reference is partially decoded (the QA-A-001-01 failure mode).
Exits 1 on any mismatch.
"""
import subprocess
import sys
from html.entities import html5

INSPECT = sys.argv[1] if len(sys.argv) > 1 else "target/debug/examples/inspect"
SEP = "\ue000"  # private use; appears in no replacement text


def run(html, *args):
    p = subprocess.run(
        [INSPECT, "--no-tree", *args, "-"],
        input=html.encode(),
        capture_output=True,
        timeout=60,
    )
    assert p.returncode == 0, p.stderr
    return p.stdout.decode()


def unescape_debug(s):
    """Undo the inspect example's escape_debug."""
    out, i = [], 0
    while i < len(s):
        c = s[i]
        if c == "\\":
            n = s[i + 1]
            if n == "u":
                j = s.index("}", i)
                out.append(chr(int(s[i + 3 : j], 16)))
                i = j + 1
                continue
            out.append({"n": "\n", "t": "\t", "r": "\r", "\\": "\\", '"': '"'}[n])
            i += 2
            continue
        out.append(c)
        i += 1
    return "".join(out)


def visible(out):
    line = [l for l in out.split("\n") if l.startswith('visible-text: "')][-1]
    return unescape_debug(line[len('visible-text: "') : -1])


def check(names, suffix):
    bad = []
    # Text.
    src = "<!doctype html><p>" + SEP.join("&" + n + suffix for n in names) + "</p>"
    got = visible(run(src, "--text")).split(SEP)
    assert len(got) == len(names), (len(got), len(names))
    for n, g in zip(names, got):
        want = html5[n] + suffix
        if g != want:
            bad.append(("text", n, want, g))
    # Attribute values: each reference in its own <p title="...">, read back
    # from the debug tree, which prints each attribute as a name="value" line.
    src = "<!doctype html>" + "".join(
        '<p title="&' + n + suffix + '"></p>' for n in names
    )
    p = subprocess.run(
        [INSPECT, "-"], input=src.encode(), capture_output=True, timeout=60
    )
    lines = [
        l.lstrip("| ")[len('title="') : -1]
        for l in p.stdout.decode().split("\n")
        if l.lstrip("| ").startswith('title="')
    ]
    assert len(lines) == len(names), (len(lines), len(names))
    for n, raw in zip(names, lines):
        want = html5[n] + suffix
        g = unescape_debug(raw)
        if g != want:
            bad.append(("attribute", n, want, g))
    return bad


def main():
    semi = sorted(k for k in html5 if k.endswith(";"))
    legacy = sorted(k for k in html5 if not k.endswith(";"))
    total_bad = []
    for label, names, suffix in [("';'-terminated", semi, ""), ("legacy", legacy, " ")]:
        bad = check(names, suffix)
        ok = len(names) - len({b[1] for b in bad})
        print(f"{label}: {ok}/{len(names)} names decode correctly in text and attributes")
        total_bad += bad
    for b in total_bad[:50]:
        print("MISMATCH", *map(repr, b))
    print(sys.version.split()[0], "html.entities.html5 entries:", len(html5))
    sys.exit(1 if total_bad else 0)


if __name__ == "__main__":
    main()
