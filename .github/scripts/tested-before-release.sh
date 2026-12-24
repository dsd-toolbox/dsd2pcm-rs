#!/bin/bash
# Prints the block "Tested before release" for a GitHub release page, in Markdown: what was run on the released commit, counted from the job records. Nothing is typed and nothing
# is estimated: a figure that cannot be read has no line, and without any figure nothing is printed. The release never depends on it: call it with `|| true`.
#   tested-before-release.sh [--plan URL] [--not-covered TEXT] > block.md
# Needs gh and jq, GH_TOKEN with `actions: read` and `contents: read`, and the variables of the workflow run (GITHUB_REPOSITORY, GITHUB_SHA, GITHUB_REF_NAME, GITHUB_RUN_ID).
# Two sources: the line `lab-figures: {...}` in the message of the release tag (the maintainers' own machines), and GitHub's job records of the same commit.
# Counted: jobs that ended green on this commit, of this run too. Core hours: processor time where the machines measured it, else the cores set aside for the job times its duration.
# Tests and fuzz inputs are read from the job logs (cargo test, nextest, pytest, libFuzzer), or from a job's own line `release-figure: tests=N` / `release-figure: fuzz_inputs=N`,
# which then counts instead. This file is kept in step by the maintainers' pipeline: propose changes there, not here.
set -euo pipefail
plan=; gap=
while [ $# -gt 0 ]; do
  case $1 in
    --plan) plan=$2; shift 2 ;;
    --not-covered) gap=$2; shift 2 ;;
    *) echo "usage: $0 [--plan URL] [--not-covered TEXT]" >&2; exit 2 ;;
  esac
done
W=$(mktemp -d); trap 'rm -rf "${W:?}"' EXIT; export W
R=repos/$GITHUB_REPOSITORY

# --- the lab's figures, from the annotated tag
echo null > "$W/lab"
if gh api "$R/git/ref/tags/$GITHUB_REF_NAME" --jq 'select(.object.type == "tag") | .object.sha' > "$W/tag" && [ -s "$W/tag" ]; then
  gh api "$R/git/tags/$(cat "$W/tag")" --jq .message | sed -n 's/^lab-figures: //p' | head -1 > "$W/line" || true
  jq -ce 'select(.v == 1)' "$W/line" > "$W/ok" 2>/dev/null && [ -s "$W/ok" ] && mv "$W/ok" "$W/lab"
fi

