#!/usr/bin/env python3
"""Time and peak memory of `crossfoot validate` on single reports, one process each
(measured with /usr/bin/time).

usage: perf_one.py CROSSFOOT_BIN FILE... [--cache DIR]... [--calc 21|11]
Prints a markdown table: report, package MB, facts, errors, seconds, peak RSS MB.
"""
import os, re, subprocess, sys


def main():
    a = sys.argv[1:]
    exe = a.pop(0)
    opts, files = [], []
    while a:
        x = a.pop(0)
        if x in ("--cache", "--calc"):
            opts += [x, a.pop(0)]
        else:
            files.append(x)
    print("| Report | Package MB | Facts | Errors | Seconds | Peak RSS MB |")
    print("|---|---:|---:|---:|---:|---:|")
    for f in files:
        out = subprocess.run(["/usr/bin/time", "-f", "PERF %e %M", exe, "validate", "--offline"] + opts + [f],
                             capture_output=True, text=True)
        text = out.stdout + out.stderr
        m = re.search(r"(\d+) facts, .* (\d+) error\(s\)", text)
        p = re.search(r"PERF ([\d.]+) (\d+)", text)
        facts, errs = (m.group(1), m.group(2)) if m else ("?", "?")
        secs, rss = (float(p.group(1)), int(p.group(2)) // 1024) if p else (0, 0)
        print("| %s | %d | %s | %s | %.2f | %d |" % (os.path.basename(f), os.path.getsize(f) // 1000000, facts, errs, secs, rss), flush=True)


if __name__ == "__main__":
    main()
