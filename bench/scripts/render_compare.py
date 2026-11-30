#!/usr/bin/env python3
"""Render judge: compare Crossfoot's statement row trees with Arelle's presentation view.

Both sides are <base>.pre.json files: {"roles": [{"role", "definition", "rows": [{c, depth,
pref, label}]}]} — Arelle's from bench/scripts/oim_arelle.py (the `--pre` walk of
ViewFileRelationshipSet), Crossfoot's from crates/render/examples/render.rs
(statements_with(RenderOptions::full())).

A row is identical when concept, depth, preferred label role and label text (whitespace
collapsed) agree at the same position of the role's row sequence (rows aligned with difflib
so one extra row does not fail the rest). Role order is compared too.

usage: render_compare.py ARELLE_DIR CF_DIR [--fails N]
"""
import difflib
import json
import os
import re
import sys


def norm(s):
    return " ".join((s or "").split())


def row_key(r):
    return (r["c"], r["depth"], r.get("pref") or "", norm(r.get("label")))


def main():
    args = sys.argv[1:]
    fails = 10
    if "--fails" in args:
        i = args.index("--fails")
        fails = int(args[i + 1])
        del args[i : i + 2]
    adir, cdir = args[0], args[1]
    files = 0
    files_ident = 0
    rows_total = rows_same = 0
    roles_total = roles_same = 0
    order_ok = 0
    shown = 0
    field_diffs = {"concept": 0, "depth": 0, "pref": 0, "label": 0}
    for name in sorted(os.listdir(adir)):
        if not name.endswith(".pre.json"):
            continue
        cpath = os.path.join(cdir, name)
        if not os.path.exists(cpath):
            continue
        a = json.load(open(os.path.join(adir, name)))
        c = json.load(open(cpath))
        if not isinstance(a.get("roles"), list):
            continue
        files += 1
        ar = {r["role"]: r for r in a["roles"]}
        cr = {r["role"]: r for r in c["roles"]}
        if [r["role"] for r in a["roles"]] == [r["role"] for r in c["roles"] if r["role"] in ar]:
            order_ok += 1
        ident = True
        for role, r in ar.items():
            roles_total += 1
            ak = [row_key(x) for x in r["rows"]]
            ck = [row_key(x) for x in cr.get(role, {"rows": []})["rows"]]
            n = max(len(ak), len(ck))
            rows_total += n
            if ak == ck:
                rows_same += n
                roles_same += 1
                continue
            ident = False
            sm = difflib.SequenceMatcher(None, ak, ck, autojunk=False)
            same = sum(b.size for b in sm.get_matching_blocks())
            rows_same += same
            # classify differences between rows at aligned replace positions
            for tag, i1, i2, j1, j2 in sm.get_opcodes():
                if tag != "replace":
                    continue
                for x, y in zip(ak[i1:i2], ck[j1:j2]):
                    for k, idx in (("concept", 0), ("depth", 1), ("pref", 2), ("label", 3)):
                        if x[idx] != y[idx]:
                            field_diffs[k] += 1
            if shown < fails:
                shown += 1
                print("%s %s: arelle %d rows, crossfoot %d, same %d" % (name, role, len(ak), len(ck), same))
                k = 0
                for tag, i1, i2, j1, j2 in sm.get_opcodes():
                    if tag == "equal":
                        continue
                    for x in ak[i1:i2][:3]:
                        print("   - %r" % (x,))
                    for y in ck[j1:j2][:3]:
                        print("   + %r" % (y,))
                    k += 1
                    if k >= 3:
                        break
        extra = [r for r in cr if r not in ar]
        if extra:
            ident = False
            roles_total += len(extra)
            for role in extra:
                rows_total += len(cr[role]["rows"])
            if shown < fails:
                shown += 1
                print("%s: crossfoot-only roles %s" % (name, extra[:3]))
        files_ident += ident
    pct = 100.0 * rows_same / rows_total if rows_total else 0.0
    print("Render vs Arelle: %d filings, %d identical; roles %d/%d identical; rows %d/%d (%.4f%%); role order %d/%d" % (
        files, files_ident, roles_same, roles_total, rows_same, rows_total, pct, order_ok, files))
    if any(field_diffs.values()):
        print("  aligned-row field differences: %s" % field_diffs)


if __name__ == "__main__":
    main()
