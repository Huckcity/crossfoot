#!/usr/bin/env python3
"""Stratified end-to-end parity: compare Crossfoot dumps with Arelle dumps per producer and
per taxonomy (fingerprints from ch_fingerprint.py).

usage: strat_compare.py FP.TSV CF_DIR ARELLE_DIR [ARELLE_DIR...] [--md OUT.md] [--show N]
Per stratum: filings, identical fact sets, fact recall/precision, verdict agreement and
error-code agreement (same set of error codes after mapping Crossfoot's code names to
Arelle's where they differ only in spelling).
"""
import collections, json, os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from compare import key  # noqa: E402

# Crossfoot code -> Arelle code where the two name the same check differently
CODE_MAP = {
    "xbrl.core.xml.SchemaValidationError.cvc-complex-type_2_1": "lxml.SCHEMAV_CVC_COMPLEX_TYPE_2_1",
    "xbrl.core.xml.SchemaValidationError.cvc-complex-type_3_2_2": "lxml.SCHEMAV_CVC_COMPLEX_TYPE_3_2_1",
    "xbrl.core.xml.SchemaValidationError.cvc-complex-type_2_4_a": "lxml.SCHEMAV_ELEMENT_CONTENT",
    "xbrl.core.xml.SchemaValidationError.cvc-complex-type_2_4_b": "lxml.SCHEMAV_ELEMENT_CONTENT",
}


def norm_codes(errs, crossfoot):
    s = set(errs)
    if crossfoot:
        s = {CODE_MAP.get(e, e) for e in s}
    return s


def main():
    a = sys.argv[1:]
    show = int(a[a.index("--show") + 1]) if "--show" in a else 0
    md = a[a.index("--md") + 1] if "--md" in a else None
    pos = [x for i, x in enumerate(a) if not x.startswith("--") and (i == 0 or a[i - 1] not in ("--md", "--show"))]
    fp_path, cdir, adirs = pos[0], pos[1], pos[2:]
    fp = {}
    for l in open(fp_path):
        p = l.rstrip("\n").split("\t")
        fp[os.path.basename(p[0])] = (p[1], p[3])
    rows = []
    for adir in adirs:
        for fn in sorted(os.listdir(adir)):
            if not fn.endswith(".json"):
                continue
            cp = os.path.join(cdir, fn)
            if not os.path.exists(cp):
                continue
            A = json.load(open(os.path.join(adir, fn)))
            if any(e.startswith("exception:") for e in A["errors"]):
                continue
            C = json.load(open(cp))
            ca = collections.Counter(key(f) for f in A["facts"])
            cc = collections.Counter(key(f) for f in C["facts"])
            m = sum((ca & cc).values())
            ea, ec = norm_codes(A["errors"], False), norm_codes(C["errors"], True)
            prod, tax = fp.get(fn[:-5], ("?", "?"))
            rows.append(dict(fn=fn, prod=prod, tax=tax, na=sum(ca.values()), nc=sum(cc.values()), m=m,
                             ident=ca == cc, verdict=bool(ea) == bool(ec), codes=ea == ec,
                             miss=ca - cc, extra=cc - ca, ea=ea, ec=ec))
    seen = set()
    rows = [r for r in rows if not (r["fn"] in seen or seen.add(r["fn"]))]

    def agg(rs):
        na = sum(r["na"] for r in rs); nc = sum(r["nc"] for r in rs); m = sum(r["m"] for r in rs)
        return dict(n=len(rs), facts=na, ident=sum(r["ident"] for r in rs), verdict=sum(r["verdict"] for r in rs),
                    codes=sum(r["codes"] for r in rs), recall=m / na if na else 1.0, precision=m / nc if nc else 1.0)

    out = []
    for label, keyf in (("producer", "prod"), ("taxonomy", "tax")):
        groups = collections.defaultdict(list)
        for r in rows:
            groups[r[keyf]].append(r)
        out.append("| %s | Filings | Facts (Arelle) | Identical facts | Verdict agree | Same error codes | Recall | Precision |" % label.capitalize())
        out.append("|---|---:|---:|---:|---:|---:|---:|---:|")
        for g, rs in sorted(groups.items(), key=lambda kv: -len(kv[1])):
            s = agg(rs)
            out.append("| %s | %d | %d | %d | %d | %d | %.4f | %.4f |" % (g.replace("|", "/"), s["n"], s["facts"], s["ident"], s["verdict"], s["codes"], s["recall"], s["precision"]))
        s = agg(rows)
        out.append("| **all** | %d | %d | %d | %d | %d | %.4f | %.4f |" % (s["n"], s["facts"], s["ident"], s["verdict"], s["codes"], s["recall"], s["precision"]))
        out.append("")
    print("\n".join(out))
    bad = [r for r in rows if not (r["ident"] and r["verdict"] and r["codes"])]
    for r in bad[:show]:
        print("==", r["fn"], r["prod"], "missing", sum(r["miss"].values()), "extra", sum(r["extra"].values()), "A:", sorted(r["ea"]), "CF:", sorted(r["ec"]))
        for k in list(r["miss"])[:3]:
            print("  - A only:", k)
        for k in list(r["extra"])[:3]:
            print("  + CF only:", k)
    s = agg(rows)
    print(json.dumps(dict(filings=s["n"], identical=s["ident"], verdict=s["verdict"], codes=s["codes"], recall=round(s["recall"], 5), precision=round(s["precision"], 5))))
    if md:
        open(md, "w").write("\n".join(out) + "\n")


if __name__ == "__main__":
    main()
