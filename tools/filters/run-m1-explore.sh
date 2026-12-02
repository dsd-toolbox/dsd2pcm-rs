#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# The M1 runs of DESIGN-dsd128-256.md: S1 at DSD64, DSD128 and DSD256 input rates, with
# tools/filters/explore_s1_rates.py. Needs the pinned NumPy (tools/filters/requirements.txt).
# No network, nothing written outside a temporary directory (removed at the end); the
# results go to standard output with each run's wall time.
#
#     tools/filters/run-m1-explore.sh            # PYTHON=python3 by default
#
# First the DSD64 check: its S1 stopbands must be those of `design_precise.py --report`
# (158.2 157.8 167.2 200.7 dB); if not, the script stops with status 1 before the rest.
# Then a search for DSD256 at the wide cutoff under the project's ripple rule (every stage's
# passband ripple at most 1e-4: DESIGN-dsd128-256.md): the b25524f run reached 150.9 dB but at
# a ripple of 2.3e-4. Here the design passband ripple (--dpass) is varied (1e-5, 2e-5, 5e-5)
# with the design stopband (170 and 180 dB), seed 2, 1000000 annealing steps, tap counts
# m = 239 to 263: 6 runs, all in parallel (a few GB each; about 6 minutes). The output gives
# the ripple over the whole passband and up to 20 kHz. A run whose design fails prints that
# and the others go on.
set -euo pipefail

py=${PYTHON:-python3}
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
run() { # label, arguments...
    local label=$1
    shift
    local t0=$SECONDS
    "$py" -I "$here/explore_s1_rates.py" "$@"
    echo "wall time of run $label: $((SECONDS - t0)) s"
}

echo "== 0: DSD64 check"
run 0 --rate 1 --m 47 | tee "$tmp/0.out"
if ! grep -qF "158.2 157.8 167.2 200.7" "$tmp/0.out"; then
    echo "the DSD64 check does not reproduce design_precise.py --report: stopping" >&2
    exit 1
fi

n=0
labels=()
for dpass in 1e-5 2e-5 5e-5; do
    for ds in 170 180; do
        n=$((n + 1))
        labels+=("$n: rate 4 wide q 30 ds $ds dpass $dpass anneal 1000000 seed 2")
        run "$n" --rate 4 --cutoff wide --q 30 --ds "$ds" --dpass "$dpass" --anneal 1000000 --seed 2 --m 239 247 255 263 > "$tmp/$n.out" 2>&1 &
    done
done
rc=0
for job in $(jobs -p); do wait "$job" || rc=1; done
for i in $(seq 1 "$n"); do
    echo "== ${labels[$((i - 1))]}"
    cat "$tmp/$i.out"
done
exit $rc
