//! CVT-RB2 timings must match `edid-decode --cvt ... rb=2` (#2).

mod common;

use edid_core::timing::{Refresh, Timing, cvt_rb2};

/// Timing fields parsed from edid-decode's detailed timing printout:
///
/// ```text
/// CVT:  1920x1080    59.999760 Hz  16:9    66.660 kHz    133.320000 MHz (RBv2)
///                Hfront    8 Hsync  32 Hback   40 Hpol P
///                Vfront   17 Vsync   8 Vback    6 Vpol N
/// ```
#[derive(Debug, PartialEq)]
struct Decoded {
    h_active: u32,
    v_active: u32,
    pixel_clock_khz: u32,
    h: (u32, u32, u32, bool),
    v: (u32, u32, u32, bool),
}

fn field(words: &[&str], name: &str) -> u32 {
    let i = words
        .iter()
        .position(|w| *w == name)
        .unwrap_or_else(|| panic!("no {name}"));
    words[i + 1]
        .parse()
        .unwrap_or_else(|e| panic!("bad {name}: {e}"))
}

fn polarity(words: &[&str], name: &str) -> bool {
    let i = words
        .iter()
        .position(|w| *w == name)
        .unwrap_or_else(|| panic!("no {name}"));
    match words[i + 1] {
        "P" => true,
        "N" => false,
        other => panic!("bad {name}: {other}"),
    }
}

fn parse(out: &str) -> Decoded {
    let summary = out
        .lines()
        .find(|l| l.starts_with("CVT:"))
        .expect("CVT: line");
    let words: Vec<&str> = summary.split_whitespace().collect();
    let (w, h) = words[1].split_once('x').expect("WxH");
    let mhz_idx = words.iter().position(|w| *w == "MHz").expect("MHz");
    let mhz: f64 = words[mhz_idx - 1].parse().expect("MHz value");

    let hline: Vec<&str> = out
        .lines()
        .find(|l| l.contains("Hfront"))
        .expect("Hfront")
        .split_whitespace()
        .collect();
    let vline: Vec<&str> = out
        .lines()
        .find(|l| l.contains("Vfront"))
        .expect("Vfront")
        .split_whitespace()
        .collect();

    Decoded {
        h_active: w.parse().unwrap(),
        v_active: h.parse().unwrap(),
        pixel_clock_khz: (mhz * 1000.0).round() as u32,
        h: (
            field(&hline, "Hfront"),
            field(&hline, "Hsync"),
            field(&hline, "Hback"),
            polarity(&hline, "Hpol"),
        ),
        v: (
            field(&vline, "Vfront"),
            field(&vline, "Vsync"),
            field(&vline, "Vback"),
            polarity(&vline, "Vpol"),
        ),
    }
}

fn ours(t: &Timing) -> Decoded {
    Decoded {
        h_active: t.h_active,
        v_active: t.v_active,
        pixel_clock_khz: t.pixel_clock_khz,
        h: (t.h_front_porch, t.h_sync, t.h_back_porch, t.h_sync_positive),
        v: (t.v_front_porch, t.v_sync, t.v_back_porch, t.v_sync_positive),
    }
}

const RESOLUTIONS: &[(u32, u32)] = &[
    (1280, 800),
    (1920, 1080),
    (2560, 1440),
    (2560, 1600),
    (2732, 2048),
    (3840, 2160),
    (5120, 1440),
    (7680, 4320),
];

const RATES: &[f32] = &[
    30.0, 60.0, 90.0, 120.0, 144.0, 165.0, 240.0, // integer
    23.976, 29.97, 59.94, 119.88, // video-optimized (1000/1001)
];

#[test]
fn cvt_rb2_matches_edid_decode() {
    let Some(bin) = common::edid_decode() else {
        return;
    };

    let mut clock_rounding = Vec::new();
    for &(w, h) in RESOLUTIONS {
        for &hz in RATES {
            let refresh = Refresh::from_hz(hz).unwrap();
            let nominal_hz = refresh.nominal_mhz as f64 / 1000.0;
            let mut arg = format!("w={w},h={h},fps={nominal_hz},rb=2");
            if refresh.video_optimized {
                // A bare `alt` parses as 0 in edid-decode; it needs an explicit value.
                arg.push_str(",alt=1");
            }
            let theirs = parse(&common::run(&bin, &["--cvt", &arg]));
            let mine = ours(&cvt_rb2(w, h, hz).unwrap());

            // edid-decode floors the clock in floating point, so when the exact
            // clock is a whole kHz it can come out 1 kHz low (133.319 vs the
            // exact 133.320 MHz for 1080p60). We use exact integer maths, so
            // allow edid-decode to be at most 1 kHz *below* us, never above.
            let diff = i64::from(mine.pixel_clock_khz) - i64::from(theirs.pixel_clock_khz);
            assert!(
                (0..=1).contains(&diff),
                "{w}x{h}@{hz}: pixel clock {} kHz, edid-decode {} kHz",
                mine.pixel_clock_khz,
                theirs.pixel_clock_khz
            );
            if diff == 1 {
                clock_rounding.push(format!("{w}x{h}@{hz}"));
            }

            let theirs = Decoded {
                pixel_clock_khz: mine.pixel_clock_khz,
                ..theirs
            };
            assert_eq!(mine, theirs, "{w}x{h}@{hz} ({arg})");
        }
    }
    if !clock_rounding.is_empty() {
        eprintln!(
            "edid-decode was 1 kHz low (float rounding) for: {}",
            clock_rounding.join(", ")
        );
    }
}
