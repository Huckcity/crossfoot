# Crossfoot

**Validate, inspect and convert XBRL and Inline XBRL — fast, everywhere, and judged.**

Crossfoot is an XBRL processor written in Rust. It loads XBRL instances, Inline XBRL (iXBRL)
reports and taxonomies, validates them under the XBRL 2.1, Dimensions 1.0, Calculation,
Inline XBRL 1.1 and Formula specifications, and dumps or converts the facts. It runs as a
command-line tool, a library, and in the browser (WebAssembly, files stay on your machine).

Every component is scored by something other than its own tests: the official XBRL
International conformance suites, and Arelle (the open-source reference implementation) on
thousands of real filings. The numbers below come from `bench/scoreboard`; see
[docs/SCOREBOARD.md](docs/SCOREBOARD.md) for the latest run and how to reproduce it.

<!-- numbers:start -->
Scoreboard of 1 December 2026 (`v0.1.0`):

| Judge | Cases | Pass |
|---|---:|---:|
| XBRL 2.1 conformance suite | 606 | 99.67% |
| XML Schema values and facets (W3C XSTS, XBRL packaging) | 10,085 | 99.77% |
| Dimensions 1.0 conformance suite | 347 | 100% |
| Inline XBRL 1.1 conformance suite (incl. expected output instances) | 419 | 99.76% |
| Formula 1.0 conformance suite (incl. assertion counts, output instances) | 681 | 90.60% |
| Table Linkbase 1.0 conformance suite (incl. expected layouts) | 364 | 100% |
| Units Registry structure suite | 20 | 100% (Pro) |
| ESEF conformance suite 2024 | 188 | 97.34% (Pro) |
| Companies House iXBRL filings vs Arelle: identical facts *and* verdicts | 403 filings, 28,065 facts | 100% |

Speed on the same filings, same machine: Crossfoot 0.8 s per filing, Arelle 57 s.

"Strict" scoring: the verdict, the expected error code and any expected output must all match.
<!-- numbers:end -->

## Install

Download the official binary from [Releases](https://github.com/Huckcity/crossfoot/releases)
(Linux x86-64/arm64, macOS Apple silicon/Intel, Windows), or build the community CLI:

```sh
cargo install --path crates/cli
```

## Use

```sh
crossfoot validate accounts.html            # an iXBRL report (taxonomies download and cache)
crossfoot validate report.xbrl --calc 11    # Calculations 1.1 (round-to-nearest)
crossfoot validate --offline --package frc-2026.zip accounts.html
crossfoot facts accounts.html               # tab-separated facts
crossfoot dump accounts.html                # canonical JSON (facts + error codes)
```

Taxonomies are cached in `~/.cache/crossfoot/taxonomies` (Arelle-compatible layout, so an
existing Arelle cache works with `--cache ~/.config/arelle/cache`).

## What's in the box

| Component | Crate | Judge |
|---|---|---|
| XML parser and DOM | `crossfoot-xml` | used by everything below |
| XML Schema types and validation | `crossfoot-xsd` | W3C XSTS value/facet tests (10,085) |
| DTS discovery, XBRL 2.1 | `crossfoot-dts`, `crossfoot-instance` | XBRL 2.1 conformance suite (606) |
| Dimensions 1.0 | `crossfoot-dimensions` | XDT conformance suite (347) |
| Inline XBRL 1.1 + transformation registry | `crossfoot-inline` | Inline XBRL 1.1 suite (419); Companies House filings vs Arelle |
| Calculations (XBRL 2.1, Calc 1.1) | `crossfoot-calc` | XBRL 2.1 suite; Arelle |
| XPath 2.0 and Formula 1.0 | `crossfoot-xpath`, `crossfoot-formula` | Formula conformance suite (681) |
| Engine facade | `crossfoot` | end to end |
| Browser build | `crossfoot-wasm` | — |

Crossfoot Pro adds filing rule packs (ESEF, UK FRC/HMRC/Companies House, SEC EFM), Table
Linkbase rendering, statement rendering, xBRL-JSON/CSV, the tagger and the desktop app. See the
product site for pricing.

## Reproduce the numbers

```sh
bench/scripts/fetch.sh     # suites, a Companies House day file, Arelle in a venv
bench/scoreboard           # runs every judge, writes docs/SCOREBOARD.md
```

## Licence

AGPL-3.0-only. A commercial licence for embedding Crossfoot or running it as a service
without AGPL obligations is available (Server/SDK tier).
