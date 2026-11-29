#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# M1b of DESIGN-dsd128-256.md: generates the tables of S1 for DSD128 and DSD256 input with
# tools/filters/design_precise.py, WITHOUT touching the tree, and prints what the tree needs.
# Needs the pinned NumPy (tools/filters/requirements.txt). No network; writes only to a
# temporary directory (removed at the end). About 3 to 5 minutes (the DSD256 wide design
# anneals 1000000 steps).
#
#     tools/filters/run-m1b-generate.sh          # PYTHON=python3 by default
#
# 1. `--write-to`: the generated file must start with the committed tables, unchanged (the
#    DSD64 tables must not move); the script stops with status 1 if not.
# 2. The response of the new first stages (worst stopband, ripple, sums), printed by the same
#    run.
# 3. The part of the generated file after the committed tables (the new tables), between
#    markers, to be pasted at the end of crates/dsd2pcm/src/decimator/tables_precise.rs.
set -euo pipefail

py=${PYTHON:-python3}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
t0=$SECONDS

echo "== 1 and 2: generate, compare with the committed tables, report the new first stages"
"$py" -I "$here/design_precise.py" --write-to "$tmp/tables_precise.rs"
echo "== 3: the new tables (everything after the committed file)"
committed="$root/crates/dsd2pcm/src/decimator/tables_precise.rs"
n=$(wc -c < "$committed")
echo "----- BEGIN APPENDED TABLES (after the first $n bytes) -----"
tail -c +"$((n + 1))" "$tmp/tables_precise.rs"
echo "----- END APPENDED TABLES -----"
sha256sum "$tmp/tables_precise.rs" | cut -c1-64
echo "wall time: $((SECONDS - t0)) s"
