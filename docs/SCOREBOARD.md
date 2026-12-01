# Scoreboard

Last run: 2026-12-01T17:52 at `4455c79`. Produced by `bench/scoreboard`; history in `bench/scoreboard-history.jsonl`.

## Conformance suites (official test cases, strict = verdict + expected error code + expected output)

| Suite | Variations | Strict pass | Strict % | Verdict % | Seconds |
|---|---:|---:|---:|---:|---:|
| xbrl21 | 606 | 604 | 99.67 | 99.67 | 1.7 |
| xsd | 10085 | 10062 | 99.77 | 99.77 | 2.1 |
| dimensions | 347 | 347 | 100.00 | 100.00 | 0.1 |
| inline | 419 | 419 | 100.00 (+0.24) | 100.00 | 5.1 |
| formula | 681 | 673 | 98.83 (+0.15) | 98.83 | 0.5 |
| table | 364 | 364 | 100.00 | 100.00 | 0.3 |
| enumerations | 20 | 20 | 100.00 | 100.00 | 0.0 |
| versioning | 461 | 437 | 94.79 | 95.23 | 0.2 |
| versioning-creation | 425 | 368 | 86.59 | 100.00 | 0.2 |
| utr | 20 | 20 | 100.00 | 100.00 | 0.0 |
| esef | 188 | 183 | 97.34 | 100.00 | 70.9 |

## End to end: Companies House Inline XBRL filings vs Arelle

| Filings | Facts (Arelle) | Fact recall | Fact precision | Value mismatches | Identical filings | Verdict agreement | Crossfoot s/filing | Arelle s/filing |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 403 | 28065 | 1.0000 | 1.0000 | 0 | 100.0% | 100.0% | 0.448 | 57.01 |

Second, stratified sample (every producer and taxonomy year in the day file): 662 filings, 44643 facts, recall 1.0000, identical 100.0%, verdict agreement 100.0%.

## Crossfoot Pro filing-regime suites

| Suite | Variations | Strict pass | Strict % | Verdict % | Seconds |
|---|---:|---:|---:|---:|---:|
| uksef | 88 | 88 | 100.00 | 100.00 | 24.5 |
| nl-inline-2025 | 237 | 228 | 96.20 | 97.05 | 248.8 |
| nl-nt20 | 51 | 51 | 100.00 | 100.00 | 11.2 |
| kvk-nt20 | 42 | 38 | 90.48 | 90.48 | 32.9 |
| ros | 6 | 6 | 100.00 | 100.00 | 2.3 |
| edinet | 258 | 246 | 95.35 | 97.67 | 54.8 |
| ird | 156 | 152 | 97.44 | 100.00 | 6.1 |
| cipc | 2 | 2 | 100.00 | 100.00 | 0.7 |

## SEC EDGAR filings vs Arelle (EDGAR plugin, efm-pragmatic)

300 filings: EFM code sets identical on 299 (99.67%), filings with false errors: 0; facts identical on 293 of 293 non-blocked filings.
