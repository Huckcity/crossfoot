# Status

**Current milestone:** M1 (engine release). **Wave:** 1 running.

## Resume here

1. Read `docs/CHARTER.md`, then this file, then `docs/WORKSTREAMS.md`.
2. Rebuild judges if the machine is fresh: `bench/scripts/fetch.sh` (suites, corpus, Arelle venv).
3. `bench/scoreboard --fast` and compare with `docs/SCOREBOARD.md`.
4. Continue from "Next actions".

## What works (spine, 30 Nov 2026)

- Workspace of 17 crates with frozen contracts (`crates/core`, `crates/xsd` API, each crate's `lib.rs` header).
- XML parser + arena DOM (`crates/xml`), exact decimals, basic XSD components and simple types.
- DTS discovery (parallel), concepts, role types, linkbases, locators, prohibition/override networks.
- XBRL instance loader; Inline XBRL loader (contexts/units/facts/continuations/tuples/targets, common transforms).
- Engine facade + `crossfoot validate|dump|facts` CLI.
- Judges: conformance runner for 7 suites (2,625 variations, ~12 s); Arelle end-to-end dump + compare on Companies House filings; `bench/scoreboard` writes `docs/SCOREBOARD.md`.
- First end-to-end: 3 Companies House filings, same 587 facts as Arelle; ~2 s per filing (debug) vs ~40 s for Arelle.

## Workstreams now

See `docs/WORKSTREAMS.md`.

## Next actions

1. Merge wave 1 (xbrl21, xsd, dimensions, inline, formula) one by one, rerunning the scoreboard after each.
2. Wave 2: rules (ESEF/UK), table, web app (wasm validator/viewer), licence + product page.
3. M1 release: tag v0.1.0, binaries, Pages demo, sandbox licence purchase.

## Approvals Adam owes

- Domain `crossfoot.dev` (checked free on 30 Nov 2026).
- Live Stripe products (Pro £490/yr, Team £1,990/yr, Server £4,900/yr) when M1 ships.
