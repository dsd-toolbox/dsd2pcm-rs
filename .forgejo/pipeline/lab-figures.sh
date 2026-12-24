#!/bin/bash
# Counts the testing behind one commit from the Git server's own job records and prints ONE line of JSON (numbers and fixed words only, no job or host name). devsys#3206.
# The tag rule (pipeline.py) runs it just before a final release tag and puts the line into the tag's message; the release workflow on GitHub reads it there and adds
# GitHub's own figures (tested-before-release.sh). Only curl, jq and awk; nothing is estimated: what cannot be read is null, and the reader leaves that line out.
# Env: API (.../api/v1), TOKEN, REPO, SHA; SINCE = the previous release tag (optional: without it no review figures); PROM = address of the metrics server (optional: without it no processor time).
# Counted: jobs that ended green on this commit in the workflows of WORKFLOWS. Left out: jobs on the pipeline's own small seats (waiting, verdicts), skipped jobs. `open` = jobs of the
# same workflows that were red, cancelled or not finished at that moment.
#   seconds, longest  from the first to the last line of the job's log    tests, fuzz  from the logs (tests: cargo test, nextest, pytest; fuzz: libFuzzer), or the job's own line
#   `release-figure: tests=N` / `release-figure: fuzz_inputs=N`, which then counts instead    cpu_seconds, cpus  from the runner's record per job (ci_job_cpu_seconds)
#   changes, one, two, requests  merged pull requests since SINCE, those approved by at least one and by two or more of the team's reviewer accounts (never the author), and requests for changes that the same reviewer later approved
set -euo pipefail
WORKFLOWS='^(candidate-gate|nightly-|ci|arm64|rust-|deep-campaign)'
JQ_URL=https://github.com/jqlang/jq/releases/download/jq-1.7.1/jq-linux-amd64
JQ_SHA=5942c9b0934e510ee61eb3e30273f1b3fe2590df93933a93d7c58b81d19c8ff5
W=$(mktemp -d); trap 'rm -rf "${W:?}"' EXIT
if ! command -v jq >/dev/null; then   # the image of the tag job has none: the pinned static binary
  mkdir "$W/bin"; curl -fsSL -m 120 -o "$W/bin/jq" "$JQ_URL"
  echo "$JQ_SHA  $W/bin/jq" | sha256sum -c --quiet - >&2; chmod +x "$W/bin/jq"; PATH=$W/bin:$PATH
fi
(umask 077; printf 'header = "Authorization: token %s"\n' "$TOKEN" > "$W/auth")   # not on the command line
get() { curl -fsS -m 60 -K "$W/auth" "$API/repos/$REPO/$1"; }
pages() { # PATH-WITH-QUERY KEY: every item of a list as one line of JSON; KEY = the field that holds the list, or "" when the answer is the list
  local n=1
  while [ "$n" -le 40 ]; do
    get "$1&limit=50&page=$n" > "$W/page" || return 1
    jq -c --arg k "$2" 'if $k == "" then . else .[$k] end | .[]?' "$W/page" > "$W/items" || return 1
    cat "$W/items"
    [ "$(wc -l < "$W/items")" -eq 50 ] || return 0
    n=$((n + 1))
  done
  return 1   # more than 2000 items: not read to the end, so not counted
}

# --- jobs
pages "actions/runs?head_sha=$SHA" workflow_runs | jq -r --arg s "$SHA" --arg w "$WORKFLOWS" 'select(.commit_sha == $s and (.workflow_id | test($w))) | .id' | sort -u > "$W/runs"
while read -r id; do get "actions/runs/$id/jobs" | jq -c '(if type == "object" then .jobs else . end)[]'; done < "$W/runs" > "$W/all"
jq -c 'select(.status != "skipped" and ((.runs_on[0] // "") | startswith("pipeline-") | not))' "$W/all" > "$W/jobs"
jq -c 'select(.status == "success")' "$W/jobs" > "$W/green"
[ -s "$W/green" ] || { echo "lab-figures: no green job on $SHA" >&2; exit 1; }

count() { # LOGFILE KIND: the marker's sum when the job wrote one, else what the test or fuzz program printed
  local esc; esc=$(printf '\033')
  sed "s/${esc}\[[0-9;]*m//g" "$1" | awk -v kind="$2" '
    match($0, "release-figure: " (kind == "tests" ? "tests" : "fuzz_inputs") "=[0-9]+") { s = substr($0, RSTART, RLENGTH); sub(/.*=/, "", s); own += s; found = 1 }
    kind == "tests" && match($0, /test result: ok\. [0-9]+ passed/) { split(substr($0, RSTART, RLENGTH), a, " "); n += a[4] }
    kind == "tests" && match($0, /tests? run: [0-9]+ passed/) { m = split(substr($0, RSTART, RLENGTH), a, " "); n += a[m - 1] }
    kind == "tests" && match($0, /=+ .*[0-9]+ passed.* in [0-9.]+s/) { s = $0; sub(/ passed.*/, "", s); sub(/.*[^0-9]/, "", s); n += s }
    kind == "fuzz" && match($0, /Done [0-9]+ runs in [0-9]+ second/) { split(substr($0, RSTART, RLENGTH), a, " "); n += a[2] }
    END { printf "%d\n", found ? own : n }'
}
: > "$W/logged"
while IFS=$'\t' read -r id task; do
  if get "actions/jobs/$id/logs" > "$W/log" && [ -s "$W/log" ]; then
    first=$(grep -aoE -m1 '^[0-9]{4}-[0-9-]+T[0-9:]+' "$W/log" || true); last=$(grep -aoE '^[0-9]{4}-[0-9-]+T[0-9:]+' "$W/log" | tail -1 || true)
    jq -nc --arg f "$first" --arg l "$last" --arg t "$task" --argjson tests "$(count "$W/log" tests)" --argjson fuzz "$(count "$W/log" fuzz)" \
      '{task: $t, s: (try (($l + "Z" | fromdate) - ($f + "Z" | fromdate)) catch null), tests: $tests, fuzz: $fuzz}' >> "$W/logged"
  else echo '{"task":null,"s":null,"tests":null,"fuzz":null}' >> "$W/logged"; fi
