#!/usr/bin/env python3
"""Summarise bench/scripts/cli_speed.sh and arelle_speed.sh CSVs: per build, median/mean/p90 wall, CPU (user+sys), max RSS.

usage: speed_summary.py OUT.csv [OUT.csv ...]
"""
import csv, statistics as st, sys
from collections import defaultdict

def q(xs, p):
    xs = sorted(xs); k = (len(xs) - 1) * p; f = int(k); c = min(f + 1, len(xs) - 1)
    return xs[f] + (xs[c] - xs[f]) * (k - f)

for path in sys.argv[1:]:
    rows = list(csv.DictReader(open(path)))
    by = defaultdict(list)
    for r in rows:
        by[r.get('build', 'arelle')].append(r)
    print(f'## {path}')
    print('| build | runs | rc!=0 | wall median | wall mean | wall p90 | wall max | user+sys median | sys median | RSS median MB | load1 median |')
    print('|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|')
    for b, rs in by.items():
        w = [float(r['wall']) for r in rs]; cpu = [float(r['user']) + float(r['sys']) for r in rs]
        s = [float(r['sys']) for r in rs]; m = [int(r['maxrss_kb']) / 1024 for r in rs]
        bad = sum(1 for r in rs if r['rc'] != '0')
        ld = [float(r['load1']) for r in rs]
        print(f'| {b} | {len(rs)} | {bad} | {st.median(w):.2f} | {st.mean(w):.2f} | {q(w, .9):.2f} | {max(w):.2f} | {st.median(cpu):.2f} | {st.median(s):.2f} | {st.median(m):.0f} | {st.median(ld):.1f} |')
    if any('out_sha' in r for r in rows):
        per = defaultdict(set)
        for r in rows:
            per[r['file']].add(r['out_sha'])
        print(f'files where builds disagree on output: {sum(1 for v in per.values() if len(v) > 1)} of {len(per)}')
