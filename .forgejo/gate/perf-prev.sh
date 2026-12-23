#!/bin/bash
# Performance of the candidate's dsd2pcm against the previous release's, same machine, alternating order.
#   perf-prev.sh OLD_BIN NEW_BIN OUTDIR [ROUNDS]   (default 5; a 60 s 2-channel and 6-channel music-like DSF)
# Records the load average before and after; waits up to 30 min for the 1-minute load to be at most 2.0, then measures;
# exits 3 (not measured) if it never gets quiet. Fails if the candidate's best time is more than 5 % slower than the old one's.
# One case is reported and does not decide unless it is more than 30 % slower: 6 ch at 352.8 kHz. It uses every core, and its time jumps between about 440 and 570 ms on an empty
# host. In 20 series there (gate run 3332, 23 Dec 2026) the best of 5, 10 and 15 rounds were over +5 % in 3, 2 and 3 of them, with a mean near zero,
# the largest at +17 %, so more rounds do not help. The other three cases decide; their spread is about 1 %.
# Every round's time is kept in OUTDIR/rounds.txt. The inputs and the output file are in a work directory under target/, never in OUTDIR:
# OUTDIR is uploaded even when the job is killed.
set -euo pipefail
old=$1 new=$2 out=$3 rounds=${4:-5}
mkdir -p "$out" target
work=$(mktemp -d target/perf-prev.XXXXXX)
trap 'rm -rf "$work"' EXIT
# The builds are done before this runs; wait for the host to go quiet (poll every WAIT_STEP s, up to WAIT_MAX s).
step=${WAIT_STEP:-30}; max=${WAIT_MAX:-1800}; waited=0
while :; do
    load=$(cut -d' ' -f1 /proc/loadavg)
    awk -v l="$load" 'BEGIN{exit !(l>2.0)}' || break
    if (( waited >= max )); then
        echo "load1 before: $load" | tee "$out/load.txt"
        echo "INVALID: the machine stayed busy for ${waited} s (load $load); not measured"; exit 3
    fi
    echo "load1 $load above 2.0; waiting ${step} s (${waited}/${max} s)"
    sleep "$step"; waited=$(( waited + step ))
done
echo "load1 before: $load (waited ${waited} s)" | tee "$out/load.txt"
# one_ms BIN CH RATE: run BIN once and set ms
one_ms() {
    local s
    s=$(date +%s%N)
    "$1" "$work/in-$2ch.dsf" "$work/o.wav" --rate "$3" >/dev/null 2>&1 || return 1
    ms=$(( ($(date +%s%N) - s) / 1000000 ))
}
rc=0
: > "$out/rounds.txt"
for ch in 2 6; do
    python3 -I .github/scripts/make-test-dsf.py --music 60 "$ch" "$work/in-${ch}ch.dsf"
    for rate in 176400 352800; do
        bo=999999; bn=999999
        for r in $(seq 1 "$rounds"); do
            if (( r % 2 )); then order="$old $new"; else order="$new $old"; fi
            for b in $order; do
                one_ms "$b" "$ch" "$rate"
                who=candidate; [ "$b" = "$old" ] && who=previous
                echo "$ch $rate $r $who $ms" >> "$out/rounds.txt"
                if [ "$b" = "$old" ]; then (( ms < bo )) && bo=$ms; else (( ms < bn )) && bn=$ms; fi
            done
        done
        pct=$(( (bn - bo) * 100 / bo ))
        echo "${ch} ch, ${rate} Hz, default filter: previous best ${bo} ms, candidate best ${bn} ms (${pct}%)" | tee -a "$out/perf.txt"
        if (( bn * 100 > bo * 105 )); then
            if [ "$ch" = 6 ] && [ "$rate" = 352800 ] && (( bn * 100 <= bo * 130 )); then
                echo "  over 5 %, reported only: this case alone varies by that much" | tee -a "$out/perf.txt"
            else echo "  SLOWER than 5 %"; rc=1; fi
        fi
    done
done
echo "load1 after: $(cut -d' ' -f1 /proc/loadavg)" | tee -a "$out/load.txt"
exit $rc
