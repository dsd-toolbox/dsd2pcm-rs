#!/usr/bin/env bash
# Deep deterministic test campaign for a Rust product (devsys #2524, owner 21 Dec 2026: the same rigor for all
# Rust we ship). Product-agnostic: run from the repository root inside the lab Rust CI image.
#
#   deep-campaign.sh fuzz [SECONDS]   every cargo-fuzz target (fuzz/), in parallel, SECONDS each (default 7200);
#                                     -rss_limit_mb per process = min(4096, 80 % of the job's memory limit / processes)
#   deep-campaign.sh --self-test      checks the memory sizes, the shard split, the summary and whose plan a suite uses; builds nothing
#   deep-campaign.sh miri             the tests of .github/scripts/miri-core.sh, with its flags, one test per Miri run (nightly)
#   deep-campaign.sh asan             cargo test --lib with AddressSanitizer (nightly)
#   deep-campaign.sh lsan             cargo test --lib with LeakSanitizer (nightly)
#   deep-campaign.sh valgrind         the unit tests under valgrind memcheck, one test per run
#   deep-campaign.sh deny             cargo deny check (advisories, bans, licences, sources)
#   deep-campaign.sh mutants          cargo mutants: mutation score (a trend, never red on missed mutants)
#   deep-campaign.sh tsan             cargo test (lib + integration) with ThreadSanitizer and -Zbuild-std
#   deep-campaign.sh plan SUITE [N]   lists the suite's units once per run, for at most N shards (default 8, at most 16):
#                                     DEEP_PLAN (default deep-plan/) gets units.txt, suite (whose plan it is), shards.json and
#                                     valgrind's test binaries. A suite makes its own plan when there is none or another suite's
#   deep-campaign.sh summary SUITE DIR SHARDS RESULT
#                                     puts the shards' results under DIR together. SHARDS is shards.json's text, RESULT the
#                                     state of the shard jobs. Exit 0 only when every shard and every planned unit passed
#
# Small units: DEEP_SHARD=i/N (default 1/1) runs every N-th unit from the i-th. A unit is one test, for mutants cargo-mutants'
# own --shard; fuzz and deny are not split. A unit counts only if it finished: one that timed out, was never started or ran
# no test makes the shard UNFINISHED. Tests that are #[ignore]d in the suite's build are not units; the plan's log names them.
#
# Output: deep-out/<suite>[-i].log, .result (one line: verdict, suite, shard, host, duration) and -units.tsv (test, scope,
# status, host, duration). Exit 0 = pass, 1 = findings or unfinished units, 2 = broken (the suite could not run: that is a
# failure of the campaign, never a pass).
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
# pick I N: every N-th line of standard input from the I-th.
pick() { awk -v i="$1" -v n="$2" '(NR - 1) % n == i - 1'; }
# shards_json N: ["1/N","2/N",...]
shards_json() { seq 1 "$1" | sed "s#.*#\"&/$1\"#" | paste -sd, | sed 's/.*/[&]/'; }
# summary SUITE DIR SHARDS RESULT: see the head of the file. Writes OUT/summary.txt, and OUT/SUITE.result when red.
summary() {
  local suite="$1" dir="$2" shards="$3" state="$4" out="${DEEP_OUT:-deep-out}" bad=0 s line f missing
  mkdir -p "$out"; : > "$out/summary.txt"; : > "$out/bad.txt"
  # A plan that could not list the units says why.
  find "$dir" -name plan.result -exec cat {} + >> "$out/bad.txt"
  while read -r s; do
    [ -n "$s" ] || continue
    line=$(find "$dir" -name "$suite*.result" -exec grep -hF -- " $suite shard=$s " {} + | head -1)
    [ -n "$line" ] || line="UNFINISHED $suite shard=$s host=? duration=? no result: the job did not run to its end"
    echo "$line" >> "$out/summary.txt"
  done < <(printf '%s\n' "$shards" | tr -d '[]" ' | tr ',' '\n')
  [ -s "$out/summary.txt" ] || echo "BROKEN $suite the plan gave no shards" >> "$out/bad.txt"
  grep -v '^PASS ' "$out/summary.txt" >> "$out/bad.txt"
  find "$dir" -name "$suite*-units.tsv" -exec cat {} + | LC_ALL=C sort > "$out/units.tsv"
  # Every planned unit must have ended ok in some shard, whatever the shards say of themselves.
  f=$(find "$dir" -name units.txt | head -1)
  if [ -n "$f" ]; then
    missing=$(LC_ALL=C comm -23 <(LC_ALL=C sort -u "$f") <(awk -F'\t' '$3 == "ok" {print $2 "\t" $1}' "$out/units.tsv" | LC_ALL=C sort -u))
    if [ -n "$missing" ]; then
      echo "UNFINISHED $suite $(printf '%s\n' "$missing" | wc -l) of $(wc -l < "$f") planned units did not pass: $(printf '%s\n' "$missing" | cut -f2 | head -5 | paste -sd' ')" >> "$out/bad.txt"
    fi
  fi
  [ "$state" = success ] || echo "UNFINISHED $suite the shard jobs ended as '$state'" >> "$out/bad.txt"
  if [ -s "$out/units.tsv" ]; then echo "units (test, scope, status, host, duration):"; cat "$out/units.tsv"; fi
  echo "shards:"; cat "$out/summary.txt"
  if [ -s "$out/bad.txt" ]; then
    bad=1; echo "SUITE RED:" | tee -a "$out/summary.txt"; tee -a "$out/summary.txt" < "$out/bad.txt"; head -20 "$out/bad.txt" > "$out/$suite.result"
  else echo "SUITE GREEN: every shard and every unit finished and passed" | tee -a "$out/summary.txt"; fi
  rm -f "$out/bad.txt"
  return "$bad"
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
  want() { if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got [$2] want [$3]"; rc=1; fi; }
  want "shards_json 3" "$(shards_json 3)" '["1/3","2/3","3/3"]'
  want "pick 2 of 3" "$(seq 7 | pick 2 3 | paste -sd,)" 2,5
  t=$(mktemp -d); mkdir -p "$t/in/plan" "$t/in/a" "$t/in/b"
  try_summary() { if DEEP_OUT="$t/out" summary miri "$t/in" "$1" "$2" >/dev/null; then echo green; else echo red; fi; }
  printf 'lib\tx::a\nlib\tx::b\n' > "$t/in/plan/units.txt"
  printf 'x::a\tlib\tok\th\t1s\n' > "$t/in/a/miri-1-units.tsv"; echo "PASS miri shard=1/2 host=h duration=1s ok=1" > "$t/in/a/miri-1.result"
  want "summary: a shard without a result is red" "$(try_summary '["1/2","2/2"]' success)" red
  echo "PASS miri shard=2/2 host=h duration=1s ok=1" > "$t/in/b/miri-2.result"
  want "summary: a planned unit that no shard ran is red" "$(try_summary '["1/2","2/2"]' success)" red
  printf 'x::b\tlib\tunfinished\th\t1s\n' > "$t/in/b/miri-2-units.tsv"
  want "summary: an unfinished unit is red" "$(try_summary '["1/2","2/2"]' success)" red
  printf 'x::b\tlib\tok\th\t1s\n' > "$t/in/b/miri-2-units.tsv"
  want "summary: every unit passed is green" "$(try_summary '["1/2","2/2"]' success)" green
  want "summary: a failed shard job is red" "$(try_summary '["1/2","2/2"]' failure)" red
  want "summary: no shards is red" "$(try_summary '' skipped)" red
  echo "SKIP miri shard=2/2 host=h duration=1s" > "$t/in/b/miri-2.result"
  want "summary: a skipped shard is red" "$(try_summary '["1/2","2/2"]' success)" red
  # Whole suites, one after the other in one checkout, with a stand-in for cargo: --lib has one test, --tests adds another,
  # and a run passes the tests it is given by name.
  mkdir -p "$t/bin" "$t/repo"; self=$(realpath "$0")
  cat > "$t/bin/cargo" <<'CARGO'
#!/usr/bin/env bash
args=" $* "; tests=(x::lib); [[ "$args" != *" --tests "* ]] || tests+=(x::integration)
[[ "$args" != *" --list "* ]] || echo "$args" >> "$CARGO_LISTS"
[[ "$args" != *" --ignored "* ]] || exit 0
for n in "${tests[@]}"; do
  if [[ "$args" = *" --list "* ]]; then echo "$n: test"; elif [[ "$args" = *" $n "* ]]; then echo "test $n ... ok"; fi
done
CARGO
  chmod +x "$t/bin/cargo"
  try_suite() {
    ( cd "$t/repo" && : > "$t/lists" && env -u DEEP_DIR -u DEEP_OUT -u DEEP_PLAN -u DEEP_SHARD PATH="$t/bin:$PATH" CARGO_LISTS="$t/lists" \
        bash "$self" "$1" 2>/dev/null | sed -E 's/^([A-Z]+) .* (ok=[0-9]+) .* (of [0-9]+ units).*/\1 \2 \3/'; echo "lists=$(wc -l < "$t/lists")" ) | paste -sd' '
  }
  want "plan: asan makes its own" "$(try_suite asan)" "release-figure: tests=1 PASS ok=1 of 1 units lists=2"
  want "plan: tsan does not use the plan of asan" "$(try_suite tsan)" "release-figure: tests=2 PASS ok=2 of 2 units lists=2"
  want "plan: tsan uses its own plan again" "$(try_suite tsan)" "release-figure: tests=2 PASS ok=2 of 2 units lists=0"
  rm "$t/repo/deep-plan/suite"; echo "lib+tests	x::lib" > "$t/repo/deep-plan/units.txt"
  want "plan: one without a suite's name is not used" "$(try_suite tsan)" "release-figure: tests=2 PASS ok=2 of 2 units lists=2"
  rm -rf "$t"
  exit "$rc"
fi
if [ "${1:-}" = summary ]; then
  [ $# -eq 5 ] || { echo "usage: deep-campaign.sh summary SUITE DIR SHARDS RESULT" >&2; exit 2; }
  summary "$2" "$3" "$4" "$5"; exit
fi
SUITE="${1:-}"; ARG="${2:-}"
# DEEP_DIR: the Cargo root when it is not the repository root (e.g. crates/dsd-measure-core); output stays at the top.
TOP=$(pwd); if [ -n "${DEEP_DIR:-}" ]; then cd "$DEEP_DIR" || { echo "BROKEN: DEEP_DIR $DEEP_DIR missing" >&2; exit 2; }; fi
NIGHTLY="${DEEP_NIGHTLY:-nightly-2026-11-01}"
TRIPLE="x86_64-unknown-linux-gnu"
JOBS="${DEEP_JOBS:-$(( $(nproc) > 16 ? 16 : $(nproc) ))}"
OUT="${DEEP_OUT:-$TOP/deep-out}"; mkdir -p "$OUT"
PLAN="${DEEP_PLAN:-$TOP/deep-plan}"
SHARD="${DEEP_SHARD:-1/1}"; SI="${SHARD%%/*}"; SN="${SHARD#*/}"
[[ "$SHARD" =~ ^[1-9][0-9]*/[1-9][0-9]*$ ]] && [ "$SI" -le "$SN" ] || { echo "bad DEEP_SHARD '$SHARD' (want i/N, 1 <= i <= N)" >&2; exit 2; }
TAG="$SUITE"; [ "$SN" -eq 1 ] || TAG="$SUITE-$SI"
HOST=$(hostname -s 2>/dev/null || uname -n); START=$(date +%s)
LOG="$OUT/$TAG.log"
log() { printf '[deep %s] %s\n' "$(date -u +%H:%M:%SZ)" "$*" | tee -a "$LOG" >&2; }
result() { printf '%s %s shard=%s host=%s duration=%ss %s\n' "$1" "$SUITE" "$SHARD" "$HOST" "$(( $(date +%s) - START ))" "${2:-}" | tee "$OUT/$TAG.result"; }
broken() { log "BROKEN: $*"; result BROKEN "$*"; exit 2; }
ws() { if grep -q '^\[workspace\]' Cargo.toml 2>/dev/null; then echo --workspace; fi; }
# Crates that need a live FUSE mount, audio hardware or a GUI toolkit are excluded by the product in
# .forgejo/deep-campaign.exclude (one package name per line); --exclude needs --workspace.
excl() { [ -f "$TOP/.forgejo/deep-campaign.exclude" ] && [ -n "$(ws)" ] && grep -vE '^\s*(#|$)' "$TOP/.forgejo/deep-campaign.exclude" | sed 's/^/--exclude /' | tr '\n' ' '; }
# The build of a sanitizer suite: san_cargo SUITE ARGS... runs cargo test ARGS with the flags of that suite.
san_cargo() {
  local suite="$1" san extra="" std=""; shift
  case "$suite" in asan) san=address; extra="-C link-arg=-shared-libasan";; lsan) san=leak;; tsan) san=thread; std=-Zbuild-std;; esac
  # shellcheck disable=SC2046,SC2086
  RUSTFLAGS="-Zsanitizer=$san -C linker=clang $extra" RUSTDOCFLAGS="-Zsanitizer=$san" CARGO_TARGET_DIR="target/deep-$suite" \
    ASAN_OPTIONS="detect_leaks=1:abort_on_error=1" TSAN_OPTIONS="halt_on_error=1" \
    timeout -k 60 "${DEEP_TIMEOUT:-7200}" nice -n 10 cargo +"$NIGHTLY" test $std $(ws) $(excl) --target "$TRIPLE" -j "$JOBS" "$@"
}
# not_ignored SCOPE CMD...: the tests CMD lists with --list, without the #[ignore]d ones, as "SCOPE<TAB>test".
not_ignored() {
  local scope="$1" all ign; shift
  all=$("$@" --list --format terse </dev/null 2>>"$LOG") && ign=$("$@" --list --ignored --format terse </dev/null 2>>"$LOG") || return 1
  all=$(sed -n 's/: test$//p' <<<"$all" | LC_ALL=C sort -u); ign=$(sed -n 's/: test$//p' <<<"$ign" | LC_ALL=C sort -u)
  [ -z "$ign" ] || log "not units, #[ignore]d in this build: $(paste -sd' ' <<<"$ign")"
  LC_ALL=C comm -23 <(printf '%s\n' "$all") <(printf '%s\n' "$ign") | sed "/^\$/d; s#^#$scope\t#"
}
# The unit-test binaries of the workspace, relative to the current directory. Optimised as in the lab's test jobs: without it
# one binary did not end within an hour under valgrind.
build_bins() {
  # shellcheck disable=SC2046
  CARGO_PROFILE_DEV_OPT_LEVEL=2 cargo test $(ws) $(excl) --lib --no-run --message-format=json -j "$JOBS" 2>>"$LOG" | python3 -I -c 'import json,os,sys
for l in sys.stdin:
    try: m=json.loads(l)
    except ValueError: continue
    if m.get("reason")=="compiler-artifact" and m.get("executable") and m.get("profile",{}).get("test"): print(os.path.relpath(m["executable"]))'
}
# list_units SUITE: the suite's units as its own build sees them, one "scope<TAB>test" per line. Fails if a listing fails.
list_units() {
  local b
  case "$1" in
    miri) RUSTUP_TOOLCHAIN="$NIGHTLY" "$MIRI_CORE" units 2>>"$LOG" </dev/null;;
    asan|lsan) not_ignored lib san_cargo "$1" --lib --;;
    tsan) not_ignored lib+tests san_cargo tsan --lib --tests --;;
    valgrind) while read -r b; do not_ignored "$b" "./$b" || return 1; done < "$PLAN/valgrind-bins.txt";;
  esac
}
# make_plan SUITE: units.txt (and valgrind's binaries) into PLAN. Called by `plan`, or by a suite that runs without one.
# The suite's name is written last, so a plan that was cut short is nobody's.
make_plan() {
  mkdir -p "$PLAN"; rm -f "$PLAN/suite"
  if [ "$1" = valgrind ]; then
    build_bins > "$PLAN/valgrind-bins.txt" && [ -s "$PLAN/valgrind-bins.txt" ] || broken "the test binaries were not built (see log)"
    ! grep -qE '^(/|\.\./)' "$PLAN/valgrind-bins.txt" || broken "a test binary is outside the workspace"
    tar -czf "$PLAN/valgrind-bins.tar.gz" -T "$PLAN/valgrind-bins.txt" || broken "cannot pack the test binaries"
  fi
  list_units "$1" > "$PLAN/units.txt" || broken "could not list the tests of $1 (see log)"
  [ -s "$PLAN/units.txt" ] || broken "the list of the tests of $1 is empty"
  echo "$1" > "$PLAN/suite" || broken "cannot write the plan of $1"
  log "plan: $(wc -l < "$PLAN/units.txt") units of $1"
}
# planned: PLAN holds a finished plan of this suite. Another suite's list may lack some of this one's tests (#560).
planned() { [ -s "$PLAN/units.txt" ] && [ "$(cat "$PLAN/suite" 2>/dev/null)" = "$SUITE" ]; }
# own_units: this shard's units into OUT/TAG-units.sel.
own_units() {
  planned || make_plan "$SUITE"
  SEL="$OUT/$TAG-units.sel"; TSV="$OUT/$TAG-units.tsv"; : > "$TSV"
  pick "$SI" "$SN" < "$PLAN/units.txt" > "$SEL"
  [ -s "$SEL" ] || broken "shard $SHARD has no units"
  log "shard $SHARD: $(wc -l < "$SEL") of $(wc -l < "$PLAN/units.txt") units"
}
# run_units SECONDS RUNNER: each unit of the shard by itself, as RUNNER LIMIT SCOPE TEST. SECONDS is for the whole shard, so
# the shard always ends with a result line inside the job's limit; one unit gets at most DEEP_UNIT_TIMEOUT (default 3600).
run_units() {
  local end=$(( START + $1 )) runner="$2" scope name t0 cap rc st
  while IFS=$'\t' read -r scope name; do
    t0=$(date +%s); cap="${DEEP_UNIT_TIMEOUT:-3600}"; [ "$cap" -le $(( end - t0 )) ] || cap=$(( end - t0 ))
    st=unfinished
    if [ "$cap" -gt 0 ]; then
      "$runner" "$cap" "$scope" "$name" >"$OUT/unit.log" 2>&1 </dev/null; rc=$?
      case "$rc" in
        # Exit 0 without a passed test (the name matched nothing) proves nothing.
        0) if grep -qE '^test result: ok\. [1-9][0-9]* passed' "$OUT/unit.log"; then st=ok; else st=skipped; fi;;
        124|125|126|127|137) ;;
        *) st=FAILED;;
      esac
      cat "$OUT/unit.log" >>"$LOG"; [ "$st" = ok ] || log "$st (exit $rc): $name"
    fi
    printf '%s\t%s\t%s\t%s\t%ss\n' "$name" "$scope" "$st" "$HOST" "$(( $(date +%s) - t0 ))" | tee -a "$TSV" >&2
  done < "$SEL"
  rm -f "$OUT/unit.log"
}
# batch_units: the status of each unit of a suite that runs all of a shard's tests in one go, from the log.
batch_units() {
  local ran="$OUT/ran.tsv"
  sed -n -E 's/^test (.*) \.\.\. (ok|FAILED)$/\1\t\2/p' "$LOG" | sed 's/ - should panic\t/\t/' > "$ran"
  awk -F'\t' -v OFS='\t' -v h="$HOST" 'FILENAME == ARGV[1] {if (st[$1] != "FAILED") st[$1] = $2; next}
    {print $2, $1, ($2 in st ? st[$2] : "unfinished"), h, "-"}' "$ran" "$SEL" > "$TSV"
  rm -f "$ran"
}
# finish_units [RC]: the shard's verdict from the units' states and, for a suite in one go, cargo's exit code.
finish_units() {
  local rc="${1:-0}" ok failed open sum
  ok=$(cut -f3 "$TSV" | grep -cx ok); failed=$(cut -f3 "$TSV" | grep -cx FAILED); open=$(cut -f3 "$TSV" | grep -cxE 'unfinished|skipped')
  sum="ok=$ok failed=$failed unfinished=$open of $(wc -l < "$SEL") units rc=$rc"
  [ "$failed" -eq 0 ] || { result FAIL "$sum"; exit 1; }
  [ "$open" -eq 0 ] || { result UNFINISHED "$sum"; exit 1; }
  [ "$rc" -eq 0 ] || { result FAIL "$sum"; exit 1; }
  # The tests' own output goes to the log file, not to the job's log: this line is what the release page's figures are read from.
  echo "release-figure: tests=$ok"
  result PASS "$sum"
}
MIRI_CORE="$TOP/.github/scripts/miri-core.sh"
miri_unit() { RUSTUP_TOOLCHAIN="$NIGHTLY" timeout -k 60 "$1" nice -n 10 "$MIRI_CORE" unit "$2" "$3"; }
# 99 is a memcheck error, 101 a failing test. 1 is valgrind's own fatal exit: the test did not run to its end.
valgrind_unit() {
  timeout -k 60 "$1" valgrind -q --error-exitcode=99 --leak-check=full --errors-for-leak-kinds=definite "./$2" --test-threads=1 --exact "$3"
  local rc=$?; [ "$rc" -ne 1 ] || rc=125; return "$rc"
}
: > "$LOG"
command -v cargo >/dev/null || broken "cargo not found"
log "suite=$SUITE repo=$(git rev-parse --short HEAD 2>/dev/null || echo ?) jobs=$JOBS"

