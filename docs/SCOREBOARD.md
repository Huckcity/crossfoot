# Scoreboard

Last run: 2026-12-01T00:14 at `11c870c`. Produced by `bench/scoreboard`; history in `bench/scoreboard-history.jsonl`.

## Conformance suites (official test cases, strict = verdict + expected error code + expected output)

| Suite | Variations | Strict pass | Strict % | Verdict % | Seconds |
|---|---:|---:|---:|---:|---:|
| xbrl21 | 606 | 604 | 99.67 | 99.67 | 1.5 |
| xsd | 10085 | 10062 | 99.77 | 99.77 | 2.4 |
| dimensions | 347 | 347 | 100.00 | 100.00 | 0.2 |
| inline | 419 | 418 | 99.76 | 99.76 | 5.9 |
| formula | 681 | 617 | 90.60 | 96.18 | 0.8 |
| table | 364 | 364 | 100.00 | 100.00 | 0.7 |
| utr | 20 | 20 | 100.00 (+45.00) | 100.00 | 0.0 |
| esef | 188 | 183 | 97.34 (+97.34) | 100.00 | 78.3 |

## End to end: Companies House Inline XBRL filings vs Arelle

| Filings | Facts (Arelle) | Fact recall | Fact precision | Value mismatches | Identical filings | Verdict agreement | Crossfoot s/filing | Arelle s/filing |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 403 | 28065 | 1.0000 | 1.0000 | 0 | 100.0% | 100.0% | 0.824 | 57.01 |
