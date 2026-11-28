//! DisplayID 2.0 extension blocks (EDID extension tag 0x70) carrying modes
//! that don't fit an 18-byte DTD: pixel clock above 655.35 MHz, or more
//! than 4095 active pixels or lines.
//!
//! VESA DisplayID 2.0 §2 (section structure), §4.1 (Display Parameters),
//! §4.4 (Type VII Detailed Timing). edid-decode: v4l-utils
//! `utils/edid-decode/parse-displayid-block.cpp`.

use crate::base::{BLOCK_LEN, checksum};
use crate::timing::Timing;

/// DisplayID version 2.0.
const VERSION: u8 = 0x20;
/// "None of the listed primary use cases; generic display" (DisplayID 2.0
/// Table 2-3). Any display use case makes edid-decode require a Display
/// Parameters data block, which the base section carries.
const PRODUCT_TYPE_GENERIC_DISPLAY: u8 = 0x02;
/// The section length byte can't exceed 121: the section plus the EDID tag
/// and checksum must fit 128 bytes.
const MAX_SECTION_PAYLOAD: usize = 121;
const TYPE_VII_TAG: u8 = 0x22;
const TYPE_VII_LEN: usize = 20;
const DISPLAY_PARAMETERS_TAG: u8 = 0x21;
const DISPLAY_PARAMETERS_LEN: usize = 29;
const DATA_BLOCK_HEADER: usize = 3;

/// What the base section's Display Parameters say about the display. Kept
/// consistent with the EDID base block, as edid-decode cross-checks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayParameters {
    /// Image size, equal to the base block's display size (within 10 mm).
    pub width_mm: u16,
    pub height_mm: u16,
    /// Native pixel format, the base block's preferred (first) DTD.
    pub native_width: u16,
    pub native_height: u16,
}

/// Where a DisplayID block sits in the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayIdRole {
    /// The first DisplayID block: base section with product type, extension
    /// count and Display Parameters.
    Base {
        extension_sections: u8,
        params: DisplayParameters,
    },
    /// Further blocks: extension sections, Type VII timings only.
    Extension,
}

/// One DisplayID timing: exact CVT-RB2 (1 kHz clock resolution).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayIdTiming {
    pub timing: Timing,
    /// edid-decode requires at least one preferred DisplayID timing. We mark
    /// the user's first (native) mode.
    pub preferred: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayIdBlock {
    pub role: DisplayIdRole,
    pub timings: Vec<DisplayIdTiming>,
}

impl DisplayIdBlock {
    /// Type VII timings that fit in a block with `role`.
    pub fn capacity(role: DisplayIdRole) -> usize {
        let params = match role {
            DisplayIdRole::Base { .. } => DATA_BLOCK_HEADER + DISPLAY_PARAMETERS_LEN,
            DisplayIdRole::Extension => 0,
        };
        (MAX_SECTION_PAYLOAD - params - DATA_BLOCK_HEADER) / TYPE_VII_LEN
    }

    /// Encode. Panics only on a programming error (too many timings); the
    /// planner sizes blocks with [`Self::capacity`].
    pub fn encode(&self) -> [u8; BLOCK_LEN] {
        assert!(
            self.timings.len() <= Self::capacity(self.role),
            "planner overfilled a DisplayID block"
        );

        let mut payload = Vec::with_capacity(MAX_SECTION_PAYLOAD);
        let (product_type, extension_count) = match self.role {
            DisplayIdRole::Base {
                extension_sections,
                params,
            } => {
                payload.extend_from_slice(&display_parameters(params));
                (PRODUCT_TYPE_GENERIC_DISPLAY, extension_sections)
            }
            // Extension sections: product type 0 ("same as base") and
            // extension count 0, as edid-decode requires.
            DisplayIdRole::Extension => (0, 0),
        };
        if !self.timings.is_empty() {
            payload.push(TYPE_VII_TAG);
            payload.push(0x00); // block revision 0: byte 3 bit 7 = preferred
            payload.push((self.timings.len() * TYPE_VII_LEN) as u8);
            for t in &self.timings {
                payload.extend_from_slice(&type_vii(t));
            }
        }

        let mut b = [0u8; BLOCK_LEN];
        b[0] = 0x70; // DisplayID extension tag
        // §2.1 section header: version, payload length, product type,
        // extension count; then payload and the section checksum.
        b[1] = VERSION;
        b[2] = payload.len() as u8;
        b[3] = product_type;
        b[4] = extension_count;
        b[5..5 + payload.len()].copy_from_slice(&payload);
        let end = 5 + payload.len();
        b[end] = checksum(&b[1..end]);
        // Zero padding, then the EDID block checksum.
        b[BLOCK_LEN - 1] = checksum(&b[..BLOCK_LEN - 1]);
        b
    }
}

