#!/usr/bin/env python3
"""Fetch ESEF/UKSEF report packages and Arelle's published validation results from
filings.xbrl.org (JSON:API at https://filings.xbrl.org/api/filings).

usage: esef_fetch.py OUTDIR [--n 600] [--seed 1] [--list-only] [--first ID,ID...] [--pages 1-14,20]
  OUTDIR/index.json      every filing record (cached; refreshed with --refresh)
  OUTDIR/sample.json     the stratified sample (country x period year), with message lists
  OUTDIR/pkg/<id>.zip    the report packages
  OUTDIR/msgs/<id>.json  the repository's validation messages (Arelle's results)
Polite: about one request a minute (the site's limit), back-off on 429; packages without\nerrors in the repository's results need no messages request., identifies itself.
"""
import json, os, random, sys, time, urllib.error, urllib.parse, urllib.request
from collections import defaultdict

UA = "Crossfoot (ALGD LTD) support@crossfoot.dev"
BASE = "https://filings.xbrl.org"
_last = [0.0]
DELAY = float(os.environ.get("ESEF_DELAY", "61"))  # the site answers 429 to bursts


def get(url, binary=False):
    wait = DELAY - (time.time() - _last[0])
    if wait > 0:
        time.sleep(wait)
    _last[0] = time.time()
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    for attempt in range(8):
        try:
            t0 = time.time()
            with urllib.request.urlopen(req, timeout=180) as r:
                data = r.read()
            if "-v" in sys.argv:
                print("get %.1fs %s" % (time.time() - t0, url[-60:]), flush=True)
            _last[0] = time.time()
            return data if binary else json.loads(data)
        except urllib.error.HTTPError as e:
            if e.code == 404 or attempt == 7:
                raise
            # 429: honour Retry-After, else back off
            ra = e.headers.get("Retry-After")
            print("http", e.code, url[-60:], "retry-after", ra, flush=True)
            time.sleep(int(ra) if ra and ra.isdigit() else 61)
        except Exception:  # noqa
            if attempt == 7:
                raise
            time.sleep(5 * (attempt + 1))


def main():
    a = sys.argv[1:]
    out = a[0]
    n = int(a[a.index("--n") + 1]) if "--n" in a else 600
    seed = int(a[a.index("--seed") + 1]) if "--seed" in a else 1
    os.makedirs(os.path.join(out, "pkg"), exist_ok=True)
    os.makedirs(os.path.join(out, "msgs"), exist_ok=True)
    idx = os.path.join(out, "index.json")
    if not os.path.exists(idx) or "--refresh" in a:
        # one cached file per index page, so an interrupted run resumes
        os.makedirs(os.path.join(out, "index"), exist_ok=True)
        # --pages 1-14,18,22: fetch only these index pages (the site allows about one request
        # a minute, so a partial index spread over the id range saves the budget for packages)
        pages = None
        if "--pages" in a:
            pages = []
            for part in a[a.index("--pages") + 1].split(","):
                lo, _, hi = part.partition("-")
                pages += list(range(int(lo), int(hi or lo) + 1))
        recs, page = [], 1
        while True:
            if pages is not None:
                if not pages:
                    break
                page = pages.pop(0)
            pp = os.path.join(out, "index", "%03d.json" % page)
            if not os.path.exists(pp):
                d = get(BASE + "/api/filings?page%%5Bsize%%5D=1000&page%%5Bnumber%%5D=%d" % page)
                json.dump(d, open(pp, "w"))
            d = json.load(open(pp))
            recs += [dict(id=x["id"], **x["attributes"]) for x in d["data"]]
            print("index", len(recs), flush=True)
            if pages is None:
                if not d["links"].get("next") or not d["data"]:
                    break
                page += 1
        json.dump(recs, open(idx, "w"))
    recs = json.load(open(idx))
    # stratify: country x year of period end; only packages Arelle processed into a report
    strata = defaultdict(list)
    for r in recs:
        if not r.get("package_url") or not r.get("period_end"):
            continue
        strata[(r["country"], r["period_end"][:4])].append(r)
    rnd = random.Random(seed)
    for v in strata.values():
        rnd.shuffle(v)
    keys = sorted(strata)
    sample, i = [], 0
    while len(sample) < n and any(strata[k] for k in keys):
        for k in keys:
            if strata[k] and len(sample) < n:
                sample.append(strata[k].pop())
        i += 1
    if "--first" in a:
        # filings fetched before the stratified sample (e.g. the largest banks' reports for
        # the performance check)
        first = a[a.index("--first") + 1].split(",")
        byid = {r["id"]: r for r in recs}
        sample = [byid[i] for i in first if i in byid] + [r for r in sample if r["id"] not in first]
    print("strata", len(keys), "sample", len(sample), flush=True)
    if "--list-only" in a:
        return
    for k, r in enumerate(sample):
        pid = r["id"]
        mp = os.path.join(out, "msgs", pid + ".json")
        if not os.path.exists(mp) and not r.get("error_count"):
            # no errors in the repository's Arelle run: inconsistencies/warnings are counted in
            # the index record; the messages themselves are not needed for the verdict
            json.dump([], open(mp, "w"))
        if not os.path.exists(mp):
            msgs, url = [], BASE + "/api/filings/%s/validation_messages?page%%5Bsize%%5D=1000" % pid
            while url:
                d = get(url)
                msgs += [x["attributes"] for x in d["data"]]
                url = d.get("links", {}).get("next")
            json.dump(msgs, open(mp, "w"))
        pp = os.path.join(out, "pkg", pid + ".zip")
        if not os.path.exists(pp):
            try:
                data = get(BASE + urllib.parse.quote(r["package_url"], safe="/%"), binary=True)
                open(pp + ".part", "wb").write(data)
                os.rename(pp + ".part", pp)
            except Exception as e:  # noqa
                print("fail", pid, e, flush=True)
                continue
        r["pkg"] = pp
        print("fetched", k, pid, r["country"], r["period_end"], flush=True)
        json.dump([x for x in sample if x.get("pkg")], open(os.path.join(out, "sample.json"), "w"), indent=0)


if __name__ == "__main__":
    main()
