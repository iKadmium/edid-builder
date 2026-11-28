//! Snapshot suite (#9): every case's EDID is checked against
//! `tests/fixtures/<name>.bin` and its `edid-decode --check --skip-sha`
//! output against `tests/fixtures/<name>.txt`. Each EDID must also pass
//! edid-decode with zero failures and zero warnings, and decode back to
//! exactly the requested modes.
//!
//! Regenerate after an intended change with
//!
//! ```sh
//! UPDATE_FIXTURES=1 cargo test -p edid-core --test fixtures
//! ```
//!
//! and review the diff. Without edid-decode on `PATH` only the `.bin`
//! files are compared or written.

mod common;

use std::path::PathBuf;

use edid_core::{Config, Mode, generate};

struct Case {
    /// Fixture file stem.
    name: &'static str,
    config: Config,
}

fn modes(list: &[(u16, u16, f32)]) -> Config {
    Config {
        modes: list
            .iter()
            .map(|&(width, height, refresh_hz)| Mode {
                width,
                height,
                refresh_hz,
            })
            .collect(),
        ..Config::default()
    }
}

/// Add a case here for every new generator feature (HDR #7, VRR #8, CTA
/// #4, DisplayID #5, …), then run with `UPDATE_FIXTURES=1`.
fn cases() -> Vec<Case> {
    let c = |name, config| Case { name, config };
    vec![
        // Single-mode, base block only (#3)
        c("1080p60", modes(&[(1920, 1080, 60.0)])),
        c("1080p59.94", modes(&[(1920, 1080, 59.94)])),
        c("1080p165-front-porch-capped", modes(&[(1920, 1080, 165.0)])),
        c("4k60", modes(&[(3840, 2160, 60.0)])),
        c("2560x1600-120", modes(&[(2560, 1600, 120.0)])),
        c("ipad-2732x2048-60", modes(&[(2732, 2048, 60.0)])),
        c("phone-2400x1080-120", modes(&[(2400, 1080, 120.0)])),
        c("portrait-1080x1920-60", modes(&[(1080, 1920, 60.0)])),
        c("vga-640x480-60", modes(&[(640, 480, 60.0)])),
        // Two modes, base block only (#3)
        c(
            "steam-deck-1280x800-90-60",
            modes(&[(1280, 800, 90.0), (1280, 800, 60.0)]),
        ),
        c(
            "1440p144-1080p60",
            modes(&[(2560, 1440, 144.0), (1920, 1080, 60.0)]),
        ),
        c(
            "4k60-1280x800-60",
            modes(&[(3840, 2160, 60.0), (1280, 800, 60.0)]),
        ),
        // CTA-861 extension: more modes and the HDMI level by fastest mode (#4)
        c(
            "hdmi14-8-modes",
            modes(&[
                (1920, 1080, 60.0),
                (1920, 1080, 120.0),
                (1280, 800, 90.0),
                (1280, 800, 60.0),
                (2560, 1440, 60.0),
                (1920, 1200, 60.0),
                (1280, 720, 60.0),
                (2560, 1600, 60.0),
            ]),
        ),
        c(
            "hdmi20-7-streaming-modes",
            modes(&[
                (2560, 1600, 120.0),
                (1920, 1080, 60.0),
                (1280, 800, 90.0),
                (2560, 1440, 144.0),
                (2400, 1080, 120.0),
                (2732, 2048, 60.0),
                (1920, 1080, 59.94),
            ]),
        ),
        c("hdmi21-frl-2560x1600-144", modes(&[(2560, 1600, 144.0)])),
        // More extension blocks via the HDMI Forum EEODB (#6)
        c(
            "3-blocks-9-modes",
            modes(&[
                (2560, 1600, 60.0),
                (1920, 1080, 60.0),
                (1280, 800, 60.0),
                (1280, 800, 90.0),
                (1920, 1200, 60.0),
                (2560, 1440, 60.0),
                (1280, 720, 60.0),
                (1600, 900, 60.0),
                (1366, 768, 60.0),
            ]),
        ),
        c(
            "4-blocks-20-modes",
            modes(&[
                (1920, 1080, 60.0),
                (1920, 1080, 120.0),
                (1920, 1080, 59.94),
                (1920, 1200, 60.0),
                (2560, 1440, 60.0),
                (2560, 1600, 60.0),
                (1280, 720, 60.0),
                (1280, 800, 60.0),
                (1280, 800, 90.0),
                (1366, 768, 60.0),
                (1600, 900, 60.0),
                (1680, 1050, 60.0),
                (2048, 1536, 60.0),
                (2160, 1440, 60.0),
                (2224, 1668, 60.0),
                (2388, 1668, 60.0),
                (2400, 1080, 60.0),
                (2532, 1170, 60.0),
                (2796, 1290, 60.0),
                (3440, 1440, 60.0),
            ]),
        ),
        // DisplayID 2.0 for modes beyond DTD limits (#5)
        c(
            "displayid-1080p60-1440p165-4k120-5120x1440",
            modes(&[
                (1920, 1080, 60.0),
                (2560, 1440, 165.0),
                (3840, 2160, 120.0),
                (5120, 1440, 120.0),
            ]),
        ),
        c(
            "displayid-native-4k120-fallback",
            modes(&[(3840, 2160, 120.0), (1920, 1080, 120.0)]),
        ),
        c(
            "displayid-8k60-halved-fallback",
            modes(&[(7680, 4320, 60.0)]),
        ),
        c(
            "displayid-two-sections",
            modes(&[
                (1920, 1080, 60.0),
                (2560, 1440, 165.0),
                (2560, 1440, 180.0),
                (3840, 2160, 120.0),
                (3840, 2160, 144.0),
                (5120, 1440, 120.0),
                (5120, 2160, 60.0),
            ]),
        ),
    ]
}

