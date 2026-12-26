#!/usr/bin/env bash
# next.sh PREV "REPORT TEXT" [TOOL NAME]: save PREV's report, print its summary, end it, start the next run.
race="$(cd "$(dirname "$0")" && pwd)"; cd "$race"
printf '%s\n' "$2" > "runs/$1/report.md"; ./summary.py "runs/$1"
[ -s "runs/$1/server.jsonl" ] && grep -vE '"ev": "(open|h4-rows)"' "runs/$1/server.jsonl" | cut -c20- | tr '\n' ' '; echo
./run.sh end >/dev/null; rm -f runs/$1/pp.sock runs/$1/sampler.pid runs/$1/viewport-set
[ -n "${3:-}" ] && ./run.sh start "$3" "$4"
