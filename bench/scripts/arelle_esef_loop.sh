#!/bin/sh
# Keep one Arelle process dumping (and validating, XBRL 2.1 calcs on) every ESEF package in
# sample.json as packages arrive from esef_fetch.py. Stops when STOPFILE exists.
# usage: arelle_esef_loop.sh ESEF_DIR OUTDIR LIST STOPFILE
esef=$1; out=$2; list=$3; stop=$4
here=$(dirname "$0")
py=${ARELLE_PY:-/home/adam/switchboard/streams/sriety/repos/crossfoot/bench/tools/arelle-venv/bin/python}
while [ ! -e "$stop" ]; do
  python3 -c "import json,sys; print('\n'.join(r['pkg'] for r in json.load(open(sys.argv[1]))))" "$esef/sample.json" > "$list"
  nice -n 15 "$py" "$here/arelle_dump.py" "$out" --calc 2 --list "$list"
  sleep 60
done
