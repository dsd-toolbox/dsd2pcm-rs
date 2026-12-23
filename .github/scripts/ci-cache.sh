#!/usr/bin/env bash
# Build cache for CI jobs: `ci-cache.sh enable` turns on sccache when the job image has it (some CI runners mount
# a per-host sccache directory and set SCCACHE_DIR; sccache keys every entry on the compiler, its flags and the
# inputs, so a change of Cargo.lock, toolchain or image misses by itself and nothing stale can be served);
# `ci-cache.sh stats` prints hits and misses. Without sccache the job builds cold, as before: nothing is skipped.
set -u
case "${1:-}" in
  enable)
    if command -v sccache >/dev/null 2>&1; then
      echo "RUSTC_WRAPPER=$(command -v sccache)" >> "${GITHUB_ENV:?}"
      echo "sccache on (dir ${SCCACHE_DIR:-default})"
    else
      echo "sccache is not in this image: cold build"
    fi ;;
  stats)
    command -v sccache >/dev/null 2>&1 && sccache --show-stats || echo "no sccache stats" ;;
  *) echo "usage: ci-cache.sh enable|stats" >&2; exit 2 ;;
esac
