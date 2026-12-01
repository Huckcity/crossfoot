# Scoreboard

Last run: 2026-12-01T12:08 at `f564e5d`. Produced by `bench/scoreboard`; history in `bench/scoreboard-history.jsonl`.

## Conformance suites (official test cases, strict = verdict + expected error code + expected output)

| Suite | Variations | Strict pass | Strict % | Verdict % | Seconds |
|---|---:|---:|---:|---:|---:|
| xbrl21 | 606 | 604 | 99.67 | 99.67 | 1.0 |
| xsd | 10085 | 10062 | 99.77 | 99.77 | 1.7 |
| dimensions | 347 | 347 | 100.00 | 100.00 | 0.1 |
| inline | 419 | 418 | 99.76 | 99.76 | 4.8 |
| formula | 681 | 672 | 98.68 (+8.08) | 98.68 | 0.5 |
| table | 364 | 364 | 100.00 | 100.00 | 0.3 |
| utr | 20 | 20 | 100.00 | 100.00 | 0.0 |
| esef | 188 | 183 | 97.34 | 100.00 | 53.4 |

## End to end: Companies House Inline XBRL filings vs Arelle

| Filings | Facts (Arelle) | Fact recall | Fact precision | Value mismatches | Identical filings | Verdict agreement | Crossfoot s/filing | Arelle s/filing |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 403 | 28065 | 1.0000 | 1.0000 | 0 | 100.0% | 100.0% | 0.614 | 57.01 |
