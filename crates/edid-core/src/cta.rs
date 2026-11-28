//! CTA-861 extension block (CTA-861-I §7.5, revision 3) carrying HDMI
//! identity and extra DTDs.

use core::fmt;

use crate::base::{BLOCK_LEN, checksum};
use crate::dtd::{self, DTD_LEN, DtdError, ImageSizeMm};
use crate::timing::Timing;

/// HDMI 1.4 VSDB maximum TMDS clock, the ceiling for the HDMI VSDB field.
pub const HDMI_1_4_MAX_TMDS_MHZ: u32 = 340;
/// HDMI 2.0 maximum TMDS character rate (HDMI Forum VSDB field ceiling).
pub const HDMI_2_0_MAX_TMDS_MHZ: u32 = 600;

/// HDMI capabilities to advertise, derived from the fastest mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdmiLevel {
    /// HDMI 1.4: HDMI VSDB, 340 MHz TMDS.
    Hdmi14,
    /// HDMI 2.0: plus the HDMI Forum VSDB at 600 MHz with SCDC.
    Hdmi20,
    /// HDMI 2.1: plus Fixed Rate Link, 12 Gbps × 4 lanes. edid-decode can't
    /// map FRL to a pixel clock, so it skips the TMDS check at this level.
    Hdmi21Frl,
}

impl HdmiLevel {
    /// The lowest level whose link can carry `max_pixel_clock_khz`. Kept as
    /// low as possible: advertising FRL to a driver on a real HDMI 2.0 port
    /// would only make it attempt FRL link training.
    pub fn for_clock(max_pixel_clock_khz: u32) -> Self {
        if max_pixel_clock_khz <= HDMI_1_4_MAX_TMDS_MHZ * 1000 {
            HdmiLevel::Hdmi14
        } else if max_pixel_clock_khz <= HDMI_2_0_MAX_TMDS_MHZ * 1000 {
            HdmiLevel::Hdmi20
        } else {
            HdmiLevel::Hdmi21Frl
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CtaError {
    Dtd {
        index: usize,
        error: DtdError,
    },
    /// Data blocks plus DTDs exceed the 123 usable bytes.
    TooManyDtds {
        count: usize,
        max: usize,
    },
}

impl fmt::Display for CtaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CtaError::Dtd { index, error } => write!(f, "CTA DTD {index}: {error}"),
            CtaError::TooManyDtds { count, max } => write!(
                f,
                "{count} timings don't fit in a CTA-861 block with these data blocks (max {max})"
            ),
        }
    }
}

/// Where a CTA block sits in the extension chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CtaRole {
    /// Block 1. Carries the data blocks: the HF-EEODB when there is more
    /// than one extension, then VCDB, HDMI VSDB and possibly the HDMI Forum VSDB.
    First {
        hdmi: HdmiLevel,
        /// Total extension blocks in the EDID. The base block says 1 when
        /// this is above 1, and the HF-EEODB says the real count.
        total_extensions: u8,
    },
    /// Blocks 2+: DTDs only.
    Continuation,
}

/// Everything in one CTA-861 extension block.
#[derive(Debug, Clone, PartialEq)]
pub struct CtaBlock {
    pub role: CtaRole,
    /// Total number of native DTDs across the whole EDID, counted from the
    /// base block's first DTD (byte 3, low nibble). We mark only the
    /// preferred mode as native: edid-decode warns about several.
    pub native_dtds: u8,
    /// Already [`dtd::fit`]ted, each with its image size.
    pub dtds: Vec<(Timing, ImageSizeMm)>,
}

/// Bytes available for data blocks + DTDs: 128 minus 4 header bytes and the
/// checksum.
const PAYLOAD_LEN: usize = BLOCK_LEN - 4 - 1;

impl CtaBlock {
    /// How many DTDs fit alongside the data blocks for `role`.
    pub fn dtd_capacity(role: CtaRole) -> usize {
        (PAYLOAD_LEN - data_blocks(role).len()) / DTD_LEN
    }

