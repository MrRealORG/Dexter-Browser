"""Linux developer measurement: process start to written frame, and peak RSS.

Runs the release CLI on each local sample several times and prints the
median wall time and the largest child peak RSS. Each run is a fresh
process that parses, styles, lays out and paints one 760 by 630 frame,
encodes a PNG and exits, so the time includes startup and system fonts.
These are builder-machine numbers, not Windows measurements, and they are
not a comparison with any other browser.
"""
import os
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SAMPLES = ["reader.html", "article.html", "events.html", "orbit.html", "selectors.html",
           "acceptance/long.html", "reader-landmarks.html"]
RUNS = 7

def measure(cmd):
    start = time.perf_counter()
    child = subprocess.Popen(cmd, stdout=subprocess.DEVNULL)
    _, status, usage = os.wait4(child.pid, 0)
    elapsed = (time.perf_counter() - start) * 1000
    if os.waitstatus_to_exitcode(status):
        raise SystemExit(f"Failed: {' '.join(map(str, cmd))}")
    return elapsed, usage.ru_maxrss

if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    print(f"binary {binary.name}, {binary.stat().st_size} bytes, {RUNS} runs each")
    with tempfile.TemporaryDirectory() as d:
        out = Path(d, "frame.png")
        rows = [("demo (Orbit kit, scripts on)", [binary, "--demo", out])]
        rows += [(s, [binary, ROOT / "fixtures" / s, out]) for s in SAMPLES]
        for name, cmd in rows:
            results = [measure(cmd) for _ in range(RUNS)]
            ms = statistics.median(r[0] for r in results)
            rss = max(r[1] for r in results)
            print(f"{name:32} median {ms:7.1f} ms   peak RSS {rss:6d} KiB")
