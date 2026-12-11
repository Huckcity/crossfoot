#!/bin/sh
# Arelle's side of bench/scripts/cli_speed.sh: one `arelleCmdLine --validate` process per filing, XBRL 2.1
# calculations (Crossfoot's default), taxonomies from Arelle's own cache (--workOffline; fill it once online).
#
# usage: bench/scripts/arelle_speed.sh ARELLECMDLINE LIST OUT.csv LOGDIR
#   OUT.csv  file,wall,user,sys,maxrss_kb,rc,errors,load1  (errors = messages at level ERROR; Arelle exits 0
#            either way, and its warnings, such as ix headerDisplayNone, do not make a filing invalid)
# Example setup: uv venv -p 3.12 arelle-venv && VIRTUAL_ENV=$PWD/arelle-venv uv pip install arelle-release
set -u
arelle=$1; list=$2; out=$3; logs=$4
mkdir -p "$logs"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
echo "file,wall,user,sys,maxrss_kb,rc,errors,load1" > "$out"
while read -r f; do
  b=$(basename "$f")
  /usr/bin/time -o "$tmp/t" -f "%e,%U,%S,%M,%x" "$arelle" --file "$f" --validate --calc c10 --workOffline \
    --logFormat "[%(levelname)s] [%(messageCode)s] %(message)s - %(file)s" --logFile "$logs/$b.log" >/dev/null 2>&1
  e=$(grep -c '^\[ERROR\]' "$logs/$b.log")
  echo "$b,$(tail -1 "$tmp/t"),$e,$(cut -d' ' -f1 /proc/loadavg)" >> "$out"
done < "$list"
