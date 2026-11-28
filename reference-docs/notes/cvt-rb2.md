# CVT Reduced Blanking v2 (CVT-RB2)

Implemented in `crates/edid-core/src/timing.rs` (`cvt_rb2`). Source: VESA CVT
2.0 §5.4; CVT 1.2 defines the same RB2 values. Cross-checked against
edid-decode's `calc_cvt_mode` (v4l-utils 1.32.0, `utils/edid-decode/calc-gtf-cvt.cpp`).

## Fixed parameters

| | Value |
| --- | --- |
| H blank | 80 px (front porch 8, sync 32, back porch 40) |
| H sync polarity | positive |
| V sync | 8 lines, polarity negative |
| V back porch | 6 lines (fixed) |
| V front porch | ≥ 1 line (absorbs the rest of the blanking) |
| Min V blank time | 460 µs |
| Pixel clock step | 0.001 MHz (1 kHz), rounded down |
| Pixel granularity | 1 (any width works; no rounding to 8 like CVT/RB1) |

## Formula (progressive, no margins)

```
H_PERIOD_EST = (1/R − 460 µs) / V_ACTIVE
VBI_LINES    = floor(460 µs / H_PERIOD_EST) + 1
V_BLANK      = max(VBI_LINES, 1 + 8 + 6)
V_FRONT      = V_BLANK − 8 − 6
H_TOTAL      = H_ACTIVE + 80
V_TOTAL      = V_ACTIVE + V_BLANK
PIXEL_CLOCK  = floor(R × V_TOTAL × H_TOTAL × MULT / 1 kHz) kHz
MULT         = 1000/1001 if video-optimized, else 1
```

`R` is the *nominal* rate. For video-optimized modes (59.94 = 60 × 1000/1001)
the blanking is computed at 60 Hz and only the clock is scaled.

## Implementation notes

- All integer maths. `VBI_LINES = floor(460·V·R_mHz / (1e9 − 460·R_mHz)) + 1`.
- The only float step is converting the user's Hz (f32) to integer mHz.
- User rates within 1 mHz of `N × 1000/1001` (59.94, 119.88, 23.976, 29.97…)
  are treated as video-optimized rates of integer `N`.
- **edid-decode can be 1 kHz lower than us.** It floors `freq / 1e6 / 0.001` in
  double precision, which for exact whole-kHz clocks lands at x.99999… and floors
  down (e.g. 1080p60: exact 133.320 MHz, edid-decode probably prints 133.319). The
  integration test allows edid-decode to be 0–1 kHz below us.
- In edid-decode, `--cvt ...,alt` without a value parses as `alt=0`; tests pass `alt=1`.
- Refresh is capped at 1000 Hz, which keeps the `1 − 460 µs·R` denominator positive.

## Decisions

- **CVT-RB2 for every mode, including ones that happen to match a CTA-861
  VIC.** We don't use the CTA timing for those. Rationale: one timing formula is
  simpler to test and to reason about, and RB2 gives the lowest pixel clock,
  which matters for DTD limits (#4, #5). VIC listing can be revisited in #4 if a
  real sink or driver needs it.
- No interlaced modes, no margins.
