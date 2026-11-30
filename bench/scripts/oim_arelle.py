#!/usr/bin/env python3
"""OIM + render judges, Arelle side. Loads each filing once with Arelle (no validation) and
writes, per filing:

  OUTDIR/<basename>.oim.json   xBRL-JSON saved by Arelle's saveLoadableOIM plugin
  OUTDIR/<basename>.pre.json   presentation trees, same walk as `arelleCmdLine --pre`
                               (ViewFileRelationshipSet): roles sorted by definition, root
                               concepts, children in arc order, label by preferredLabel with
                               linkroleHint, qname fallback.

usage: oim_arelle.py OUTDIR FILE [FILE...]   (or --list FILE_WITH_PATHS)
Run with the Arelle venv python. Existing outputs are skipped.
"""
import json
import os
import sys
import time

from arelle import Cntlr, XbrlConst
from arelle.ModelDtsObject import ModelConcept


def pre_trees(mx, lang):
    out = []
    rs = mx.relationshipSet(XbrlConst.parentChild)
    if not rs:
        return out
    roles = []
    for lr in rs.linkRoleUris:
        rts = mx.roleTypes.get(lr)
        if rts:
            definition = rts[0].genLabel(lang=lang, strip=True) or rts[0].definition or lr
        else:
            definition = lr
        roles.append((definition, lr))
    roles.sort()
    for definition, lr in roles:
        lrs = mx.relationshipSet(XbrlConst.parentChild, lr)
        rows = []

        def walk(concept, rel, pref, depth, rset, visited):
            if concept is None or not isinstance(concept, ModelConcept):
                return
            label = concept.label(pref, lang=lang, linkroleHint=rset.linkrole)
            rows.append({
                "c": concept.qname.clarkNotation,
                "depth": depth,
                "pref": (rel.preferredLabel or "") if rel is not None else "",
                "label": label,
                "abstract": bool(concept.isAbstract),
            })
            if concept in visited:
                return
            visited.add(concept)
            for r in rset.fromModelObject(concept):
                nested = rset
                if r.targetRole:
                    nested = mx.relationshipSet(rset.arcrole, r.targetRole)
                walk(r.toModelObject, r, r.preferredLabel or None, depth + 1, nested, visited)
            visited.remove(concept)

        for root in lrs.rootConcepts:
            walk(root, None, None, 0, lrs, set())
        out.append({"role": lr, "definition": definition, "rows": rows})
    return out


def main():
    args = sys.argv[1:]
    outdir = args.pop(0)
    if args and args[0] == "--list":
        with open(args[1]) as fh:
            files = [l.strip() for l in fh if l.strip()]
    else:
        files = args
    os.makedirs(outdir, exist_ok=True)
    cntlr = Cntlr.Cntlr(logFileName="logToBuffer")
    cntlr.webCache.workOffline = False
    cntlr.modelManager.defaultLang = "en"
    from arelle.plugin.saveLoadableOIM import saveLoadableOIM
    for path in files:
        base = os.path.join(outdir, os.path.basename(path))
        if os.path.exists(base + ".pre.json"):
            continue
        t0 = time.time()
        try:
            mx = cntlr.modelManager.load(path)
            try:
                saveLoadableOIM(mx, base + ".oim.json")
            except Exception as ex:  # noqa
                with open(base + ".oim.json", "w") as fh:
                    json.dump({"exception": repr(ex)}, fh)
            pre = pre_trees(mx, "en")
            mx.close()
        except Exception as ex:  # noqa
            pre = {"exception": repr(ex)}
        with open(base + ".pre.json", "w") as fh:
            json.dump({"roles": pre, "seconds": round(time.time() - t0, 3)}, fh)
        print(os.path.basename(path), round(time.time() - t0, 2), flush=True)


if __name__ == "__main__":
    main()
