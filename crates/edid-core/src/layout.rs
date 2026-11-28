//! Layout planning: which mode goes in which block, and how many blocks.
//!
//! Kept separate from the byte encoders (`base`, `cta`, `dtd`) so placement
//! decisions can be tested on their own. [`plan`] decides, [`Layout::encode`]
//! writes.
//!
//! Placement order is the user's mode order, so the most important modes
//! (listed first) land in the blocks every parser reads:
//!
//! 1. Base block: the first [`base::MAX_DTDS`] modes (the first is preferred
//!    and native).
//! 2. CTA-861 block 1: HDMI data blocks, then as many DTDs as fit.
//! 3. CTA-861 blocks 2+: DTDs only, signalled with the HDMI Forum EEODB,
//!    since EDID 1.3 (required by HDMI) otherwise needs a Block Map for
//!    more than 2 blocks.

use crate::base::{self, BaseBlock, BitDepth, DisplaySizeCm, RangeLimits, Revision};
use crate::cta::{CtaBlock, CtaRole, HdmiLevel};
use crate::timing::{self, Timing};
use crate::{Config, Error, Mode, dtd};

/// Default total size limit: 4 blocks = 512 bytes (base + 3 CTA-861).
///
/// EDID allows up to 256 blocks, but the more blocks, the more parsers and
/// buffers you meet that stop early. 512 bytes holds 19–20 modes and is
/// still small next to real HDMI 2.1 TVs (often 256–512 bytes).
/// A larger budget is a #14 (Advanced) candidate.
pub const DEFAULT_MAX_BLOCKS: usize = 4;

/// A planned EDID, ready to encode.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub base: BaseBlock,
    pub cta: Vec<CtaBlock>,
}

impl Layout {
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut edid = self.base.encode().map_err(Error::BaseBlock)?.to_vec();
        for block in &self.cta {
            edid.extend_from_slice(&block.encode().map_err(Error::Cta)?);
        }
        Ok(edid)
    }

    /// Where each mode ended up, in input order: `(block index, slot)`.
    pub fn placement(&self) -> Vec<(usize, usize)> {
        let base = (0..self.base.dtds.len()).map(|slot| (0, slot));
        let cta = self
            .cta
            .iter()
            .enumerate()
            .flat_map(|(b, block)| (0..block.dtds.len()).map(move |slot| (b + 1, slot)));
        base.chain(cta).collect()
    }
}

/// Plan an EDID for `config` within `max_blocks` 128-byte blocks.
pub fn plan(config: &Config, max_blocks: usize) -> Result<Layout, Error> {
    if config.modes.is_empty() {
        return Err(Error::NoModes);
    }
    if config.hdr.enabled {
        return Err(Error::NotImplemented("HDR (#7)"));
    }
    if config.vrr.is_some() {
        return Err(Error::NotImplemented("VRR (#8)"));
    }

    let timings = resolve(&config.modes)?;

    // HDMI level is set by the fastest mode; it decides block 1's data
    // blocks and therefore its capacity.
    let max_clock = timings.iter().map(|t| t.pixel_clock_khz).max().unwrap_or(0);
    let hdmi = HdmiLevel::for_clock(max_clock);

    let extensions = extensions_needed(timings.len(), hdmi);
    let max_extensions = max_blocks.saturating_sub(1).max(1);
    if extensions > max_extensions {
        let index = capacity(hdmi, max_extensions);
        return Err(Error::OverBudget {
            index,
            mode: config.modes[index],
            max_modes: index,
            max_blocks,
        });
    }

    let native = timings[0];
    let display_size = DisplaySizeCm::for_native(native.h_active, native.v_active);
    // The range limits must also cover the mandatory 640×480@60 established timing.
    let mut covered = timings.clone();
    covered.push(base::DMT_640X480_60);
    let range = RangeLimits::covering(&covered).map_err(Error::BaseBlock)?;

    let (base_dtds, mut rest) = timings.split_at(timings.len().min(base::MAX_DTDS));
    let mut cta = Vec::with_capacity(extensions);
    for i in 0..extensions {
        let role = if i == 0 {
            CtaRole::First {
                hdmi,
                total_extensions: extensions as u8,
            }
        } else {
            CtaRole::Continuation
        };
        let (these, more) = rest.split_at(rest.len().min(CtaBlock::dtd_capacity(role)));
        rest = more;
        cta.push(CtaBlock {
            role,
            native_dtds: 1,
            dtds: these
                .iter()
                .map(|t| (*t, display_size.image_for(t)))
                .collect(),
        });
    }
    debug_assert!(rest.is_empty());

    let base = BaseBlock {
        revision: Revision::V1_3,
        dtds: base_dtds.to_vec(),
        established_640x480: true,
        range,
        display_size,
        bit_depth: BitDepth::Bpc8,
        continuous_frequency: false,
        name: base::DEFAULT_NAME.into(),
        // With more than one extension the HF-EEODB carries the real count.
        extension_count: 1,
    };
    Ok(Layout { base, cta })
}

