#!/bin/bash
# Fails if tracked files, commit identities or commit messages carry private details:
#
#     .github/scripts/check-private-names.sh
#
# - Patterns: names in the home.arpa special-use domain, private (RFC 1918) IPv4 addresses,
#   and the extended regular expression in $PRIVATE_NAMES (a repository secret, kept
#   outside the repository; when it is empty or unset the built-in patterns still run).
#   Matching ignores case. A $PRIVATE_NAMES that matches the empty string (a stray `|`,
#   only spaces) or is not a valid regex is refused: it would match every line, or nothing.
# - Tracked files: every file in the index (`git grep`), except this script and its test,
#   which spell the patterns out. Binary files are skipped.
# - Commit identities: author and committer name and e-mail address of every commit from
#   $BASE_SHA (exclusive) to HEAD, or of the whole history without it. CI passes the commits a
#   change adds (pull request base, or the pushed range on main). The lab's own e-mail
#   domain and fixed accounts (lab_identities below) are not private details and are removed from
#   the log before matching (the local part of a noreply address is kept);
#   names and every other address are still checked.
# - No-reply addresses: with REQUIRE_NOREPLY=1 (the lab's CI, on pull requests; needs a
#   BASE_SHA) the author and committer address of each of these commits must be a no-reply one
#   (noreply@..., or a domain with a label "noreply"; in the lab's own domain only
#   <name>-agent@) or the pipeline account. The publish
#   mirror refuses any other, and after the merge no later commit can take it back. GitHub's CI
#   leaves it unset: a contributor may use any address there. Prints the commit, not the address.
# - Commit messages: the subject and body of every commit from $BASE_SHA (exclusive) to HEAD,
#   against the same patterns. Only with a BASE_SHA: the old history keeps the messages it
#   has, and the publish mirror refuses a message that names a private host (a merge commit
#   made by `git pull` does: "Merge branch 'x' of ssh://<host>/...").
# Exit status: 0 clean, 1 private details found, 2 the check itself failed (a bad regex, a
# git error). An error never passes. Tests: check-private-names-test.sh.
# Adapted from the same check in sacdfs, which skips private addresses in files; here they
# are checked in files too (none is needed in this repository's docs or tests).
set -euo pipefail

fail() {
    echo "::error::the private-names check itself failed: $*"
    exit 2
}

cd "$(git rev-parse --show-toplevel)" || fail "not in a git work tree"
patterns='\.home\.arpa\b'
patterns+='|\b192\.168\.[0-9]{1,3}\.[0-9]{1,3}\b'
patterns+='|\b10\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\b'
patterns+='|\b172\.(1[6-9]|2[0-9]|3[01])\.[0-9]{1,3}\.[0-9]{1,3}\b'
builtin=$patterns
if [[ -n "${PRIVATE_NAMES:-}" ]]; then
    [[ -n "${PRIVATE_NAMES//[[:space:]]/}" ]] || fail "PRIVATE_NAMES is only white space"
    # grep: 0 = the regex matches an empty line, 1 = it does not, 2 = it is invalid.
    rc=0
    printf '\n' | grep -qiE -e "$PRIVATE_NAMES" 2> /dev/null || rc=$?
    case $rc in
        0) fail "PRIVATE_NAMES matches the empty string (a stray '|' or only spaces?)" ;;
        1) patterns+="|$PRIVATE_NAMES" ;;
        *) fail "PRIVATE_NAMES is not a valid extended regular expression" ;;
    esac
fi
status=0

# git grep: 0 = a match, 1 = none, anything else = an error.
# PRIVATE_NAMES_SKIP_DIRS (space separated, e.g. ".forgejo/"): folders the PRIVATE_NAMES list is
# not applied to; the built-in patterns always are. Only the public repository's CI sets it: the
# pipeline files it publishes name container paths and the other products, which that repository's
# longer list forbids elsewhere. The lab's own CI leaves it unset, so a line the publish mirror
# would refuse is caught before the merge.
rc=0
git grep -nIiE -e "$builtin" -- . \
    ':(exclude).github/scripts/check-private-names.sh' \
    ':(exclude).github/scripts/check-private-names-test.sh' || rc=$?
