#!/usr/bin/env python3
"""End-to-end judge, Arelle side: load each filing with Arelle, validate it and write the
canonical fact dump (same shape as `crossfoot dump`, see crates/core/src/canonical.rs).

usage: arelle_dump.py OUTDIR [--no-validate] [--skip-loading PATTERNS] FILE [FILE...]   (or --list FILE_WITH_PATHS)
  --calc N          Arelle ValidateCalcsMode (0 none = Arelle's default, 2 XBRL 2.1, 4 Calc 1.1)
  --no-validate     facts only (no validation; errors are load errors only)
  --skip-loading    Arelle's --skipLoading: '|'-separated file name patterns not to load (e.g. the
                    standard taxonomy's label/reference/presentation linkbases, which do not
                    affect facts or instance validity; cuts Arelle's time per filing)
Writes OUTDIR/<basename>.json with {"facts": [...], "errors": [...], "seconds": t}.
"""
import json
import os
import re
import sys
import time
from decimal import Decimal, InvalidOperation

from arelle import Cntlr

TAG = re.compile(r"<[^>]*>")


def fnv64(s):
    h = 0xcbf29ce484222325
    for b in s.encode("utf-8"):
        h ^= b
        h = (h * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return h


def normalize_text(v):
    if "<" in v and ">" in v:
        out, in_tag = [], False
        for ch in v:
            if ch == "<":
                in_tag = True
                out.append(" ")
            elif ch == ">" and in_tag:
                in_tag = False
            elif not in_tag:
                out.append(ch)
        s = "".join(out)
        s = s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", '"').replace("&apos;", "'").replace("&nbsp;", " ").replace("&amp;", "&")
    else:
        s = v
    collapsed = " ".join(w for w in re.split(r"[\s ]+", s) if w)
    if len(collapsed) > 120:
        return "#%016x:%d" % (fnv64(collapsed), len(collapsed))
    return collapsed


def canon_decimal(v):
    try:
        d = Decimal(v.strip())
    except (InvalidOperation, AttributeError):
        return str(v).strip()
    if not d.is_finite():
        return v.strip()
    if d == 0:
        return "0"
    s = format(d.normalize(), "f")
    if "." in s:
        s = s.rstrip("0").rstrip(".")
    return s


def dt(d):
    return d.strftime("%Y-%m-%dT%H:%M:%S") + ("Z" if d.tzinfo is not None else "")


def period_key(ctx):
    if ctx.isForeverPeriod:
        return "forever"
    if ctx.isInstantPeriod:
        return "i:" + dt(ctx.instantDatetime)
    return "d:%s/%s" % (dt(ctx.startDatetime), dt(ctx.endDatetime))


def dump_model(mx):
    facts = []
    for f in mx.factsInInstance:
        if not f.isItem:
            continue
        c = f.qname.clarkNotation
        ctx = f.context
        if ctx is not None:
            scheme, ident = ctx.entityIdentifier
            e = "%s|%s" % (scheme, (ident or "").strip())
            p = period_key(ctx)
            d = {}
            for dq, dv in ctx.qnameDims.items():
                if dv.isExplicit:
                    d[dq.clarkNotation] = dv.memberQname.clarkNotation if dv.memberQname is not None else ""
                else:
                    tm = dv.typedMember
                    d[dq.clarkNotation] = normalize_text((tm.stringValue if tm is not None else "").strip())
        else:
            e, p, d = "", "", {}
        u = ""
        if f.unit is not None:
            num, den = f.unit.measures
            ns = sorted(q.clarkNotation for q in num)
            ds = sorted(q.clarkNotation for q in den)
            u = "*".join(ns) + (("/" + "*".join(ds)) if ds else "")
        numeric = f.isNumeric
        if f.isNil:
            v = ""
        elif f.isFraction:
            num = f.fractionValue[0] if hasattr(f, "fractionValue") else ""
            den = f.fractionValue[1] if hasattr(f, "fractionValue") else ""
            v = "%s/%s" % (canon_decimal(str(num)), canon_decimal(str(den)))
        elif numeric:
            v = canon_decimal(f.value)
        else:
            v = normalize_text(f.value or "")
        if f.decimals is not None:
            dec = "INF" if f.decimals == "INF" else str(int(f.decimals))
        elif f.precision is not None:
            dec = "pINF" if f.precision == "INF" else "p%d" % int(f.precision)
        else:
            dec = ""
        lang = "" if numeric else (f.xmlLang or "").lower()
        facts.append({"c": c, "e": e, "p": p, "d": dict(sorted(d.items())), "u": u, "v": v, "dec": dec, "nil": bool(f.isNil), "lang": lang})
    facts.sort(key=lambda x: (x["c"], x["e"], x["p"], sorted(x["d"].items()), x["u"], x["v"], x["dec"], x["nil"], x["lang"]))
    return facts


def entries_of(path):
    """A report package (.zip) is loaded through its report document inside the archive
    (Arelle's archive/inner path form): the first Inline XBRL or XBRL file under reports/.
    A plain zip of filing documents (Companies House CIC accounts + CIC34 report) gives each
    document as a separate report, as Crossfoot loads it."""
    if not path.lower().endswith(".zip"):
        return [path]
    import zipfile
    # Windows tools write `\\` separators; Arelle maps them, so name entries with `/`
    names = sorted(n.replace("\\", "/") for n in zipfile.ZipFile(path).namelist())
    rep = [n for n in names if "/reports/" in "/" + n and n.lower().endswith((".xhtml", ".html", ".htm"))
           and "ixbrlviewer" not in n.lower()]
    rep = rep[:1] or [n for n in names if "/reports/" in "/" + n and n.lower().endswith((".xbrl", ".xml"))][:1]
    if not rep and not any(n.endswith("META-INF/reportPackage.json") for n in names):
        rep = [n for n in names if "meta-inf/" not in n.lower() and n.lower().endswith((".xhtml", ".html", ".htm", ".xbrl"))]
    return [os.path.join(path, r) for r in rep] or [path]


def main():
    args = sys.argv[1:]
    outdir = args.pop(0)
    validate = True
    skip = None
    calcs = 0
    while args and args[0] in ("--no-validate", "--skip-loading", "--calc"):
        opt = args.pop(0)
        if opt == "--no-validate":
            validate = False
        elif opt == "--calc":
            calcs = int(args.pop(0))
        else:
            skip = args.pop(0)
    if args and args[0] == "--list":
        with open(args[1]) as fh:
            files = [l.strip() for l in fh if l.strip()]
    else:
        files = args
    os.makedirs(outdir, exist_ok=True)
    cntlr = Cntlr.Cntlr(logFileName="logToBuffer")
    cntlr.webCache.workOffline = False
    from arelle.ModelFormulaObject import FormulaOptions
    cntlr.modelManager.formulaOptions = FormulaOptions()
    # Arelle's ValidateCalcsMode: 0 none (Arelle's default), 2 XBRL 2.1, 4 Calc 1.1 round
    cntlr.modelManager.validateCalcs = calcs
    if skip:
        import fnmatch
        cntlr.modelManager.skipLoading = re.compile("|".join(fnmatch.translate(f) for f in skip.split("|")))
    for path in files:
        out = os.path.join(outdir, os.path.basename(path) + ".json")
        if os.path.exists(out):
            continue
        t0 = time.time()
        try:
            if path.lower().endswith(".zip"):
                # apply the package's catalog for this session only (never saved to Arelle's config)
                cntlr.packages.add(path, "")
                cntlr._packageManager.rebuildRemappings(cntlr)
                cntlr._packageManager.packagesConfigChanged = False
            facts, errors = [], []
            for entry in entries_of(path):
                mx = cntlr.modelManager.load(entry)
                if validate:
                    try:
                        cntlr.modelManager.validate()
                    except Exception as ex:  # noqa: an Arelle validation crash keeps the facts
                        import traceback
                        traceback.print_exc()
                        errors.append("exception-in-validation:%s" % type(ex).__name__)
                facts += dump_model(mx)
                errors += [str(e) for e in mx.errors if e]
                mx.close()
            facts.sort(key=lambda x: (x["c"], x["e"], x["p"], sorted(x["d"].items()), x["u"], x["v"], x["dec"], x["nil"], x["lang"]))
            errors.sort()
        except Exception as ex:  # noqa
            import traceback
            traceback.print_exc()
            facts, errors = [], ["exception:%s" % type(ex).__name__]
        with open(out, "w") as fh:
            json.dump({"facts": facts, "errors": errors, "seconds": round(time.time() - t0, 3)}, fh)
        print(os.path.basename(path), len(facts), len(errors), round(time.time() - t0, 2), flush=True)


if __name__ == "__main__":
    main()
