# Scoreboard

Last run: 2026-11-30T22:03 at `690f160`. Produced by `bench/scoreboard`; history in `bench/scoreboard-history.jsonl`.

## Conformance suites (official test cases, strict = verdict + expected error code + expected output)

| Suite | Variations | Strict pass | Strict % | Verdict % | Seconds |
|---|---:|---:|---:|---:|---:|
| xbrl21 | 606 | 604 | 99.67 | 99.67 | 2.3 |
| xsd | 10085 | 10062 | 99.77 | 99.77 | 4.0 |
| dimensions | 347 | 347 | 100.00 | 100.00 | 0.4 |
| inline | 419 | 418 | 99.76 | 99.76 | 12.0 |
| formula | 681 | 617 | 90.60 | 96.18 | 1.1 |
| table | 364 | 265 | 72.80 | 72.80 | 0.6 |
| utr | 20 | 11 | 55.00 | 55.00 | 0.0 |
| esef | 188 | 80 | 42.55 | 42.55 | 0.0 |

## End to end: Companies House Inline XBRL filings vs Arelle

| Filings | Facts (Arelle) | Fact recall | Fact precision | Value mismatches | Identical filings | Verdict agreement | Crossfoot s/filing | Arelle s/filing |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 113 | 7904 | 1.0000 | 1.0000 | 0 | 100.0% | 100.0% | 1.200 | 77.86 |
