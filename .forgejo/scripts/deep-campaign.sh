#!/usr/bin/env bash
# Deep deterministic test campaign for a Rust product (devsys #2524, owner 21 Dec 2026: the same rigor for all
# Rust we ship). Product-agnostic: run from the repository root inside the lab Rust CI image.
#
#   deep-campaign.sh fuzz [SECONDS]   every cargo-fuzz target (fuzz/), in parallel, SECONDS each (default 7200);
#                                     -rss_limit_mb per process = min(4096, 80 % of the job's memory limit / processes)
#   deep-campaign.sh --self-test      checks the memory sizes of the fuzz suite, runs nothing
#   deep-campaign.sh miri             cargo miri test --lib over the workspace (nightly)
#   deep-campaign.sh asan             cargo test --lib with AddressSanitizer (nightly)
#   deep-campaign.sh lsan             cargo test --lib with LeakSanitizer (nightly)
#   deep-campaign.sh valgrind         every unit-test binary under valgrind memcheck
#   deep-campaign.sh deny             cargo deny check (advisories, bans, licences, sources)
#   deep-campaign.sh mutants          cargo mutants: mutation score (a trend, never red on missed mutants)
#   deep-campaign.sh tsan             cargo test (lib + integration) with ThreadSanitizer and -Zbuild-std
#
# Output: deep-out/<suite>.log and deep-out/<suite>.result (PASS/FAIL line). Exit 0 = pass, 1 = findings, 2 = broken
# (the suite could not run: that is a failure of the campaign, never a pass).
set -uo pipefail
# fuzz_memory BYTES PROCESSES: the memory limit of one fuzzing process and the size of AddressSanitizer's quarantine
# (freed memory it holds back to catch a use after free), both in MB. All processes together get 80 % of the job's memory.
# The quarantine is 256 MB by default and fills up whatever the input is: with a limit of 436 MB the round_trip target
# (409 MB after 150 s) ended as "out of memory" on inputs that need nothing, one of them empty (#447). A process with
# less than 1024 MB therefore gets a quarantine of a quarter of its limit; the memory limit itself stays.
fuzz_memory() {
  local rss=$(( $1 * 8 / 10 / 1048576 / $2 )) quarantine=256
  [ "$rss" -le 4096 ] || rss=4096; [ "$rss" -ge 256 ] || rss=256
  [ "$rss" -ge 1024 ] || quarantine=$(( rss / 4 ))
  echo "$rss $quarantine"
}
if [ "${1:-}" = --self-test ]; then
  rc=0
  while read -r bytes procs want; do
    got=$(fuzz_memory "$bytes" "$procs")
    if [ "$got" = "$want" ]; then echo "ok   fuzz_memory $bytes $procs = $got"; else echo "FAIL fuzz_memory $bytes $procs = $got, want $want"; rc=1; fi
  done <<'CASES'
8589934592 15 436 109
51539607552 15 2621 256
137438953472 15 4096 256
1073741824 15 256 64
CASES
  exit "$rc"
fi
SUITE="${1:-}"; ARG="${2:-}"
# DEEP_DIR: the Cargo root when it is not the repository root (e.g. crates/dsd-measure-core); output stays at the top.
TOP=$(pwd); if [ -n "${DEEP_DIR:-}" ]; then cd "$DEEP_DIR" || { echo "BROKEN: DEEP_DIR $DEEP_DIR missing" >&2; exit 2; }; fi
NIGHTLY="${DEEP_NIGHTLY:-nightly-2026-11-01}"
TRIPLE="x86_64-unknown-linux-gnu"
JOBS="${DEEP_JOBS:-$(( $(nproc) > 16 ? 16 : $(nproc) ))}"
OUT="${DEEP_OUT:-$TOP/deep-out}"; mkdir -p "$OUT"
LOG="$OUT/$SUITE.log"
log() { printf '[deep %s] %s\n' "$(date -u +%H:%M:%SZ)" "$*" | tee -a "$LOG" >&2; }
result() { printf '%s %s %s\n' "$1" "$SUITE" "${2:-}" | tee "$OUT/$SUITE.result"; }
broken() { log "BROKEN: $*"; result BROKEN "$*"; exit 2; }
ws() { if grep -q '^\[workspace\]' Cargo.toml 2>/dev/null; then echo --workspace; fi; }
# Crates that need a live FUSE mount, audio hardware or a GUI toolkit are excluded by the product in
# .forgejo/deep-campaign.exclude (one package name per line); --exclude needs --workspace.
excl() { [ -f "$TOP/.forgejo/deep-campaign.exclude" ] && [ -n "$(ws)" ] && grep -vE '^\s*(#|$)' "$TOP/.forgejo/deep-campaign.exclude" | sed 's/^/--exclude /' | tr '\n' ' '; }
: > "$LOG"
command -v cargo >/dev/null || broken "cargo not found"
log "suite=$SUITE repo=$(git rev-parse --short HEAD 2>/dev/null || echo ?) jobs=$JOBS"

