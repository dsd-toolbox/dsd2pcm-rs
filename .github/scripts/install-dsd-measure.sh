#!/bin/bash
# Installs dsd-measure at the commit the release comparison pins (suites/dsd2pcm.toml) as ~/.local/bin/dsd-measure, with every
# package checked by its hash: the commit names its own files, its requirements.lock holds the hashes of NumPy, SciPy and the
# rest, and the build backend is pinned here. A changed or missing hash fails the install.
set -euo pipefail
commit=905a1551a7fd18b56f79c2f4bfb694d1543d094a   # v0.1.4
dir=${DSD_MEASURE_DIR:-$HOME/.local/share/dsd-measure}; bin=${DSD_MEASURE_BIN:-$HOME/.local/bin}
rm -rf "$dir"; mkdir -p "$dir" "$bin"
git init -q "$dir/src"
git -C "$dir/src" fetch -q --depth 1 https://github.com/dsd-toolbox/dsd-measure "$commit"
git -C "$dir/src" checkout -q --detach FETCH_HEAD
[ "$(git -C "$dir/src" rev-parse HEAD)" = "$commit" ] || { echo "$0: not the pinned commit" >&2; exit 1; }
python3 -m venv "$dir/venv"
pip() { "$dir/venv/bin/python" -m pip --disable-pip-version-check -q "$@"; }
cat > "$dir/build.txt" <<'PIN'
setuptools==80.9.0 --hash=sha256:062d34222ad13e0cc312a4c02d73f059e86a4acbfbdea8f8f76b28c99f306922
PIN
pip install --require-hashes --only-binary=:all: -r "$dir/build.txt"
pip install --require-hashes --only-binary=:all: -r "${DSD_MEASURE_LOCK:-$dir/src/requirements.lock}"
pip install --no-deps --no-build-isolation "$dir/src"
ln -sf "$dir/venv/bin/dsd-measure" "$bin/dsd-measure"
"$bin/dsd-measure" --version
