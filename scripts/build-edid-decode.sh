#!/usr/bin/env bash
# Build edid-decode from source at the ref pinned in pins.env.
#
#   scripts/build-edid-decode.sh [install-dir]
#
# Installs the binary to <install-dir>/edid-decode (default: .tools/bin).
# Needs git, meson, ninja and a C++17 compiler. There are no upstream
# release binaries and distro packages are years out of date.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=../pins.env
. "$root/pins.env"

bindir="${1:-$root/.tools/bin}"
src="$root/.tools/src/edid-decode"

if [ ! -d "$src/.git" ]; then
  git clone --quiet "$EDID_DECODE_REPO" "$src"
fi
git -C "$src" fetch --quiet origin "$EDID_DECODE_REF"
git -C "$src" checkout --quiet --detach FETCH_HEAD
sha="$(git -C "$src" rev-parse HEAD)"

# Upstream moved from a Makefile to meson; support both so old pins still build.
if [ -f "$src/meson.build" ]; then
  rm -rf "$src/build"
  meson setup --buildtype=release "$src/build" "$src" >/dev/null
  ninja -C "$src/build" >/dev/null
  bin="$(find "$src/build" -type f -name edid-decode -perm -u+x | head -n1)"
else
  make -C "$src" -j"$(nproc)" >/dev/null
  bin="$src/edid-decode"
fi
[ -x "$bin" ] || { echo "edid-decode binary not found after build" >&2; exit 1; }

mkdir -p "$bindir"
install -m 0755 "$bin" "$bindir/edid-decode"
echo "edid-decode $sha -> $bindir/edid-decode"
