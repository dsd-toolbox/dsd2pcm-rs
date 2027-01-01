#!/bin/bash
# Performance of the candidate's dsd2pcm against the previous release's, same machine, alternating order.
#   perf-prev.sh OLD_BIN NEW_BIN OUTDIR [ROUNDS]   (default 5; a 60 s 2-channel and 6-channel music-like DSF)
# Records the load average before and after; waits up to 30 min for the 1-minute load to be at most 2.0, then measures;
# exits 3 (not measured) if it never gets quiet, and then says what kind of load it was (busy_report).
# Fails if the candidate is more than 5 % slower than the old release in any case.
# Three cases compare the best time of ROUNDS rounds. 6 ch at 352.8 kHz compares medians: with the default number of threads its single runs scatter
# too much for a best time, also on an empty host. The limit is 5 % there too. How far one program differs from itself there by each rule, largest of
# 20 comparisons (#453, 24 Dec 2026, 300 rounds a series):
#   default threads, best of 15 (the rule before)   9.9 %
#   default threads, median of 30                   2.6 % (10 of the 20 with the output file removed before each run)
#   --threads 4, median of 15                       1.1 %
# So the case runs twice: with 4 threads, where a small slowdown shows, and with the default threads, as users run it.
# Every round's time is kept in OUTDIR/rounds.txt.
# The inputs and the output file are in a work directory under target/, never in OUTDIR: OUTDIR is uploaded even when the job is killed.
set -euo pipefail
old=$1 new=$2 out=$3 rounds=${4:-5}
mkdir -p "$out" target
work=$(mktemp -d target/perf-prev.XXXXXX)
trap 'rm -rf "$work"' EXIT
# busy_report: what kept the whole host busy, over 10 s. A container cannot see the host's processes, but /proc/stat counts the whole host:
# CPUs in use (guest = virtual machines), tasks running, and tasks waiting for a disk. A load that stays far above the running tasks on an idle host points to tasks
# stuck in uninterruptible sleep (state D: a hung mount or driver); the kernel's procs_blocked counts only those that wait for a disk (#682).
busy_report() {
    local i
    for (( i = 0; i <= 10; i++ )); do
        if (( i )); then sleep 1; fi
        cat /proc/stat
    done | awk -v hz="$(getconf CLK_TCK)" '
        $1 == "cpu" { n++; for (f = 2; f <= 11; f++) { if (n == 1) first[f] = $f; last[f] = $f } }
        $1 ~ /^cpu[0-9]+$/ && n == 1 { cpus++ }
        $1 == "procs_running" { run += $2 }
        $1 == "procs_blocked" { blocked += $2 }
        END {
            for (f = 2; f <= 11; f++) d[f] = (last[f] - first[f]) / hz / (n - 1)
            # user and nice contain guest and guest_nice
            printf "host over %d s, in CPUs of %d: user %.1f, nice %.1f, system %.1f, irq %.1f, guest (virtual machines) %.1f, iowait %.1f, idle %.1f\n",
                n - 1, cpus, d[2] - d[10], d[3] - d[11], d[4], d[7] + d[8], d[10] + d[11], d[6], d[5]
            printf "tasks, mean of %d samples: running %.1f (this script included), waiting for a disk %.1f\n", n, run / n, blocked / n
        }'
}
# The builds are done before this runs; wait for the host to go quiet (poll every WAIT_STEP s, up to WAIT_MAX s).
step=${WAIT_STEP:-30}; max=${WAIT_MAX:-1800}; waited=0
while :; do
    load=$(cut -d' ' -f1 /proc/loadavg)
    awk -v l="$load" 'BEGIN{exit !(l>2.0)}' || break
    if (( waited >= max )); then
        echo "load1 before: $load" | tee "$out/load.txt"
        busy_report | tee -a "$out/load.txt" || true
        echo "INVALID: the machine stayed busy for ${waited} s (load $load); not measured"; exit 3
    fi
    echo "load1 $load above 2.0; waiting ${step} s (${waited}/${max} s)"
    sleep "$step"; waited=$(( waited + step ))
done
echo "load1 before: $load (waited ${waited} s)" | tee "$out/load.txt"
# one_ms BIN CH RATE [OPTION...]: run BIN once and set ms
one_ms() {
    local s bin=$1 ch=$2 rate=$3; shift 3
    s=$(date +%s%N)
    "$bin" "$work/in-${ch}ch.dsf" "$work/o.wav" --rate "$rate" "$@" >/dev/null 2>&1 || return 1
    ms=$(( ($(date +%s%N) - s) / 1000000 ))
}
rc=0
: > "$out/rounds.txt"
# compare CH RATE ROUNDS best|median [OPTION...]: ROUNDS rounds of both programs in turns; sets rc=1 if the candidate's value is more than 5 % higher
compare() {
    local ch=$1 rate=$2 n=$3 stat=$4 r b order who name vo vn pct; shift 4
    name="${*:-default threads}"; name=${name//[ -]/_}; name=${name#__}
    for (( r = 1; r <= n; r++ )); do
        if (( r % 2 )); then order="$old $new"; else order="$new $old"; fi
        for b in $order; do
            one_ms "$b" "$ch" "$rate" "$@"
            who=candidate; [ "$b" = "$old" ] && who=previous
            echo "$ch $rate $r $who $ms $name" >> "$out/rounds.txt"
        done
    done
    # the value of one program: the smallest time, or the middle one (the lower of the two middle ones when ROUNDS is even)
    value() {
        awk -v c="$ch" -v r="$rate" -v w="$1" -v n="$name" '$1 == c && $2 == r && $4 == w && $6 == n { print $5 }' "$out/rounds.txt" | sort -n |
            awk -v s="$stat" '{ v[NR] = $1 } END { print (s == "best") ? v[1] : v[int((NR + 1) / 2)] }'
    }
    vo=$(value previous); vn=$(value candidate)
    pct=$(( (vn - vo) * 100 / vo ))
    echo "${ch} ch, ${rate} Hz, default filter, ${name//_/ }: previous $stat of $n ${vo} ms, candidate $stat of $n ${vn} ms (${pct}%)" | tee -a "$out/perf.txt"
    if (( vn * 100 > vo * 105 )); then echo "  SLOWER than 5 %"; rc=1; fi
}
for ch in 2 6; do
    python3 -I .github/scripts/make-test-dsf.py --music 60 "$ch" "$work/in-${ch}ch.dsf"
done
compare 2 176400 "$rounds" best
compare 2 352800 "$rounds" best
compare 6 176400 "$rounds" best
compare 6 352800 15 median --threads 4
compare 6 352800 30 median
echo "load1 after: $(cut -d' ' -f1 /proc/loadavg)" | tee -a "$out/load.txt"
exit $rc