case "$SUITE" in
  fuzz)
    secs="${ARG:-7200}"
    [ -d fuzz ] || { log "no fuzz/ directory: nothing to fuzz"; result SKIP "no fuzz targets"; exit 0; }
    command -v cargo-fuzz >/dev/null || broken "cargo-fuzz missing"
    # As the products' own drivers do: from fuzz/, toolchain from the environment (cargo-fuzz runs cargo again inside).
    root=$(pwd); OUT=$(cd "$OUT" && pwd); LOG="$OUT/$SUITE.log"; cd fuzz || broken "cannot enter fuzz/"
    export RUSTUP_TOOLCHAIN="$NIGHTLY" CARGO_TARGET_DIR="$root/target/deep-fuzz"
    mapfile -t targets < <(cargo fuzz list 2>>"$LOG" | while read -r t; do [ -f "fuzz_targets/$t.rs" ] && echo "$t"; done)
    [ "${#targets[@]}" -gt 0 ] || broken "cargo fuzz list returned no targets"
    log "building ${#targets[@]} targets: ${targets[*]}"
    cargo fuzz build -O >>"$LOG" 2>&1 || broken "fuzz build failed (tail: $(grep -E 'error' "$LOG" | tail -1 | cut -c1-160))"
    per=$(( JOBS / ${#targets[@]} )); [ "$per" -ge 1 ] || per=1
    # Memory: every target runs $per fuzzing processes, each limited to rss MB. The total (targets x per x rss) must fit
    # in the job's memory limit (48 GB on the big runners, 8 GB on the transitional one); 80 % of it is used.
    memmax=$(cat /sys/fs/cgroup/memory.max 2>/dev/null); case "$memmax" in ''|max|*[!0-9]*) memmax=$(( $(awk '/MemTotal/{print $2}' /proc/meminfo) * 1024 ));; esac
    procs=$(( per * ${#targets[@]} )); read -r rss quarantine < <(fuzz_memory "$memmax" "$procs")
    # cargo fuzz adds its own options to ASAN_OPTIONS and keeps ours. The export also reaches `cargo fuzz cmin` below, which is
    # wanted: cmin runs one process per target at the same time in the same memory.
    [ "$quarantine" = 256 ] || export ASAN_OPTIONS="${ASAN_OPTIONS:+$ASAN_OPTIONS:}quarantine_size_mb=$quarantine"
    log "memory: limit ${memmax} bytes, $procs fuzz processes, -rss_limit_mb=$rss, quarantine_size_mb=$quarantine"
    pids=()
    for t in "${targets[@]}"; do
      mkdir -p "corpus/$t"
      ( timeout -k 60 $(( secs + 600 )) nice -n 10 cargo fuzz run -O "$t" -- \
          -max_total_time="$secs" -fork="$per" -ignore_crashes=1 -rss_limit_mb="$rss" \
          >"$OUT/fuzz-$t.log" 2>&1; echo "rc=$?" >>"$OUT/fuzz-$t.log" ) &
      pids+=("$!")
    done
    for p in "${pids[@]}"; do wait "$p"; done
    crashes=0; execs=0; summary=""
    for t in "${targets[@]}"; do
      c=$(find "artifacts/$t" -type f \( -name 'crash-*' -o -name 'oom-*' -o -name 'timeout-*' \) 2>/dev/null | wc -l)
      e=$(grep -oE '#[0-9]+' "$OUT/fuzz-$t.log" | tail -1 | tr -d '#'); e=${e:-0}
      crashes=$(( crashes + c )); execs=$(( execs + e ))
      summary="$summary $t:execs=$e,findings=$c"
      [ "$e" -gt 0 ] || { log "target $t made no executions"; }
    done
    # Unique findings: libFuzzer prints one "SUMMARY:" line per crash; the same line = the same bug.
    uniq_bugs=$(cat "$OUT"/fuzz-*.log 2>/dev/null | grep -E '^SUMMARY: ' | sed -E 's/0x[0-9a-f]+//g; s/[0-9]+ byte\(s\)//' | sort -u | tee "$OUT/fuzz-unique.txt" | wc -l)
    summary="$summary unique=$uniq_bugs"
    # Shrink each corpus to the inputs that add coverage before it is saved for the next run.
    # In parallel like the runs; worst case = the longest one (1800 s), not the sum.
    pids=(); cmin_start=$(date +%s)
    for t in "${targets[@]}"; do
      ( s=$(date +%s); timeout -k 30 1800 cargo fuzz cmin -O "$t" >"$OUT/cmin-$t.log" 2>&1; rc=$?
        log "cmin $t rc=$rc in $(( $(date +%s) - s )) s$([ "$rc" -ne 0 ] && echo ' (corpus kept unminimised)')" ) &
      pids+=("$!")
    done
    for p in "${pids[@]}"; do wait "$p"; done
    log "cmin of ${#targets[@]} targets took $(( $(date +%s) - cmin_start )) s"
    log "fuzz summary:$summary"
    [ "$execs" -gt 0 ] || broken "fuzzing made 0 executions in total"
    mkdir -p "$OUT/artifacts"; cp -r artifacts/. "$OUT/artifacts/" 2>/dev/null || true
    if [ "$crashes" -gt 0 ]; then result FAIL "$crashes findings;$summary"; exit 1; fi
    result PASS "$execs execs;$summary"
    ;;
  miri)
    cargo +"$NIGHTLY" miri --version >/dev/null 2>&1 || broken "miri missing for $NIGHTLY"
    if [ -f "$TOP/.github/scripts/miri-core.sh" ]; then
      # The product's own Miri runner: it skips the tests that need an hour or more under Miri and runs the
      # rest at the generic kernel level (a plain `cargo miri test --lib` timed out after 4 h, #438).
      # all = library, containers, flac, frames; capi is a part of its own.
      # The whole-suite run measured 214 min in the candidate gate, so this branch has a 21600 s cap.
      MIRI_CAP="${DEEP_TIMEOUT:-21600}"
      ( export RUSTUP_TOOLCHAIN="$NIGHTLY"; cd "$TOP" || exit 2
        timeout -k 60 "$MIRI_CAP" nice -n 10 bash -c \
          'bash "$1/.github/scripts/miri-core.sh" all && bash "$1/.github/scripts/miri-core.sh" capi' _ "$TOP" ) >>"$LOG" 2>&1; rc=$?
    else
      MIRI_CAP="${DEEP_TIMEOUT:-14400}"
      # shellcheck disable=SC2046
      MIRIFLAGS="${MIRIFLAGS:--Zmiri-disable-isolation}" timeout -k 60 "$MIRI_CAP" nice -n 10 \
        cargo +"$NIGHTLY" miri test $(ws) $(excl) --lib -j "$JOBS" >>"$LOG" 2>&1; rc=$?
    fi
    passed=$(grep -cE '^test .* \.\.\. ok$' "$LOG"); failed=$(grep -cE '^test .* \.\.\. FAILED$' "$LOG")
    [ "$rc" -eq 124 ] && broken "timed out after ${MIRI_CAP}s ($passed passed so far)"
    [ $(( passed + failed )) -gt 0 ] || broken "miri ran no tests (rc=$rc)"
    if [ "$rc" -ne 0 ]; then result FAIL "rc=$rc passed=$passed failed=$failed"; exit 1; fi
    result PASS "passed=$passed"
    ;;
  asan|lsan)
    san=$([ "$SUITE" = asan ] && echo address || echo leak)
    extra=$([ "$SUITE" = asan ] && echo "-C link-arg=-shared-libasan" || true)
    # shellcheck disable=SC2046
    RUSTFLAGS="-Zsanitizer=$san -C linker=clang $extra" RUSTDOCFLAGS="-Zsanitizer=$san" \
      ASAN_OPTIONS="detect_leaks=1:abort_on_error=1" CARGO_TARGET_DIR="target/deep-$SUITE" \
      timeout -k 60 "${DEEP_TIMEOUT:-7200}" nice -n 10 cargo +"$NIGHTLY" test $(ws) $(excl) --lib --target "$TRIPLE" -j "$JOBS" >>"$LOG" 2>&1; rc=$?
    passed=$(grep -cE '^test .* \.\.\. ok$' "$LOG")
    [ "$passed" -gt 0 ] || [ "$rc" -ne 0 ] || broken "no tests ran"
    if grep -qE 'ERROR: (AddressSanitizer|LeakSanitizer)' "$LOG"; then result FAIL "sanitizer report (see log)"; exit 1; fi
    [ "$passed" -gt 0 ] || broken "build or run failed before any test (rc=$rc)"
    if [ "$rc" -ne 0 ]; then result FAIL "rc=$rc"; exit 1; fi
    result PASS "passed=$passed"
    ;;
  valgrind)
    command -v valgrind >/dev/null || broken "valgrind missing"
    # shellcheck disable=SC2046
    cargo test $(ws) $(excl) --lib --no-run --message-format=json -j "$JOBS" 2>>"$LOG" \
      | python3 -I -c 'import json,sys
for l in sys.stdin:
    try: m=json.loads(l)
    except ValueError: continue
    if m.get("reason")=="compiler-artifact" and m.get("executable") and m.get("profile",{}).get("test"): print(m["executable"])' > "$OUT/valgrind-bins.txt"
    [ -s "$OUT/valgrind-bins.txt" ] || broken "no test binaries built"
    bad=0; n=0
    while read -r b; do
      n=$((n+1)); log "valgrind $b"
      timeout -k 60 3600 valgrind -q --error-exitcode=99 --leak-check=full --errors-for-leak-kinds=definite \
        "$b" --test-threads=1 >>"$LOG" 2>&1; rc=$?
      # Only 0 is clean. 99 is a memcheck error, 101 a failing test: findings. 124/137 the time limit, 1 valgrind's own fatal exit, 126/127 a binary
      # that cannot start: nothing was proven about this binary, so the suite is broken, never a pass.
      case "$rc" in
        0) ;;
        1|124|126|127|137) broken "valgrind did not run $b to its end (exit $rc), after $n binaries, $bad with findings" ;;
        *) bad=$((bad+1)); log "valgrind: exit $rc in $b" ;;
      esac
    done < "$OUT/valgrind-bins.txt"
    if [ "$bad" -gt 0 ]; then result FAIL "$bad of $n binaries with memcheck errors or failing tests"; exit 1; fi
    result PASS "$n binaries clean"
    ;;
  deny)
    command -v cargo-deny >/dev/null || broken "cargo-deny missing"
    [ -f deny.toml ] || [ -f "$TOP/deny.toml" ] || { log "no deny.toml: cargo-deny is not configured for this product"; result SKIP "no deny.toml"; exit 0; }
    cargo deny --log-level error check >>"$LOG" 2>&1; rc=$?
    if [ "$rc" -ne 0 ]; then result FAIL "rc=$rc"; exit 1; fi
    result PASS ""
    ;;
  tsan)
    # Races in threaded code (FUSE handlers, audio threads). std is rebuilt with TSan, else it reports false races.
    # shellcheck disable=SC2046
    RUSTFLAGS="-Zsanitizer=thread -C linker=clang" RUSTDOCFLAGS="-Zsanitizer=thread" TSAN_OPTIONS="halt_on_error=1" \
      CARGO_TARGET_DIR="target/deep-tsan" timeout -k 60 "${DEEP_TIMEOUT:-7200}" nice -n 10 \
      cargo +"$NIGHTLY" test -Zbuild-std $(ws) $(excl) --lib --tests --target "$TRIPLE" -j "$JOBS" >>"$LOG" 2>&1; rc=$?
    passed=$(grep -cE '^test .* \.\.\. ok$' "$LOG")
    if grep -q 'WARNING: ThreadSanitizer' "$LOG"; then result FAIL "ThreadSanitizer report (see log)"; exit 1; fi
    [ "$passed" -gt 0 ] || broken "build or run failed before any test (rc=$rc)"
    if [ "$rc" -ne 0 ]; then result FAIL "rc=$rc passed=$passed"; exit 1; fi
    result PASS "passed=$passed"
    ;;
  mutants)
    command -v cargo-mutants >/dev/null || broken "cargo-mutants is not in this image: no mutant was tested"
    # shellcheck disable=SC2046
    timeout -k 60 "${DEEP_TIMEOUT:-16200}" nice -n 10 cargo mutants $( [ -n "$(ws)" ] && echo --workspace ) \
      -j "$(( JOBS / 2 > 0 ? JOBS / 2 : 1 ))" --timeout-multiplier 3 --output "$OUT" -- --lib >>"$LOG" 2>&1; rc=$?
    caught=$(wc -l < "$OUT/mutants.out/caught.txt" 2>/dev/null || echo 0); missed=$(wc -l < "$OUT/mutants.out/missed.txt" 2>/dev/null || echo 0)
    [ "$rc" -eq 124 ] && broken "timed out (caught=$caught missed=$missed so far)"
    [ $(( caught + missed )) -gt 0 ] || broken "no mutants tested (rc=$rc)"
    # A score that is tracked over time, not a red issue per missed mutant (equivalent mutants never die).
    result PASS "score=$(( 100 * caught / (caught + missed) ))% caught=$caught missed=$missed (missed list in mutants.out/missed.txt)"
    ;;
  *) echo "usage: deep-campaign.sh fuzz [SECONDS]|miri|asan|lsan|tsan|valgrind|deny|mutants" >&2; exit 2 ;;
esac
