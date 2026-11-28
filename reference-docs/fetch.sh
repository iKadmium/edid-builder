#!/usr/bin/env bash
# Fetch freely licensed reference sources into reference-docs/vendor/ (gitignored).
#
#   ./reference-docs/fetch.sh
#
# Pins live in pins.env at the repo root.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../pins.env
. "$here/../pins.env"
vendor="$here/vendor"
mkdir -p "$vendor"

# Linux kernel DRM EDID/DisplayID parsing (GPL-2.0). Individual files only.
kernel_files=(
  drivers/gpu/drm/drm_edid.c
  drivers/gpu/drm/drm_displayid.c
  drivers/gpu/drm/drm_displayid_internal.h
  include/drm/drm_edid.h
  include/drm/drm_connector.h
  drivers/gpu/drm/tests/drm_kunit_edid.h
  drivers/gpu/drm/tests/drm_connector_test.c
  Documentation/admin-guide/edid.rst
  drivers/gpu/drm/amd/display/amdgpu_dm/amdgpu_dm.c
)
echo "Fetching kernel files at $KERNEL_REF"
for f in "${kernel_files[@]}"; do
  dest="$vendor/linux/$f"
  mkdir -p "$(dirname "$dest")"
  curl -fsSL "https://raw.githubusercontent.com/torvalds/linux/$KERNEL_REF/$f" -o "$dest"
done
echo "$KERNEL_REF" > "$vendor/linux/REF"

# edid-decode (MIT). Full source: it doubles as the most complete
# human-readable description of every block we emit.
echo "Fetching edid-decode at $EDID_DECODE_REF"
# Shallow fetch of just the pinned commit: git.linuxtv.org tends to 502 on full clones.
if [ ! -d "$vendor/edid-decode/.git" ]; then
  git init --quiet "$vendor/edid-decode"
  git -C "$vendor/edid-decode" remote add origin "$EDID_DECODE_REPO"
fi
git -C "$vendor/edid-decode" fetch --quiet --depth 1 origin "$EDID_DECODE_REF"
git -C "$vendor/edid-decode" checkout --quiet --detach FETCH_HEAD
git -C "$vendor/edid-decode" rev-parse HEAD > "$vendor/edid-decode.REF"

echo "Done. See reference-docs/README.md for the index."
