# Scoreboard

Last run: 2026-12-11T20:16 at `0e97dd4`. Produced by `bench/scoreboard`; history in `bench/scoreboard-history.jsonl`.

## Conformance suites (official test cases, strict = verdict + expected error code + expected output)

| Suite | Variations | Strict pass | Strict % | Verdict % | Seconds |
|---|---:|---:|---:|---:|---:|
| xbrl21 | 606 | 604 | 99.67 | 99.67 | 0.5 |
| xsd | 10085 | 10062 | 99.77 | 99.77 | 1.0 |
| dimensions | 347 | 347 | 100.00 | 100.00 | 0.1 |
| inline | 419 | 419 | 100.00 | 100.00 | 2.6 |
| formula | 681 | 673 | 98.83 | 98.83 | 0.3 |
| table | 364 | 364 | 100.00 | 100.00 | 0.2 |
| enumerations | 20 | 20 | 100.00 | 100.00 | 0.0 |
| versioning | 461 | 437 | 94.79 | 95.23 | 0.2 |
| versioning-creation | 425 | 368 | 86.59 | 100.00 | 0.1 |
| utr | 20 | 20 | 100.00 | 100.00 | 0.0 |
| esef | 188 | 188 | 100.00 (+2.66) | 100.00 | 30.5 |

## End to end: Companies House Inline XBRL filings vs Arelle

| Filings | Facts (Arelle) | Fact recall | Fact precision | Value mismatches | Identical filings | Verdict agreement | Crossfoot s/filing | Arelle s/filing |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 403 | 28065 | 1.0000 | 1.0000 | 0 | 100.0% | 100.0% | 0.407 | 57.01 |

Second, stratified sample (every producer and taxonomy year in the day file): 662 filings, 44643 facts, recall 1.0000, identical 100.0%, verdict agreement 100.0%.

## Crossfoot Pro filing-regime suites

| Suite | Variations | Strict pass | Strict % | Verdict % | Seconds |
|---|---:|---:|---:|---:|---:|
| uksef | 88 | 88 | 100.00 | 100.00 | 15.2 |
| nl-inline-2025 | 237 | 228 | 96.20 | 97.05 | 98.6 |
| nl-nt20 | 51 | 51 | 100.00 | 100.00 | 5.7 |
| kvk-nt20 | 42 | 38 | 90.48 | 90.48 | 22.2 |
| ros | 6 | 6 | 100.00 | 100.00 | 1.7 |
| edinet | 258 | 246 | 95.35 | 97.67 | 28.3 |
| ird | 156 | 152 | 97.44 | 100.00 | 3.8 |
| cipc | 2 | 2 | 100.00 | 100.00 | 0.6 |
