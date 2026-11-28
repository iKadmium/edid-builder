//! Layout planning: which mode goes in which block, and how many blocks.
//!
//! Kept separate from the byte encoders (`base`, `cta`, `dtd`, `displayid`)
//! so placement decisions can be tested on their own. [`plan`] decides,
//! [`Layout::encode`] writes.
//!
//! Every mode becomes a CVT-RB2 timing. Modes that fit an 18-byte DTD go,
//! in the user's order, to:
//!
//! 1. Base block (EDID 1.3): the first [`base::MAX_DTDS`].
//! 2. CTA-861 block 1: HDMI data blocks, then as many DTDs as fit.
//! 3. CTA-861 blocks 2+: DTDs only.
//!
//! Modes that don't fit a DTD (above 655.35 MHz, or more than 4095 pixels
//! or lines) go to DisplayID 2.0 blocks as exact Type VII timings, after
//! the CTA blocks (HDMI requires the first extension to be CTA-861). More
//! than one extension is signalled with the HDMI Forum EEODB.
//!
//! The native (first) mode is special, see `notes/displayid.md`:
//! - The base block's first DTD must be a native-resolution timing. If the
//!   native mode itself doesn't fit a DTD (e.g. 4K120), a *fallback* is used:
//!   native resolution at 60 Hz, halved until it fits (7680×4320 →
//!   3840×2160@60), the way real high-refresh monitors do it.
//! - With DisplayID present, its preferred timing is the native mode, as a
//!   duplicate when the native mode already sits in the base block.

use crate::base::{
    self, BaseBlock, BitDepth, DisplaySizeCm, MAX_RANGE_VALUE, RangeLimits, Revision,
};
use crate::cta::{CtaBlock, CtaRole, HdmiLevel};
use crate::displayid::{DisplayIdBlock, DisplayIdRole, DisplayIdTiming, DisplayParameters};
use crate::timing::{self, Timing};
use crate::{Config, Error, FitError, Mode, dtd};

/// Default total size limit: 4 blocks = 512 bytes.
///
/// EDID allows up to 256 blocks, but the more blocks, the more parsers and
/// buffers you meet that stop early. 512 bytes is still small next to real
/// HDMI 2.1 TVs (often 256–512 bytes). A larger budget is a #14 candidate.
pub const DEFAULT_MAX_BLOCKS: usize = 4;

/// A planned EDID, ready to encode.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub base: BaseBlock,
    pub cta: Vec<CtaBlock>,
    pub displayid: Vec<DisplayIdBlock>,
}

impl Layout {
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut edid = self.base.encode().map_err(Error::BaseBlock)?.to_vec();
        for block in &self.cta {
            edid.extend_from_slice(&block.encode().map_err(Error::Cta)?);
        }
        for block in &self.displayid {
            edid.extend_from_slice(&block.encode());
        }
        Ok(edid)
    }

    /// All DTD timings in order: base block, then CTA blocks.
    pub fn dtd_timings(&self) -> Vec<Timing> {
        let cta = self.cta.iter().flat_map(|c| c.dtds.iter().map(|(t, _)| *t));
        self.base.dtds.iter().copied().chain(cta).collect()
    }

    /// All DisplayID timings in order.
    pub fn displayid_timings(&self) -> Vec<DisplayIdTiming> {
        self.displayid
            .iter()
            .flat_map(|d| d.timings.iter().copied())
            .collect()
    }
}

/// One user mode after resolving.
#[derive(Debug, Clone, Copy)]
struct Resolved {
    /// Exact CVT-RB2 timing (1 kHz clock), as DisplayID carries it.
    exact: Timing,
    /// The DTD form, if it fits one.
    dtd: Option<Timing>,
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

    let modes = resolve(&config.modes)?;
    let native = modes[0];

    // Base block DTD 1: the native mode, or a native-resolution fallback.
    // If the user listed the fallback themselves, use their entry.
    let (first_dtd, fallback_from_user) = match native.dtd {
        Some(t) => (t, None),
        None => {
            let fallback = fallback_for(&native.exact).ok_or(Error::ModeDoesNotFit {
                index: 0,
                mode: config.modes[0],
                reason: FitError::NoBaseTiming,
            })?;
            let listed = modes.iter().position(|m| m.dtd == Some(fallback));
            (fallback, listed)
        }
    };

