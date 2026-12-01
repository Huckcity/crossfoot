#!/usr/bin/env python3
"""Pick a stratified Arelle comparison sample from the Companies House day file.

usage: ch_stratify.py FP.TSV ARELLE_DIR OUT_LIST [--total 650] [--seed 7]
Every (producer, taxonomy) stratum gets up to 3 compared filings and every producer up to 8
(counting filings already dumped in ARELLE_DIR); the rest is filled at random to --total.
"""
import collections, os, random, sys


def main():
    a = sys.argv[1:]
    fp_path, adir, out = a[0], a[1], a[2]
    total = int(a[a.index("--total") + 1]) if "--total" in a else 650
    seed = int(a[a.index("--seed") + 1]) if "--seed" in a else 7
    fp = [l.rstrip("\n").split("\t") for l in open(fp_path)]
    done = set(f[:-5] for f in os.listdir(adir) if f.endswith(".json"))
    by = collections.defaultdict(list)
    have = collections.Counter()
    for path, prod, raw, tax in fp:
        if os.path.basename(path) in done:
            have[(prod, tax)] += 1
        else:
            by[(prod, tax)].append(path)
    rnd = random.Random(seed)
    pick = []
    for k in sorted(by):
        v = by[k]
        rnd.shuffle(v)
        need = max(0, min(len(v) + have[k], 3) - have[k])
        pick += v[:need]
        by[k] = v[need:]
    picked = set(pick)
    prodtot = collections.Counter()
    for path, prod, raw, tax in fp:
        if os.path.basename(path) in done or path in picked:
            prodtot[prod] += 1
    for prod in sorted(set(p for p, _ in by)):
        pool = [x for (p, t), v in sorted(by.items()) if p == prod for x in v]
        rnd.shuffle(pool)
        take = pool[: max(0, 8 - prodtot[prod])]
        pick += take
        s = set(take)
        for k in by:
            if k[0] == prod:
                by[k] = [x for x in by[k] if x not in s]
    rest = [x for k in sorted(by) for x in by[k]]
    rnd.shuffle(rest)
    pick += rest[: max(0, total - len(pick))]
    print("picked", len(pick), "already compared", sum(have.values()))
    open(out, "w").write("\n".join(pick) + "\n")


if __name__ == "__main__":
    main()