done < <(jq -r '[.id, .task_id] | @tsv' "$W/green")

# --- processor time: a record for every job of a minute or more, else null
echo null > "$W/cpu"
if [ -n "${PROM:-}" ]; then
  tasks=$(jq -r '.task // empty' "$W/logged" | paste -sd'|')
  # no token goes to the metrics server
  if curl -fsS -m 30 --get --data-urlencode "query=last_over_time(ci_job_cpu_seconds{task=~\"$tasks\"}[14d])" "$PROM/api/v1/query" > "$W/prom"; then
    jq -c --slurpfile l "$W/logged" 'if .status != "success" then null else [.data.result[] | {task: .metric.task, cpu: .metric.cpu, v: (.value[1] | tonumber)}] as $r
      | if $l | all(. as $j | $j.s != null and ($j.s < 60 or any($r[]; .task == $j.task)))
        then {seconds: ($r | map(.v) | add // 0 | round), cpus: ($r | map(.cpu) | unique)} else null end end' "$W/prom" > "$W/cpu" || echo null > "$W/cpu"
  fi
fi

# --- reviews of the changes since the previous release
reviews() {
  local n since ok=0 changes=0 one=0 two=0 a requests=0 row
  get "compare/$SINCE...$SHA" > "$W/cmp" || return 1
  jq -e '.total_commits == (.commits | length)' "$W/cmp" >/dev/null || return 1
  since=$(get "git/commits/$SINCE" | jq -r '.commit.committer.date | sub("\\.[0-9]+"; "")') || return 1
  jq -c '[.commits[].sha]' "$W/cmp" > "$W/shas"
  for n in $(seq 1 40); do   # newest activity first: a change merged after the previous release was touched after it
    get "pulls?state=closed&sort=recentupdate&limit=50&page=$n" > "$W/pulls" || return 1
    jq -r --slurpfile s "$W/shas" '.[] | select(.merged and (.merge_commit_sha as $m | $s[0] | index($m))) | [.number, .user.login] | @tsv' "$W/pulls" >> "$W/merged"
    if jq -e --arg d "$since" 'def t: sub("Z$"; "+00:00") | capture("^(?<d>.{19})(?<s>[+-])(?<h>..):(?<m>..)$") | (.d + "Z" | fromdate) - ((.s + "1" | tonumber) * ((.h | tonumber) * 3600 + (.m | tonumber) * 60));
      length < 50 or (.[-1].updated_at | t) < ($d | t)' "$W/pulls" >/dev/null; then ok=1; break; fi
  done
  [ "$ok" = 1 ] || return 1
  while IFS=$'\t' read -r n author; do
    pages "pulls/$n/reviews?x=1" "" > "$W/rv" || return 1
    row=$(jq -sr --arg a "$author" 'map(select(.user.login != $a and (.user.login | startswith("reviewer")))) as $r
      | [([$r[] | select(.state == "APPROVED" and (.dismissed | not)) | .user.login] | unique | length),
         ([range($r | length) as $i | select($r[$i].state == "REQUEST_CHANGES" and any($r[$i + 1:][]; .state == "APPROVED" and .user.login == $r[$i].user.login))] | length)] | @tsv' "$W/rv") || return 1
    a=${row%%$'\t'*}; changes=$((changes + 1)); one=$((one + (a >= 1))); two=$((two + (a >= 2))); requests=$((requests + ${row##*$'\t'}))
  done < <(sort -u "$W/merged")
  jq -nc --arg s "$SINCE" --argjson c "$changes" --argjson o "$one" --argjson t "$two" --argjson q "$requests" '{since: $s, changes: $c, one: $o, two: $t, requests: $q}'
}
rv=null
if [ -n "${SINCE:-}" ]; then rv=$(reviews) || rv=null; fi

jq -nc --slurpfile jobs "$W/jobs" --slurpfile l "$W/logged" --slurpfile cpu "$W/cpu" --argjson rv "$rv" '
  def total(f): if any($l[]; f == null) then null else $l | map(f) | add end;
  def system: if test("^lab-arm64") then "Linux ARM64" elif test("^lab-windows") then "Windows x86-64" elif test("^lab-macos") then "macOS ARM64" elif test("^(lab-|fuse$)") then "Linux x86-64" else null end;
  ($jobs | map(select(.status == "success"))) as $g | ($g | map(.runs_on[0] // "" | system) | unique) as $sys
  | {v: 1, jobs: ($g | length), open: (($jobs | length) - ($g | length)), seconds: total(.s), longest: (if total(.s) == null then null else $l | map(.s) | max end), tests: total(.tests), fuzz: total(.fuzz),
     cpu_seconds: $cpu[0].seconds, cpus: $cpu[0].cpus, systems: (if any($sys[]; . == null) then null else $sys end), reviews: $rv}'
