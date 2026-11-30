# Scoreboard

Last run: 2026-11-30T23:11 at `aa99b01`. Produced by `bench/scoreboard`; history in `bench/scoreboard-history.jsonl`.

## Conformance suites (official test cases, strict = verdict + expected error code + expected output)

| Suite | Variations | Strict pass | Strict % | Verdict % | Seconds |
|---|---:|---:|---:|---:|---:|
| xbrl21 | 606 | 604 | 99.67 | 99.67 | 1.4 |
| xsd | 10085 | 10062 | 99.77 | 99.77 | 2.1 |
| dimensions | 347 | 347 | 100.00 | 100.00 | 0.2 |
| inline | 419 | 418 | 99.76 | 99.76 | 7.4 |
| formula | 681 | 617 | 90.60 | 96.18 | 1.2 |
| table | 364 | 364 | 100.00 (+27.20) | 100.00 | 0.6 |
| utr | 20 | 11 | 55.00 | 55.00 | 0.0 |
| esef | 188 | 0 | 0.00 (**-42.55**) | 56.91 | 0.4 |

## End to end: Companies House Inline XBRL filings vs Arelle

| Filings | Facts (Arelle) | Fact recall | Fact precision | Value mismatches | Identical filings | Verdict agreement | Crossfoot s/filing | Arelle s/filing |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 308 | 21053 | 1.0000 | 1.0000 | 0 | 100.0% | 99.7% | 1.036 | 54.98 |

**Regressions vs previous run:** esef
