#!/bin/sh
# Seconds per filing as a user sees them: every build of the `crossfoot` CLI validates each filing in its own
# process (`crossfoot --offline validate FILE`), interleaved so that load drift hits all builds alike: for each
# filing every build runs once, in an order that rotates per filing and per round.
#
# usage: bench/scripts/cli_speed.sh ROUNDS LIST OUT.csv NAME=/path/to/crossfoot [NAME=/path ...]
#   LIST     one filing path per line
#   OUT.csv  round,build,file,wall,user,sys,maxrss_kb,rc,out_sha,load1 (seconds; out_sha = first 16 hex of
#            sha256 of stdout+stderr, so builds that disagree on any filing show up)
# Taxonomies come from the local cache (--offline): fill it once with a run without --offline.
# Summarise with bench/scripts/speed_summary.py OUT.csv. Needs GNU time at /usr/bin/time.
set -u
rounds=$1; list=$2; out=$3; shift 3
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
echo "round,build,file,wall,user,sys,maxrss_kb,rc,out_sha,load1" > "$out"
nb=$#
for r in $(seq 1 "$rounds"); do
  i=0
  while read -r f; do
    i=$((i + 1)); k=0
    while [ $k -lt $nb ]; do
      idx=$(( (i + k + r) % nb + 1 ))
      eval spec=\${$idx}
      name=${spec%%=*}; bin=${spec#*=}
      /usr/bin/time -o "$tmp/t" -f "%e,%U,%S,%M,%x" "$bin" --offline validate "$f" > "$tmp/o" 2>&1
      sha=$(sha256sum < "$tmp/o" | cut -c1-16)
      echo "$r,$name,$(basename "$f"),$(tail -1 "$tmp/t"),$sha,$(cut -d' ' -f1 /proc/loadavg)" >> "$out"
      k=$((k + 1))
    done
  done < "$list"
done
