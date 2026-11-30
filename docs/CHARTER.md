# Crossfoot — charter

**Crossfoot is an XBRL platform:** validate, inspect, tag and convert XBRL and Inline XBRL
(iXBRL) with an engine scored against the official XBRL International conformance suites and
against Arelle on thousands of real filings. It runs as a CLI, a library, a browser app (files
never leave the machine), a desktop app and a hosted API.

*To crossfoot* is the auditor's check that rows and columns add up the same both ways. The
calculation linkbase does exactly that, and so does this project's way of being judged.

## Who pays, and what they pay today

| Buyer | Pays today | Crossfoot offer |
|---|---|---|
| Companies and accountants filing iXBRL accounts (UK Companies House/HMRC, EU ESEF issuers, SEC filers) | Tagging/validation software and filing agents, £300–£15,000 a year; ESEF tools €2k–€15k/year | Pro seat: validate with the filing rules, view, render, tag |
| Auditors checking ESEF/iXBRL reports | Validator seats (Altova XMLSpy/RaptorXML, CoreFiling) | Pro/Team seats, batch CLI |
| Developers and data teams consuming or producing XBRL | Altova RaptorXML+XBRL Server (several thousand € per server), CoreFiling SDKs ("contact sales"), or slow free Arelle | Engine/SDK and server licence; hosted API |

**Pricing (self-serve, published, no sales calls):**

- **Free:** browser viewer and validator (wasm, local), Community CLI and library under AGPL-3.0
  (XBRL 2.1, Dimensions, Inline XBRL, calculation checks, canonical dump).
- **Pro, £490 per seat per year:** filing rule packs (ESEF, UK FRC/HMRC/Companies House, SEC
  EFM), Formula engine, Table Linkbase rendering, statement rendering and export, xBRL-JSON and
  xBRL-CSV conversion, the tagger, batch mode, the desktop app. Offline Ed25519 licence key.
- **Team, £1,990 per year** for 5 seats.
- **Server/SDK, £4,900 per server per year:** commercial (non-AGPL) licence to embed the engine
  or run it as a service.
- **Hosted API:** £99 a month for 2,000 validations, then usage-based.

**Why clones don't kill it:** a free clone of one engine is plausible (Arelle is that, and it
is Python and slow). Eleven judged engines in one fast native/wasm core, plus filing rules, a
tagger and an application with migration from the incumbents, is not.

## Components and judges

| # | Component | Owner dir | Judge | Metric | M1 target | Final |
|---|---|---|---|---|---|---|
| 1 | XML parser, XML Schema | `crates/xml`, `crates/xsd` | schema-validity cases in the XBRL 2.1 and XDT suites; W3C XSD tests later | suite strict % | supports rows 2–3 | W3C XSD ≥ 95% |
| 2 | DTS and XBRL 2.1 instance validation | `crates/dts`, `crates/instance` | XBRL 2.1 conformance suite (606 variations) | strict % | ≥ 95% | 100% minus documented |
| 3 | Dimensions 1.0 | `crates/dimensions` | XDT conformance suite (347) | strict % | ≥ 95% | 100% |
| 4 | Inline XBRL 1.1 + transformation registry | `crates/inline` | iXBRL 1.1 suite (419, incl. expected output instances); Companies House corpus vs Arelle | strict %; fact recall/precision | ≥ 95%; ≥ 0.999 | 100%; 1.0 |
| 5 | Calculations (XBRL 2.1 and Calc 1.1) | `crates/calc` | calc cases of the XBRL 2.1 suite; Arelle calc results on the corpus | strict %; verdict agreement | in row 2 | Calc 1.1 parity with Arelle |
| 6 | XPath 2.0 and Formula 1.0 | `crates/xpath`, `crates/formula` | Formula conformance suite (681, incl. assertion counts and output instances) | strict % | — | ≥ 95% |
| 7 | Table Linkbase 1.0 | `crates/table` | Table conformance suite (364, incl. expected layouts) | strict % | — | ≥ 90% |
| 8 | Filing rules (ESEF, UK, EFM) and UTR | `crates/rules` | ESEF conformance suite (188); UTR suite (20); Arelle UK/ESEF plugin verdicts on the corpus | strict %; verdict agreement | — | ≥ 95% |
| 9 | OIM: xBRL-JSON / xBRL-CSV | `crates/oim` | Arelle OIM output and round trip on the corpus | fact identity % | — | 100% |
| 10 | Rendering (statements from presentation linkbases) | `crates/render` | Arelle presentation-tree dump on the corpus | tree identity % | — | ≥ 99% |
| 11 | Tagger: accounts → iXBRL | `crates/tagger` | strip-and-retag on Companies House filings: filer's own tags are the answer key; output must pass Crossfoot and Arelle validation | tag precision/recall | — | ≥ 0.9 / 0.8 |
| E2E | Whole filings | engine | Companies House day file (20,580 filings) vs Arelle: facts and error verdicts | identical filings % | ≥ 99% | ≥ 99.9% |

Performance budget: Crossfoot must stay at least 10× faster than Arelle per filing on the
corpus (Arelle runs about 40 s per Companies House filing on this machine, load plus
validation).

## Milestones and gates

- **M1 — engine release (end of day 1).** Rows 2–5 judged at the M1 targets, E2E ≥ 99% identical on
  the 400-filing sample. CLI binaries, crates, a browser validator/viewer on GitHub Pages, Pro
  licence keys proven in the Stripe sandbox, product page. *Gate:* if a suite is below 90%
  at the end of day 1, ship M1 with that component flagged "beta" and move its depth to M2.
- **M2 — Formula and filing rules.** Rows 6 and 8 ≥ 90%; Pro features gated. *Gate:* formula
  below 80% → ship rules first (they don't depend on formula), formula as beta.
- **M3 — Table, OIM, rendering, desktop app.** Rows 7, 9, 10 at target; Tauri app.
- **M4 — Tagger and hosted API.** Row 11 at target; hosted API with accounts and billing;
  published comparisons against Arelle and the commercial validators on the same inputs.

## Licence

Engine crates: AGPL-3.0-only, with a commercial licence sold as Server/SDK. Pro-only crates
(rules, tagger, app) live behind the licence check, and their source is not published.
