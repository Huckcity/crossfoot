# Status

**Current milestone:** v0.2.0 released (1 Dec 2026): engine, rule packs, tagger, desktop app, hosted API (preview). Remaining to launch: Adam's approvals (below).

## Resume here

1. Read `docs/CHARTER.md`, then this file, then `docs/WORKSTREAMS.md`.
2. Fresh machine: `bench/scripts/fetch.sh`. Private repos sit next to this one: `../crossfoot-pro` (rule packs,
   tagger, official binary, `conformance-pro`, `bench-tagger`) and `../crossfoot-site` (Worker: pages, licence
   service, `/tax/` mirror, `/app/`).
3. `bench/scoreboard` and compare with `docs/SCOREBOARD.md`.

## What works

- Tagger (`crossfoot tag`, Pro): strip-and-retag on 300 held-out CH filings — numeric P 0.896 / R 0.797,
  key document facts recall 0.858; judge `crossfoot-pro/bench-tagger`.
- Scoreboard: XBRL 2.1 99.67%, XSTS 99.77%, Dimensions 100%, Inline 99.76%, Formula 98.68%, Table 100%,
  UTR 100% (Pro), ESEF 97.34% (Pro); 403 Companies House filings identical to Arelle (facts + verdicts);
  0.6 s/filing vs Arelle 57 s. UK pack = Arelle validate/UK on 142/143 filings.
- v0.1.0 released: official binaries for 5 platforms (built by `crossfoot-pro/.github/workflows/build.yml`,
  uploaded to the public release with `gh release upload`), crates on crates.io (publishing in order).
- CLI: validate, facts, dump, table, convert (xBRL-JSON/CSV/XML), render (HTML/JSON), licence; Pro gating.
- Browser app at the preview `/app/` (wasm engine, taxonomy mirror, viewer, validation panel).
- Licence service proven in the ALGD Tests sandbox (buy, renew, refund/cancel → revoked).
- Fuzzing: `fuzz/` (5 targets); found and fixed 5 crash classes, then clean reruns (engine/xml/package/schema 40 min,
  engine/values 30 min). XML entity-expansion budget added (billion laughs, found by the API security review).
- Crossfoot Desktop (Tauri 2, crossfoot-pro `app/desktop`): native engine + rule packs, viewer, statements,
  exports, batch, licence; e2e via tauri-driver; bundles build on Linux/macOS/Windows (`desktop.yml`, unsigned).
- Hosted API on the preview (`/api/`, crossfoot-site): Worker for auth/metering/billing + engine in a Cloudflare
  Container; keys hashed in D1; Stripe meter for overage; sandbox e2e passed; `docs/API-SECURITY.md` in the site repo.
- crates.io: all 16 crates at 0.1.0.

## Next actions

1. Launch once approved: custom domain on the site Worker, `wrangler.live.jsonc` with live Stripe objects (licences
   + API meter), live D1, then point the CLI's licence service default at the domain.
2. Tagger beyond the targets' edge (P 0.9 / R 0.8): more statement phrasings, DOCX/PDF inputs, FRS 102 full accounts.
3. Per-target DTS for inline (last inline variation); EFM pack (SEC filings + Arelle EFM judge); single-instance
   desktop window; publish comparisons against commercial validators.

## Approvals Adam owes

- Domain `crossfoot.dev` (checked free on 30 Nov 2026).
- Live Stripe products: Pro £490/seat/yr, Team £1,990/yr, Server £4,900/server/yr.
- Live API: Stripe meter + product + 2 prices in live mode, a restricted live STRIPE_KEY, API_IP_PEPPER, live D1.
- Code-signing certificates for the desktop app (macOS Developer ID, Windows) — optional.
- Refund wording on /terms/ ("refund the current year in full if you cancel within 14 days of a charge").
