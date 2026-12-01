#!/usr/bin/env python3
"""ESEF real filings: compare Crossfoot's core validation verdicts with the Arelle results
published by filings.xbrl.org, and (optionally) facts with local Arelle dumps.

usage: esef_compare.py ESEF_DIR CF_DIR [--arelle ARELLE_DIR] [--md OUT.md] [--show N]
  ESEF_DIR  output of esef_fetch.py (sample.json, msgs/<id>.json)
  CF_DIR    corpus-binary dumps (<id>.zip.json)
Only core specifications are compared (XBRL 2.1, Dimensions, Inline XBRL, calculations,
XML Schema, report/taxonomy packages); ESEF rule-pack messages (ESEF.*, message:*, ...) are
out of scope. Calculation inconsistencies are compared separately from errors.
"""
import collections, json, os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from compare import key  # noqa: E402

CORE_PREFIXES = ("xbrl.", "xbrl:", "xbrldte:", "xbrldie:", "xbrlxe:", "xmlSchema", "xmlschema", "lxml.", "ix11.", "ix.",
                 "ix:", "ixe:", "ixtrans", "ixTransform", "calc11e:", "xmlSyntax", "xml:", "tpe:", "rpe:", "utre:",
                 "xbrl21:", "xbrldt", "xbrldi", "IOerror", "nonDTSschemaRefs", "arelle:ixdsTargetNotDefined")
INCONSISTENCY = {"xbrl.5.2.5.2:calcInconsistency", "calc11e:inconsistentCalculationUsingRounding",
                 "calc11e:inconsistentCalculationUsingTruncation", "calc11e:excessDigits",
                 "calc11e:disallowedDuplicateFactsUsingTruncation"}
# Crossfoot code -> Arelle code where the two name the same check differently
CODE_MAP = {
    "xbrl.core.xml.SchemaValidationError.cvc-complex-type_2_1": "lxml.SCHEMAV_CVC_COMPLEX_TYPE_2_1",
    "xbrl.core.xml.SchemaValidationError.cvc-complex-type_3_2_2": "lxml.SCHEMAV_CVC_COMPLEX_TYPE_3_2_1",
    "xbrl.core.xml.SchemaValidationError.cvc-complex-type_2_4_a": "lxml.SCHEMAV_ELEMENT_CONTENT",
    "xbrl.core.xml.SchemaValidationError.cvc-complex-type_2_4_b": "lxml.SCHEMAV_ELEMENT_CONTENT",
    # the repository's Arelle used tpe: for report packages too
    "rpe:invalidDirectoryStructure": "tpe:invalidDirectoryStructure",
}


def is_core(code):
    return code.startswith(CORE_PREFIXES)