/// Turn modes into DTD-ready timings, rejecting invalid, unrepresentable and
/// duplicate modes with the offending mode's index.
fn resolve(modes: &[Mode]) -> Result<Vec<Timing>, Error> {
    let mut timings: Vec<Timing> = Vec::with_capacity(modes.len());
    for (index, &mode) in modes.iter().enumerate() {
        let t = timing::cvt_rb2(mode.width.into(), mode.height.into(), mode.refresh_hz).map_err(
            |reason| Error::InvalidMode {
                index,
                mode,
                reason,
            },
        )?;
        let t = dtd::fit(&t).map_err(|reason| Error::ModeDoesNotFit {
            index,
            mode,
            reason,
        })?;
        // Same timing = same mode, e.g. 59.94 and 59.940 or 60 and 60.0001.
        if let Some(first) = timings.iter().position(|o| *o == t) {
            return Err(Error::DuplicateMode { index, first, mode });
        }
        timings.push(t);
    }
    Ok(timings)
}

/// Modes that fit in the base block plus `extensions` CTA blocks.
fn capacity(hdmi: HdmiLevel, extensions: usize) -> usize {
    let first = CtaBlock::dtd_capacity(CtaRole::First {
        hdmi,
        total_extensions: extensions.max(1) as u8,
    });
    let rest = CtaBlock::dtd_capacity(CtaRole::Continuation) * extensions.saturating_sub(1);
    base::MAX_DTDS + first + rest
}

/// CTA blocks needed for `modes` modes. HDMI always needs at least one.
fn extensions_needed(modes: usize, hdmi: HdmiLevel) -> usize {
    (1..).find(|&n| capacity(hdmi, n) >= modes).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::tests::assert_checksums;

    fn modes(n: usize) -> Config {
        Config {
            modes: (0..n)
                .map(|i| Mode {
                    width: 1280 + 16 * i as u16,
                    height: 720,
                    refresh_hz: 60.0,
                })
                .collect(),
            ..Config::default()
        }
    }

    #[test]
    fn block_count_grows_with_modes() {
        let blocks = |n| plan(&modes(n), DEFAULT_MAX_BLOCKS).unwrap().cta.len() + 1;
        assert_eq!(blocks(1), 2);
        assert_eq!(blocks(8), 2, "2 base + 6 in CTA block 1 (HDMI 1.4)");
        assert_eq!(blocks(9), 3);
        assert_eq!(blocks(14), 3);
        assert_eq!(blocks(15), 4);
        assert_eq!(blocks(20), 4);
    }

    #[test]
    fn modes_keep_input_order() {
        let layout = plan(&modes(12), DEFAULT_MAX_BLOCKS).unwrap();
        let p = layout.placement();
        assert_eq!(p.len(), 12);
        assert_eq!(&p[..3], &[(0, 0), (0, 1), (1, 0)]);
        assert_eq!(p[8], (2, 0), "9th mode opens CTA block 2");
        let widths: Vec<u32> = layout
            .base
            .dtds
            .iter()
            .chain(
                layout
                    .cta
                    .iter()
                    .flat_map(|c| c.dtds.iter().map(|(t, _)| t)),
            )
            .map(|t| t.h_active)
            .collect();
        assert!(widths.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn eeodb_only_with_more_than_one_extension() {
        let one = plan(&modes(8), DEFAULT_MAX_BLOCKS)
            .unwrap()
            .encode()
            .unwrap();
        assert_eq!(one.len(), 256);
        assert_eq!(one[126], 1);
        assert_eq!(one[128 + 5], 0x00, "VCDB first, no EEODB");

        let three = plan(&modes(14), DEFAULT_MAX_BLOCKS)
            .unwrap()
            .encode()
            .unwrap();
        assert_eq!(three.len(), 384);
        assert_checksums(&three);
        assert_eq!(three[126], 1, "base block says 1, EEODB says 2");
        assert_eq!(&three[128 + 4..128 + 7], &[0xE2, 0x78, 2]);
        assert_eq!(three[256 + 2], 4, "continuation block: DTDs only");
    }

    #[test]
    fn over_budget_names_the_first_mode_that_does_not_fit() {
        let err = plan(&modes(21), DEFAULT_MAX_BLOCKS).unwrap_err();
        assert!(
            matches!(
                err,
                Error::OverBudget {
                    index: 20,
                    max_modes: 20,
                    max_blocks: 4,
                    ..
                }
            ),
            "{err:?}"
        );
        let err = plan(&modes(9), 2).unwrap_err();
        assert!(matches!(err, Error::OverBudget { index: 8, .. }), "{err:?}");
    }

    #[test]
    fn duplicates_are_rejected_with_both_positions() {
        let mut c = modes(3);
        c.modes.push(Mode {
            refresh_hz: 60.000_1,
            ..c.modes[1]
        });
        assert!(matches!(
            plan(&c, DEFAULT_MAX_BLOCKS),
            Err(Error::DuplicateMode {
                index: 3,
                first: 1,
                ..
            })
        ));
    }

    #[test]
    fn deterministic() {
        let c = modes(17);
        assert_eq!(
            plan(&c, 4).unwrap().encode().unwrap(),
            plan(&c, 4).unwrap().encode().unwrap()
        );
    }
}