/// §4.1 Display Parameters data block (tag 0x21, revision 0, 29 bytes).
fn display_parameters(p: DisplayParameters) -> [u8; DATA_BLOCK_HEADER + DISPLAY_PARAMETERS_LEN] {
    let mut d = [0u8; DATA_BLOCK_HEADER + DISPLAY_PARAMETERS_LEN];
    d[0] = DISPLAY_PARAMETERS_TAG;
    d[1] = 0x00; // revision 0; bit 7 clear: image size in 0.1 mm units
    d[2] = DISPLAY_PARAMETERS_LEN as u8;
    let le = |v: u16| v.to_le_bytes();
    d[3..5].copy_from_slice(&le(p.width_mm.saturating_mul(10)));
    d[5..7].copy_from_slice(&le(p.height_mm.saturating_mul(10)));
    d[7..9].copy_from_slice(&le(p.native_width));
    d[9..11].copy_from_slice(&le(p.native_height));
    // Scan left-to-right/top-to-bottom, luminance "minimum guaranteed",
    // CIE 1931, bit 7: audio speakers not integrated.
    d[11] = 0x80;
    // Native chromaticity: sRGB/BT.709 primaries and D65 white, 12-bit
    // fixed point (value / 4096), x in the low 12 bits, then y.
    for (i, (x, y)) in [(2621, 1352), (1229, 2458), (614, 246), (1281, 1348)]
        .into_iter()
        .enumerate()
    {
        let at = 12 + 3 * i;
        d[at] = (x & 0xFF) as u8;
        d[at + 1] = ((x >> 8) & 0x0F) as u8 | (((y & 0x0F) << 4) as u8);
        d[at + 2] = (y >> 4) as u8;
    }
    // Luminance (24–29) 0 = not specified, until HDR (#7).
    // 30: colour depth not defined, technology not specified.
    d[31] = 120; // native gamma 2.2: (gamma × 100) − 100
    d
}

/// §4.4 Type VII detailed timing descriptor (20 bytes). Every field is
/// stored minus one; the clock is in 1 kHz units.
fn type_vii(t: &DisplayIdTiming) -> [u8; TYPE_VII_LEN] {
    let tm = &t.timing;
    let mut d = [0u8; TYPE_VII_LEN];
    let clock = tm.pixel_clock_khz - 1;
    d[0..3].copy_from_slice(&clock.to_le_bytes()[..3]);
    // Byte 3: bit 7 preferred, bit 4 interlaced (no), bits 6–5 stereo (none),
    // bits 3–0 aspect ratio.
    d[3] = (u8::from(t.preferred) << 7) | aspect_code(tm.h_active, tm.v_active);
    let put = |d: &mut [u8; TYPE_VII_LEN], at: usize, v: u32| {
        d[at..at + 2].copy_from_slice(&((v - 1) as u16).to_le_bytes());
    };
    put(&mut d, 4, tm.h_active);
    put(&mut d, 6, tm.h_blank());
    put(&mut d, 8, tm.h_front_porch);
    d[9] |= u8::from(tm.h_sync_positive) << 7;
    put(&mut d, 10, tm.h_sync);
    put(&mut d, 12, tm.v_active);
    put(&mut d, 14, tm.v_blank());
    put(&mut d, 16, tm.v_front_porch);
    d[17] |= u8::from(tm.v_sync_positive) << 7;
    put(&mut d, 18, tm.v_sync);
    d
}

