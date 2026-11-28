//! The 128-byte EDID 1.4 base block (VESA E-EDID Release A Rev 2, §3).

use core::fmt;

use crate::dtd::{self, DTD_LEN, DtdError, ImageSizeMm};
use crate::timing::Timing;

pub const BLOCK_LEN: usize = 128;

/// PNP manufacturer ID. "LNX" is what the Linux kernel uses for its built-in
/// synthetic EDIDs (`drivers/gpu/drm/drm_edid_load.c`, `Documentation/EDID`),
/// so it is the established choice for generated, non-hardware EDIDs.
pub const MANUFACTURER: [u8; 3] = *b"LNX";
/// Product code. Fixed, so a regenerated EDID stays the "same monitor" to the
/// OS (Windows keys per-display settings on manufacturer + product + serial).
pub const PRODUCT_CODE: u16 = 0x0001;
/// Year of manufacture. edid-decode fails a year more than one year in the
/// future, so keep this at or before the current year.
pub const YEAR: u16 = 2026;
pub const DEFAULT_NAME: &str = "EDID Builder";

/// sRGB / BT.709 primaries and D65 white as 10-bit CIE xy (E-EDID 1.4
/// §3.7, Table 3.12). Byte order is 0x19–0x22: two bytes of packed low bits,
/// then Rx Ry Gx Gy Bx By Wx Wy high bytes. Values (×1024, rounded):
/// R 655,338  G 307,614  B 154,61  W 320,337. edid-decode compares these
/// exact bytes when the sRGB flag is set.
const SRGB_CHROMATICITY: [u8; 10] = [0xEE, 0x91, 0xA3, 0x54, 0x4C, 0x99, 0x26, 0x0F, 0x50, 0x54];

/// Gamma 2.2, stored as `(gamma × 100) − 100`. sRGB requires 2.2.
const GAMMA_2_2: u8 = 120;

/// EDID structure revision.
///
/// HDMI requires 1.3 (edid-decode fails an HDMI VSDB in a 1.4 EDID). 1.4 is
/// kept for a future connector-neutral / DisplayPort variant (#14), which
/// unlocks bit depth, interface type, continuous frequency and +255 range
/// offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revision {
    V1_3,
    V1_4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitDepth {
    Bpc8,
    Bpc10,
}

impl BitDepth {
    /// E-EDID 1.4 §3.6.1, byte 0x14 bits 6–4.
    fn bits(self) -> u8 {
        match self {
            BitDepth::Bpc8 => 0b010 << 4,
            BitDepth::Bpc10 => 0b011 << 4,
        }
    }
}

/// Display Range Limits (E-EDID 1.4 §3.10.3.3). Must cover every timing in
/// the whole EDID, extensions included, or edid-decode warns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeLimits {
    pub min_v_hz: u16,
    pub max_v_hz: u16,
    pub min_h_khz: u16,
    pub max_h_khz: u16,
    /// Max pixel clock in 10 MHz units, rounded up.
    pub max_clock_10mhz: u8,
}

/// The largest rate a range-limits byte can hold with the +255 offset flag.
pub const MAX_RANGE_VALUE: u16 = 255 + 255;

impl RangeLimits {
    /// Tightest limits covering all `timings`: rates floored/ceiled to whole
    /// Hz and kHz (after rounding to mHz / Hz), clock rounded up to 10 MHz.
    pub fn covering(timings: &[Timing]) -> Result<Self, BaseBlockError> {
        let first = timings.first().ok_or(BaseBlockError::NoTimings)?;
        let mut r = Self::of(first);
        for t in &timings[1..] {
            let o = Self::of(t);
            r.min_v_hz = r.min_v_hz.min(o.min_v_hz);
            r.max_v_hz = r.max_v_hz.max(o.max_v_hz);
            r.min_h_khz = r.min_h_khz.min(o.min_h_khz);
            r.max_h_khz = r.max_h_khz.max(o.max_h_khz);
            r.max_clock_10mhz = r.max_clock_10mhz.max(o.max_clock_10mhz);
        }
        for (what, v) in [
            ("vertical rate (Hz)", r.max_v_hz),
            ("horizontal rate (kHz)", r.max_h_khz),
        ] {
            if v > MAX_RANGE_VALUE {
                return Err(BaseBlockError::RangeTooLarge { what, value: v });
            }
        }
        Ok(r)
    }

