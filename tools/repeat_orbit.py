"""Linux developer check for state drift across repeated click and paint cycles."""
import os
from pathlib import Path
import subprocess
import tempfile
import sys

binary = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as d:
    path = Path(d, "frame.png")
    def draw(clicks):
        cmd = [str(binary), "--demo", str(path), *clicks]
        child = subprocess.Popen(cmd)
        _, status, stats = os.wait4(child.pid, 0)
        child.returncode = os.waitstatus_to_exitcode(status)
        if child.returncode:
            raise SystemExit(child.returncode)
        print(f"{len(clicks)} clicks, child peak RSS {stats.ru_maxrss} KiB", flush=True)
        return path.read_bytes()
    first = draw([])
    for n in [10, 250]:
        if draw(["radio","sensor","camera","reset"] * n) != first:
            raise SystemExit("Reset did not restore the original rendered frame")
    print("Both repeated sequences produced the original PNG.")
