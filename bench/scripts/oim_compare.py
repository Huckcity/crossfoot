#!/usr/bin/env python3
"""OIM judge: compare Crossfoot's xBRL-JSON (and xBRL-CSV) with Arelle's xBRL-JSON at the fact
level. Facts are compared by concept, entity, period, unit, language, taxonomy-defined
dimensions, value and decimals with every SQName expanded through the document's own
namespace map, so prefixes, fact ids and documentInfo ordering do not matter. Numeric values
compare in the value space. Footnote links
are compared as (source fact, link type, link group, target fact) edges.

usage: oim_compare.py ARELLE_DIR CF_DIR [--csv] [--fails N] [--quiet]
  ARELLE_DIR holds <base>.oim.json (bench/scripts/oim_arelle.py)
  CF_DIR holds <base>.cf.json and <base>.csv/ (crates/oim/examples/oim.rs) and optional
  <base>.rt-diff.txt / round-trip lines in CF_DIR/run.log
"""
import collections
import csv
import io
import json
import os
import re
import sys
from decimal import Decimal

OIM = "https://xbrl.org/2021"
RESERVED_LINKS = {
    "footnote": "http://www.xbrl.org/2003/arcrole/fact-footnote",
    "explanatoryFact": "http://www.xbrl.org/2009/arcrole/fact-explanatoryFact",
    "_": "http://www.xbrl.org/2003/role/link",
}
DECIMAL = re.compile(r"^[+-]?(\d+\.?\d*|\.\d+)$")
ADJUSTED = [0]
SQNAME = re.compile(r"^([A-Za-z_][\w.\-]*):([A-Za-z_][\w.\-]*)$")


def canon_decimal(v):
    d = Decimal(v)
    if d == 0:
        return "0"
    s = format(d.normalize(), "f")
    if "." in s:
        s = s.rstrip("0").rstrip(".")
    return s


class Doc:
    def __init__(self, namespaces):
        self.ns = dict(namespaces or {})
        self.ns.setdefault("xbrl", OIM)

    def expand(self, sq):
        if sq is None:
            return None
        m = SQNAME.match(sq)
        if m and m.group(1) in self.ns:
            return "{%s}%s" % (self.ns[m.group(1)], m.group(2))
        return sq

    def expand_value(self, v):
        """Expand values made only of bound SQNames (QName / enumeration values)."""
        if not isinstance(v, str) or not v or len(v) > 2000:
            return v
        toks = v.split(" ")
        if all(SQNAME.match(t) and SQNAME.match(t).group(1) in self.ns for t in toks):
            return " ".join(self.expand(t) for t in toks)
        return v

    def unit(self, u):
        if u is None:
            return None
        num, _, den = u.partition("/")
        f = lambda s: "*".join(sorted(self.expand(m.strip("() ")) for m in s.split("*") if m.strip("() ")))
        return f(num) + ("/" + f(den) if den else "")


def fact_key(doc, f):
    dims = f.get("dimensions", {})
    out = {}
    taxdims = []
    for k, v in dims.items():
        if k in ("concept", "entity", "unit"):
            continue
        if k == "noteId":
            continue
        if k == "language":
            out["language"] = (v or "").lower()
        elif k == "period":
            out["period"] = v
        else:
            taxdims.append((doc.expand(k), doc.expand(v) if isinstance(v, str) and SQNAME.match(v or "") else v))
    out["concept"] = doc.expand(dims.get("concept"))
    ent = dims.get("entity")
    if ent and ":" in ent.partition(":")[2]:
        # Arelle defect: qname(scheme, identifier) splits an identifier containing ':' and
        # keeps only the part after it ("http://x" -> "//x"). Compare both sides that way.
        ADJUSTED[0] += 1
        p, _, ident = ent.partition(":")
        ent = p + ":" + ident.partition(":")[2]
    out["entity"] = doc.expand(ent) if ent else None
    out["unit"] = doc.unit(dims.get("unit"))
    out["dims"] = tuple(sorted(taxdims, key=lambda x: x[0]))
    v = f.get("value")
    if isinstance(v, str) and DECIMAL.match(v):
        # numeric values compare in the value space (Arelle writes -0.0 for a signed zero)
        v = canon_decimal(v)
    out["value"] = doc.expand_value(v)
    out["decimals"] = f.get("decimals")
    return (out["concept"], out.get("entity"), out.get("period"), out.get("unit"), out.get("language"), out["dims"], out["value"], out["decimals"])


