//! EDID generation for custom display modes.
//!
//! Pure Rust, no I/O, no platform dependencies, so it can be compiled to
//! WASM for the frontend and tested natively against real EDID tooling.

pub mod base;
pub mod dtd;
pub mod timing;

use core::fmt;

use base::{BaseBlock, BaseBlockError, BitDepth, DisplaySizeCm, RangeLimits};
use dtd::DtdError;
use timing::{Timing, TimingError};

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
    /// The mode is valid but can't be stored anywhere the generator can
    /// currently write. Until the DisplayID extension (#5) exists, that
    /// means the 18-byte DTD limits.
    ModeDoesNotFit {
        index: usize,
        mode: Mode,
        reason: DtdError,
    },
    /// A base block field can't hold the configuration.
    BaseBlock(BaseBlockError),
    /// A feature that a later issue implements.
    NotImplemented(&'static str),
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
            Error::BaseBlock(e) => write!(f, "{e}"),
            Error::NotImplemented(what) => write!(f, "not implemented yet: {what}"),
        }
    }
}

impl std::error::Error for Error {}

/// Generate a complete EDID (base block plus extensions).
///
/// Currently supports what fits in the base block alone: up to
/// [`base::MAX_DTDS`] modes that each fit an 18-byte DTD, without HDR or VRR.
pub fn generate(config: &Config) -> Result<Vec<u8>, Error> {
    if config.modes.is_empty() {
        return Err(Error::NoModes);
    }
    if config.hdr.enabled {
        return Err(Error::NotImplemented("HDR (#7)"));
    }
    if config.vrr.is_some() {
        return Err(Error::NotImplemented("VRR (#8)"));
    }
    if config.modes.len() > base::MAX_DTDS {
        return Err(Error::NotImplemented(
            "more than 2 modes needs the CTA-861 extension block (#4, #6)",
        ));
    }

    let timings = config
        .modes
        .iter()
        .enumerate()
        .map(|(index, &mode)| mode_timing(index, mode))
        .collect::<Result<Vec<Timing>, Error>>()?;

    let native = &timings[0];
    let block = BaseBlock {
        range: RangeLimits::covering(&timings).map_err(Error::BaseBlock)?,
        display_size: DisplaySizeCm::for_native(native.h_active, native.v_active),
        dtds: timings,
        bit_depth: BitDepth::Bpc8,
        continuous_frequency: false,
        name: base::DEFAULT_NAME.into(),
        extension_count: 0,
    };
    Ok(block.encode().map_err(Error::BaseBlock)?.to_vec())
}

fn mode_timing(index: usize, mode: Mode) -> Result<Timing, Error> {
    let t = timing::cvt_rb2(mode.width.into(), mode.height.into(), mode.refresh_hz).map_err(
        |reason| Error::InvalidMode {
            index,
            mode,
            reason,
        },
    )?;
    dtd::fit(&t).map_err(|reason| Error::ModeDoesNotFit {
        index,
        mode,
        reason,
    })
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
        assert_eq!(edid.len(), 128);
        base::tests::assert_checksums(&edid);
    }

    #[test]
    fn errors_name_the_offending_mode() {
        let err =
            generate(&config(&[mode(1920, 1080, 60.0), mode(3840, 2160, 120.0)])).unwrap_err();
        assert!(matches!(err, Error::ModeDoesNotFit { index: 1, .. }));
        assert!(
            err.to_string()
                .starts_with("mode 2 (3840×2160@120) does not fit"),
            "{err}"
        );

        let err = generate(&config(&[mode(0, 1080, 60.0)])).unwrap_err();
        assert!(matches!(err, Error::InvalidMode { index: 0, .. }));
    }

    #[test]
    fn unimplemented_features_say_which_issue() {
        let mut c = config(&[mode(1920, 1080, 60.0)]);
        c.hdr.enabled = true;
        assert_eq!(generate(&c), Err(Error::NotImplemented("HDR (#7)")));
    }
}