    pub fn encode(&self) -> Result<[u8; BLOCK_LEN], CtaError> {
        let blocks = data_blocks(self.role);
        let max = Self::dtd_capacity(self.role);
        if self.dtds.len() > max {
            return Err(CtaError::TooManyDtds {
                count: self.dtds.len(),
                max,
            });
        }

        let mut b = [0u8; BLOCK_LEN];
        b[0] = 0x02; // CTA-861 extension tag
        b[1] = 0x03; // revision 3 (required by HDMI)
        let dtd_offset = 4 + blocks.len();
        b[2] = dtd_offset as u8;
        // Byte 3 (CTA-861-I Table 56): bit 7 = IT formats underscanned by
        // default (edid-decode warns otherwise), bits 6–4 = basic audio and
        // YCbCr 4:4:4 / 4:2:2: none, RGB only, bits 3–0 = native DTD count.
        b[3] = 0x80 | (self.native_dtds & 0x0F);
        b[4..dtd_offset].copy_from_slice(&blocks);

        for (index, (t, size)) in self.dtds.iter().enumerate() {
            let at = dtd_offset + index * DTD_LEN;
            let d = dtd::encode(t, *size).map_err(|error| CtaError::Dtd { index, error })?;
            b[at..at + DTD_LEN].copy_from_slice(&d);
        }
        // Remaining bytes stay zero (padding), then the checksum.
        b[BLOCK_LEN - 1] = checksum(&b[..BLOCK_LEN - 1]);
        Ok(b)
    }
}

/// Data block collection for `role`, in order. The HF-EEODB must be the
/// first data block of block 1, and the HDMI Forum VSDB must immediately
/// follow the HDMI VSDB. Continuation blocks have none.
fn data_blocks(role: CtaRole) -> Vec<u8> {
    let CtaRole::First {
        hdmi,
        total_extensions,
    } = role
    else {
        return Vec::new();
    };
    let mut v = Vec::with_capacity(27);
    if total_extensions > 1 {
        v.extend_from_slice(&hf_eeodb(total_extensions));
    }
    v.extend_from_slice(&video_capability_data_block());
    v.extend_from_slice(&hdmi_vsdb());
    if hdmi != HdmiLevel::Hdmi14 {
        v.extend_from_slice(&hdmi_forum_vsdb(hdmi));
    }
    v
}

/// Data block header byte: tag code in bits 7–5, payload length in 4–0
/// (CTA-861-I §7.4).
const fn header(tag: u8, len: usize) -> u8 {
    (tag << 5) | (len as u8)
}

/// HDMI Forum EDID Extension Override Data Block (HDMI 2.1 §10.3.6,
/// extended tag 0x78). It lets an HDMI (EDID 1.3) sink have more than one
/// extension without a Block Map: the base block says 1 extension, this says
/// the real count. Linux honours it (`edid_hfeeodb_extension_block_count`).
fn hf_eeodb(total_extensions: u8) -> [u8; 3] {
    [header(7, 2), 0x78, total_extensions]
}

/// Video Capability Data Block (CTA-861-I §7.5.6, extended tag 0x00).
/// edid-decode fails a CTA block without it.
///
/// 0x4A = QS 1 (RGB quantization range selectable; required since
/// CTA-861-H), S_PT 00 (no data), S_IT 10 (IT always underscanned, matching
/// byte 3), S_CE 10 (CE always underscanned). A PC monitor's values.
fn video_capability_data_block() -> [u8; 3] {
    [header(7, 2), 0x00, 0x4A]
}

/// HDMI Vendor-Specific Data Block (HDMI 1.4b §8.3.2), IEEE OUI 00-0C-03,
/// stored little-endian.
///
/// Physical address 1.0.0.0, no deep colour (until HDR, #7), Max_TMDS_Clock
/// 340 MHz in 5 MHz units.
fn hdmi_vsdb() -> [u8; 8] {
    let payload = [
        0x03,
        0x0C,
        0x00, // OUI
        0x10,
        0x00, // physical address 1.0.0.0
        0x00, // Supports_AI / DC_xx / DVI_Dual: none
        (HDMI_1_4_MAX_TMDS_MHZ / 5) as u8,
    ];
    let mut b = [0u8; 8];
    b[0] = header(3, payload.len());
    b[1..].copy_from_slice(&payload);
    b
}

