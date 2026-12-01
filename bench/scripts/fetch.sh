#!/usr/bin/env bash
# Rebuild the judge environment on a fresh machine: conformance suites, the Companies House
# corpus, Arelle (reference implementation) in a venv. Everything lands in gitignored dirs.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p conformance/x tools corpus/ch
fetch() { local url=$1 out=conformance/$(basename "$1"); [ -s "$out" ] || curl -fsSL -A "Mozilla/5.0" -o "$out" "$url"; local d=conformance/x/$(basename "$1" .zip); mkdir -p "$d"; (cd "$d" && unzip -qo "../../$(basename "$1")"); }
fetch https://www.xbrl.org/2025/XBRL-CONF-2025-07-16.zip
fetch https://www.xbrl.org/2025/XBRL-XDT-CONF-2025-09-09.zip
fetch https://www.xbrl.org/2020/inlineXBRL-1.1-conformanceSuite-2020-04-08.zip
fetch https://www.xbrl.org/2024/table-linkbase-conformance-2024-12-17.zip
fetch https://www.xbrl.org/2013/utr-structure-conf-cr-2013-11-18.zip
fetch https://www.esma.europa.eu/sites/default/files/2025-01/esef_conformance_suite_2024.zip
fetch https://xbrl.org/Specification/formula/REC-2011-10-24/conformance/formula-conformance-2022-07-21.zip
fetch https://www.xbrl.org/2014/extensible-enumerations-CONF-2014-10-29.zip
fetch https://www.xbrl.org/2011/versioning-conformance-suite-2011-10-19.zip
# W3C XSTS value/facet tests in XBRL form (Arelle's packaging)
[ -s conformance/xsdtests.zip ] || curl -fsSL -o conformance/xsdtests.zip https://github.com/Arelle/xbrl-xsdtests/releases/download/v2026.08.07-1508/xbrl-xsdtests_v2026-08-07-1508.zip
mkdir -p conformance/x/xsdtests && (cd conformance/x/xsdtests && unzip -qo ../../xsdtests.zip)
# Arelle (reference implementation + its source for reading)
[ -d tools/arelle-src ] || git clone -q --depth 1 https://github.com/Arelle/Arelle.git tools/arelle-src
[ -x tools/arelle-venv/bin/python ] || { uv venv -q -p 3.12 tools/arelle-venv && VIRTUAL_ENV=$PWD/tools/arelle-venv uv pip install -q arelle-release; }
# Companies House accounts: one day's bulk file (latest listed)
last=$(curl -fsSL -A "Mozilla/5.0" https://download.companieshouse.gov.uk/en_accountsdata.html | grep -oE 'Accounts_Bulk_Data-[0-9-]+\.zip' | sort -u | tail -1)
[ -s "corpus/ch/$last" ] || curl -fsSL -A "Mozilla/5.0" -o "corpus/ch/$last" "https://download.companieshouse.gov.uk/$last"
mkdir -p corpus/ch/all && (cd corpus/ch/all && unzip -qo "../$last")
echo "judges ready: $(ls conformance/x | wc -l) suites, $(ls corpus/ch/all | wc -l) filings"
