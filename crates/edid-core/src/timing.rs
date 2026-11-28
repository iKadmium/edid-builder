//! Video timings derived from a user's `W×H@Hz` request.
//!
//! Users never see or enter any of this: [`cvt_rb2`] works out every porch,
//! sync width and the pixel clock.

use core::fmt;

/// A complete progressive video timing, in pixels/lines and kHz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    pub h_active: u32,
    pub h_front_porch: u32,
    pub h_sync: u32,
    pub h_back_porch: u32,
    pub h_sync_positive: bool,

    pub v_active: u32,
    pub v_front_porch: u32,
    pub v_sync: u32,
    pub v_back_porch: u32,
    pub v_sync_positive: bool,

    pub pixel_clock_khz: u32,
}

impl Timing {
    pub fn h_blank(&self) -> u32 {
        self.h_front_porch + self.h_sync + self.h_back_porch
    }

    pub fn v_blank(&self) -> u32 {
        self.v_front_porch + self.v_sync + self.v_back_porch
    }

    pub fn h_total(&self) -> u32 {
        self.h_active + self.h_blank()
    }

    pub fn v_total(&self) -> u32 {
        self.v_active + self.v_blank()
    }

    /// The refresh rate this timing actually produces, in millihertz, rounded
    /// to nearest. Slightly below the request because the pixel clock is
    /// rounded down to a whole kHz.
    pub fn refresh_mhz(&self) -> u32 {
        let num = u64::from(self.pixel_clock_khz) * 1_000_000;
        let den = u64::from(self.h_total()) * u64::from(self.v_total());
        // Cannot overflow u32: refresh is capped at MAX_REFRESH_HZ on input.
        ((num + den / 2) / den) as u32
    }
}

/// Why a mode can't be turned into a timing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimingError {
    /// Width or height is zero.
    ZeroSize,
    /// Refresh rate is not a finite number in `(0, MAX_REFRESH_HZ]`.
    InvalidRefresh(f32),
    /// The pixel clock does not fit in 32 bits of kHz (> ~4.29 THz).
    PixelClockOverflow,
}

impl fmt::Display for TimingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TimingError::ZeroSize => write!(f, "width and height must be non-zero"),
            TimingError::InvalidRefresh(hz) => write!(
                f,
                "refresh rate {hz} Hz is invalid (must be > 0 and ≤ {MAX_REFRESH_HZ} Hz)"
            ),
            TimingError::PixelClockOverflow => write!(f, "pixel clock is too large"),
        }
    }
}

/// Highest refresh rate accepted. Well past anything real, and keeps the
/// CVT vertical blanking estimate (which divides by `1 s − 460 µs·rate`)
/// positive.
pub const MAX_REFRESH_HZ: u32 = 1000;

/// A refresh request resolved to an exact rate.
///
/// The UI takes decimal Hz. Rates within 1 mHz of `N × 1000/1001` (59.94,
/// 119.88, 23.976, 29.97, …) are treated as the NTSC-style fractional rate of
/// integer `N`. CVT-RB2 has a dedicated "video optimized" variant for exactly
/// these. Everything else is taken at face value, rounded to 1 mHz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refresh {
    /// Nominal rate in mHz: the integer rate for video-optimized rates
    /// (60_000 for 59.94 Hz), otherwise the request itself.
    pub nominal_mhz: u64,
    /// Rate is `nominal × 1000/1001`.
    pub video_optimized: bool,
}

impl Refresh {
    pub fn from_hz(hz: f32) -> Result<Self, TimingError> {
        if !hz.is_finite() || hz <= 0.0 || hz > MAX_REFRESH_HZ as f32 {
            return Err(TimingError::InvalidRefresh(hz));
        }
        // The only floating-point step: user input → integer millihertz.
        // f32 has ~7 significant digits, ample for 1 mHz at ≤ 1000 Hz.
        let mhz = (f64::from(hz) * 1000.0).round() as u64;
        if mhz == 0 {
            return Err(TimingError::InvalidRefresh(hz));
        }

        if !mhz.is_multiple_of(1000) {
            // Nearest integer Hz (in mHz) to mhz × 1001/1000.
            let candidate = (mhz * 1001 + 500_000) / 1_000_000 * 1000;
            // |candidate × 1000/1001 − mhz| ≤ 1 mHz, scaled by 1001.
            if candidate > 0 && (candidate * 1000).abs_diff(mhz * 1001) <= 1001 {
                return Ok(Refresh {
                    nominal_mhz: candidate,
                    video_optimized: true,
                });
            }
        }
        Ok(Refresh {
            nominal_mhz: mhz,
            video_optimized: false,
        })
    }
}