case "$SUITE" in
  plan)
    n="${3:-8}"; [[ "$n" =~ ^[1-9][0-9]?$ ]] || broken "the number of shards must be 1 to 16, got '${n:0:20}'"
    [ "$n" -le 16 ] || n=16
    rm -rf "$PLAN"; mkdir -p "$PLAN"
    case "$ARG" in
      fuzz|deny) n=1;;
      mutants) command -v cargo-mutants >/dev/null || broken "cargo-mutants is not in this image: no mutant can be tested";;
      miri|asan|lsan|tsan|valgrind)
        make_plan "$ARG"
        # No shard without units.
        units=$(wc -l < "$PLAN/units.txt"); [ "$n" -le "$units" ] || n=$units;;
      *) broken "unknown suite '${ARG:0:40}'";;
    esac
    shards_json "$n" > "$PLAN/shards.json"; log "shards of $ARG: $(cat "$PLAN/shards.json")"
    ;;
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
    echo "release-figure: fuzz_inputs=$execs"   # as in finish_units
    result PASS "$execs execs;$summary"
    ;;
  miri)
    # The product's own Miri runner has the flags, the generic kernel level and the tests that are left out (an hour or more
    # each, #438). One test per run: a slow one cannot hide the others.
    cargo +"$NIGHTLY" miri --version >/dev/null 2>&1 || broken "miri missing for $NIGHTLY"
    own_units; run_units "${DEEP_TIMEOUT:-14400}" miri_unit; finish_units
    ;;
  asan|lsan|tsan)
    # tsan: races in threaded code; std is rebuilt with TSan, else it reports false races.
    own_units; mapfile -t names < <(cut -f2 "$SEL")
    args=(--lib); [ "$SUITE" != tsan ] || args+=(--tests)
    san_cargo "$SUITE" "${args[@]}" --no-fail-fast -- --exact "${names[@]}" >>"$LOG" 2>&1; rc=$?
    batch_units
    if grep -qE '(ERROR|WARNING): (Address|Leak|Thread)Sanitizer' "$LOG"; then result FAIL "sanitizer report (see log)"; exit 1; fi
    finish_units "$rc"
    ;;
  valgrind)
    command -v valgrind >/dev/null || broken "valgrind missing"
    # The plan's binaries, built once for all shards. Without a plan own_units has just built them here.
    if planned; then
      tar -xzf "$PLAN/valgrind-bins.tar.gz" || broken "cannot unpack the plan's test binaries"
    fi
    own_units; run_units "${DEEP_TIMEOUT:-10800}" valgrind_unit; finish_units
    ;;
  deny)
    command -v cargo-deny >/dev/null || broken "cargo-deny missing"
    [ -f deny.toml ] || [ -f "$TOP/deny.toml" ] || { log "no deny.toml: cargo-deny is not configured for this product"; result SKIP "no deny.toml"; exit 0; }
    cargo deny --log-level error check >>"$LOG" 2>&1; rc=$?
    if [ "$rc" -ne 0 ]; then result FAIL "rc=$rc"; exit 1; fi
    result PASS ""
    ;;
  mutants)
    command -v cargo-mutants >/dev/null || broken "cargo-mutants is not in this image: no mutant was tested"
    # shellcheck disable=SC2046
    timeout -k 60 "${DEEP_TIMEOUT:-16200}" nice -n 10 cargo mutants $( [ -n "$(ws)" ] && echo --workspace ) \
      $( [ "$SN" -eq 1 ] || echo "--shard $(( SI - 1 ))/$SN" ) -j "$(( JOBS / 2 > 0 ? JOBS / 2 : 1 ))" --timeout-multiplier 3 --output "$OUT" -- --lib >>"$LOG" 2>&1; rc=$?
    caught=$(wc -l < "$OUT/mutants.out/caught.txt" 2>/dev/null || echo 0); missed=$(wc -l < "$OUT/mutants.out/missed.txt" 2>/dev/null || echo 0)
    # 0 all caught, 2 some missed, 3 some timed out: cargo-mutants ran to its end. Anything else did not.
    case "$rc" in
      0|2|3) ;;
      124|137) result UNFINISHED "stopped by the time limit (caught=$caught missed=$missed so far)"; exit 1;;
      *) broken "cargo mutants ended with exit $rc (caught=$caught missed=$missed so far)";;
    esac
    [ $(( caught + missed )) -gt 0 ] || broken "no mutants tested (rc=$rc)"
    # A score that is tracked over time, not a red issue per missed mutant (equivalent mutants never die).
    result PASS "score=$(( 100 * caught / (caught + missed) ))% caught=$caught missed=$missed (missed list in mutants.out/missed.txt)"
    ;;
  *) echo "usage: deep-campaign.sh fuzz [SECONDS]|miri|asan|lsan|tsan|valgrind|deny|mutants|plan SUITE [N]|summary SUITE DIR SHARDS RESULT" >&2; exit 2 ;;
esac
