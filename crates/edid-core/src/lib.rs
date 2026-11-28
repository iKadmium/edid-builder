//! EDID generation for custom display modes.
//!
//! Pure Rust, no I/O, no platform dependencies, so it can be compiled to
//! WASM for the frontend and tested natively against real EDID tooling.

pub mod base;
pub mod cta;
pub mod displayid;
pub mod dtd;
pub mod layout;
pub mod timing;

use core::fmt;

use base::BaseBlockError;
use cta::CtaError;
use timing::TimingError;

/// A display mode as the user thinks about it. Timings (porches, sync,
/// pixel clock) are derived internally; the user never supplies them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mode {
    pub width: u16,
    pub height: u16,
    pub refresh_hz: f32,
}

/// HDR10 / HLG advertisement.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Hdr {
    pub enabled: bool,
}

/// Variable refresh rate range advertisement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vrr {
    pub min_hz: u16,
    pub max_hz: u16,
}

/// Everything needed to generate an EDID.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Config {
    /// First mode is the preferred (native) mode.
    pub modes: Vec<Mode>,
    pub hdr: Hdr,
    pub vrr: Option<Vrr>,
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}×{}@{}", self.width, self.height, self.refresh_hz)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    NoModes,
    /// The mode can't be turned into a timing at all.
    InvalidMode {
        index: usize,
        mode: Mode,
        reason: TimingError,
    },
    /// The mode is valid but no EDID structure can describe it.
    ModeDoesNotFit {
        index: usize,
        mode: Mode,
        reason: FitError,
    },
    /// The same mode (same timing) is listed twice.
    DuplicateMode {
        index: usize,
        first: usize,
        mode: Mode,
    },
    /// More modes than the block budget holds. `index` is the first mode
    /// that doesn't fit; modes are placed in list order.
    OverBudget {
        index: usize,
        mode: Mode,
        max_modes: usize,
        max_blocks: usize,
    },
    /// A base block field can't hold the configuration.
    BaseBlock(BaseBlockError),
    /// The CTA-861 extension can't hold the configuration.
    Cta(CtaError),
    /// A feature that a later issue implements.
    NotImplemented(&'static str),
}

/// Why a valid mode can't go in an EDID at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitError {
    /// Horizontal rate above 510 kHz. The base block's range limits must
    /// cover every timing, and EDID 1.3 (HDMI) can't express more. E.g. 4K240.
    HorizontalRate { khz: u32 },
    /// Vertical rate above 510 Hz, the same limit.
    VerticalRate { hz: u32 },
    /// The native (first) mode doesn't fit an 18-byte DTD, and no
    /// native-resolution stand-in does either (it is too small even at 240 Hz
    /// for the 10 MHz minimum).
    NoBaseTiming,
}

impl fmt::Display for FitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FitError::HorizontalRate { khz } => write!(
                f,
                "its horizontal rate of {khz} kHz is above the EDID maximum of 510 kHz"
            ),
            FitError::VerticalRate { hz } => {
                write!(
                    f,
                    "its refresh rate of {hz} Hz is above the EDID maximum of 510 Hz"
                )
            }
            FitError::NoBaseTiming => write!(
                f,
                "it is too small for the base block's detailed timing (pixel clock under 10 MHz)"
            ),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoModes => write!(f, "add at least one mode"),
            Error::InvalidMode {
                index,
                mode,
                reason,
            } => {
                write!(f, "mode {} ({mode}): {reason}", index + 1)
            }
            Error::ModeDoesNotFit {
                index,
                mode,
                reason,
            } => {
                write!(f, "mode {} ({mode}) does not fit: {reason}", index + 1)
            }
            Error::DuplicateMode { index, first, mode } => write!(
                f,
                "mode {} ({mode}) is the same as mode {}",
                index + 1,
                first + 1
            ),
            Error::OverBudget {
                index,
                mode,
                max_modes,
                max_blocks,
            } => write!(
                f,
                "mode {} ({mode}) does not fit: an EDID of {max_blocks} blocks holds at most \
                 {max_modes} modes at this HDMI level",
                index + 1
            ),
            Error::BaseBlock(e) => write!(f, "{e}"),
            Error::Cta(e) => write!(f, "{e}"),
            Error::NotImplemented(what) => write!(f, "not implemented yet: {what}"),
        }
    }
}

impl std::error::Error for Error {}

/// Generate a complete EDID (base block plus extensions).
///
/// See [`layout`] for where modes go. Every mode must currently fit an
/// 18-byte DTD (DisplayID is #5), and HDR/VRR aren't implemented yet.
pub fn generate(config: &Config) -> Result<Vec<u8>, Error> {
    layout::plan(config, layout::DEFAULT_MAX_BLOCKS)?.encode()
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn rejects_empty_mode_list() {
        assert_eq!(generate(&Config::default()), Err(Error::NoModes));
    }

    #[test]
    fn generates_a_base_block() {
        let edid = generate(&config(&[mode(1920, 1080, 60.0)])).unwrap();
        assert_eq!(edid.len(), 256, "base + CTA");
        base::tests::assert_checksums(&edid);
        assert_eq!((edid[18], edid[19]), (1, 3), "HDMI requires EDID 1.3");
        assert_eq!(edid[126], 1);
        assert_eq!(edid[128], 0x02, "CTA-861 extension");
    }

    #[test]
    fn errors_name_the_offending_mode() {
        let err =
            generate(&config(&[mode(1920, 1080, 60.0), mode(3840, 2160, 240.0)])).unwrap_err();
        assert!(matches!(err, Error::ModeDoesNotFit { index: 1, .. }));
        assert!(
            err.to_string()
                .starts_with("mode 2 (3840×2160@240) does not fit: its horizontal rate of 583 kHz"),
            "{err}"
        );

        let err = generate(&config(&[mode(0, 1080, 60.0)])).unwrap_err();
        assert!(matches!(err, Error::InvalidMode { index: 0, .. }));
    }

    #[test]
    fn modes_beyond_the_budget_are_not_dropped() {
        let modes: Vec<Mode> = (0..21).map(|i| mode(1280 + i * 16, 720, 60.0)).collect();
        let err = generate(&config(&modes)).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("mode 21 (1600×720@60) does not fit"),
            "{err}"
        );
        assert!(
            generate(&config(&modes[..20])).is_ok(),
            "4 blocks hold 2 + 6 + 6 + 6"
        );
    }

    #[test]
    fn unimplemented_features_say_which_issue() {
        let mut c = config(&[mode(1920, 1080, 60.0)]);
        c.hdr.enabled = true;
        assert_eq!(generate(&c), Err(Error::NotImplemented("HDR (#7)")));
    }
}