case $rc in
    0) echo "::error::private details in tracked files (matches above)"; status=1 ;;
    1) ;;
    *) fail "git grep exited with $rc" ;;
esac
if [[ -n "${PRIVATE_NAMES:-}" ]]; then
    rc=0
    skip=()
    for d in ${PRIVATE_NAMES_SKIP_DIRS:-}; do skip+=(":(exclude)$d"); done
    git grep -nIiE -e "$PRIVATE_NAMES" -- . "${skip[@]}" \
        ':(exclude).github/scripts/check-private-names.sh' \
        ':(exclude).github/scripts/check-private-names-test.sh' || rc=$?
    case $rc in
        0) echo "::error::private names in tracked files (matches above)"; status=1 ;;
        1) ;;
        *) fail "git grep exited with $rc" ;;
    esac
fi

# Known lab commit addresses: the agents' noreply domain, the operator and pipeline accounts.
# Only the lab domain is removed; the local part of a noreply address stays visible to the scan.
lab_identities='s/@noreply\.home\.arpa>/@lab>/g; s/<(labops|pipeline)@home\.arpa>/<lab>/g'

range=HEAD
if [[ -n "${BASE_SHA:-}" && "$BASE_SHA" != 0000000000000000000000000000000000000000 ]]; then
    git cat-file -e "$BASE_SHA^{commit}" 2> /dev/null || fail "BASE_SHA is not in the clone"
    range="$BASE_SHA..HEAD"
fi
if git rev-parse --verify -q HEAD > /dev/null; then
    log=$(git log --format='%h %an <%ae> %cn <%ce>' "$range") || fail "git log exited with $?"
    log=$(printf '%s\n' "$log" | sed -E "$lab_identities") || fail "sed exited with $?"
    rc=0
    hits=$(printf '%s\n' "$log" | grep -iE -e "$patterns") || rc=$?
    case $rc in
        0) printf '%s\n' "$hits"; echo "::error::private details in commit identities (matches above)"; status=1 ;;
        1) ;;
        *) fail "grep exited with $rc" ;;
    esac
fi

case ${REQUIRE_NOREPLY:-} in
    '' | 0) ;;
    1)
        [[ $range != HEAD ]] || fail "REQUIRE_NOREPLY needs a BASE_SHA: the old history keeps its addresses"
        log=$(git log --format='%h author %ae%n%h committer %ce' "$range") || fail "git log exited with $?"
        hits=$(printf '%s\n' "$log" | awk '
            NF == 0 { next }
            { a = tolower($0); sub(/^[^ ]+ [^ ]+ /, "", a) }
            a ~ /@noreply\.home\.arpa$/ && a !~ /^[a-z0-9][a-z0-9-]*-agent@/ { print $1, $2; next }
            a !~ /^(noreply@[a-z0-9.-]+|[^@ ]+@([a-z0-9-]+\.)*noreply\.[a-z0-9.-]+|pipeline@home\.arpa)$/ { print $1, $2 }
        ') || fail "awk exited with $?"
        if [[ -n "$hits" ]]; then
            printf '%s\n' "$hits"
            echo "::error::the commits above have an author or committer address that is not a no-reply one; the publish mirror would refuse main. Set user.email to a no-reply address and make these commits again on a new branch"
            status=1
        fi
        ;;
    *) fail "REQUIRE_NOREPLY must be 1, 0 or empty" ;;
esac

if [[ $range != HEAD ]] && git rev-parse --verify -q HEAD > /dev/null; then
    msgs=$(git log --format='%h %B' "$range") || fail "git log exited with $?"
    rc=0
    hits=$(printf '%s\n' "$msgs" | grep -iE -e "$patterns") || rc=$?
    case $rc in
        0) printf '%s\n' "$hits"; echo "::error::private details in commit messages (matches above; a merge made by git pull names the host: use git merge origin/<branch>)"; status=1 ;;
        1) ;;
        *) fail "grep exited with $rc" ;;
    esac
fi

if [[ $status -eq 0 ]]; then
    echo "no private details in $(git ls-files | wc -l) tracked files or the commits of $range"
fi
exit "$status"
