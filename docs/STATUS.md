# Status

**Current milestone:** LIVE at https://crossfoot.dev; v0.3.3 released 25 Dec 2026 (a zip of separate reports, such as a Companies House CIC bundle, is validated report by report). v0.3.2 (16 Dec 2026) (`--inline-target`, mimalloc on the static Linux CLI). v0.3.1 (11 Dec 2026): ESEF suite 188/188, local files on Windows. v0.3.0 (1 Dec 2026) brought the breadth: EDGAR, UKSEF, NL, ROS, EDINET, IRD, CIPC, Versioning, Enumerations, taxonomy diff, edge cases at scale.

## Resume here

1. Read `docs/CHARTER.md`, then this file, then `docs/WORKSTREAMS.md`.
2. Fresh machine: `bench/scripts/fetch.sh`. Private repos sit next to this one: `../crossfoot-pro` (rule packs,
   tagger, official binary, `conformance-pro`, `bench-tagger`) and `../crossfoot-site` (Worker: pages, licence
   service, `/tax/` mirror, `/app/`).
3. `bench/scoreboard` and compare with `docs/SCOREBOARD.md`.

## What works

- Tagger (`crossfoot tag`, Pro): strip-and-retag on 300 held-out CH filings — numeric P 0.896 / R 0.797,
  key document facts recall 0.858; judge `crossfoot-pro/bench-tagger`.
- Scoreboard: XBRL 2.1 99.67%, XSTS 99.77%, Dimensions 100%, Inline 100%, Formula 98.83%, Table 100%,
  UTR 100% (Pro), ESEF 100% (Pro); 403 Companies House filings identical to Arelle (facts + verdicts).
  UK pack (v0.3.2, 18 Dec 2026) = Arelle 2.48.1 validate/UK on 573/576 sampled Companies House filings (897/936
  judged; the rest are CIC zips, #10, and filings with two ApplicableLegislation facts, where Arelle picks one at
  random), 0 false errors; 11,517 filings of the 5 Dec 2026 day file, 0 crashes.
- Speed, released CLI against Arelle 2.48.1, one process per filing, taxonomy caches warm (`bench/scripts/cli_speed.sh`,
  `arelle_speed.sh`): 0.32 s vs 9.68 s median on 50 Companies House filings (v0.3.2, 16 Dec 2026; v0.3.1 0.48 s); 0.90 s vs 14.05 s mean on 11
  ESEF reports (v0.3.1, 11 Dec 2026). Findings match Arelle on all 12 once Arelle loads every target as its ESEF plugin does; the
  Danish DKGAAP target 404s, and `--inline-target (default)` matches plain `arelleCmdLine --validate` (issue #5).
- Releases: tag `vX.Y.Z` here and run `cargo publish --workspace` (18 crates); tag `vX.Y.Z` and `desktop-vX.Y.Z`
  in crossfoot-pro, which run the Slipway pipelines `.slipway/build.yaml` (CLI for 5 platforms) and
  `.slipway/desktop.yaml` (installers); `slipway artifact download`, then `gh release create`/`upload` with
  `SHA256SUMS` here. Then the site (crossfoot-site: numbers, version strings, `/app/` and `container/pkg` wasm).
- CLI: validate, facts, dump, table, convert (xBRL-JSON/CSV/XML), render (HTML/JSON), licence; Pro gating.
- Browser app at https://crossfoot.dev/app/ (wasm engine, taxonomy mirror, viewer, validation panel).
- Licence service live at crossfoot.dev (the CLI's default), proven in the ALGD Tests sandbox first (buy, renew,
  refund/cancel → revoked).
- Fuzzing: `fuzz/` (5 targets); found and fixed 5 crash classes, then clean reruns (engine/xml/package/schema 40 min,
  engine/values 30 min). XML entity-expansion budget added (billion laughs, found by the API security review).
- Crossfoot Desktop (Tauri 2, crossfoot-pro `app/desktop`): native engine + rule packs, viewer, statements,
  exports, batch, licence; e2e via tauri-driver; bundles build on Linux/macOS/Windows (`.slipway/desktop.yaml`): macOS dmgs are
  Developer ID signed, notarised and stapled; Windows msi/setup.exe are Azure Trusted Signing signed (ALGD LTD).
- Hosted API at https://crossfoot.dev/api/ (crossfoot-site): Worker for auth/metering/billing + engine in a Cloudflare
  Container; keys hashed in D1; Stripe meter for overage; sandbox e2e passed; `docs/API-SECURITY.md` in the site repo.
- crates.io: all 18 crates at 0.3.3.

## Breadth vs Arelle (after wave 4)

Done: EDGAR (EFM pack + SEC transforms), UKSEF, NL SBR/KVK, ROS, EDINET, IRD, CIPC, Versioning 1.0, Extensible
Enumerations, taxonomy diff/browse, whole CH day file + 1,065 stratified filings + 113 ESEF reports. Not yet: EBA/EIOPA
filing rules, Denmark (DBA, no public suite), SEC R-file rendering, taxonomy browser panel in the apps (APIs exist),
sharing one DTS across filings (proposal in WORKSTREAMS), more ESEF reports (filings.xbrl.org rate-limits to ~45/h;
`bench/scripts/esef_fetch.py` resumes).

## Next actions

1. Tagger beyond the targets' edge (P 0.9 / R 0.8): more statement phrasings, DOCX/PDF inputs, FRS 102 full accounts.
2. Per-target DTS for inline (last inline variation); single-instance
   desktop window; publish comparisons against commercial validators.

## Owed by Adam

- Stripe dashboard re-authentication to create the restricted live key `crossfoot-api-worker` (Checkout Sessions
  write, meter events write, Subscriptions/Customers/Prices/Products read) → `secrets set CROSSFOOT_STRIPE_API_KEY`,
  then Secrets Store binding STRIPE_KEY_STORE in `wrangler.live.jsonc`. Until then API overage queues in D1.

## Community & Integration Issues (2026-12-02)

- `erp-mafia/accounted` issue #4360 (open, optional single-binary iXBRL validator): https://github.com/erp-mafia/accounted/issues/4360
