//! Base-block-only EDIDs must pass `edid-decode --check` cleanly (#3), and
//! every requested mode must come back out as a DTD.

mod common;

use edid_core::timing::cvt_rb2;
use edid_core::{Config, Mode, generate};

fn mode(width: u16, height: u16, refresh_hz: f32) -> Mode {
    Mode {
        width,
        height,
        refresh_hz,
    }
}

/// `(width, height, refresh_hz)`
type Modes = &'static [(u16, u16, f32)];

const CASES: &[(&str, Modes)] = &[
    ("1080p60", &[(1920, 1080, 60.0)]),
    ("1080p59.94", &[(1920, 1080, 59.94)]),
    ("1080p165-front-porch-capped", &[(1920, 1080, 165.0)]),
    ("4k60", &[(3840, 2160, 60.0)]),
    ("2560x1600@120", &[(2560, 1600, 120.0)]),
    ("steam-deck-1280x800@90", &[(1280, 800, 90.0)]),
    ("ipad-2732x2048@60", &[(2732, 2048, 60.0)]),
    ("phone-2400x1080@120", &[(2400, 1080, 120.0)]),
    ("portrait-1080x1920@60", &[(1080, 1920, 60.0)]),
    ("vga-640x480@60", &[(640, 480, 60.0)]),
    (
        "two-modes-1440p144-1080p60",
        &[(2560, 1440, 144.0), (1920, 1080, 60.0)],
    ),
    (
        "two-modes-4k60-steam-deck",
        &[(3840, 2160, 60.0), (1280, 800, 60.0)],
    ),
];

#[test]
fn base_block_passes_edid_decode_check() {
    // Generate everything first so a generator error fails even without
    // edid-decode installed.
    let edids: Vec<Vec<u8>> = CASES
        .iter()
        .map(|&(name, modes)| {
            let config = Config {
                modes: modes.iter().map(|&(w, h, hz)| mode(w, h, hz)).collect(),
                ..Config::default()
            };
            generate(&config).unwrap_or_else(|e| panic!("{name}: {e}"))
        })
        .collect();

    let Some(bin) = common::edid_decode() else {
        return;
    };
    for (&(name, modes), edid) in CASES.iter().zip(&edids) {
        let checked = common::check_clean(&bin, name, edid);

        assert_eq!(
            checked.dtds.len(),
            modes.len(),
            "{name}: DTD count\n{}",
            checked.output
        );
        for (&(w, h, hz), &(dw, dh, dhz)) in modes.iter().zip(&checked.dtds) {
            assert_eq!((dw, dh), (u32::from(w), u32::from(h)), "{name}: DTD size");
            // DTD clocks are rounded down to 10 kHz, which costs up to
            // 10 kHz / clock of the refresh rate (≈ 0.05 % for 640×480@60
            // at 21.4 MHz), plus CVT's own 1 kHz floor. Never faster.
            let clock_khz = f64::from(cvt_rb2(w.into(), h.into(), hz).unwrap().pixel_clock_khz);
            let allowed = 10.0 / clock_khz + 1e-5;
            let err = (f64::from(hz) - dhz) / f64::from(hz);
            assert!(
                // 59.94 is really 59.94006 (60 × 1000/1001), hence a hair of slack below 0.
                (-1e-5..=allowed).contains(&err),
                "{name}: {w}x{h} requested {hz} Hz, decoded {dhz} Hz (allowed −{:.4} %)",
                allowed * 100.0
            );
        }
    }
}
