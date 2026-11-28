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

# git.linuxtv.org intermittently answers large pack requests with HTTP 502,
# so fetch only the pinned commit (shallow), retry with backoff, and fall
# back to a cgit snapshot tarball.
retry() {
  local n
  for n in 1 2 3 4; do
    "$@" && return 0
    echo "attempt $n failed: $*" >&2
    sleep $((n * 5))
  done
  return 1
}

fetch_git() {
  rm -rf "$src"
  git init --quiet "$src"
  git -C "$src" remote add origin "$EDID_DECODE_REPO"
  retry git -C "$src" fetch --quiet --depth 1 origin "$EDID_DECODE_REF" &&
    git -C "$src" checkout --quiet --detach FETCH_HEAD
}

fetch_snapshot() {
  local url="${EDID_DECODE_REPO%.git}.git/snapshot/edid-decode-$EDID_DECODE_REF.tar.gz"
  local tmp
  tmp="$(mktemp -d)"
  retry curl -fsSL "$url" -o "$tmp/src.tar.gz" || return 1
  rm -rf "$src"
  mkdir -p "$src"
  tar -xzf "$tmp/src.tar.gz" -C "$src" --strip-components=1
  rm -rf "$tmp"
}

if fetch_git; then
  sha="$(git -C "$src" rev-parse HEAD)"
else
  echo "git fetch failed; trying snapshot tarball" >&2
  fetch_snapshot || { echo "could not fetch edid-decode $EDID_DECODE_REF" >&2; exit 1; }
  sha="$EDID_DECODE_REF (snapshot)"
fi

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