    fn of(t: &Timing) -> Self {
        // Rates are rounded to the nearest mHz / Hz first, so a 144.0003 Hz
        // mode (clock rounded to 10 kHz) reports as 144, not 145. That stays
        // inside edid-decode's ±0.5 tolerance.
        let clock_hz = u64::from(t.pixel_clock_khz) * 1000;
        let frame = u64::from(t.h_total()) * u64::from(t.v_total());
        let v_mhz = (clock_hz * 1000 + frame / 2) / frame;
        let h_hz = (clock_hz + u64::from(t.h_total()) / 2) / u64::from(t.h_total());
        let clamp = |v: u64| v.clamp(1, u64::from(u16::MAX)) as u16;
        RangeLimits {
            min_v_hz: clamp(v_mhz / 1000),
            max_v_hz: clamp(v_mhz.div_ceil(1000)),
            min_h_khz: clamp(h_hz / 1000),
            max_h_khz: clamp(h_hz.div_ceil(1000)),
            max_clock_10mhz: u64::from(t.pixel_clock_khz).div_ceil(10_000).clamp(1, 255) as u8,
        }
    }

    /// E-EDID 1.4 §3.10.3.3, Table 3.26.
    ///
    /// - 1.4: class 0x01 (range limits only); values above 255 use the +255
    ///   offset flags in byte 4.
    /// - 1.3: class 0x00 (default GTF; "range limits only" doesn't exist in
    ///   1.3) and byte 4 must be 0, so values are capped at 255. edid-decode
    ///   reads a 255 maximum in a 1.3 EDID as "up to 510".
    fn encode(&self, revision: Revision) -> [u8; DTD_LEN] {
        if revision == Revision::V1_3 {
            let cap = |v: u16| v.min(255) as u8;
            return [
                0,
                0,
                0,
                0xFD,
                0,
                cap(self.min_v_hz),
                cap(self.max_v_hz),
                cap(self.min_h_khz),
                cap(self.max_h_khz),
                self.max_clock_10mhz,
                0x00,
                0x0A,
                0x20,
                0x20,
                0x20,
                0x20,
                0x20,
                0x20,
            ];
        }
        let mut flags = 0u8;
        let mut split = |v: u16, max_bit: u8, min_bit: u8, is_min: bool| -> u8 {
            if v > 255 {
                flags |= if is_min { min_bit } else { max_bit };
                (v - 255) as u8
            } else {
                v as u8
            }
        };
        // Bits 1/0: vertical max/min +255; bits 3/2: horizontal max/min +255.
        let v_max = split(self.max_v_hz, 0x02, 0x01, false);
        let v_min = split(self.min_v_hz, 0x02, 0x01, true);
        let h_max = split(self.max_h_khz, 0x08, 0x04, false);
        let h_min = split(self.min_h_khz, 0x08, 0x04, true);
        [
            0,
            0,
            0,
            0xFD,
            flags,
            v_min,
            v_max,
            h_min,
            h_max,
            self.max_clock_10mhz,
            0x01,
            0x0A,
            0x20,
            0x20,
            0x20,
            0x20,
            0x20,
            0x20,
        ]
    }
}

/// VESA DMT 0x04, 640×480@60 (DMT 1.13): 25.175 MHz, 800 × 525 total. The
/// timing behind the established-timing bit, so the range limits can cover it.
pub const DMT_640X480_60: Timing = Timing {
    h_active: 640,
    h_front_porch: 16,
    h_sync: 96,
    h_back_porch: 48,
    h_sync_positive: false,
    v_active: 480,
    v_front_porch: 10,
    v_sync: 2,
    v_back_porch: 33,
    v_sync_positive: false,
    pixel_clock_khz: 25_175,
};

/// Physical display size in whole centimetres (bytes 0x15–0x16).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplaySizeCm {
    pub width: u8,
    pub height: u8,
}

impl DisplaySizeCm {
    /// A plausible size for a `width × height` px native mode: 96 DPI (so
    /// Windows recommends 100 % scaling), scaled up so the short side is at
    /// least 10 cm and down so the long side fits the 255 cm byte. edid-decode
    /// warns about anything under 10 cm.
    pub fn for_native(width: u32, height: u32) -> Self {
        // mm at 96 DPI, in µm for precision: px × 25.4 mm / 96.
        let (w, h) = (
            u64::from(width) * 25_400 / 96,
            u64::from(height) * 25_400 / 96,
        );
        let (short, long) = (w.min(h).max(1), w.max(h).max(1));
        let (num, den) = if short < 100_000 {
            (100_000, short)
        } else if long > 2_550_000 {
            (2_550_000, long)
        } else {
            (1, 1)
        };
        let cm = |um: u64| ((um * num / den + 5_000) / 10_000).clamp(10, 255) as u8;
        DisplaySizeCm {
            width: cm(w),
            height: cm(h),
        }
    }

