# Reference docs

These are the sources behind every byte the generator writes. When code cites
a spec section (`// CTA-861-J §7.5.13`), the document is listed here.

**Policy: nothing third-party is committed.** Most of these specs are
copyrighted and gated behind registration or payment, so we can't
redistribute them. Instead:

| Folder | Contents | In git? |
| --- | --- | --- |
| `specs/` | Spec PDFs you download yourself (filenames below) | No (gitignored) |
| `vendor/` | Freely licensed source code, fetched by `./fetch.sh` | No (gitignored) |
| `notes/` | **Our own** write-ups: byte layouts, decisions, gotchas, with section citations | Yes |

Run `./reference-docs/fetch.sh` once after cloning. Put PDFs in `specs/`
using the suggested filenames so citations and agents can find them.

## Specifications

Availability is as of 2026-11. Verify before relying on it and update this table.

| Spec | Version | Suggested filename | Used for | Availability |
| --- | --- | --- | --- | --- |
| VESA E-EDID | Release A Rev 2 (EDID 1.4) | `vesa-e-edid-1.4.pdf` | Base block | VESA site; historically a free public download |
| VESA DisplayID | 2.1a | `vesa-displayid-2.1a.pdf` | DisplayID extension, Type VII/IX timings, Adaptive-Sync block | Free download from VESA |
| VESA CVT | 2.0 (or 1.2) | `vesa-cvt-2.0.pdf` | CVT-RB2 timing formula | VESA; may need membership. `edid-decode --cvt` is the oracle either way |
| VESA DMT | 1.13 | `vesa-dmt-1.13.pdf` | Cross-checking legacy timings | VESA, free |
| CTA-861 | J (Oct 2025), supersedes I + 861.7 | `cta-861-j.pdf` | CTA extension, VIC table, HDR static metadata, colorimetry | CTA website, may be free with account or paid |
| HDMI | 2.1b | n/a | HDMI VSDB, HF-VSDB (VRRmin/max, max TMDS) | Adopters only, so we rely on the CTA, kernel and edid-decode sources |
| AMD FreeSync VSDB | n/a | n/a | FreeSync range over HDMI | No public spec. See `amdgpu_dm.c` and edid-decode |

## Source code references (`vendor/`, via `fetch.sh`)

| Source | License | Pin | Why |
| --- | --- | --- | --- |
| Linux `drivers/gpu/drm/drm_edid.c`, `drm_displayid.c`, `drm_displayid_internal.h`, `include/drm/drm_edid.h` | GPL-2.0 | `pins.env` | How the kernel actually parses what we emit; the KUnit harness target |
| Linux `drivers/gpu/drm/tests/drm_kunit_edid.h`, `drm_connector_test.c` | GPL-2.0 | `pins.env` | Existing KUnit EDID test patterns |
| Linux `amdgpu_dm.c` | MIT | `pins.env` | AMD VSDB / FreeSync range parsing |
| Linux `Documentation/admin-guide/edid.rst` | GPL-2.0 | `pins.env` | `drm.edid_firmware` usage, for the install docs |
| edid-decode (`utils/edid-decode` from the v4l-utils release) | MIT | `pins.env` | Most complete readable description of every block; the conformance oracle |

`vendor/` is reference-only. Never copy code from it into `crates/`.
Re-implement from the spec and cite the spec.

## Notes

`notes/` is where our own understanding lives, one file per topic
(`base-block.md`, `cta-861.md`, `displayid.md`, `cvt-rb2.md`, `hdr.md`,
`vrr.md`). Each implementation issue should add or update the matching note.