/// DisplayID aspect ratio code, or 8 ("undefined", computed from the
/// active area) for anything not in the table.
fn aspect_code(w: u32, h: u32) -> u8 {
    const RATIOS: [(u32, u32); 8] = [
        (1, 1),
        (5, 4),
        (4, 3),
        (15, 9),
        (16, 9),
        (16, 10),
        (64, 27),
        (256, 135),
    ];
    RATIOS
        .iter()
        .position(|&(a, b)| w * b == h * a)
        .map_or(8, |i| i as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::tests::assert_checksums;
    use crate::timing::cvt_rb2;

    fn timing(w: u32, h: u32, hz: f32, preferred: bool) -> DisplayIdTiming {
        DisplayIdTiming {
            timing: cvt_rb2(w, h, hz).unwrap(),
            preferred,
        }
    }

    const PARAMS: DisplayParameters = DisplayParameters {
        width_mm: 1020,
        height_mm: 570,
        native_width: 3840,
        native_height: 2160,
    };

    #[test]
    fn capacity() {
        let base = DisplayIdRole::Base {
            extension_sections: 0,
            params: PARAMS,
        };
        assert_eq!(
            DisplayIdBlock::capacity(base),
            4,
            "121 − 32 − 3 = 86 → 4 × 20"
        );
        assert_eq!(
            DisplayIdBlock::capacity(DisplayIdRole::Extension),
            5,
            "121 − 3 = 118 → 5 × 20"
        );
    }

    #[test]
    fn base_section_layout() {
        let block = DisplayIdBlock {
            role: DisplayIdRole::Base {
                extension_sections: 1,
                params: PARAMS,
            },
            timings: vec![
                timing(3840, 2160, 120.0, true),
                timing(5120, 1440, 120.0, false),
            ],
        };
        let b = block.encode();
        assert_checksums(&b);
        let len = usize::from(b[2]);
        assert_eq!(len, 32 + 3 + 40);
        assert_eq!(&b[0..5], &[0x70, 0x20, len as u8, 0x02, 1]);
        let section_sum = b[1..=5 + len].iter().fold(0u8, |s, &x| s.wrapping_add(x));
        assert_eq!(section_sum, 0, "DisplayID section checksum");
        assert_eq!(&b[5..8], &[0x21, 0x00, 29], "Display Parameters first");
        assert_eq!(
            u16::from_le_bytes([b[8], b[9]]),
            10200,
            "image width in 0.1 mm"
        );
        assert_eq!(u16::from_le_bytes([b[12], b[13]]), 3840, "native width");
        assert_eq!(&b[37..40], &[0x22, 0x00, 40], "Type VII header");
        assert!(b[6 + len..127].iter().all(|&x| x == 0), "padding");
    }

    #[test]
    fn type_vii_fields_are_minus_one() {
        let t = timing(3840, 2160, 120.0, true);
        let d = type_vii(&t);
        let clock = u32::from_le_bytes([d[0], d[1], d[2], 0]) + 1;
        assert_eq!(
            clock, t.timing.pixel_clock_khz,
            "1 kHz units, exact (no 10 kHz rounding)"
        );
        assert_eq!(d[3], 0x80 | 4, "preferred, 16:9");
        assert_eq!(u16::from_le_bytes([d[4], d[5]]) + 1, 3840);
        assert_eq!(u16::from_le_bytes([d[6], d[7]]) + 1, 80, "H blank");
        assert_eq!(
            u16::from_le_bytes([d[8], d[9] & 0x7F]) + 1,
            8,
            "H front porch"
        );
        assert_eq!(d[9] & 0x80, 0x80, "+hsync");
        assert_eq!(d[17] & 0x80, 0, "−vsync");
        assert_eq!(u16::from_le_bytes([d[18], d[19]]) + 1, 8, "V sync");
    }

    #[test]
    fn extension_sections_have_no_product_type_or_count() {
        let b = DisplayIdBlock {
            role: DisplayIdRole::Extension,
            timings: vec![timing(7680, 4320, 60.0, false)],
        }
        .encode();
        assert_checksums(&b);
        assert_eq!(&b[0..5], &[0x70, 0x20, 23, 0, 0]);
    }

    #[test]
    fn aspect_codes() {
        assert_eq!(aspect_code(3840, 2160), 4);
        assert_eq!(aspect_code(2560, 1600), 5);
        assert_eq!(aspect_code(3440, 1440), 8, "43:18 isn't in the table");
        assert_eq!(aspect_code(5120, 2160), 6, "64:27");
    }
}