/// HDMI Forum Vendor-Specific Data Block (HDMI 2.1 §10.3.2), IEEE OUI
/// C4-5D-D8, stored little-endian.
///
/// Version 1; Max_TMDS_Character_Rate 600 MHz; SCDC_Present (mandatory
/// above 340 Mcsc); Max_FRL_Rate 6 (3/6 Gbps × 3 lanes, 6/8/10/12 Gbps ×
/// 4 lanes) only at [`HdmiLevel::Hdmi21Frl`].
fn hdmi_forum_vsdb(hdmi: HdmiLevel) -> [u8; 8] {
    let frl = if hdmi == HdmiLevel::Hdmi21Frl {
        6 << 4
    } else {
        0
    };
    let payload = [
        0xD8,
        0x5D,
        0xC4,                              // OUI
        0x01,                              // version
        (HDMI_2_0_MAX_TMDS_MHZ / 5) as u8, // max TMDS character rate
        0x80,                              // SCDC_Present
        frl,                               // Max_FRL_Rate (bits 7–4)
    ];
    let mut b = [0u8; 8];
    b[0] = header(3, payload.len());
    b[1..].copy_from_slice(&payload);
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::tests::assert_checksums;
    use crate::timing::cvt_rb2;

    fn first(hdmi: HdmiLevel, total_extensions: u8) -> CtaRole {
        CtaRole::First {
            hdmi,
            total_extensions,
        }
    }

    fn fitted(w: u32, h: u32, hz: f32) -> (Timing, ImageSizeMm) {
        (
            dtd::fit(&cvt_rb2(w, h, hz).unwrap()).unwrap(),
            ImageSizeMm {
                width: 600,
                height: 340,
            },
        )
    }

    #[test]
    fn hdmi_level_follows_the_fastest_clock() {
        assert_eq!(HdmiLevel::for_clock(340_000), HdmiLevel::Hdmi14);
        assert_eq!(HdmiLevel::for_clock(340_010), HdmiLevel::Hdmi20);
        assert_eq!(HdmiLevel::for_clock(600_000), HdmiLevel::Hdmi20);
        assert_eq!(HdmiLevel::for_clock(600_010), HdmiLevel::Hdmi21Frl);
    }

    #[test]
    fn hdmi_1_4_layout() {
        let block = CtaBlock {
            role: first(HdmiLevel::Hdmi14, 1),
            native_dtds: 1,
            dtds: vec![fitted(1280, 800, 60.0)],
        }
        .encode()
        .unwrap();
        assert_checksums(&block);
        assert_eq!(&block[0..4], &[0x02, 0x03, 4 + 3 + 8, 0x81]);
        assert_eq!(&block[4..7], &[0xE2, 0x00, 0x4A], "VCDB");
        assert_eq!(
            &block[7..15],
            &[0x67, 0x03, 0x0C, 0x00, 0x10, 0x00, 0x00, 68],
            "HDMI VSDB"
        );
        assert_ne!(&block[15..17], &[0, 0], "first DTD starts at the offset");
        assert!(block[15 + 18..127].iter().all(|&b| b == 0), "zero padding");
    }

    #[test]
    fn hdmi_forum_vsdb_follows_hdmi_vsdb() {
        let b = data_blocks(first(HdmiLevel::Hdmi20, 1));
        assert_eq!(&b[11..19], &[0x67, 0xD8, 0x5D, 0xC4, 0x01, 120, 0x80, 0x00]);
        let b = data_blocks(first(HdmiLevel::Hdmi21Frl, 1));
        assert_eq!(b[18], 0x60, "Max_FRL_Rate 6");
    }

    #[test]
    fn capacity() {
        // 123 payload bytes; data blocks 11 (HDMI 1.4) / 19 (HDMI 2.x), +3 with EEODB.
        assert_eq!(CtaBlock::dtd_capacity(first(HdmiLevel::Hdmi14, 1)), 6);
        assert_eq!(CtaBlock::dtd_capacity(first(HdmiLevel::Hdmi20, 1)), 5);
        assert_eq!(CtaBlock::dtd_capacity(first(HdmiLevel::Hdmi14, 3)), 6);
        assert_eq!(CtaBlock::dtd_capacity(first(HdmiLevel::Hdmi20, 3)), 5);
        assert_eq!(CtaBlock::dtd_capacity(CtaRole::Continuation), 6);
        let too_many = CtaBlock {
            role: first(HdmiLevel::Hdmi20, 1),
            native_dtds: 1,
            dtds: vec![fitted(1280, 800, 60.0); 6],
        };
        assert_eq!(
            too_many.encode(),
            Err(CtaError::TooManyDtds { count: 6, max: 5 })
        );
    }

    #[test]
    fn eeodb_is_the_first_data_block_when_needed() {
        assert_eq!(
            &data_blocks(first(HdmiLevel::Hdmi14, 3))[..3],
            &[0xE2, 0x78, 3]
        );
        assert_eq!(
            data_blocks(first(HdmiLevel::Hdmi14, 1))[1],
            0x00,
            "no EEODB for 1 extension: VCDB first"
        );
    }

    #[test]
    fn continuation_blocks_hold_only_dtds() {
        let b = CtaBlock {
            role: CtaRole::Continuation,
            native_dtds: 1,
            dtds: vec![fitted(1280, 800, 60.0); 6],
        }
        .encode()
        .unwrap();
        assert_checksums(&b);
        assert_eq!(
            &b[0..4],
            &[0x02, 0x03, 4, 0x81],
            "offset 4: no data blocks; byte 3 as block 1"
        );
        assert_eq!(b[4 + 6 * 18], 0, "padding after six DTDs");
    }
}
