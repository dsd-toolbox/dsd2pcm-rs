#!/bin/sh
# Rust for an ARM job that runs in a stock container (.forgejo/workflows): rustup-init pinned to one version and
# checked against its SHA-256, then TOOLCHAIN. Run as root after the checkout, with curl and a C compiler installed.
#   sh .forgejo/scripts/arm-setup.sh TOOLCHAIN [TARGET...]
# The lab's ARM runner is rootless: root here is the runner's own unprivileged user on the host.
set -eu
toolchain=${1:?usage: arm-setup.sh TOOLCHAIN [TARGET...]}
shift
[ "$(uname -m)" = aarch64 ] || { echo "arm-setup.sh: this is $(uname -m), not aarch64" >&2; exit 1; }
v=1.29.3
case "$(. /etc/os-release && echo "$ID")" in
  alpine) host=aarch64-unknown-linux-musl; sum=956deacdc27ab82ae7ac821d5d3e9e95e4795d476d17efe99743bb8531ca1031 ;;
  *) host=aarch64-unknown-linux-gnu; sum=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282 ;;
esac
git config --system --add safe.directory '*'
# The UBI arm64 image ships /root without write permission.
chmod u+w "$HOME"
dir=$(mktemp -d)
curl -sSfL --proto =https --tlsv1.2 -o "$dir/rustup-init" "https://static.rust-lang.org/rustup/archive/$v/$host/rustup-init"
echo "$sum  $dir/rustup-init" | sha256sum -c
chmod 0755 "$dir/rustup-init"
"$dir/rustup-init" -y --no-modify-path --profile minimal --default-toolchain "$toolchain"
rm -rf "$dir"
for t in "$@"; do "$HOME/.cargo/bin/rustup" target add "$t"; done
echo "$HOME/.cargo/bin" >> "$GITHUB_PATH"
"$HOME/.cargo/bin/rustc" -vV