// VESA CVT 2.0 §5.4 (Reduced Blanking Timing Version 2) constants.
// CVT 1.2 defines the same RB2 values.
const RB2_H_BLANK: u32 = 80;
const RB2_H_SYNC: u32 = 32;
const RB2_H_FRONT_PORCH: u32 = 8;
const RB2_V_SYNC: u32 = 8;
const RB2_V_BACK_PORCH: u32 = 6;
const RB2_MIN_V_FRONT_PORCH: u32 = 1;
const RB2_MIN_V_BLANK_US: u64 = 460;

/// CVT Reduced Blanking v2 timing for a progressive `width × height @ refresh`.
///
/// Implemented in exact integer arithmetic. The spec's
/// `floor(x / CLOCK_STEP) × CLOCK_STEP` with a 0.001 MHz step becomes a floor
/// to whole kHz. Floating-point implementations (including edid-decode) can
/// land 1 kHz lower when the exact clock is a whole kHz.
pub fn cvt_rb2(width: u32, height: u32, refresh_hz: f32) -> Result<Timing, TimingError> {
    if width == 0 || height == 0 {
        return Err(TimingError::ZeroSize);
    }
    cvt_rb2_exact(width, height, Refresh::from_hz(refresh_hz)?)
}

/// [`cvt_rb2`] for an already-resolved [`Refresh`].
pub fn cvt_rb2_exact(width: u32, height: u32, refresh: Refresh) -> Result<Timing, TimingError> {
    if width == 0 || height == 0 {
        return Err(TimingError::ZeroSize);
    }
    let r = refresh.nominal_mhz;
    let v = u64::from(height);

    // Estimated line period: H_PERIOD_EST = (1/R − MIN_VBLANK) / V_ACTIVE.
    // VBI_LINES = floor(MIN_VBLANK / H_PERIOD_EST) + 1
    //           = floor(MIN_VBLANK·V·R / (1 − MIN_VBLANK·R)) + 1
    // with R in mHz and MIN_VBLANK in µs, so 1 s = 1e9 µs·mHz.
    let den = 1_000_000_000 - RB2_MIN_V_BLANK_US * r; // > 0 since R ≤ 1000 Hz
    let vbi_lines = (RB2_MIN_V_BLANK_US * v * r / den) as u32 + 1;
    let min_vbi = RB2_MIN_V_FRONT_PORCH + RB2_V_SYNC + RB2_V_BACK_PORCH;
    let v_blank = vbi_lines.max(min_vbi);

    let h_total = u128::from(width + RB2_H_BLANK);
    let v_total = u128::from(height + v_blank);

    // ACT_PIXEL_FREQ = floor(R × V_TOTAL × H_TOTAL × REFRESH_MULTIPLIER / step)
    // Hz = mHz / 1000, kHz = Hz / 1000.
    let mut num = u128::from(r) * v_total * h_total;
    let mut div: u128 = 1_000_000;
    if refresh.video_optimized {
        num *= 1000;
        div *= 1001;
    }
    let pixel_clock_khz = u32::try_from(num / div).map_err(|_| TimingError::PixelClockOverflow)?;

    Ok(Timing {
        h_active: width,
        h_front_porch: RB2_H_FRONT_PORCH,
        h_sync: RB2_H_SYNC,
        h_back_porch: RB2_H_BLANK - RB2_H_FRONT_PORCH - RB2_H_SYNC,
        h_sync_positive: true,
        v_active: height,
        v_front_porch: v_blank - RB2_V_SYNC - RB2_V_BACK_PORCH,
        v_sync: RB2_V_SYNC,
        v_back_porch: RB2_V_BACK_PORCH,
        v_sync_positive: false,
        pixel_clock_khz,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected values worked by hand from the CVT 2.0 RB2 formula.
    /// Columns: w, h, Hz, v_front_porch, pixel clock kHz.
    const HAND_WORKED: &[(u32, u32, f32, u32, u32)] = &[
        // vbi = floor(460·1080·60 / (1e6 − 460·60)) + 1 = floor(30.65) + 1 = 31
        // clk = 60 × (1080 + 31) × (1920 + 80) = 133_320_000 Hz
        (1920, 1080, 60.0, 31 - 14, 133_320),
        // Same blanking as 60 Hz, clock × 1000/1001 = 133_186.81… kHz
        (1920, 1080, 59.94, 31 - 14, 133_186),
        // vbi = floor(460·2160·60 / 972_400) + 1 = floor(61.31) + 1 = 62
        // clk = 60 × 2222 × 3920 = 522_614_400 Hz
        (3840, 2160, 60.0, 62 - 14, 522_614),
        // vbi = floor(460·800·90 / 958_600) + 1 = floor(34.55) + 1 = 35
        // clk = 90 × 835 × 1360 = 102_204_000 Hz
        (1280, 800, 90.0, 35 - 14, 102_204),
        // vbi = floor(460·480·30 / 986_200) + 1 = 7, below the 15-line minimum
        // clk = 30 × 495 × 720 = 10_692_000 Hz
        (640, 480, 30.0, 1, 10_692),
    ];

    #[test]
    fn hand_worked_examples() {
        for &(w, h, hz, vfp, clk) in HAND_WORKED {
            let t = cvt_rb2(w, h, hz).unwrap();
            assert_eq!(t.v_front_porch, vfp, "{w}x{h}@{hz} v_front_porch");
            assert_eq!(t.pixel_clock_khz, clk, "{w}x{h}@{hz} pixel clock");
        }
    }

    #[test]
    fn fixed_rb2_parameters() {
        let t = cvt_rb2(2560, 1600, 120.0).unwrap();
        assert_eq!(
            (t.h_front_porch, t.h_sync, t.h_back_porch),
            (8, 32, 40),
            "RB2 horizontal blanking is fixed"
        );
        assert_eq!((t.v_sync, t.v_back_porch), (8, 6));
        assert!(t.v_front_porch >= 1);
        assert!(t.h_sync_positive && !t.v_sync_positive);
    }

    #[test]
    fn actual_refresh_is_close_to_request() {
        for &(w, h) in &[
            (1280, 800),
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
            (7680, 4320),
        ] {
            for &hz in &[
                24.0f32, 30.0, 60.0, 90.0, 120.0, 144.0, 165.0, 240.0, 59.94, 119.88,
            ] {
                let t = cvt_rb2(w, h, hz).unwrap();
                let want = f64::from(hz) * 1000.0;
                let got = f64::from(t.refresh_mhz());
                // Clock is floored to 1 kHz; that costs well under 0.01 %.
                assert!(
                    (got - want).abs() / want < 1e-4,
                    "{w}x{h}@{hz}: actual {got} mHz"
                );
            }
        }
    }

    #[test]
    fn resolves_fractional_ntsc_rates() {
        for (hz, nominal) in [
            (59.94, 60_000),
            (119.88, 120_000),
            (23.976, 24_000),
            (29.97, 30_000),
        ] {
            assert_eq!(
                Refresh::from_hz(hz).unwrap(),
                Refresh {
                    nominal_mhz: nominal,
                    video_optimized: true
                },
                "{hz}"
            );
        }
        for (hz, mhz) in [
            (60.0, 60_000),
            (59.5, 59_500),
            (74.25, 74_250),
            (165.0, 165_000),
        ] {
            assert_eq!(
                Refresh::from_hz(hz).unwrap(),
                Refresh {
                    nominal_mhz: mhz,
                    video_optimized: false
                },
                "{hz}"
            );
        }
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(cvt_rb2(0, 1080, 60.0), Err(TimingError::ZeroSize));
        assert_eq!(cvt_rb2(1920, 0, 60.0), Err(TimingError::ZeroSize));
        for hz in [0.0, -60.0, f32::NAN, f32::INFINITY, 1000.5, 0.0001] {
            assert!(
                matches!(cvt_rb2(1920, 1080, hz), Err(TimingError::InvalidRefresh(_))),
                "{hz}"
            );
        }
    }

    #[test]
    fn extremes_do_not_panic() {
        // ~7.96 THz: reported, not wrapped.
        assert_eq!(
            cvt_rb2(u32::from(u16::MAX), u32::from(u16::MAX), 1000.0),
            Err(TimingError::PixelClockOverflow)
        );
        assert!(cvt_rb2(u32::from(u16::MAX), u32::from(u16::MAX), 60.0).is_ok());
        assert!(cvt_rb2(1, 1, 1000.0).is_ok());
        assert!(cvt_rb2(1, 1, 0.001).is_ok());
    }
}
