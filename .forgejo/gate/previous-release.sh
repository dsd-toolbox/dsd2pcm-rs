#!/bin/bash
# Prints the previous release tag: PREVIOUS if set, else the highest final tag on GitHub below this
# version, or this version's own tag if that is the highest (a trunk that has not bumped yet).
set -euo pipefail
if [ -n "${PREVIOUS:-}" ]; then echo "$PREVIOUS"; exit 0; fi
ver=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | sed -n 1p)
tags=$(git ls-remote --tags --refs https://github.com/dsd-toolbox/dsd2pcm-rs | sed 's|.*refs/tags/||' | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' || true)
below=$( (echo "$tags"; echo "v$ver") | sort -Vu | grep -B1 -x "v$ver" | head -n1)
[ "$below" = "v$ver" ] && below=$(echo "$tags" | sort -V | tail -n1)
echo "$below"
