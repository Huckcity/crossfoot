#!/usr/bin/env python3
"""Poor man's profiler: sample a running process's thread stacks with eu-stack and print
the hottest crossfoot frames (inclusive and self). No perf permissions needed.

usage: pmp.py PID [--samples 40] [--interval 0.25] [--depth 6]
"""
import collections, re, subprocess, sys, time

SYM = re.compile(r"#\d+\s+0x[0-9a-f]+\s+(\S+)")


def short(sym):
    # legacy/v0 mangled Rust names: keep crate::...::fn identifiers
    parts = re.findall(r"\d+([A-Za-z_][A-Za-z0-9_]*)", sym)
    keep = [p for p in parts if not re.match(r"^(Cs|Nt|Nv|Ms|B|Ns|NC|INv|INt|C|Cs\w+)$", p)]
    s = "::".join(keep[-3:]) if keep else sym
    return s[:90]


def main():
    a = sys.argv[1:]
    pid = a[0]
    n = int(a[a.index("--samples") + 1]) if "--samples" in a else 40
    iv = float(a[a.index("--interval") + 1]) if "--interval" in a else 0.25
    depth = int(a[a.index("--depth") + 1]) if "--depth" in a else 6
    incl, selfc, chains = collections.Counter(), collections.Counter(), collections.Counter()
    total = 0
    for _ in range(n):
        out = subprocess.run(["eu-stack", "-p", pid], capture_output=True, text=True).stdout
        for th in out.split("TID ")[1:]:
            syms = [m.group(1) for m in SYM.finditer(th)]
            cf = [short(s) for s in syms if "crossfoot" in s or "Cs" in s and "rayon" not in s]
            if not any("crossfoot" in s for s in syms):
                continue
            total += 1
            selfc[short(syms[0])] += 1
            for s in set(cf):
                incl[s] += 1
            chains[" < ".join(cf[:depth])] += 1
        time.sleep(iv)
    print("thread samples:", total)
    print("== self")
    for s, c in selfc.most_common(25):
        print("%5.1f%%  %s" % (100 * c / total, s))
    print("== inclusive")
    for s, c in incl.most_common(40):
        print("%5.1f%%  %s" % (100 * c / total, s))
    print("== chains")
    for s, c in chains.most_common(20):
        print("%5.1f%%  %s" % (100 * c / total, s))


if __name__ == "__main__":
    main()
