#!/bin/bash
# Performance of the candidate's dsd2pcm against the previous release's, same machine, alternating order.
#   perf-prev.sh OLD_BIN NEW_BIN OUTDIR [ROUNDS]   (default 5; a 60 s 2-channel and 6-channel music-like DSF)
# Records the load average before and after; exits 3 (invalid) if the machine was busy (1-minute load over 2
# before the first round). Fails if the candidate's best time is more than 5 % slower than the old one's.
set -euo pipefail
old=$1 new=$2 out=$3 rounds=${4:-5}
mkdir -p "$out"
load=$(cut -d' ' -f1 /proc/loadavg)
echo "load1 before: $load" | tee "$out/load.txt"
awk -v l="$load" 'BEGIN{exit !(l>2.0)}' && { echo "INVALID: the machine is busy (load $load)"; exit 3; }
rc=0
for ch in 2 6; do
    python3 -I .github/scripts/make-test-dsf.py --music 60 "$ch" "$out/in-${ch}ch.dsf"
    for rate in 176400 352800; do
        bo=999999; bn=999999
        for r in $(seq 1 "$rounds"); do
            if (( r % 2 )); then order="$old $new"; else order="$new $old"; fi
            for b in $order; do
                s=$(date +%s%N)
                "$b" "$out/in-${ch}ch.dsf" "$out/o.wav" --rate "$rate" >/dev/null 2>&1
                ms=$(( ($(date +%s%N) - s) / 1000000 ))
                if [ "$b" = "$old" ]; then (( ms < bo )) && bo=$ms; else (( ms < bn )) && bn=$ms; fi
            done
        done
        pct=$(( (bn - bo) * 100 / bo ))
        echo "${ch} ch, ${rate} Hz, default filter: previous best ${bo} ms, candidate best ${bn} ms (${pct}%)" | tee -a "$out/perf.txt"
        if (( bn * 100 > bo * 105 )); then echo "  SLOWER than 5 %"; rc=1; fi
    done
done
rm -f "$out"/in-*.dsf "$out/o.wav"
echo "load1 after: $(cut -d' ' -f1 /proc/loadavg)" | tee -a "$out/load.txt"
exit $rc
