# Crossfoot

**Validate, inspect and convert XBRL and Inline XBRL — fast, everywhere, and judged.**

**[Try free in your browser (Working Paper P/3 sample) →](https://crossfoot.dev/app/?sample=p3)** · **[Site](https://crossfoot.dev)** · **[Conformance](https://crossfoot.dev/conformance/)** · **[Pro & API Pricing](https://crossfoot.dev/pricing/)** · **[Releases (v0.3.0)](https://github.com/Huckcity/crossfoot/releases/latest)**

Crossfoot is an XBRL processor written in Rust. It loads XBRL instances, Inline XBRL (iXBRL)
reports and taxonomies, validates them under the XBRL 2.1, Dimensions 1.0, Calculation,
Inline XBRL 1.1 and Formula specifications, and dumps or converts the facts. It runs as a
command-line tool, a library, and in the browser (WebAssembly, files stay on your machine).

Every component is scored by something other than its own tests: the official XBRL
International conformance suites, and Arelle (the open-source reference implementation) on
thousands of real filings. The numbers below come from `bench/scoreboard`; see
[docs/SCOREBOARD.md](docs/SCOREBOARD.md) for the latest run and how to reproduce it.

<!-- numbers:start -->
Scoreboard of 1 December 2026 (`v0.3.0`):

| Judge | Cases | Pass |
|---|---:|---:|
| XBRL 2.1 conformance suite | 606 | 99.67% |
| XML Schema values and facets (W3C XSTS, XBRL packaging) | 10,085 | 99.77% |
| Dimensions 1.0 | 347 | 100% |
| Inline XBRL 1.1 (incl. expected output instances) | 419 | 100% |
| Formula 1.0 (incl. assertion counts, output instances) | 681 | 98.83% |
| Table Linkbase 1.0 (incl. expected layouts) | 364 | 100% |
| Extensible Enumerations 1.0 | 20 | 100% |
| Versioning 1.0 (validate reports / generate reports) | 461 / 425 | 94.79% / 86.59% |
| Companies House iXBRL filings vs Arelle: identical facts *and* verdicts | 1,065 filings, 72,708 facts | 100% |
| The whole Companies House day file (crash-free, every firing error confirmed by Arelle) | 20,610 filings | 100% |
| ESEF reports from filings.xbrl.org vs Arelle (facts) | 113 reports, 20 countries | 110 identical, 3 explained |

Crossfoot Pro filing rules (same judges, private packs):

| Judge | Cases | Pass |
|---|---:|---:|
| ESEF conformance suite 2024 | 188 | 100% |
| UKSEF conformance suite 3.0 | 88 | 100% |
| SEC EDGAR filings vs Arelle's EDGAR plugin (EFM codes) | 300 filings | 99.67%, 0 false errors |
| Netherlands SBR/KVK inline 2025 / NT20 | 237 / 51 | 96.20% / 100% |
| Japan EDINET | 258 | 95.35% |
| Hong Kong IRD | 156 | 97.44% |
| Ireland ROS, South Africa CIPC, Units Registry | 6 / 2 / 20 | 100% |

Speed as a user runs it, one process per filing, on 50 Companies House filings from the 5 Dec 2026 day file, same machine, 16 Dec 2026: the v0.3.2 Linux release binary takes 0.32 s per filing (median; v0.3.1 took 0.48 s in the same interleaved run), Arelle 2.48.1 takes 9.68 s, with the same verdict on all 50. On 11 ESEF reports the v0.3.1 binary takes 0.90 s per report (mean), Arelle 14.05 s. Method and commands: `bench/scripts/cli_speed.sh` and `bench/scripts/arelle_speed.sh`.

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
crossfoot validate --inline-target '(default)' report.zip   # one ix target only
```

A report with several Inline XBRL targets is validated target by target, each over the taxonomy
its own references name, as Arelle does with its ESEF or inline document set plugin (and as
filings.xbrl.org reports). Danish ESEF reports carry a second `DKGAAP` target and UKSEF reports a
`UKFRS` one. If a target's taxonomy can't be loaded, that's an `IOerror`, as it is in Arelle.
`--inline-target` picks one target, like Arelle's `--inlineTarget`: `'(default)'` for the facts
without a `target` attribute (the ESEF report itself), or a name such as `DKGAAP`.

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
