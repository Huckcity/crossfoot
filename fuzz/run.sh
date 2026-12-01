#!/usr/bin/env bash
# usage: fuzz/run.sh TARGET SECONDS — libFuzzer in fork mode (keeps going after crashes,
# every crash saved under artifacts/TARGET/), niced, RSS-limited.
cd "$(dirname "$0")"
mkdir -p logs
nice -n 15 cargo +nightly fuzz run -O "$1" "corpus/$1" -- -fork=1 -ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1 \
  -max_total_time="$2" -rss_limit_mb=3072 -max_len=262144 -timeout=20 > "logs/$1.log" 2>&1
echo "$1 done: $(ls artifacts/$1 2>/dev/null | wc -l) artifacts"
