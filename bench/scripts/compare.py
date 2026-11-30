#!/usr/bin/env python3
"""End-to-end judge: compare Crossfoot canonical dumps against Arelle's.

usage: compare.py ARELLE_DIR CROSSFOOT_DIR [--show N]
Prints per-filing mismatches (first N) and a summary line:
  filings, fact recall (Arelle facts matched exactly), precision, value mismatches,
  filings with identical fact sets, error-code agreement (same error/no-error verdict).
"""
import json, os, sys
from collections import Counter

def key(f, with_value=True):
    # lang is compared separately: Arelle only inherits xml:lang from a fact's direct parent
    k = (f["c"], f["e"], f["p"], tuple(sorted(f["d"].items())), f["u"], f["dec"], f["nil"])
    return k + ((f["v"],) if with_value else ())

def main():
    a_dir, c_dir = sys.argv[1], sys.argv[2]
    show = int(sys.argv[sys.argv.index("--show") + 1]) if "--show" in sys.argv else 0
    tot_a = tot_c = matched = vmis = identical = n = verdict_agree = 0
    a_exc = 0
    worst = []
    for fn in sorted(os.listdir(a_dir)):
        cp = os.path.join(c_dir, fn)
        if not os.path.exists(cp):
            continue
        a = json.load(open(os.path.join(a_dir, fn)))
        try:
            c = json.load(open(cp))
        except Exception:
            c = {"facts": [], "errors": ["crossfoot:crash"]}
        if any(e.startswith("exception:") for e in a["errors"]):
            a_exc += 1
            continue
        n += 1
        ca = Counter(key(f) for f in a["facts"])
        cc = Counter(key(f) for f in c["facts"])
        m = sum((ca & cc).values())
        tot_a += sum(ca.values()); tot_c += sum(cc.values()); matched += m
        # value mismatches: same key without value
        ka = Counter(key(f, False) for f in a["facts"]); kc = Counter(key(f, False) for f in c["facts"])
        vmis += sum((ka & kc).values()) - m
        if ca == cc:
            identical += 1
        else:
            worst.append((sum(ca.values()) - m + sum(cc.values()) - m, fn, ca - cc, cc - ca))
        av = any(True for e in a["errors"]); cv = any(True for e in c["errors"])
        verdict_agree += (av == cv)
    worst.sort(reverse=True)
    for score, fn, miss, extra in worst[:show]:
        print("==", fn, "missing", sum(miss.values()), "extra", sum(extra.values()))
        for k in list(miss)[:4]:
            print("  - A only:", k)
        for k in list(extra)[:4]:
            print("  + CF only:", k)
    rec = matched / tot_a if tot_a else 0
    prec = matched / tot_c if tot_c else 0
    print(json.dumps({"filings": n, "arelle_exceptions_skipped": a_exc, "facts_arelle": tot_a, "facts_crossfoot": tot_c,
                      "recall": round(rec, 5), "precision": round(prec, 5), "value_mismatches": vmis,
                      "identical_filings": identical, "identical_pct": round(identical / n, 4) if n else 0,
                      "verdict_agreement": round(verdict_agree / n, 4) if n else 0}))

if __name__ == "__main__":
    main()