    /// A display size for a whole mode list: [`Self::for_native`] for the
    /// first mode, grown where needed so that *every* mode's image (its aspect
    /// ratio fitted inside the display, see [`Self::image_for`]) is at least
    /// 100 mm on both sides. edid-decode warns about smaller DTD images, which
    /// happens with e.g. a portrait mode on a display sized for a wide native
    /// mode.
    pub fn for_modes(timings: &[Timing]) -> Self {
        let Some(native) = timings.first() else {
            return Self::for_native(1, 1);
        };
        let mut size = Self::for_native(native.h_active, native.v_active);
        for t in timings {
            let (w, h) = (u64::from(t.h_active), u64::from(t.v_active));
            // Fitted image of a wide mode: full display width, height
            // width × h/w. Of a tall mode: full height, width height × w/h.
            // Each must be ≥ 100 mm, so width ≥ 100·w/h and height ≥ 100·h/w,
            // rounded up to whole cm.
            let min_w_cm = (100 * w).div_ceil(h).div_ceil(10).min(255) as u8;
            let min_h_cm = (100 * h).div_ceil(w).div_ceil(10).min(255) as u8;
            size.width = size.width.max(min_w_cm);
            size.height = size.height.max(min_h_cm);
        }
        size
    }

    /// DTD image size for a mode on this display: the mode's aspect ratio
    /// fitted inside the display. edid-decode requires each DTD's size to be
    /// within 9 mm of the display on at least one axis and consistent with
    /// the mode's aspect ratio.
    pub fn image_for(&self, t: &Timing) -> ImageSizeMm {
        let (dw, dh) = (u64::from(self.width) * 10, u64::from(self.height) * 10);
        let (w, h) = (u64::from(t.h_active), u64::from(t.v_active));
        let (mw, mh) = if w * dh >= h * dw {
            (dw, (dw * h + w / 2) / w) // wider than display: full width
        } else {
            ((dh * w + h / 2) / h, dh) // taller: full height
        };
        ImageSizeMm {
            width: mw as u16,
            height: mh as u16,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BaseBlockError {
    NoTimings,
    TooManyTimings(usize),
    Dtd { index: usize, error: DtdError },
    RangeTooLarge { what: &'static str, value: u16 },
    InvalidName(String),
}

impl fmt::Display for BaseBlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BaseBlockError::NoTimings => write!(f, "the base block needs a preferred timing"),
            BaseBlockError::TooManyTimings(n) => {
                write!(
                    f,
                    "the base block holds at most {MAX_DTDS} timings, got {n}"
                )
            }
            BaseBlockError::Dtd { index, error } => write!(f, "timing {index}: {error}"),
            BaseBlockError::RangeTooLarge { what, value } => write!(
                f,
                "maximum {what} {value} exceeds the EDID range-limits maximum of {MAX_RANGE_VALUE}"
            ),
            BaseBlockError::InvalidName(name) => write!(
                f,
                "monitor name {name:?} must be 1–13 printable ASCII characters, \
                 not ending in a space"
            ),
        }
    }
}

/// Descriptor slots used by the base block: DTDs first (edid-decode fails
/// a DTD after a display descriptor), then range limits and the name.
pub const MAX_DTDS: usize = 2;

/// Everything that goes into the base block.
#[derive(Debug, Clone, PartialEq)]
pub struct BaseBlock {
    pub revision: Revision,
    /// Already [`dtd::fit`]ted. The first is the preferred, native mode.
    pub dtds: Vec<Timing>,
    /// Advertise the 640×480@60 established timing. CTA-861 requires it
    /// (or VIC 1) whenever a CTA extension is present. Remember to include
    /// [`DMT_640X480_60`] in the range limits.
    pub established_640x480: bool,
    pub range: RangeLimits,
    pub display_size: DisplaySizeCm,
    /// 1.4 only. In 1.3 bit depth is signalled by the HDMI VSDB deep colour bits.
    pub bit_depth: BitDepth,
    /// 1.4 only: the "continuous frequency" feature bit (VRR over DP).
    pub continuous_frequency: bool,
    pub name: String,
    pub extension_count: u8,
}

impl BaseBlock {
    /// VESA E-EDID 1.4 §3.1, Table 3.1 (1.3: VESA E-EDID Release A Rev 1).
    pub fn encode(&self) -> Result<[u8; BLOCK_LEN], BaseBlockError> {
        let v14 = self.revision == Revision::V1_4;
        if self.dtds.is_empty() {
            return Err(BaseBlockError::NoTimings);
        }
        if self.dtds.len() > MAX_DTDS {
            return Err(BaseBlockError::TooManyTimings(self.dtds.len()));
        }

        let mut b = [0u8; BLOCK_LEN];
        // §3.3 header
        b[0..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00]);
        // §3.4 vendor & product
        b[8..10].copy_from_slice(&manufacturer_id(MANUFACTURER).to_be_bytes());
        b[10..12].copy_from_slice(&PRODUCT_CODE.to_le_bytes());
        // bytes 12–15 serial number: 0 = unused
        b[16] = 0; // week unspecified
        b[17] = (YEAR - 1990) as u8;
        // §3.5 version 1.4
        b[18] = 1;
        b[19] = if v14 { 4 } else { 3 };
        // §3.6 basic display parameters
        // Digital. 1.4: bit depth + interface undefined. 1.3: bits 6–0 are
        // reserved (bit 0 = DFP 1.x), so plain 0x80.
        b[20] = if v14 {
            0x80 | self.bit_depth.bits()
        } else {
            0x80
        };
        b[21] = self.display_size.width;
        b[22] = self.display_size.height;
        b[23] = GAMMA_2_2;
        // Feature support: sRGB default colour space (0x04); preferred timing
        // (0x02: 1.3 "first DTD is preferred", required; 1.4 "is native").
        // 1.4: bits 4–3 = 00 RGB 4:4:4 only; bit 0 continuous frequency.
        // 1.3: bits 4–3 = 01 RGB colour display; bit 0 would mean GTF.
        b[24] = 0x04
            | 0x02
            | if v14 {
                u8::from(self.continuous_frequency)
            } else {
                0x08
            };
        // §3.7 chromaticity
        b[25..35].copy_from_slice(&SRGB_CHROMATICITY);
        // §3.8 established timings I (byte 35): bit 5 = 640×480@60 (DMT 0x04)
        if self.established_640x480 {
            b[35] = 0x20;
        }
        // §3.9 standard timings: 0x0101 marks an unused slot
        b[38..54].fill(0x01);

