#!/bin/bash
# Performance of the candidate's dsd2pcm against the previous release's, same machine, alternating order.
#   perf-prev.sh OLD_BIN NEW_BIN OUTDIR [ROUNDS]   (default 5, 15 for 6 ch 352.8 kHz; a 60 s 2-channel and 6-channel music-like DSF)
# Records the load average before and after; waits up to 30 min for the 1-minute load to be at most 2.0, then measures;
# exits 3 (not measured) if it never gets quiet. Fails if the candidate's best time is more than 5 % slower than the old one's.
# Every round's time is kept in OUTDIR/rounds.txt.
#   perf-prev.sh --noise OLD_BIN NEW_BIN OUTDIR
# The noise series alone, no verdict: the 6 ch 352.8 kHz case repeated NOISE_RUNS times (default 20, 0 = off; about 6 min, no new run is started after
# NOISE_MAX = 900 s) to measure how far two best-of-15 values differ by noise alone: OUTDIR/noise.txt. The gate runs it as the last measurement of the
# perf job, so that it takes no time from the steps that decide. Set the default to 0 once #453 has its numbers.
# The inputs and the output file are in a work directory under target/, never in OUTDIR: OUTDIR is uploaded even when the job is killed.
set -euo pipefail
noise=0; if [ "${1:-}" = --noise ]; then noise=1; shift; fi
old=$1 new=$2 out=$3 rounds=${4:-5}
if (( noise )) && (( ${NOISE_RUNS:-20} <= 0 )); then echo "noise series off (NOISE_RUNS=0)"; exit 0; fi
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
# noise_series RUNS: RUNS gate-like runs of 6 ch 352.8 kHz; one line per run with the best of the first 5, 10 and 15 rounds, then the spread
noise_series() {
    local runs=$1 end=$(( SECONDS + ${NOISE_MAX:-900} )) run r b bo bn order line
    for (( run = 1; run <= runs; run++ )); do
        if (( SECONDS >= end )); then echo "noise series stopped at its time limit after $(( run - 1 )) of $runs runs"; break; fi
        bo=999999; bn=999999; line="run $run load1 $(cut -d' ' -f1 /proc/loadavg)"
        for (( r = 1; r <= 15; r++ )); do
            if (( r % 2 )); then order="$old $new"; else order="$new $old"; fi
            for b in $order; do
                one_ms "$b" 6 352800 || { echo "noise series: $b failed in run $run"; return 1; }
                if [ "$b" = "$old" ]; then (( ms < bo )) && bo=$ms; else (( ms < bn )) && bn=$ms; fi
            done
            if (( r % 5 == 0 )); then line="$line best-of-$r $bo $bn"; fi
        done
        echo "$line"
    done | tee "$out/noise.txt"
    [ "${PIPESTATUS[0]}" = 0 ] || return 1
    # fields: run N load1 L best-of-5 OLD NEW best-of-10 OLD NEW best-of-15 OLD NEW
    awk '$1 == "run" { n++; for (i = 5; i <= 11; i += 3) { d = ($(i+2) - $(i+1)) * 100 / $(i+1); s[i] += d; q[i] += d * d; if (d > 5) o[i]++ } }
        END { if (n < 2) { print "noise: fewer than 2 runs, no spread"; exit }
              for (i = 5; i <= 11; i += 3) { m = s[i] / n; v = (q[i] - n * m * m) / (n - 1); if (v < 0) v = 0
                  printf "noise, best of %d, %d runs: mean %+.1f %%, sd %.1f %%, over +5 %%: %d\n", (i - 5) / 3 * 5 + 5, n, m, sqrt(v), o[i] } }' \
        "$out/noise.txt" > "$out/noise-summary.txt"
    cat "$out/noise-summary.txt"
}
if (( noise )); then
    python3 -I .github/scripts/make-test-dsf.py --music 60 6 "$work/in-6ch.dsf"
    noise_series "${NOISE_RUNS:-20}"
    exit
fi
rc=0
: > "$out/rounds.txt"
for ch in 2 6; do
    python3 -I .github/scripts/make-test-dsf.py --music 60 "$ch" "$work/in-${ch}ch.dsf"
    for rate in 176400 352800; do
        bo=999999; bn=999999
        # 6 ch at 352.8 kHz alone has a run-to-run spread of about 25 % (sd 4.3 % of the best of 5 in 22 gate runs, 3 of them over +5 %
        # with a symmetric spread around zero: noise, not a slowdown). The limit stays 5 %; that configuration takes the best of more rounds.
        n=$rounds
        if [ "$ch" = 6 ] && [ "$rate" = 352800 ]; then n=${NOISY_ROUNDS:-15}; (( n < rounds )) && n=$rounds; fi
        for r in $(seq 1 "$n"); do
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
        if (( bn * 100 > bo * 105 )); then echo "  SLOWER than 5 %"; rc=1; fi
    done
done
echo "load1 after: $(cut -d' ' -f1 /proc/loadavg)" | tee -a "$out/load.txt"
exit $rc
