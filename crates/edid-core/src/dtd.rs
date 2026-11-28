//! 18-byte Detailed Timing Descriptors.
//!
//! Used in the base block (VESA E-EDID 1.4 §3.10.2) and in CTA-861
//! extension blocks (same layout).

use core::fmt;

use crate::timing::Timing;

pub const DTD_LEN: usize = 18;

/// Why a timing can't be expressed as a DTD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DtdError {
    /// Below 10 MHz. The field allows less, but edid-decode treats such
    /// DTDs as invalid data.
    PixelClockTooLow { khz: u32 },
    /// Above 655.35 MHz (16-bit field in 10 kHz units).
    PixelClockTooHigh { khz: u32 },
    /// Pixel clock is not a multiple of 10 kHz. Use [`fit`] first.
    PixelClockNotRepresentable { khz: u32 },
    /// Active or blanking above 4095 (12-bit fields).
    TooLarge {
        field: &'static str,
        value: u32,
        max: u32,
    },
}

impl fmt::Display for DtdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DtdError::PixelClockTooLow { khz } => {
                write!(
                    f,
                    "pixel clock {} MHz is below the 10 MHz DTD minimum",
                    mhz(*khz)
                )
            }
            DtdError::PixelClockTooHigh { khz } => {
                write!(
                    f,
                    "pixel clock {} MHz is above the 655.35 MHz DTD maximum",
                    mhz(*khz)
                )
            }
            DtdError::PixelClockNotRepresentable { khz } => {
                write!(
                    f,
                    "pixel clock {} MHz is not a multiple of 10 kHz",
                    mhz(*khz)
                )
            }
            DtdError::TooLarge { field, value, max } => {
                write!(f, "{field} {value} exceeds the DTD maximum of {max}")
            }
        }
    }
}

fn mhz(khz: u32) -> String {
    format!("{}.{:03}", khz / 1000, khz % 1000)
}

const MIN_CLOCK_KHZ: u32 = 10_000;
const MAX_CLOCK_KHZ: u32 = 655_350;
const MAX_12BIT: u32 = 0xFFF;
const MAX_10BIT: u32 = 0x3FF;
const MAX_6BIT: u32 = 0x3F;

/// Adjust a timing so it can be stored in a DTD, without changing its
/// totals (beyond clock rounding):
///
/// - The pixel clock is rounded down to 10 kHz (DTD resolution), like CVT's
///   own clock rounding, so a mode never runs faster than requested.
/// - A vertical front porch over 63 lines (6-bit field) is capped at 63 and
///   the excess moved to the back porch. Total blanking, and so the refresh
///   rate, is unchanged. CVT-RB2 at high refresh rates needs this:
///   1080p165 has a 75-line front porch. CVT 2.0's RBv3 "early vsync"
///   option shifts blanking the same way.
///
/// Fails if the timing still can't be represented.
pub fn fit(t: &Timing) -> Result<Timing, DtdError> {
    let mut t = *t;
    t.pixel_clock_khz = t.pixel_clock_khz / 10 * 10;
    if t.v_front_porch > MAX_6BIT {
        t.v_back_porch += t.v_front_porch - MAX_6BIT;
        t.v_front_porch = MAX_6BIT;
    }
    check(&t)?;
    Ok(t)
}

fn check(t: &Timing) -> Result<(), DtdError> {
    let khz = t.pixel_clock_khz;
    if khz < MIN_CLOCK_KHZ {
        return Err(DtdError::PixelClockTooLow { khz });
    }
    if khz > MAX_CLOCK_KHZ {
        return Err(DtdError::PixelClockTooHigh { khz });
    }
    if !khz.is_multiple_of(10) {
        return Err(DtdError::PixelClockNotRepresentable { khz });
    }
    let fields = [
        ("horizontal active", t.h_active, MAX_12BIT),
        ("horizontal blanking", t.h_blank(), MAX_12BIT),
        ("vertical active", t.v_active, MAX_12BIT),
        ("vertical blanking", t.v_blank(), MAX_12BIT),
        ("horizontal front porch", t.h_front_porch, MAX_10BIT),
        ("horizontal sync", t.h_sync, MAX_10BIT),
        ("vertical front porch", t.v_front_porch, MAX_6BIT),
        ("vertical sync", t.v_sync, MAX_6BIT),
    ];
    for (field, value, max) in fields {
        if value > max {
            return Err(DtdError::TooLarge { field, value, max });
        }
    }
    Ok(())
}

/// Physical image size in millimetres, as stored in a DTD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImageSizeMm {
    pub width: u16,
    pub height: u16,
}