# --- GitHub's figures
count() { # LOGFILE KIND: the marker's sum when the job wrote one, else what the test or fuzz program printed (the same rules as for the lab's figures)
  local esc; esc=$(printf '\033')
  sed "s/${esc}\[[0-9;]*m//g" "$1" | awk -v kind="$2" '
    match($0, "release-figure: " (kind == "tests" ? "tests" : "fuzz_inputs") "=[0-9]+") { s = substr($0, RSTART, RLENGTH); sub(/.*=/, "", s); own += s; found = 1 }
    kind == "tests" && match($0, /test result: ok\. [0-9]+ passed/) { split(substr($0, RSTART, RLENGTH), a, " "); n += a[4] }
    kind == "tests" && match($0, /tests? run: [0-9]+ passed/) { m = split(substr($0, RSTART, RLENGTH), a, " "); n += a[m - 1] }
    kind == "tests" && match($0, /=+ .*[0-9]+ passed.* in [0-9.]+s/) { s = $0; sub(/ passed.*/, "", s); sub(/.*[^0-9]/, "", s); n += s }
    kind == "fuzz" && match($0, /Done [0-9]+ runs in [0-9]+ second/) { split(substr($0, RSTART, RLENGTH), a, " "); n += a[2] }
    END { printf "%d\n", found ? own : n }'
}
fetch_log() { # JOB-ID: a newer gh refuses a log with colour codes without the option, an older one does not know the option
  local p=repos/$GITHUB_REPOSITORY/actions/jobs/$1/logs
  gh api --allow-escape-sequences "$p" > "$W/log.$1" 2>/dev/null || gh api "$p" > "$W/log.$1" 2> "$W/err.$1"
}
one_log() { # JOB-ID
  if fetch_log "$1" && [ -s "$W/log.$1" ]; then
    printf '{"tests":%d,"fuzz":%d}\n' "$(count "$W/log.$1" tests)" "$(count "$W/log.$1" fuzz)" > "$W/fig.$1"
  else
    echo "tested-before-release: the log of job $1 cannot be read, so no tests and no fuzz inputs are given: $(head -c 200 "$W/err.$1" 2>/dev/null | tr '\n' ' ')" >&2
    echo '{"tests":null,"fuzz":null}' > "$W/fig.$1"
  fi
  rm -f "$W/log.$1"
}
export -f count fetch_log one_log
github() {
  gh api --paginate "$R/actions/runs?head_sha=$GITHUB_SHA&per_page=100" --jq '.workflow_runs[].id' > "$W/runs" || return 1
  while read -r id; do gh api --paginate "$R/actions/runs/$id/jobs?filter=latest&per_page=100" --jq '.jobs[]' || return 1; done < "$W/runs" > "$W/jobs"
  jq -r 'select(.conclusion == "success") | .id' "$W/jobs" > "$W/ids"
  [ -s "$W/ids" ] || return 1
  xargs -P 8 -I{} bash -c 'one_log {}' < "$W/ids"
  cat "$W"/fig.* > "$W/logged"
  jq -nc --slurpfile jobs "$W/jobs" --slurpfile l "$W/logged" --argjson own "${GITHUB_RUN_ID:-0}" '
    # standard runners of public repositories (GitHub documentation, "GitHub-hosted runners"); a label that is not here has no core count, and the line is left out
    def cores: if . == "ubuntu-slim" then 1 elif test("^ubuntu-(latest|[0-9.]+)(-arm)?$") then 4 elif test("^windows-(latest|[0-9]+(-vs[0-9]+)?(-arm)?)$") then 4
      elif test("^macos-[0-9]+-intel$") then 4 elif test("^macos-(latest|[0-9]+)$") then 3 else null end;
    def system: (if test("arm$") then "ARM64" else "x86-64" end) as $a
      | if test("^ubuntu-") then "Linux " + $a elif test("^windows-") then "Windows " + $a elif test("^macos-.*intel$") then "macOS x86-64" elif test("^macos-") then "macOS ARM64" else null end;
    def total(f): if any(f; . == null) then null else [f] | add // 0 end;
    ($jobs | map(select(.conclusion == "success")) | map({s: ((.completed_at | fromdate) - (.started_at | fromdate)), l: (.labels[0] // "")})) as $g
    | {jobs: ($g | length), open: ([$jobs[] | select(.conclusion != "success" and .conclusion != "skipped" and (.run_id != $own or .conclusion != null))] | length),
       seconds: ($g | map(.s) | add), longest: ($g | map(.s) | max), core_seconds: total($g[] | (.l | cores) as $c | if $c == null then null else $c * .s end),
       tests: total($l[].tests), fuzz: total($l[].fuzz), systems: ([$g[].l | system] | unique | if any(.[]; . == null) then null else . end)}'
}
gh_figures=$(github) || gh_figures=null

# --- the block
jq -nr --slurpfile lab "$W/lab" --argjson gh "$gh_figures" --arg plan "$plan" --arg gap "$gap" '
  def big: tostring | [while(length > 0; .[:-3]) | .[-3:]] | reverse | join(",");
  def hours: . / 360 | round | "\(. / 10 | floor | big).\(. % 10)";
  def s(n): if n == 1 then "" else "s" end;
  $lab[0] as $lab
  | [ (if $lab.seconds != null and $gh.seconds != null then
         "**Machine hours:** \($lab.seconds + $gh.seconds | hours) in \($lab.jobs + $gh.jobs | big) jobs (\($lab.seconds | hours) in \($lab.jobs) on our own machines, \($gh.seconds | hours) in \($gh.jobs) on GitHub)" else empty end),
      (if $lab.cpu_seconds != null and $gh.core_seconds != null then
         "**Core hours:** \($lab.cpu_seconds + $gh.core_seconds | hours) (\($lab.cpu_seconds | hours) of processor time measured on our own machines, \($gh.core_seconds | hours) set aside on GitHub)" else empty end),
      (if $lab.longest != null and $gh.longest != null then "**Longest continuous job:** \([$lab.longest, $gh.longest] | max | hours) hours" else empty end),
      (if $lab.tests != null and $gh.tests != null and $lab.tests + $gh.tests > 0 then "**Tests passed:** \($lab.tests + $gh.tests | big), counted in the job logs; a test that runs in several jobs counts in each" else empty end),
      (if $lab.fuzz != null and $gh.fuzz != null and $lab.fuzz + $gh.fuzz > 0 then "**Fuzz inputs:** \($lab.fuzz + $gh.fuzz | big), counted in the job logs" else empty end),
      (if $lab.systems != null and $gh.systems != null then "**Systems:** \($lab.systems + $gh.systems | unique | join(", "))" else empty end),
      (if ($lab.cpus // []) != [] then "**Processors of our own machines:** \($lab.cpus | join(", "))" else empty end),
      ($lab.reviews | if . != null and .changes > 0 then "**Reviews by AI agents:** \(.changes) change\(s(.changes)) since \(.since), \(.one) approved by a reviewer other than the author, \(.two) of them by two; \(.requests) request\(s(.requests)) for changes answered before the merge" else empty end),
      (if $lab.open != null and $gh.open != null and $lab.open + $gh.open > 0 then "**Not green or not finished when this was counted:** \($lab.open + $gh.open) job\(s($lab.open + $gh.open))" else empty end) ] as $lines
  | if $lines == [] then empty else
      "## Tested before release", "", "Counted by a script from the job records of the released commit; the checks of the single changes before it are not included.", "", ($lines[] | "- " + .),
      (if $gap != "" then "- **Not covered:** \($gap)" else empty end), (if $plan != "" then "", "[Test plan](\($plan))" else empty end) end'