        // §3.10 four 18-byte descriptors
        let mut descriptors: Vec<[u8; DTD_LEN]> = Vec::with_capacity(4);
        for (index, t) in self.dtds.iter().enumerate() {
            let size = self.display_size.image_for(t);
            descriptors
                .push(dtd::encode(t, size).map_err(|error| BaseBlockError::Dtd { index, error })?);
        }
        descriptors.push(self.range.encode(self.revision));
        descriptors.push(name_descriptor(&self.name)?);
        while descriptors.len() < 4 {
            descriptors.push(DUMMY_DESCRIPTOR);
        }
        for (i, d) in descriptors.iter().enumerate() {
            b[54 + i * DTD_LEN..54 + (i + 1) * DTD_LEN].copy_from_slice(d);
        }

        b[126] = self.extension_count;
        b[127] = checksum(&b[..127]);
        Ok(b)
    }
}

/// §3.10.3.10 Dummy descriptor: tag 0x10, rest zero.
const DUMMY_DESCRIPTOR: [u8; DTD_LEN] = {
    let mut d = [0u8; DTD_LEN];
    d[3] = 0x10;
    d
};

/// §3.10.3.4 Display Product Name (tag 0xFC): up to 13 ASCII characters,
/// terminated by 0x0A if shorter and padded with spaces.
fn name_descriptor(name: &str) -> Result<[u8; DTD_LEN], BaseBlockError> {
    let valid = !name.is_empty()
        && name.len() <= 13
        && name.bytes().all(|c| c.is_ascii_graphic() || c == b' ')
        && !name.ends_with(' ');
    if !valid {
        return Err(BaseBlockError::InvalidName(name.to_owned()));
    }
    let mut d = [0x20u8; DTD_LEN];
    d[..5].copy_from_slice(&[0, 0, 0, 0xFC, 0]);
    d[5..5 + name.len()].copy_from_slice(name.as_bytes());
    if name.len() < 13 {
        d[5 + name.len()] = 0x0A;
    }
    Ok(d)
}

