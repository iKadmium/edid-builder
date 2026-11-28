# DisplayID 2.0 extension

Implemented in `crates/edid-core/src/displayid.rs`; placement in `layout.rs`.
Sources: VESA DisplayID 2.0 §2 (section structure), §4.1 (Display
Parameters), §4.4 (Type VII timing). edid-decode checks: v4l-utils
`utils/edid-decode/parse-displayid-block.cpp` (`parse_displayid_block`,
`displayid_block`, `parse_displayid_type_1_7_timing`,
`parse_displayid_parameters_v2`, `check_displayid_blocks`) and
`edid-decode.cpp` (`print_native_res`). Linux: `drivers/gpu/drm/drm_displayid.c`,
`drm_mode_displayid_detailed` in `drm_edid.c`.

## When

A mode goes to DisplayID when it doesn't fit an 18-byte DTD: pixel clock
above 655.35 MHz, or more than 4095 active pixels/lines. With CVT-RB2 that
covers e.g. 1440p165 (679 MHz), 4K120 (1076 MHz), 5120×1440, 8K. DisplayID
keeps the **exact** CVT clock (1 kHz units), not the 10 kHz DTD rounding.

DisplayID blocks come **after** all CTA blocks: HDMI requires block 1 to be
CTA-861. Any second extension means the HF-EEODB (`layout.md`).

## Block layout

```
70                       EDID extension tag (DisplayID)
20 <len> <type> <ext>    section: version 2.0, payload bytes (≤ 121),
                         product type, extension section count
<data blocks>            base section: Display Parameters, then Type VII
<section checksum>       sum of bytes 1 .. 5+len ≡ 0
00 ... 00 <EDID checksum>
```

- **Base section** (first DisplayID block): product type 0x02 (generic
  display), extension count = number of further DisplayID blocks, Display
  Parameters (32 bytes) + up to **4** Type VII timings.
- **Extension sections**: product type 0, count 0, same version, up to **5**
  Type VII timings.
- **Type VII** (tag 0x22, block revision 0): 20 bytes, every field stored
  minus one; byte 3 bit 7 = preferred (revision 0/1 only), bits 3–0 aspect
  code (1:1 … 256:135, else 8 "undefined").
- **Display Parameters** (tag 0x21, revision 0, 29 bytes): image size in 0.1 mm
  (= the base block's display size), native pixel format (= base DTD 1),
  no speakers, sRGB primaries + D65 (12-bit), luminance unset (until HDR, #7),
  gamma 2.2.

## edid-decode rules that shaped this

- The first DisplayID block is the "base" section even inside an EDID, so it needs
  a non-zero **product type**. A display product type requires a **Display
  Parameters** block and a Type VII block.
- **At least one preferred DisplayID timing** is required, whenever DisplayID is
  present.
- **Native resolution must agree** between the base block's preferred DTD,
  the CTA native DTD and Display Parameters' native pixel format.
- Display Parameters' **image size within 10 mm** of the base block's.
- Extension sections: product type 0, extension count 0, same version.
- Base block **range limits cover DisplayID timings too**, and the HDMI TMDS
  check counts them (FRL disables it above 600 MHz).

## Decisions

- **Native mode and the preferred timing.** EDID 1.3 needs base DTD 1 to be the
  preferred, native-resolution timing, and DisplayID needs its own preferred one.
  - Native fits a DTD: it is DTD 1 *and* is repeated as DisplayID's preferred
    timing. The kernel merges identical modes, so it stays the single preferred mode.
  - Native doesn't fit (4K120): DTD 1 is a **fallback** at native resolution,
    60 Hz (halved until it fits: 8K60 → 3840×2160@60; 120/240/30 Hz for
    clocks under 10 MHz), and the native mode is DisplayID's preferred timing.
    That's how real high-refresh monitors do it. Linux sorts preferred modes by
    area, then refresh, so the native mode wins. If the user listed the fallback
    themselves, their entry is used instead of adding a copy.
- **Limits EDID can't express:** the range limits must cover every timing and
  max out at 510 kHz / 510 Hz (EDID 1.3, with edid-decode reading 255 as up to
  510). Modes above that (4K240 ≈ 583 kHz, 1080p480) are rejected by mode
  (`FitError::HorizontalRate` / `VerticalRate`).
- DisplayID 2.0, not 2.1. Bump when the Adaptive-Sync block (#8) needs it.

## Known oddities

- Display Parameters luminance is left at 0 until HDR (#7). edid-decode decodes a
  zero half-float there as "0.000031 cd/m^2". It's harmless for SDR, and #7 must
  write real values.

## Unverified

- Windows' handling of DisplayID 2.0 inside an HDMI (1.3 + EEODB) EDID.
- Whether the duplicate native timing is merged cleanly everywhere.
