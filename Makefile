# `make check` runs what a change must pass before it is pushed (.github/scripts/check.sh).
# CI's lint job runs the same command. Heavier checks are CI jobs only (docs/testing.md).
.PHONY: check
check:
	@.github/scripts/check.sh
