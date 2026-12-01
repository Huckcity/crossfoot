# Status

**Current milestone:** M1 released (v0.1.0, 1 Dec 2026). Working on M3/M4: tagger (in progress), desktop app, hosted API.

## Resume here

1. Read `docs/CHARTER.md`, then this file, then `docs/WORKSTREAMS.md`.
2. Fresh machine: `bench/scripts/fetch.sh`. Private repos sit next to this one: `../crossfoot-pro` (rule packs,
   tagger, official binary, `conformance-pro`, `bench-tagger`) and `../crossfoot-site` (Worker: pages, licence
   service, `/tax/` mirror, `/app/`).
3. `bench/scoreboard` and compare with `docs/SCOREBOARD.md`.

## What works

- Scoreboard: XBRL 2.1 99.67%, XSTS 99.77%, Dimensions 100%, Inline 99.76%, Formula 98.68%, Table 100%,
  UTR 100% (Pro), ESEF 97.34% (Pro); 403 Companies House filings identical to Arelle (facts + verdicts);
  0.8 s/filing vs Arelle 57 s. UK pack = Arelle validate/UK on 142/143 filings.
- v0.1.0 released: official binaries for 5 platforms (built by `crossfoot-pro/.github/workflows/build.yml`,
  uploaded to the public release with `gh release upload`), crates on crates.io (publishing in order).
- CLI: validate, facts, dump, table, convert (xBRL-JSON/CSV/XML), render (HTML/JSON), licence; Pro gating.
- Browser app at the preview `/app/` (wasm engine, taxonomy mirror, viewer, validation panel).
- Licence service proven in the ALGD Tests sandbox (buy, renew, refund/cancel → revoked).
- Fuzzing: `fuzz/` (5 targets); 40 min each found and fixed 5 crash classes; rerun with `fuzz/run.sh TARGET SECS`.

## Next actions

1. Tagger (crossfoot-pro branch `tagger`): finish to targets (held-out numeric P ≥ 0.9, R ≥ 0.8), wire into the
   official CLI, merge.
2. Desktop app (Tauri) on `app/web`; hosted API (accounts + Stripe subscriptions) — M3/M4.
3. Publish 0.1.1 crates with the fuzz fixes; per-target DTS for inline (last inline variation).

## Approvals Adam owes

- Domain `crossfoot.dev` (checked free on 30 Nov 2026).
- Live Stripe products: Pro £490/seat/yr, Team £1,990/yr, Server £4,900/server/yr.
- Refund wording on /terms/ ("refund the current year in full if you cancel within 14 days of a charge").
