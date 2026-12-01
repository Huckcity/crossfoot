#!/bin/sh
# Run arelle_dump.py over a list in N parallel processes (nice 15), skipping finished files.
# usage: arelle_parallel.sh OUTDIR LIST N LOGPREFIX [arelle_dump options...]
set -e
out=$1; list=$2; n=$3; logp=$4; shift 4
here=$(dirname "$0")
py=${ARELLE_PY:-/home/adam/switchboard/streams/sriety/repos/crossfoot/bench/tools/arelle-venv/bin/python}
rm -f "$logp".part-*
split -n r/"$n" -d "$list" "$logp".part-
for p in "$logp".part-*; do
  nohup nice -n 15 "$py" "$here/arelle_dump.py" "$out" "$@" --list "$p" >> "$p.log" 2>&1 &
  echo $! >> "$logp.pids"
done
