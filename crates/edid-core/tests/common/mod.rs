//! Shared helpers for integration tests that shell out to `edid-decode`.

#![allow(dead_code)] // Each test binary uses a different subset.

use std::process::{Command, Output};

/// Locate edid-decode: `$EDID_DECODE`, else `edid-decode` on `PATH`.
///
/// Returns `None` (after printing why) when it isn't installed, so callers can
/// skip, unless `EDID_DECODE_REQUIRED=1`, in which case this panics. CI sets
/// that so the suite can never silently pass without the oracle.
pub fn edid_decode() -> Option<String> {
    let bin = std::env::var("EDID_DECODE").unwrap_or_else(|_| "edid-decode".into());
    match Command::new(&bin).arg("--version").output() {
        Ok(out) if out.status.success() => Some(bin),
        result => {
            let why = match result {
                Ok(out) => format!("exited with {}", out.status),
                Err(e) => e.to_string(),
            };
            let required = std::env::var("EDID_DECODE_REQUIRED").is_ok_and(|v| v == "1");
            assert!(
                !required,
                "EDID_DECODE_REQUIRED=1 but `{bin} --version` failed: {why}"
            );
            eprintln!(
                "SKIPPED: edid-decode not available ({why}). \
                 Build it with scripts/build-edid-decode.sh and put .tools/bin on PATH."
            );
            None
        }
    }
}

/// Run edid-decode with `args`, panicking with its stderr on failure.
pub fn run(bin: &str, args: &[&str]) -> String {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(bin)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {bin}: {e}"));
    assert!(
        status.success(),
        "{bin} {args:?} exited with {status}\nstderr:\n{}",
        String::from_utf8_lossy(&stderr)
    );
    String::from_utf8(stdout).expect("edid-decode output is UTF-8")
}

/// Result of `edid-decode --check` on one EDID.
pub struct Checked {
    pub output: String,
    /// `(width, height, refresh_hz)` of every detailed timing edid-decode
    /// printed, in EDID order: base and CTA DTDs, then DisplayID Type VII.
    pub dtds: Vec<(u32, u32, f64)>,
}

/// Run `edid-decode --check --skip-sha` on `edid`, fed through stdin so the
/// output never contains a (temporary) file name. Panics, with the full
/// output, unless edid-decode reports zero failures *and* zero warnings.
pub fn check_clean(bin: &str, name: &str, edid: &[u8]) -> Checked {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = Command::new(bin)
        .args(["--check", "--skip-sha", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("failed to run {bin}: {e}"));
    child
        .stdin
        .take()
        .unwrap()
        .write_all(edid)
        .expect("write EDID to edid-decode");
    let out = child.wait_with_output().expect("wait for edid-decode");
    let output = String::from_utf8_lossy(&out.stdout).into_owned();
    let report = || {
        format!(
            "{name}:\n{output}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stderr)
        )
    };

    assert!(
        out.status.success(),
        "edid-decode failed ({}) for {}",
        out.status,
        report()
    );
    assert!(
        output.contains("EDID conformity: PASS"),
        "not PASS for {}",
        report()
    );
    assert!(
        !output.contains("\nWarnings:"),
        "edid-decode warnings for {}",
        report()
    );

    // Base/CTA DTDs print as "DTD 1:  1920x1080   60.000000 Hz ...";
    // DisplayID Type VII timings as "DTD:  3840x2160  119.99 Hz ...".
    let dtds = output
        .lines()
        .map(str::trim_start)
        .filter(|l| l.starts_with("DTD") && l.contains(" Hz"))
        .map(|l| {
            let skip = if l.starts_with("DTD:") { 1 } else { 2 };
            let mut words = l.split_whitespace().skip(skip);
            let (w, h) = words.next().and_then(|s| s.split_once('x')).expect("WxH");
            let hz = words.next().and_then(|s| s.parse().ok()).expect("refresh");
            (
                w.parse().expect("width"),
                h.trim_end_matches('i').parse().expect("height"),
                hz,
            )
        })
        .collect();
    Checked { output, dtds }
}

/// Assert edid-decode decoded exactly the requested modes: each requested
/// mode appears among the decoded timings at its size and refresh rate, and
/// the only other timing allowed is base DTD 1, the native-resolution
/// fallback used when the native mode needs DisplayID. (The native mode
/// repeated as DisplayID's preferred timing matches a requested mode.)
///
/// DTD clocks are rounded down to 10 kHz, which costs up to 10 kHz / clock of
/// the refresh rate (about 0.05 % for 640×480@60 at 21.4 MHz), plus CVT's own
/// 1 kHz floor. Never faster, except that 59.94 is really 59.94006
/// (60 × 1000/1001), hence a hair of slack below 0.
pub fn assert_modes_decoded(name: &str, modes: &[edid_core::Mode], checked: &Checked) {
    let matches = |m: &edid_core::Mode, &(dw, dh, dhz): &(u32, u32, f64)| {
        let (w, h, hz) = (
            u32::from(m.width),
            u32::from(m.height),
            f64::from(m.refresh_hz),
        );
        let clock_khz = f64::from(
            edid_core::timing::cvt_rb2(w, h, m.refresh_hz)
                .unwrap()
                .pixel_clock_khz,
        );
        let err = (hz - dhz) / hz;
        (dw, dh) == (w, h) && (-1e-5..=10.0 / clock_khz + 1e-5).contains(&err)
    };
    for m in modes {
        assert!(
            checked.dtds.iter().any(|d| matches(m, d)),
            "{name}: requested {m} not among decoded timings {:?}\n{}",
            checked.dtds,
            checked.output
        );
    }
    let extras: Vec<usize> = (0..checked.dtds.len())
        .filter(|&i| !modes.iter().any(|m| matches(m, &checked.dtds[i])))
        .collect();
    assert!(
        extras.is_empty() || extras == [0],
        "{name}: unexpected decoded timings at {extras:?}: {:?}\n{}",
        checked.dtds,
        checked.output
    );
    if extras == [0] {
        let (fw, fh, _) = checked.dtds[0];
        let (nw, nh) = (u32::from(modes[0].width), u32::from(modes[0].height));
        assert!(
            (0..8).any(|shift| (fw, fh) == ((nw >> shift).max(1), (nh >> shift).max(1))),
            "{name}: base DTD 1 {fw}x{fh} is neither requested nor a native-resolution fallback"
        );
    }
}