/// §3.4.1: three letters A–Z as 5-bit values (A = 1), big-endian, bit 15 = 0.
pub fn manufacturer_id(letters: [u8; 3]) -> u16 {
    letters
        .iter()
        .fold(0u16, |acc, &c| (acc << 5) | u16::from(c - b'A' + 1))
}

/// Byte that makes the block sum to 0 mod 256.
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes
        .iter()
        .fold(0u8, |s, &b| s.wrapping_add(b))
        .wrapping_neg()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::timing::cvt_rb2;

    /// Shared helper: every 128-byte block must sum to 0 mod 256.
    pub(crate) fn assert_checksums(edid: &[u8]) {
        assert_eq!(
            edid.len() % BLOCK_LEN,
            0,
            "EDID length must be a multiple of 128"
        );
        for (i, block) in edid.chunks(BLOCK_LEN).enumerate() {
            let sum = block.iter().fold(0u8, |s, &b| s.wrapping_add(b));
            assert_eq!(sum, 0, "block {i} checksum");
        }
    }

    fn block_for(modes: &[(u32, u32, f32)]) -> [u8; BLOCK_LEN] {
        block_rev(Revision::V1_4, modes)
    }

    fn block_rev(revision: Revision, modes: &[(u32, u32, f32)]) -> [u8; BLOCK_LEN] {
        let dtds: Vec<Timing> = modes
            .iter()
            .map(|&(w, h, hz)| dtd::fit(&cvt_rb2(w, h, hz).unwrap()).unwrap())
            .collect();
        BaseBlock {
            revision,
            established_640x480: revision == Revision::V1_3,
            range: RangeLimits::covering(&dtds).unwrap(),
            display_size: DisplaySizeCm::for_native(dtds[0].h_active, dtds[0].v_active),
            dtds,
            bit_depth: BitDepth::Bpc8,
            continuous_frequency: false,
            name: DEFAULT_NAME.into(),
            extension_count: 0,
        }
        .encode()
        .unwrap()
    }

    #[test]
    fn header_and_fixed_fields() {
        let b = block_for(&[(1920, 1080, 60.0)]);
        assert_checksums(&b);
        assert_eq!(&b[0..8], &[0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
        assert_eq!(&b[8..10], &[0x31, 0xD8], "LNX");
        assert_eq!((b[18], b[19]), (1, 4), "EDID 1.4");
        assert_eq!(b[20], 0xA0, "digital, 8 bpc, interface undefined");
        assert_eq!((b[21], b[22]), (51, 29), "1920×1080 at 96 DPI");
        assert_eq!(
            b[24], 0x06,
            "sRGB + native preferred, no continuous frequency"
        );
        assert_eq!(&b[35..38], &[0, 0, 0]);
        assert!(b[38..54].iter().all(|&x| x == 1));
        assert_eq!(b[126], 0);
    }

    #[test]
    fn descriptor_order_is_dtds_then_range_then_name() {
        let one = block_for(&[(1920, 1080, 60.0)]);
        let tags = |b: &[u8; BLOCK_LEN]| {
            (0..4)
                .map(|i| {
                    let d = &b[54 + i * 18..54 + (i + 1) * 18];
                    if d[0] != 0 || d[1] != 0 { 0 } else { d[3] }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(tags(&one), vec![0, 0xFD, 0xFC, 0x10]);
        let two = block_for(&[(2560, 1440, 144.0), (1920, 1080, 60.0)]);
        assert_eq!(tags(&two), vec![0, 0, 0xFD, 0xFC]);
        assert_checksums(&two);
    }

    #[test]
    fn range_limits_cover_all_timings() {
        let a = dtd::fit(&cvt_rb2(1920, 1080, 60.0).unwrap()).unwrap();
        let b = dtd::fit(&cvt_rb2(2560, 1440, 144.0).unwrap()).unwrap();
        let r = RangeLimits::covering(&[a, b]).unwrap();
        assert_eq!(
            (r.min_v_hz, r.max_v_hz),
            (60, 144),
            "1080p60 RB2 is exactly 60.000 Hz"
        );
        assert!(r.min_h_khz <= 66 && r.max_h_khz >= 222);
        assert_eq!(r.max_clock_10mhz, 59, "586.6 MHz rounds up to 590");
    }

    #[test]
    fn range_limits_use_offsets_above_255() {
        let r = RangeLimits {
            min_v_hz: 60,
            max_v_hz: 300,
            min_h_khz: 260,
            max_h_khz: 400,
            max_clock_10mhz: 60,
        };
        let d = r.encode(Revision::V1_4);
        assert_eq!(d[4], 0x02 | 0x08 | 0x04, "v max, h max and h min offsets");
        assert_eq!(&d[5..9], &[60, 45, 5, 145]);
    }

    #[test]
    fn edid_1_3_fields() {
        let b = block_rev(Revision::V1_3, &[(1920, 1080, 60.0)]);
        assert_checksums(&b);
        assert_eq!((b[18], b[19]), (1, 3));
        assert_eq!(b[20], 0x80, "1.3: digital, reserved bits clear");
        assert_eq!(b[24], 0x0E, "sRGB + preferred timing + RGB colour display");
        assert_eq!(b[35], 0x20, "640×480@60 established timing");
        let range = &b[54 + 18..54 + 36];
        assert_eq!(range[3], 0xFD);
        assert_eq!(range[4], 0, "1.3 has no +255 offsets");
        assert_eq!(range[10], 0x00, "1.3 class: default GTF");
    }

    #[test]
    fn edid_1_3_range_limits_cap_at_255() {
        let r = RangeLimits {
            min_v_hz: 60,
            max_v_hz: 300,
            min_h_khz: 31,
            max_h_khz: 400,
            max_clock_10mhz: 60,
        };
        let d = r.encode(Revision::V1_3);
        assert_eq!(&d[4..11], &[0, 60, 255, 31, 255, 60, 0x00]);
    }

    #[test]
    fn name_descriptor_padding() {
        let d = name_descriptor("EDID Builder").unwrap();
        assert_eq!(&d[5..18], b"EDID Builder\n");
        let d = name_descriptor("TV").unwrap();
        assert_eq!(&d[5..18], b"TV\n          ");
        for bad in ["", "Fourteen chars", "trailing ", "tab\there", "naïve"] {
            assert!(name_descriptor(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn display_size_is_plausible() {
        assert_eq!(
            DisplaySizeCm::for_native(1920, 1080),
            DisplaySizeCm {
                width: 51,
                height: 29
            }
        );
        let small = DisplaySizeCm::for_native(640, 480);
        assert!(small.width >= 10 && small.height >= 10);
        let huge = DisplaySizeCm::for_native(30_000, 10_000);
        assert_eq!(huge.width, 255);
        // Mixed aspect ratios: every fitted image stays ≥ 100 mm on both sides
        // (found by tests/random_configs.rs: a portrait mode on a display
        // sized for a wide native mode came out 92 × 200 mm).
        let modes = [
            cvt_rb2(3191, 1552, 60.0).unwrap(),
            cvt_rb2(800, 1280, 60.0).unwrap(),
            cvt_rb2(4000, 480, 30.0).unwrap(),
        ];
        let d = DisplaySizeCm::for_modes(&modes);
        for t in &modes {
            let img = d.image_for(t);
            assert!(
                img.width >= 100 && img.height >= 100,
                "{}x{}: {img:?} on {d:?}",
                t.h_active,
                t.v_active
            );
        }
        // A single mode keeps the plain 96 DPI size.
        let one = [cvt_rb2(1920, 1080, 60.0).unwrap()];
        assert_eq!(
            DisplaySizeCm::for_modes(&one),
            DisplaySizeCm::for_native(1920, 1080)
        );
        // Image sizes fit the display and keep the mode's aspect ratio.
        let d = DisplaySizeCm::for_native(2560, 1600);
        let t = cvt_rb2(1920, 1080, 60.0).unwrap();
        let img = d.image_for(&t);
        assert_eq!(u32::from(img.width), u32::from(d.width) * 10);
        assert!(u32::from(img.height) <= u32::from(d.height) * 10);
    }

    #[test]
    fn manufacturer_id_packing() {
        assert_eq!(manufacturer_id(*b"LNX"), 0x31D8);
        assert_eq!(manufacturer_id(*b"AAA"), 0b0_00001_00001_00001);
    }
}
