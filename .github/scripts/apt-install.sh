#!/bin/bash
# apt-install.sh PACKAGE...: installs Ubuntu packages on a GitHub runner, and does not wait
# for a slow package server until the job runs into its time limit. The runner's list of
# servers (/etc/apt/apt-mirrors.txt) starts with a mirror near it, and apt goes to the next
# one only when a server fails, not when it is slow. On 2026-12-24 that mirror delivered
# 20 kB/s, and the 32-bit release build spent its 45 minutes on the download.
#
# The index and the packages get APT_LIMIT seconds each (default 300). After that the first
# server is taken off the list, once, and apt continues; what is already downloaded stays.
# The second download has the same limit: then the script fails and says why. The packages
# are checked by apt as always, whichever server they come from.
set -euo pipefail
(($#)) || { echo "usage: apt-install.sh PACKAGE..." >&2; exit 2; }
limit=${APT_LIMIT:-300}
list=${APT_MIRRORS:-/etc/apt/apt-mirrors.txt}
sudo=sudo
[[ $(id -u) != 0 ]] || sudo=

fetch() {
    $sudo timeout "$limit" apt-get update -q &&
        $sudo timeout "$limit" apt-get install -y -q --no-install-recommends --download-only "$@"
}

rc=0
fetch "$@" || rc=$?
if ((rc)); then
    # 124: timeout ended apt. Anything else is a real error and stays one.
    ((rc == 124)) || { echo "::error::apt-get failed (exit $rc)"; exit "$rc"; }
    if [[ ! -f "$list" ]] || (($(grep -c '^[^#]' "$list") < 2)); then
        echo "::error::the package server is too slow (over $limit s), and there is no second one in $list"; exit 1
    fi
    first=$(grep -m1 '^[^#]' "$list")
    echo "::warning::the package server ${first%%[[:space:]]*} is too slow (over $limit s); continuing without it"
    $sudo sed -i '0,/^[^#]/{/^[^#]/d}' "$list"
    fetch "$@" || { echo "::error::the other package servers failed or are too slow, too"; exit 1; }
fi
$sudo apt-get install -y -q --no-install-recommends "$@"
