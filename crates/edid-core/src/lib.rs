//! EDID generation for custom display modes.
//!
//! Pure Rust, no I/O, no platform dependencies, so it can be compiled to
//! WASM for the frontend and tested natively against real EDID tooling.

pub mod timing;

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

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    NoModes,
    NotImplemented,
}

/// Generate a complete EDID (base block plus extensions).
pub fn generate(config: &Config) -> Result<Vec<u8>, Error> {
    if config.modes.is_empty() {
        return Err(Error::NoModes);
    }
    Err(Error::NotImplemented)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_mode_list() {
        assert_eq!(generate(&Config::default()), Err(Error::NoModes));
    }
}
