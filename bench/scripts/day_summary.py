#!/usr/bin/env python3
"""Summarize a corpus run (the `corpus` binary's output directory).

usage: day_summary.py CF_DIR [--fp FP.TSV] [--samples N] [--json OUT]
Prints: filings, panics/crashes, timing distribution, error-code histogram (filings per code,
with sample filings), and per-producer error rates when a fingerprint table is given.
"""
import collections, json, os, sys


def pct(xs, p):
    if not xs:
        return 0
    return xs[min(len(xs) - 1, int(p / 100 * len(xs)))]


def main():
    a = sys.argv[1:]
    d = a[0]
    nsamp = int(a[a.index("--samples") + 1]) if "--samples" in a else 5
    fp = {}
    if "--fp" in a:
        for l in open(a[a.index("--fp") + 1]):
            p = l.rstrip("\n").split("\t")
            fp[os.path.basename(p[0])] = (p[1], p[3])
    secs, codes, samples, panics, facts = [], collections.Counter(), collections.defaultdict(list), [], 0
    prod_err = collections.Counter()
    prod_n = collections.Counter()
    with_err = 0
    for fn in sorted(os.listdir(d)):
        if not fn.endswith(".json"):
            continue
        try:
            j = json.load(open(os.path.join(d, fn)))
        except Exception:  # noqa
            panics.append(fn)
            continue
        base = fn[:-5]
        secs.append(j.get("seconds", 0))
        facts += len(j["facts"])
        errs = set(j["errors"])
        if "crossfoot:panic" in errs:
            panics.append(fn)
        if errs:
            with_err += 1
        for c in errs:
            codes[c] += 1
            if len(samples[c]) < nsamp:
                samples[c].append(base)
        if fp:
            prod = fp.get(base, ("?", "?"))[0]
            prod_n[prod] += 1
            prod_err[prod] += bool(errs)
    secs.sort()
    out = {
        "filings": len(secs),
        "facts": facts,
        "panics": len(panics),
        "filings_with_errors": with_err,
        "seconds": {"mean": round(sum(secs) / len(secs), 3) if secs else 0, "p50": round(pct(secs, 50), 3),
                    "p90": round(pct(secs, 90), 3), "p99": round(pct(secs, 99), 3), "max": round(secs[-1], 3) if secs else 0,
                    "over_5s": sum(1 for s in secs if s > 5), "over_20s": sum(1 for s in secs if s > 20)},
        "codes": dict(codes.most_common()),
        "samples": {c: samples[c] for c in codes},
        "panic_files": panics[:50],
    }
    if fp:
        out["producer_error_rate"] = {p: [prod_err[p], prod_n[p]] for p, _ in prod_n.most_common()}
    print(json.dumps({k: out[k] for k in ("filings", "facts", "panics", "filings_with_errors", "seconds")}))
    for c, n in codes.most_common():
        print("%6d  %s  e.g. %s" % (n, c, " ".join(samples[c][:3])))
    if "--json" in a:
        json.dump(out, open(a[a.index("--json") + 1], "w"), indent=1)


if __name__ == "__main__":
    main()