def load_json_report(path):
    with open(path, encoding="utf-8") as fh:
        d = json.load(fh)
    if "facts" not in d:
        return None
    di = d.get("documentInfo", {})
    doc = Doc(di.get("namespaces"))
    ltypes = dict(RESERVED_LINKS)
    ltypes.update(di.get("linkTypes", {}))
    lgroups = dict(RESERVED_LINKS)
    lgroups.update(di.get("linkGroups", {}))
    facts = d["facts"]
    keys = {fid: fact_key(doc, f) for fid, f in facts.items()}
    edges = []
    for fid, f in facts.items():
        for t, groups in (f.get("links") or {}).items():
            for g, ids in groups.items():
                for tid in ids:
                    edges.append((keys[fid], ltypes.get(t, t), lgroups.get(g, g), keys.get(tid, ("missing", tid))))
    return list(keys.values()), edges


def csv_cell(s):
    if s == "":
        return False, None
    if s == "#nil":
        return True, None
    if s == "#empty":
        return True, ""
    if s.startswith("##"):
        return True, s[1:]
    return True, s


def load_csv_report(dirpath):
    """A small xBRL-CSV reader: tables with `$column` parameter dimensions (row-per-fact)."""
    metas = [n for n in os.listdir(dirpath) if n.endswith(".json")]
    if not metas:
        return None
    with open(os.path.join(dirpath, metas[0]), encoding="utf-8") as fh:
        meta = json.load(fh)
    di = meta.get("documentInfo", {})
    doc = Doc(di.get("namespaces"))
    ltypes = dict(RESERVED_LINKS)
    ltypes.update(di.get("linkTypes", {}))
    lgroups = dict(RESERVED_LINKS)
    lgroups.update(di.get("linkGroups", {}))
    templates = meta.get("tableTemplates", {})
    keys = {}
    for tname, t in meta.get("tables", {}).items():
        tmpl = templates[t.get("template", tname)]
        with open(os.path.join(dirpath, t["url"]), encoding="utf-8-sig", newline="") as fh:
            rows = list(csv.reader(fh))
        header = rows[0]
        col = {h: i for i, h in enumerate(header)}
        rid = tmpl.get("rowIdColumn")
        for ri, r in enumerate(rows[1:]):
            row_id = r[col[rid]] if rid else "r%d" % ri

            def resolve(spec):
                if isinstance(spec, str) and spec.startswith("$"):
                    c = col.get(spec[1:])
                    return csv_cell(r[c]) if c is not None else (False, None)
                return True, spec

            for cname, cdef in tmpl.get("columns", {}).items():
                if "dimensions" not in cdef:
                    continue
                present, value = csv_cell(r[col[cname]])
                if not present:
                    continue
                dims = {}
                for k, v in list(tmpl.get("dimensions", {}).items()) + list(cdef["dimensions"].items()):
                    p, val = resolve(v)
                    if p:
                        dims[k] = val
                f = {"value": value, "dimensions": dims}
                if "decimals" in tmpl:
                    p, dec = resolve(tmpl["decimals"])
                    if p and dec is not None:
                        f["decimals"] = int(dec)
                keys["%s.%s.%s" % (tname, row_id, cname)] = fact_key(doc, f)
    edges = []
    for t, groups in (meta.get("links") or {}).items():
        for g, srcs in groups.items():
            for src, tgts in srcs.items():
                for tid in tgts:
                    edges.append((keys.get(src, ("missing", src)), ltypes.get(t, t), lgroups.get(g, g), keys.get(tid, ("missing", tid))))
    return list(keys.values()), edges


FIELDS = ("concept", "entity", "period", "unit", "language", "dims", "value", "decimals")


