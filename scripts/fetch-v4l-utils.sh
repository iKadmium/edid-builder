#!/usr/bin/env bash
# Download and unpack the v4l-utils release pinned in pins.env.
#
#   scripts/fetch-v4l-utils.sh <dest-dir>
#
# Prints the unpacked source directory on stdout. Verifies the tarball
# against V4L_UTILS_SHA256 when it is set.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=../pins.env
. "$root/pins.env"

dest="${1:?usage: fetch-v4l-utils.sh <dest-dir>}"
name="v4l-utils-$V4L_UTILS_VERSION"
url="https://linuxtv.org/downloads/v4l-utils/$name.tar.xz"
tarball="$dest/$name.tar.xz"
mkdir -p "$dest"

if [ ! -f "$tarball" ]; then
  ok=
  for n in 1 2 3 4; do
    if curl -fsSL --retry 2 "$url" -o "$tarball.part"; then ok=1; break; fi
    echo "download attempt $n failed: $url" >&2
    sleep $((n * 5))
  done
  [ -n "$ok" ] || { echo "could not download $url" >&2; exit 1; }
  mv "$tarball.part" "$tarball"
fi

actual="$(sha256sum "$tarball" | cut -d' ' -f1)"
if [ -n "${V4L_UTILS_SHA256:-}" ]; then
  if [ "$actual" != "$V4L_UTILS_SHA256" ]; then
    echo "sha256 mismatch for $name.tar.xz: expected $V4L_UTILS_SHA256, got $actual" >&2
    rm -f "$tarball"
    exit 1
  fi
else
  echo "warning: V4L_UTILS_SHA256 not pinned; $name.tar.xz sha256 is $actual" >&2
fi

rm -rf "${dest:?}/$name"
tar -xJf "$tarball" -C "$dest"
echo "$dest/$name"