    // Split into DTD and DisplayID pools in list order, checking the block
    // budget after each mode so the error names the first one that doesn't fit.
    let mut dtds = vec![first_dtd];
    let mut did: Vec<DisplayIdTiming> = Vec::new();
    let mut all_timings = vec![first_dtd];
    let hdmi = HdmiLevel::for_clock(
        modes
            .iter()
            .map(|m| m.exact.pixel_clock_khz)
            .chain([first_dtd.pixel_clock_khz])
            .max()
            .unwrap_or(0),
    );
    let max_extensions = max_blocks.saturating_sub(1).max(1);
    for (index, m) in modes.iter().enumerate() {
        match m.dtd {
            Some(_) if index == 0 => {}                        // already DTD 1
            Some(_) if Some(index) == fallback_from_user => {} // is DTD 1
            Some(t) => {
                dtds.push(t);
                all_timings.push(t);
            }
            None => {
                if did.is_empty() && index != 0 {
                    // Native already sits in the base block: repeat it as
                    // DisplayID's (required) preferred timing.
                    did.push(DisplayIdTiming {
                        timing: native.exact,
                        preferred: true,
                    });
                }
                did.push(DisplayIdTiming {
                    timing: m.exact,
                    preferred: index == 0,
                });
                all_timings.push(m.exact);
            }
        }
        if extensions_needed(dtds.len(), did.len(), hdmi) > max_extensions {
            return Err(Error::OverBudget {
                index,
                mode: config.modes[index],
                max_modes: index,
                max_blocks,
            });
        }
    }

    let display_size = DisplaySizeCm::for_modes(&all_timings);
    // The range limits must also cover the mandatory 640×480@60 established timing.
    let mut covered = all_timings.clone();
    covered.push(base::DMT_640X480_60);
    let range = RangeLimits::covering(&covered).map_err(Error::BaseBlock)?;

    let cta_count = cta_blocks_needed(dtds.len(), hdmi);
    let did_count = displayid_blocks_needed(did.len());
    let total_extensions = (cta_count + did_count) as u8;

