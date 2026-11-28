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

# edid-decode (MIT), from the pinned v4l-utils release. The source doubles as
# the most complete human-readable description of every block we emit.
echo "Fetching edid-decode (v4l-utils $V4L_UTILS_VERSION)"
src="$("$here/../scripts/fetch-v4l-utils.sh" "$vendor/.download")"
rm -rf "$vendor/edid-decode"
cp -r "$src/utils/edid-decode" "$vendor/edid-decode"
echo "v4l-utils-$V4L_UTILS_VERSION" > "$vendor/edid-decode/REF"

echo "Done. See reference-docs/README.md for the index."
