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
    /// `(width, height, refresh_hz)` of every timing line edid-decode printed
    /// for a DTD (`DTD 1: 1920x1080 60.000000 Hz ...`).
    pub dtds: Vec<(u32, u32, f64)>,
}

/// Write `edid` to a temp file and run `edid-decode --check --skip-sha` on it.
/// Panics, with the full output, unless edid-decode reports zero failures
/// *and* zero warnings.
pub fn check_clean(bin: &str, name: &str, edid: &[u8]) -> Checked {
    let path = std::env::temp_dir().join(format!("edid-builder-{}-{name}.bin", std::process::id()));
    std::fs::write(&path, edid).expect("write temp EDID");
    let out = Command::new(bin)
        .args(["--check", "--skip-sha"])
        .arg(&path)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {bin}: {e}"));
    let _ = std::fs::remove_file(&path);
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

    let dtds = output
        .lines()
        .map(str::trim_start)
        .filter(|l| l.starts_with("DTD ") && l.contains(" Hz"))
        .map(|l| {
            let mut words = l.split_whitespace().skip(2); // "DTD", "1:"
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