def describe(a_only, b_only, limit):
    """Pair up mismatches by concept and show which fields differ."""
    out = []
    by_c = collections.defaultdict(list)
    for k in b_only:
        by_c[k[0]].append(k)
    for k in a_only[:limit]:
        cands = by_c.get(k[0]) or []
        if cands:
            best = min(cands, key=lambda c: sum(1 for x, y in zip(k, c) if x != y))
            diffs = ["%s: %r != %r" % (FIELDS[i], k[i], best[i]) for i in range(len(k)) if k[i] != best[i]]
            out.append("  %s  %s" % (k[0], "; ".join(d[:300] for d in diffs)))
        else:
            out.append("  arelle-only %r" % (k,))
    for k in b_only[: max(0, limit - len(out))]:
        if k[0] not in {a[0] for a in a_only}:
            out.append("  crossfoot-only %r" % (k,))
    return out


def main():
    args = sys.argv[1:]
    use_csv = "--csv" in args
    quiet = "--quiet" in args
    fails = 10
    if "--fails" in args:
        fails = int(args[args.index("--fails") + 1])
    pos = [a for i, a in enumerate(args) if not a.startswith("--") and (i == 0 or args[i - 1] != "--fails")]
    adir, cdir = pos[0], pos[1]
    tot_a = tot_m = tot_max = 0
    edges_a = edges_m = 0
    n = ident = 0
    missing = []
    shown = 0
    for name in sorted(os.listdir(adir)):
        if not name.endswith(".oim.json"):
            continue
        base = name[: -len(".oim.json")]
        a = load_json_report(os.path.join(adir, name))
        if a is None:
            continue
        cpath = os.path.join(cdir, base + (".csv" if use_csv else ".cf.json"))
        if not os.path.exists(cpath):
            missing.append(base)
            continue
        c = load_csv_report(cpath) if use_csv else load_json_report(cpath)
        if c is None:
            missing.append(base)
            continue
        n += 1
        ca, cb = collections.Counter(a[0]), collections.Counter(c[0])
        matched = sum((ca & cb).values())
        ea, eb = collections.Counter(a[1]), collections.Counter(c[1])
        em = sum((ea & eb).values())
        tot_a += len(a[0])
        tot_m += matched
        tot_max += max(len(a[0]), len(c[0]))
        edges_a += max(len(a[1]), len(c[1]))
        edges_m += em
        ok = matched == len(a[0]) == len(c[0]) and em == len(a[1]) == len(c[1])
        ident += ok
        if not ok and not quiet:
            print("%s: arelle %d crossfoot %d matched %d; links %d/%d" % (base, len(a[0]), len(c[0]), matched, em, max(len(a[1]), len(c[1]))))
            if shown < fails:
                shown += 1
                for line in describe(list((ca - cb).elements()), list((cb - ca).elements()), 6):
                    print(line)
    pct = 100.0 * tot_m / tot_max if tot_max else 0.0
    lpct = 100.0 * edges_m / edges_a if edges_a else 100.0
    print("OIM %s vs Arelle: %d filings, %d identical (%.2f%%); facts %d/%d matched (%.4f%%); links %d/%d (%.2f%%)%s" % (
        "xBRL-CSV" if use_csv else "xBRL-JSON", n, ident, 100.0 * ident / n if n else 0, tot_m, tot_max, pct, edges_m, edges_a, lpct,
        ("; %d without Crossfoot output" % len(missing)) if missing else ""))
    if ADJUSTED[0]:
        print("  (%d fact entities containing ':' compared after Arelle's identifier split)" % ADJUSTED[0])
    log = os.path.join(cdir, "run.log")
    if os.path.exists(log):
        rt = collections.Counter()
        for line in open(log):
            for part in line.split():
                if part.startswith("json_rt=") or part.startswith("csv_rt="):
                    k, v = part.split("=", 1)
                    rt[(k, v == "ok")] += 1
        for k in ("json_rt", "csv_rt"):
            okc, bad = rt[(k, True)], rt[(k, False)]
            if okc + bad:
                print("round trip %s: %d/%d filings canonical-identical" % (k.replace("_rt", ""), okc, okc + bad))


if __name__ == "__main__":
    main()