fn fixture(name: &str, ext: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.{ext}"))
}

fn updating() -> bool {
    std::env::var("UPDATE_FIXTURES").is_ok_and(|v| v == "1")
}

/// Compare `actual` with the fixture file, or write it when updating.
/// Returns a mismatch description instead of panicking, so one run reports
/// every stale fixture.
fn compare(name: &str, ext: &str, actual: &[u8], show: impl Fn(&[u8]) -> String) -> Option<String> {
    let path = fixture(name, ext);
    if updating() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, actual).unwrap();
        return None;
    }
    match std::fs::read(&path) {
        Ok(expected) if expected == actual => None,
        Ok(expected) => Some(format!(
            "{} differs:\n{}",
            path.display(),
            first_difference(&show(&expected), &show(actual))
        )),
        Err(_) => Some(format!(
            "{} is missing. Actual content:\n{}",
            path.display(),
            show(actual)
        )),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .chunks(16)
        .enumerate()
        .map(|(i, row)| {
            let hex: Vec<String> = row.iter().map(|b| format!("{b:02x}")).collect();
            format!("{:04x}: {}\n", i * 16, hex.join(" "))
        })
        .collect()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The first differing line, with a little context.
fn first_difference(expected: &str, actual: &str) -> String {
    let (e, a): (Vec<&str>, Vec<&str>) = (expected.lines().collect(), actual.lines().collect());
    let i = e
        .iter()
        .zip(&a)
        .position(|(x, y)| x != y)
        .unwrap_or(e.len().min(a.len()));
    let line = |v: &[&str], i: usize| v.get(i).copied().unwrap_or("<end of file>").to_owned();
    format!(
        "  first difference at line {}:\n  - expected: {}\n  + actual:   {}\n\
         Run `UPDATE_FIXTURES=1 cargo test -p edid-core --test fixtures` if intended.",
        i + 1,
        line(&e, i),
        line(&a, i)
    )
}

#[test]
fn fixtures_match_and_pass_edid_decode() {
    let cases = cases();
    let mut stale = Vec::new();

    // Binary snapshots need no external tools.
    let edids: Vec<Vec<u8>> = cases
        .iter()
        .map(|case| {
            let edid = generate(&case.config).unwrap_or_else(|e| panic!("{}: {e}", case.name));
            stale.extend(compare(case.name, "bin", &edid, hex));
            edid
        })
        .collect();

    if let Some(bin) = common::edid_decode() {
        for (case, edid) in cases.iter().zip(&edids) {
            let checked = common::check_clean(&bin, case.name, edid);
            common::assert_modes_decoded(case.name, &case.config.modes, &checked);
            stale.extend(compare(case.name, "txt", checked.output.as_bytes(), text));
        }
    }

    assert!(
        stale.is_empty(),
        "{} stale fixture(s):\n\n{}",
        stale.len(),
        stale.join("\n\n")
    );
}

/// Every fixture file on disk belongs to a case, so renamed or removed
/// cases don't leave orphans behind.
#[test]
fn no_orphaned_fixtures() {
    let names: Vec<&str> = cases().iter().map(|c| c.name).collect();
    let dir = fixture("x", "bin").parent().unwrap().to_owned();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let orphans: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|f| {
            let stem = f.rsplit_once('.').map_or(f.as_str(), |(s, _)| s);
            !names.contains(&stem)
        })
        .collect();
    assert!(
        orphans.is_empty(),
        "orphaned fixtures in {}: {orphans:?}",
        dir.display()
    );
}
