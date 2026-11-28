#!/usr/bin/env bash
# Build edid-decode from the v4l-utils release pinned in pins.env.
#
#   scripts/build-edid-decode.sh [install-dir]
#
# Installs the binary to <install-dir>/edid-decode (default: .tools/bin).
# Needs curl, meson, ninja and a C/C++ compiler. There are no upstream
# release binaries and distro packages are often years out of date.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
bindir="${1:-$root/.tools/bin}"

src="$("$root/scripts/fetch-v4l-utils.sh" "$root/.tools/src")"
build="$src/build"

# Only edid-decode is needed: turn off every optional v4l-utils component.
meson setup "$build" "$src" \
  --buildtype=release \
  -Dbpf=disabled -Dgconv=disabled -Djpeg=disabled -Dlibdvbv5=disabled \
  -Dqv4l2=disabled -Dqvidcap=disabled -Dv4l2-tracer=disabled \
  -Ddoxygen-doc=disabled >/dev/null
ninja -C "$build" utils/edid-decode/edid-decode >/dev/null

mkdir -p "$bindir"
install -m 0755 "$build/utils/edid-decode/edid-decode" "$bindir/edid-decode"
"$bindir/edid-decode" --version
echo "installed: $bindir/edid-decode"
