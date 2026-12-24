#!/bin/bash
# Prints the block "Tested before release" for a GitHub release page, in Markdown: what was run on the released commit, counted from the job records. Nothing is typed and nothing
# is estimated: a figure that cannot be read has no line, and without any figure nothing is printed. The release never depends on it: call it with `|| true`.
#   tested-before-release.sh [--plan URL] [--not-covered TEXT] > block.md
# Needs gh and jq, GH_TOKEN with `actions: read` and `contents: read`, and the variables of the workflow run (GITHUB_REPOSITORY, GITHUB_SHA, GITHUB_REF_NAME, GITHUB_RUN_ID).
# Two sources: the line `lab-figures: {...}` in the message of the release tag (the maintainers' own machines), and GitHub's job records of the same commit.
# Counted: jobs that ended green on this commit, of this run too. Core hours: processor time where the machines measured it, else the cores set aside for the job times its duration.
# Tests and fuzz inputs are read from the job logs (cargo test, nextest, pytest, libFuzzer), or from a job's own line `release-figure: tests=N` / `release-figure: fuzz_inputs=N`,
# which then counts instead. What failed is never left out: every attempt of every run is read, so a job that failed and then passed is named too. A job GitHub found no machine for
# counts as not run unless it passed in another attempt or run; one stopped on a machine always counts, because GitHub reports a job over its time limit in the same way. This file is kept in step by the maintainers' pipeline: propose changes there, not here.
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
  gh api --paginate "$R/actions/runs?head_sha=$GITHUB_SHA&per_page=100" --jq '.workflow_runs[] | {id, name, status, conclusion, created_at}' > "$W/runlist" || return 1
  jq -r .id "$W/runlist" > "$W/runs"
  while read -r id; do gh api --paginate "$R/actions/runs/$id/jobs?filter=all&per_page=100" --jq '.jobs[]' || return 1; done < "$W/runs" > "$W/attempts"
  jq -c --slurpfile a "$W/attempts" -n '($a | group_by(.run_id) | map({key: (.[0].run_id | tostring), value: (map(.run_attempt // 1) | max)}) | from_entries) as $last
    | $a[] | select((.run_attempt // 1) == $last[.run_id | tostring])' > "$W/jobs"      # the newest attempt of each run
  jq -r 'select(.conclusion == "success") | .id' "$W/jobs" > "$W/ids"
  [ -s "$W/ids" ] || return 1
  xargs -P 8 -I{} bash -c 'one_log {}' < "$W/ids"
  cat "$W"/fig.* > "$W/logged"
  jq -nc --slurpfile jobs "$W/jobs" --slurpfile a "$W/attempts" --slurpfile r "$W/runlist" --slurpfile l "$W/logged" --argjson own "${GITHUB_RUN_ID:-0}" '
    # standard runners of public repositories (GitHub documentation, "GitHub-hosted runners"); a label that is not here has no core count, and the line is left out
    def cores: if . == "ubuntu-slim" then 1 elif test("^ubuntu-(latest|[0-9.]+)(-arm)?$") then 4 elif test("^windows-(latest|[0-9]+(-vs[0-9]+)?(-arm)?)$") then 4
      elif test("^macos-[0-9]+-intel$") then 4 elif test("^macos-(latest|[0-9]+)$") then 3 else null end;
    def system: (if test("arm$") then "ARM64" else "x86-64" end) as $a
      | if test("^ubuntu-") then "Linux " + $a elif test("^windows-") then "Windows " + $a elif test("^macos-.*intel$") then "macOS x86-64" elif test("^macos-") then "macOS ARM64" else null end;
    def total(f): if any(f; . == null) then null else [f] | add // 0 end;
    ($jobs | map(select(.conclusion == "success")) | map({s: ((.completed_at | fromdate) - (.started_at | fromdate)), l: (.labels[0] // "")})) as $g
    | def name: [.workflow_name, .name];
      ([$a[] | select(.conclusion == "success") | name] | unique) as $done
    | def red: .conclusion != null and (.conclusion | IN("success", "skipped", "neutral", "cancelled") | not);
      # a run that failed at the start, or that GitHub dropped while it waited, has no job at all
      [$r[] | . as $x | select(any($a[]; .run_id == $x.id) | not)] as $empty
    | [$a[] | select(red)] as $red | [$empty[] | select(red)] as $redrun
    | [$a[] | select(.conclusion == "cancelled")] as $off
    | {jobs: ($g | length), failed: (($red | length) + ($redrun | length)),
       # only a later success of the same job in the same workflow repairs a failure
       repaired: (([$red[] | . as $x | select(any($a[]; .conclusion == "success" and name == ($x | name) and (.completed_at // "") > ($x.completed_at // "~")))] | length)
         + ([$redrun[] | . as $x | select(any($r[]; .conclusion == "success" and .name == $x.name and .created_at > $x.created_at))] | length)),
       stopped: ((((([$off[] | select((.runner_name // "") != "") | name]) + ([$off[] | name] - $done)) | unique | length))
         + ([$empty[] | select(.conclusion == "cancelled") | . as $x | select(any($r[]; .conclusion == "success" and .name == $x.name) | not) | .name] | unique | length)),
       open: (([$jobs[] | select(.conclusion == null and .run_id != $own)] | length) + ([$empty[] | select(.conclusion == null and .id != $own)] | length)),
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
      empty ] as $lines
  # what did not go well. Both sides known: one sum. A side that could not be read is named, and what the other one knows is still said.
  | def failures(n; r): "\(n) time\(s(n)) a job failed; \(if r == n then "each of them passed when it was repeated" elif r == 0 then "none of them passed later" else "\(r) of them passed when repeated, \(n - r) did not" end)";
    def jobs(n): "\(n) job\(s(n))";
    def on(head; a; text): if a != null and a > 0 then "**\(head):** \(text)" else empty end;
  [ (if $lab.failed != null and $gh.failed != null then on("Failed jobs"; $lab.failed + $gh.failed; failures($lab.failed + $gh.failed; $lab.repaired + $gh.repaired))
     else on("Failed jobs on our own machines"; $lab.failed; failures($lab.failed; $lab.repaired)), on("Failed jobs on GitHub"; $gh.failed; failures($gh.failed; $gh.repaired)) end),
    (("stopped", "open") as $k | {stopped: "Not run, or stopped before the end", open: "Not finished when this was counted"}[$k] as $t
     | if $lab[$k] != null and $gh[$k] != null then on($t; $lab[$k] + $gh[$k]; jobs($lab[$k] + $gh[$k]))
       else on($t + ", on our own machines"; $lab[$k]; jobs($lab[$k])), on($t + ", on GitHub"; $gh[$k]; jobs($gh[$k])) end),
    ([(if any($lab.failed, $lab.stopped, $lab.open; . == null) then "our own machines" else empty end), (if any($gh.failed, $gh.stopped, $gh.open; . == null) then "GitHub" else empty end)] as $blind
     | if $blind == [] then empty else "**Failed, stopped or unfinished jobs on \($blind | join(" and on ")):** could not be counted" end) ] as $bad
  | if $lines == [] then empty else
      "## Tested before release", "", "Counted by a script from the job records of the released commit; the checks of the single changes before it are not included.", "", (($lines + $bad)[] | "- " + .),
      (if $gap != "" then "- **Not covered:** \($gap)" else empty end), (if $plan != "" then "", "[Test plan](\($plan))" else empty end) end'
