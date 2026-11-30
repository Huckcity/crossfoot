# Status

**Current milestone:** M1 (engine release) — engine gates met; wave 2 running (rules, table, browser app, OIM + render).

## Resume here

1. Read `docs/CHARTER.md`, then this file, then `docs/WORKSTREAMS.md`.
2. Fresh machine: `bench/scripts/fetch.sh` (suites, Companies House day file, Arelle venv). The private
   repos sit next to this one: `../crossfoot-pro` (rule packs, tagger, official binary) and
   `../crossfoot-site` (Cloudflare Worker: pages, licence service, taxonomy mirror, browser app).
3. `bench/scoreboard --fast` and compare with `docs/SCOREBOARD.md`.
4. Continue from "Next actions".

## What works (30 Nov 2026, 22:30)

- Scoreboard on main: XBRL 2.1 99.67%, XSTS 99.77%, Dimensions 100%, Inline XBRL 99.76%, Formula 90.6%;
  113 real Companies House filings identical to Arelle (facts and verdicts); Crossfoot ~1.2 s/filing vs Arelle ~78 s.
- CLI: validate/dump/facts, taxonomy download + cache, `--offline`, `--package`, report packages (.zip/.xbri),
  `licence activate|status|refresh`, Pro gating (`--rules`, `--formula`).
- Browser engine (`crates/wasm`): fetch-round resolution, embedded standard schemas; 4.5 s for a CH filing.
- Licence service on the site Worker (preview on workers.dev), proven in the ALGD Tests sandbox: purchase,
  renewal (test clock), refund/cancel → revoked; production-signed key accepted by the CLI.
- Open-core split: public `Huckcity/crossfoot` (AGPL), private `Huckcity/crossfoot-pro`, `Huckcity/crossfoot-site`.

## Next actions

1. Merge wave 2 (rules → crossfoot-pro, table, oim/render, web app), rerunning the scoreboard after each.
2. M1 release: tag v0.1.0 (community binaries via release.yml), official Pro binaries from crossfoot-pro,
   crates.io, browser app on the preview, numbers on the site.
3. Wave 3: formula parameters + remaining areas, per-target DTS for inline, tagger, desktop app, hosted API.

## Approvals Adam owes

- Domain `crossfoot.dev` (checked free on 30 Nov 2026).
- Live Stripe products: Pro £490/seat/yr, Team £1,990/yr, Server £4,900/server/yr.
- Refund wording on /terms/ ("refund the current year in full if you cancel within 14 days of a charge").
