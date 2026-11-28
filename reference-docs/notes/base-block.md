# EDID base block (1.3 for HDMI, 1.4 supported)

> Since #4 every EDID is **1.3**, because HDMI requires it (see `cta-861.md`).
> The 1.4 layout below remains in the encoder (`Revision::V1_4`) for a
> future DisplayPort variant. The 1.3 differences are listed in `cta-861.md`.

Implemented in `crates/edid-core/src/base.rs` (block, range limits, name) and
`src/dtd.rs` (18-byte Detailed Timing Descriptors). Source: VESA E-EDID
Release A Rev 2 (EDID 1.4) §3. edid-decode's checks are in v4l-utils
`utils/edid-decode/parse-base-block.cpp` and `edid-decode.cpp`
(`print_timings`).

## Layout we emit

| Bytes | Value |
| --- | --- |
| 0–7 | header `00 FF FF FF FF FF FF 00` |
| 8–9 | manufacturer `LNX` (0x31D8) |
| 10–11 | product code 0x0001 |
| 12–15 | serial 0 (unused) |
| 16–17 | week 0 (unspecified), year 2026 |
| 18–19 | version 1.4 |
| 20 | digital, 8 bpc (10 bpc with HDR, #7), interface undefined |
| 21–22 | display size in cm (see below) |
| 23 | gamma 2.2 (120) |
| 24 | RGB 4:4:4, sRGB default (0x04), preferred = native (0x02), continuous frequency (0x01, VRR only) |
| 25–34 | sRGB chromaticity, the exact bytes edid-decode compares |
| 35–37 | established timings: none |
| 38–53 | standard timings: all 0x0101 (unused) |
| 54–125 | descriptors: DTD(s), then Range Limits, Name, Dummy padding |
| 126 | extension count |
| 127 | checksum |

## edid-decode rules that shaped this

- **Descriptor order.** A DTD after a display descriptor fails ("Invalid
  detailed timing descriptor ordering"), so DTDs come first. The base block holds
  at most 2 DTDs, alongside Range Limits and Name.
- **sRGB flag ⇔ chromaticity.** With the sRGB bit set, bytes 0x19–0x22 must be
  exactly `EE 91 A3 54 4C 99 26 0F 50 54`; sRGB chromaticity without the bit
  also fails. Gamma must be 2.2 or it warns.
- **Name descriptor** is a warning if missing in 1.4. 1–13 ASCII, `0x0A`
  terminated when shorter, space padded, and no trailing spaces before the newline.
- **Range limits** are mandatory with continuous frequency. Max pixel clock
  must be set in 1.4. Class 0x01 ("range limits only") needs byte 11 = 0x0A
  and bytes 12–17 = 0x20. Every timing in the EDID must be inside the limits
  (±0.5 Hz / ±0.5 kHz tolerance) or it warns.
- **Image sizes.** If the display size (bytes 21–22) is set, *every* DTD must
  have a size: within 9 mm of the display on at least one axis, never more
  than 9 mm larger, and consistent with the mode's aspect ratio (±10 mm). Under
  100 mm or 10 cm warns.
- **Pixel clock < 10 MHz** in a DTD fails as "invalid data".
- **Year** more than a year in the future fails.

## Decisions

- **Manufacturer `LNX`.** The Linux kernel uses this for its built-in synthetic
  EDIDs, so it's the established convention for generated EDIDs. Product 0x0001,
  serial 0: fixed so regenerating doesn't make the OS see a "new monitor".
  Open to change.
- **Display size at 96 DPI** from the native mode (1920×1080 → 51×29 cm), so
  Windows recommends 100 % scaling. Clamped to 10–255 cm keeping the aspect ratio.
  Each DTD's image size is its aspect ratio fitted inside the display.
- **Grown for mixed aspect ratios** (`DisplaySizeCm::for_modes`): width ≥
  100 mm × the widest mode's w/h, and height ≥ 100 mm × the tallest mode's h/w,
  so every fitted image stays ≥ 100 mm on both sides. Found by the random-config
  test: a portrait mode on a display sized for a wide native mode came out
  92 × 200 mm, which edid-decode warns about.
- **DTD clock rounded down** to 10 kHz (the field's resolution; CVT gives
  1 kHz), so modes never run faster than requested.
- **Vertical front porch capped at 63** (6-bit field). The excess goes to the back
  porch, and totals are unchanged. RB2's 460 µs blanking exceeds 63 lines at high
  refresh (1080p165: 75).
- **Range limits**: rates rounded to the nearest mHz/Hz, then floor/ceil to
  whole Hz/kHz; clock ceil to 10 MHz. Values > 255 use the 1.4 +255 offset
  flags, so the maximum is 510.
- **Interface type undefined** for now; revisit with the CTA block (#4).

## Limits found (feed into #5 / #6)

DTDs top out at 655.35 MHz and 4095 active pixels. With RB2 that excludes,
for example, 1440p165 (679 MHz), 4K120 (1075 MHz) and anything 5120 wide. Those
need DisplayID (#5). Range limits also can't express > 510 kHz horizontal
(4K240 is ~552 kHz).