    let (base_dtds, mut rest) = dtds.split_at(dtds.len().min(base::MAX_DTDS));
    let mut cta = Vec::with_capacity(cta_count);
    for i in 0..cta_count {
        let role = if i == 0 {
            CtaRole::First {
                hdmi,
                total_extensions,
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

    let params = DisplayParameters {
        width_mm: u16::from(display_size.width) * 10,
        height_mm: u16::from(display_size.height) * 10,
        native_width: first_dtd.h_active as u16,
        native_height: first_dtd.v_active as u16,
    };
    let mut displayid = Vec::with_capacity(did_count);
    let mut rest = did.as_slice();
    for i in 0..did_count {
        let role = if i == 0 {
            DisplayIdRole::Base {
                extension_sections: (did_count - 1) as u8,
                params,
            }
        } else {
            DisplayIdRole::Extension
        };
        let (these, more) = rest.split_at(rest.len().min(DisplayIdBlock::capacity(role)));
        rest = more;
        displayid.push(DisplayIdBlock {
            role,
            timings: these.to_vec(),
        });
    }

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
    Ok(Layout {
        base,
        cta,
        displayid,
    })
}

/// Turn modes into timings, rejecting invalid, unrepresentable and
/// duplicate modes with the offending mode's index.
fn resolve(modes: &[Mode]) -> Result<Vec<Resolved>, Error> {
    let mut out: Vec<Resolved> = Vec::with_capacity(modes.len());
    for (index, &mode) in modes.iter().enumerate() {
        let exact = timing::cvt_rb2(mode.width.into(), mode.height.into(), mode.refresh_hz)
            .map_err(|reason| Error::InvalidMode {
                index,
                mode,
                reason,
            })?;
        // EDID 1.3 range limits top out at 255 (read as up to 510) Hz and
        // kHz, and they must cover every timing in the EDID.
        let h_khz = exact.pixel_clock_khz.div_ceil(exact.h_total());
        let v_hz = u64::from(exact.pixel_clock_khz) * 1000
            / (u64::from(exact.h_total()) * u64::from(exact.v_total()));
        if h_khz > u32::from(MAX_RANGE_VALUE) {
            return Err(Error::ModeDoesNotFit {
                index,
                mode,
                reason: FitError::HorizontalRate { khz: h_khz },
            });
        }
        if v_hz > u64::from(MAX_RANGE_VALUE) {
            return Err(Error::ModeDoesNotFit {
                index,
                mode,
                reason: FitError::VerticalRate { hz: v_hz as u32 },
            });
        }
        // Same timing = same mode, e.g. 59.94 and 59.940 or 60 and 60.0001.
        if let Some(first) = out.iter().position(|o| o.exact == exact) {
            return Err(Error::DuplicateMode { index, first, mode });
        }
        out.push(Resolved {
            exact,
            dtd: dtd::fit(&exact).ok(),
        });
    }
    Ok(out)
}

/// A DTD-representable stand-in for a native mode that doesn't fit one:
/// native resolution (halved until it fits) at the first refresh rate that
/// gives a valid DTD. 60 Hz first, then 120/240 Hz for tiny modes whose
/// clock would be under the 10 MHz DTD minimum, then 30 Hz.
fn fallback_for(native: &Timing) -> Option<Timing> {
    (0..8).find_map(|shift| {
        let (w, h) = (
            (native.h_active >> shift).max(1),
            (native.v_active >> shift).max(1),
        );
        [60.0, 120.0, 240.0, 30.0].into_iter().find_map(|hz| {
            timing::cvt_rb2(w, h, hz)
                .ok()
                .and_then(|t| dtd::fit(&t).ok())
        })
    })
}

/// DTDs that fit in the base block plus `extensions` CTA blocks.
fn dtd_capacity(hdmi: HdmiLevel, extensions: usize) -> usize {
    let first = CtaBlock::dtd_capacity(CtaRole::First {
        hdmi,
        total_extensions: 2,
    });
    let rest = CtaBlock::dtd_capacity(CtaRole::Continuation) * extensions.saturating_sub(1);
    base::MAX_DTDS + first + rest
}

/// CTA blocks for `dtds` DTDs. HDMI always needs at least one.
fn cta_blocks_needed(dtds: usize, hdmi: HdmiLevel) -> usize {
    (1..).find(|&n| dtd_capacity(hdmi, n) >= dtds).unwrap()
}

/// DisplayID blocks for `timings` Type VII timings.
fn displayid_blocks_needed(timings: usize) -> usize {
    let base = DisplayIdBlock::capacity(DisplayIdRole::Base {
        extension_sections: 0,
        params: DisplayParameters {
            width_mm: 0,
            height_mm: 0,
            native_width: 0,
            native_height: 0,
        },
    });
    match timings {
        0 => 0,
        n => {
            1 + n
                .saturating_sub(base)
                .div_ceil(DisplayIdBlock::capacity(DisplayIdRole::Extension))
        }
    }
}

fn extensions_needed(dtds: usize, displayid_timings: usize, hdmi: HdmiLevel) -> usize {
    cta_blocks_needed(dtds, hdmi) + displayid_blocks_needed(displayid_timings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::tests::assert_checksums;

    fn mode(width: u16, height: u16, refresh_hz: f32) -> Mode {
        Mode {
            width,
            height,
            refresh_hz,
        }
    }

    fn config(modes: &[Mode]) -> Config {
        Config {
            modes: modes.to_vec(),
            ..Config::default()
        }
    }

    fn modes(n: usize) -> Config {
        config(
            &(0..n)
                .map(|i| mode(1280 + 16 * i as u16, 720, 60.0))
                .collect::<Vec<_>>(),
        )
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
    fn dtd_modes_keep_input_order() {
        let layout = plan(&modes(12), DEFAULT_MAX_BLOCKS).unwrap();
        let widths: Vec<u32> = layout.dtd_timings().iter().map(|t| t.h_active).collect();
        assert_eq!(widths.len(), 12);
        assert!(widths.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(layout.base.dtds.len(), 2);
        assert_eq!(
            layout.cta[1].dtds[0].0.h_active,
            1280 + 16 * 8,
            "9th mode opens CTA block 2"
        );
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
    fn modes_beyond_dtd_limits_go_to_displayid_after_cta() {
        let c = config(&[
            mode(1920, 1080, 60.0),
            mode(2560, 1440, 165.0),
            mode(3840, 2160, 120.0),
        ]);
        let layout = plan(&c, DEFAULT_MAX_BLOCKS).unwrap();
        assert_eq!(layout.dtd_timings().len(), 1, "only 1080p60 fits a DTD");
        let did = layout.displayid_timings();
        let summary: Vec<(u32, bool)> = did
            .iter()
            .map(|t| (t.timing.h_active, t.preferred))
            .collect();
        assert_eq!(
            summary,
            vec![(1920, true), (2560, false), (3840, false)],
            "native repeated as preferred"
        );
        let edid = layout.encode().unwrap();
        assert_eq!(edid.len(), 384);
        assert_checksums(&edid);
        assert_eq!(
            (edid[128], edid[256]),
            (0x02, 0x70),
            "CTA first, then DisplayID"
        );
        assert_eq!(
            &edid[128 + 4..128 + 7],
            &[0xE2, 0x78, 2],
            "EEODB counts both"
        );
        assert_eq!(
            did[0].timing.pixel_clock_khz % 10,
            0,
            "1080p60 is a whole 10 kHz anyway"
        );
        assert_eq!(
            did[2].timing.pixel_clock_khz, 1_075_804,
            "DisplayID keeps the exact 1 kHz CVT clock (4K120)"
        );
    }

    #[test]
    fn native_beyond_dtd_limits_gets_a_native_resolution_fallback() {
        let c = config(&[mode(3840, 2160, 120.0), mode(1920, 1080, 120.0)]);
        let layout = plan(&c, DEFAULT_MAX_BLOCKS).unwrap();
        let dtds = layout.dtd_timings();
        assert_eq!(
            (dtds[0].h_active, dtds[0].v_active),
            (3840, 2160),
            "fallback: native resolution"
        );
        assert_eq!(dtds[0].refresh_mhz() / 1000, 59, "at 60 Hz (59.99x)");
        assert_eq!(dtds[1].h_active, 1920);
        let did = layout.displayid_timings();
        assert_eq!(did.len(), 1);
        assert!(
            did[0].preferred && did[0].timing.h_active == 3840,
            "native 4K120 is DisplayID's preferred"
        );
    }

    #[test]
    fn huge_native_falls_back_to_a_halved_resolution() {
        let layout = plan(&config(&[mode(7680, 4320, 60.0)]), DEFAULT_MAX_BLOCKS).unwrap();
        let first = layout.base.dtds[0];
        assert_eq!((first.h_active, first.v_active), (3840, 2160));
        let DisplayIdRole::Base { params, .. } = layout.displayid[0].role else {
            panic!()
        };
        assert_eq!(
            (params.native_width, params.native_height),
            (3840, 2160),
            "matches the base block"
        );
    }

    #[test]
    fn a_user_listed_fallback_is_not_repeated() {
        let c = config(&[mode(3840, 2160, 120.0), mode(3840, 2160, 60.0)]);
        let layout = plan(&c, DEFAULT_MAX_BLOCKS).unwrap();
        assert_eq!(layout.dtd_timings().len(), 1, "the listed 4K60 is DTD 1");
    }

    #[test]
    fn rates_edid_cannot_express_are_rejected_by_mode() {
        // 4K240: ~583 kHz horizontal, above the 510 kHz range-limit maximum.
        let err = plan(
            &config(&[mode(1920, 1080, 60.0), mode(3840, 2160, 240.0)]),
            4,
        )
        .unwrap_err();
        assert!(
            matches!(
                err,
                Error::ModeDoesNotFit {
                    index: 1,
                    reason: FitError::HorizontalRate { .. },
                    ..
                }
            ),
            "{err:?}"
        );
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
        // DisplayID blocks count too: base + CTA + DisplayID needs 3.
        let err = plan(
            &config(&[mode(1920, 1080, 60.0), mode(3840, 2160, 120.0)]),
            2,
        )
        .unwrap_err();
        assert!(matches!(err, Error::OverBudget { index: 1, .. }), "{err:?}");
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
        let mut c = modes(10);
        c.modes.push(mode(5120, 1440, 120.0));
        assert_eq!(
            plan(&c, 4).unwrap().encode().unwrap(),
            plan(&c, 4).unwrap().encode().unwrap()
        );
    }
}