def main():
    a = sys.argv[1:]
    edir, cdir = a[0], a[1]
    adir = a[a.index("--arelle") + 1] if "--arelle" in a else None
    show = int(a[a.index("--show") + 1]) if "--show" in a else 0
    md = a[a.index("--md") + 1] if "--md" in a else None
    sample = json.load(open(os.path.join(edir, "sample.json")))
    rows = []
    for r in sample:
        cp = os.path.join(cdir, r["id"] + ".zip.json")
        mp = os.path.join(edir, "msgs", r["id"] + ".json")
        if not (os.path.exists(cp) and os.path.exists(mp)):
            continue
        C = json.load(open(cp))
        msgs = json.load(open(mp))
        a_err = {m["code"] for m in msgs if m["severity"] == "ERROR" and is_core(m["code"]) and m["code"] not in INCONSISTENCY}
        # messages are fetched only for filings with errors; inconsistencies are counted in the
        # index record either way
        a_inc_n = r.get("inconsistency_count") or 0
        a_rule = {m["code"] for m in msgs if m["severity"] == "ERROR" and not is_core(m["code"])}
        c_all = {CODE_MAP.get(e, e) for e in C["errors"]}
        c_err = {e for e in c_all if e not in INCONSISTENCY}
        c_inc_n = sum(1 for e in C["errors"] if e in INCONSISTENCY)
        # the `edge` runner also records Calculation 1.1 (round) inconsistencies
        c_inc11_n = sum(1 for e in C.get("calc11", []) if e in INCONSISTENCY)
        row = dict(id=r["id"], country=r["country"], year=r["period_end"][:4], a_err=a_err, c_err=c_err, a_inc=a_inc_n,
                   c_inc=c_inc_n, c_inc11=c_inc11_n, a_rule=a_rule, facts=len(C["facts"]), secs=C.get("seconds", 0),
                   panic="crossfoot:panic" in C["errors"])
        if adir:
            ap = os.path.join(adir, r["id"] + ".zip.json")
            if os.path.exists(ap):
                A = json.load(open(ap))
                # Arelle logs its own internal exceptions as error codes; the dump is usable
                # whenever it has facts
                if A["facts"] or not any(e.startswith("exception") for e in A["errors"]):
                    ca = collections.Counter(key(f) for f in A["facts"])
                    cc = collections.Counter(key(f) for f in C["facts"])
                    row.update(fa=sum(ca.values()), fc=sum(cc.values()), fm=sum((ca & cc).values()), ident=ca == cc,
                               miss=ca - cc, extra=cc - ca,
                               l_err={e for e in A["errors"] if not e.startswith("exception") and e not in INCONSISTENCY and is_core(e)},
                               l_exc=sorted({e for e in A["errors"] if e.startswith("exception")}),
                               l_inc=sum(1 for e in A["errors"] if e in INCONSISTENCY),
                               a_secs=A.get("seconds", 0))
        rows.append(row)
    n = len(rows)
    agree = sum(bool(r["a_err"]) == bool(r["c_err"]) for r in rows)
    inc_agree = sum(bool(r["a_inc"]) == bool(r["c_inc"]) for r in rows)
    inc_same = sum(r["a_inc"] == r["c_inc"] for r in rows)
    inc11_agree = sum(bool(r["a_inc"]) == bool(r["c_inc11"]) for r in rows)
    inc11_same = sum(r["a_inc"] == r["c_inc11"] for r in rows)
    either_same = sum(r["a_inc"] in (r["c_inc"], r["c_inc11"]) for r in rows)
    out = ["Filings compared: %d (panics: %d)" % (n, sum(r["panic"] for r in rows)), "",
           "| Country | Filings | Core-error verdict agree | Arelle core-error filings | Crossfoot core-error filings | Calc verdict agree |",
           "|---|---:|---:|---:|---:|---:|"]
    by = collections.defaultdict(list)
    for r in rows:
        by[r["country"]].append(r)
    for c, rs in sorted(by.items(), key=lambda kv: -len(kv[1])):
        out.append("| %s | %d | %d | %d | %d | %d |" % (c, len(rs), sum(bool(r["a_err"]) == bool(r["c_err"]) for r in rs),
                                                       sum(bool(r["a_err"]) for r in rs), sum(bool(r["c_err"]) for r in rs),
                                                       sum(bool(r["a_inc"]) == bool(r["c_inc"]) for r in rs)))
    out.append("| **all** | %d | %d | %d | %d | %d |" % (n, agree, sum(bool(r["a_err"]) for r in rows), sum(bool(r["c_err"]) for r in rows), inc_agree))
    out += ["", "| Year | Filings | Core-error verdict agree | Calc verdict agree |", "|---|---:|---:|---:|"]
    by = collections.defaultdict(list)
    for r in rows:
        by[r["year"]].append(r)
    for y, rs in sorted(by.items()):
        out.append("| %s | %d | %d | %d |" % (y, len(rs), sum(bool(r["a_err"]) == bool(r["c_err"]) for r in rs),
                                            sum(bool(r["a_inc"]) == bool(r["c_inc"]) for r in rs)))
    codes = collections.defaultdict(lambda: [0, 0, 0])
    for r in rows:
        for c in r["a_err"] | r["c_err"]:
            ina, inc = c in r["a_err"], c in r["c_err"]
            codes[c][0] += ina and not inc
            codes[c][1] += inc and not ina
            codes[c][2] += ina and inc
    out += ["", "Calculation inconsistencies vs the repository's count: XBRL 2.1 mode verdict %d/%d, same count %d/%d; "
            "Calculation 1.1 mode verdict %d/%d, same count %d/%d; same count in either mode %d/%d"
            % (inc_agree, n, inc_same, n, inc11_agree, n, inc11_same, n, either_same, n)]
    out += ["", "| Year | Filings | Same calc count (2.1) | Same calc count (1.1) |", "|---|---:|---:|---:|"]
    by = collections.defaultdict(list)
    for r in rows:
        by[r["year"]].append(r)
    for y, rs in sorted(by.items()):
        out.append("| %s | %d | %d | %d |" % (y, len(rs), sum(r["a_inc"] == r["c_inc"] for r in rs), sum(r["a_inc"] == r["c_inc11"] for r in rs)))
    out += ["", "| Code | Both | Arelle only | Crossfoot only |", "|---|---:|---:|---:|"]
    for c, (ao, co, both) in sorted(codes.items(), key=lambda kv: -sum(kv[1])):
        out.append("| `%s` | %d | %d | %d |" % (c, both, ao, co))
    fr = [r for r in rows if "fa" in r]
    if fr:
        fa = sum(r["fa"] for r in fr); fc = sum(r["fc"] for r in fr); fm = sum(r["fm"] for r in fr)
        out += ["", "Fact parity with local Arelle dumps: %d reports, %d identical, %d Arelle facts, recall %.5f, precision %.5f"
                % (len(fr), sum(r["ident"] for r in fr), fa, fm / fa if fa else 1, fm / fc if fc else 1)]
        out += ["", "Local Arelle validation (core, XBRL 2.1 calculations) on the same reports: core-error verdict agreement %d/%d, "
                "same error-code set %d/%d, identical calculation inconsistency count %d/%d; Arelle internal exceptions on %d"
                % (sum(bool(r["l_err"]) == bool(r["c_err"]) for r in fr), len(fr), sum(r["l_err"] == r["c_err"] for r in fr), len(fr),
                   sum(r["l_inc"] == r["c_inc"] for r in fr), len(fr), sum(bool(r["l_exc"]) for r in fr))]
        out += ["", "Time per report on these reports (load + validate, shared machine): Crossfoot mean %.2f s, max %.2f s; "
                "Arelle mean %.1f s, max %.1f s" % (sum(r["secs"] for r in fr) / len(fr), max(r["secs"] for r in fr),
                                                   sum(r["a_secs"] for r in fr) / len(fr), max(r["a_secs"] for r in fr))]
    print("\n".join(out))
    for r in [r for r in rows if bool(r["a_err"]) != bool(r["c_err"])][:show]:
        print("== verdict", r["id"], r["country"], r["year"], "A:", sorted(r["a_err"]), "CF:", sorted(r["c_err"]))
    for r in [r for r in rows if r["a_inc"] not in (r["c_inc"], r["c_inc11"])][:show]:
        print("== calc", r["id"], r["country"], r["year"], "A:", r["a_inc"], "CF 2.1:", r["c_inc"], "CF 1.1:", r["c_inc11"])
    for r in [r for r in fr if r["l_err"] != r["c_err"] or r["l_inc"] != r["c_inc"]][:show]:
        print("== local", r["id"], "A:", sorted(r["l_err"]), r["l_inc"], "CF:", sorted(r["c_err"]), r["c_inc"], r["l_exc"])
    for r in [r for r in fr if not r["ident"]][:show]:
        print("== facts", r["id"], "missing", sum(r["miss"].values()), "extra", sum(r["extra"].values()))
        for k in list(r["miss"])[:3]:
            print("  - A only:", k)
        for k in list(r["extra"])[:3]:
            print("  + CF only:", k)
    if md:
        open(md, "w").write("\n".join(out) + "\n")


if __name__ == "__main__":
    main()