/// Encode a timing exactly as given. Run it through [`fit`] first.
///
/// VESA E-EDID 1.4 §3.10.2, Table 3.21.
pub fn encode(t: &Timing, size: ImageSizeMm) -> Result<[u8; DTD_LEN], DtdError> {
    check(t)?;
    let lo = |v: u32| (v & 0xFF) as u8;
    let hi4 = |v: u32| ((v >> 8) & 0x0F) as u8;
    let h_blank = t.h_blank();
    let v_blank = t.v_blank();
    let clock = t.pixel_clock_khz / 10;
    let (hmm, vmm) = (
        u32::from(size.width).min(MAX_12BIT),
        u32::from(size.height).min(MAX_12BIT),
    );

    let mut d = [0u8; DTD_LEN];
    d[0] = lo(clock); // pixel clock, 10 kHz units, little-endian
    d[1] = (clock >> 8) as u8;
    d[2] = lo(t.h_active);
    d[3] = lo(h_blank);
    d[4] = (hi4(t.h_active) << 4) | hi4(h_blank);
    d[5] = lo(t.v_active);
    d[6] = lo(v_blank);
    d[7] = (hi4(t.v_active) << 4) | hi4(v_blank);
    d[8] = lo(t.h_front_porch);
    d[9] = lo(t.h_sync);
    d[10] = (((t.v_front_porch & 0x0F) << 4) | (t.v_sync & 0x0F)) as u8;
    d[11] = (((t.h_front_porch >> 8) & 0x03) << 6
        | ((t.h_sync >> 8) & 0x03) << 4
        | ((t.v_front_porch >> 4) & 0x03) << 2
        | ((t.v_sync >> 4) & 0x03)) as u8;
    d[12] = lo(hmm);
    d[13] = lo(vmm);
    d[14] = (hi4(hmm) << 4) | hi4(vmm);
    d[15] = 0; // no borders
    d[16] = 0;
    // Byte 17: non-interlaced, no stereo, digital separate sync (bits 4–3 =
    // 11), bit 2 = vsync polarity, bit 1 = hsync polarity (1 = positive).
    d[17] = 0x18 | (u8::from(t.v_sync_positive) << 2) | (u8::from(t.h_sync_positive) << 1);
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::cvt_rb2;

    #[test]
    fn encodes_1080p60_rb2() {
        let t = fit(&cvt_rb2(1920, 1080, 60.0).unwrap()).unwrap();
        let d = encode(
            &t,
            ImageSizeMm {
                width: 510,
                height: 287,
            },
        )
        .unwrap();
        #[rustfmt::skip]
        let want = [
            0x14, 0x34,       // 133.32 MHz = 13332 × 10 kHz = 0x3414
            0x80, 0x50, 0x70, // H active 1920 = 0x780, H blank 80 = 0x050
            0x38, 0x1F, 0x40, // V active 1080 = 0x438, V blank 31 = 0x01F
            0x08, 0x20,       // H front porch 8, H sync 32
            0x18,             // V front porch 17 (low nibble 1), V sync 8
            0x04,             // high bits: V front porch bit 4
            0xFE, 0x1F, 0x11, // 510 × 287 mm = 0x1FE × 0x11F
            0x00, 0x00,       // no borders
            0x1A,             // digital separate sync, +hsync, −vsync
        ];
        assert_eq!(d, want);
    }

    #[test]
    fn fit_rounds_clock_and_caps_front_porch() {
        let rb2 = cvt_rb2(1920, 1080, 165.0).unwrap();
        assert!(rb2.v_front_porch > 63);
        let t = fit(&rb2).unwrap();
        assert_eq!(t.v_front_porch, 63);
        assert_eq!(t.v_total(), rb2.v_total(), "total blanking preserved");
        assert_eq!(t.pixel_clock_khz % 10, 0);
        assert!(t.pixel_clock_khz <= rb2.pixel_clock_khz);
        assert!(rb2.pixel_clock_khz - t.pixel_clock_khz < 10);
    }

    #[test]
    fn rejects_unrepresentable() {
        let too_fast = cvt_rb2(3840, 2160, 120.0).unwrap();
        assert!(matches!(
            fit(&too_fast),
            Err(DtdError::PixelClockTooHigh { .. })
        ));
        let too_wide = cvt_rb2(5120, 1440, 30.0).unwrap();
        assert!(matches!(fit(&too_wide), Err(DtdError::TooLarge { .. })));
        let too_slow = cvt_rb2(320, 240, 30.0).unwrap();
        assert!(matches!(
            fit(&too_slow),
            Err(DtdError::PixelClockTooLow { .. })
        ));
        let unrounded = cvt_rb2(1920, 1080, 59.94).unwrap();
        assert!(matches!(
            encode(&unrounded, ImageSizeMm::default()),
            Err(DtdError::PixelClockNotRepresentable { .. })
        ));
    }
}
