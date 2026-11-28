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
