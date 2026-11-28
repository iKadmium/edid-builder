//! Property test (#6): for many pseudo-random configs, `generate` either
//! returns an error that names a real mode, or an EDID that passes
//! `edid-decode --check` cleanly and decodes to exactly the requested modes,
//! in order. Seeded, so every run checks the same configs.

mod common;

use edid_core::{Config, Error, Mode, generate};

/// xorshift64*: tiny, deterministic, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len() as u64) as usize]
    }
}

const CLIENT_SIZES: &[(u16, u16)] = &[
    (1280, 720),
    (1280, 800),
    (1366, 768),
    (1600, 900),
    (1920, 1080),
    (1920, 1200),
    (2048, 1536),
    (2160, 1440),
    (2388, 1668),
    (2400, 1080),
    (2560, 1440),
    (2560, 1600),
    (2732, 2048),
    (3440, 1440),
    (3840, 2160),
    (1080, 1920),
    (1170, 2532),
    (800, 1280),
];
const RATES: &[f32] = &[
    24.0, 30.0, 50.0, 59.94, 60.0, 72.0, 75.0, 90.0, 100.0, 119.88, 120.0, 144.0, 165.0,
];

/// A random mode. Until DisplayID (#5) lands, modes that can't fit an
/// 18-byte DTD are redrawn, except 1 in 20, which is kept to exercise the
/// error path. Otherwise one fast mode rejects a whole multi-mode config.
fn random_mode(rng: &mut Rng) -> Mode {
    loop {
        let m = random_mode_unfiltered(rng);
        let fits = edid_core::timing::cvt_rb2(m.width.into(), m.height.into(), m.refresh_hz)
            .ok()
            .and_then(|t| edid_core::dtd::fit(&t).ok())
            .is_some();
        if fits || rng.below(20) == 0 {
            return m;
        }
    }
}

fn random_mode_unfiltered(rng: &mut Rng) -> Mode {
    let (width, height) = if rng.below(4) == 0 {
        // Arbitrary sizes, including odd ones.
        (640 + rng.below(3400) as u16, 480 + rng.below(1800) as u16)
    } else {
        rng.pick(CLIENT_SIZES)
    };
    let refresh_hz = if rng.below(5) == 0 {
        30.0 + rng.below(2100) as f32 / 10.0 // 30.0–239.9 Hz in 0.1 steps
    } else {
        rng.pick(RATES)
    };
    Mode {
        width,
        height,
        refresh_hz,
    }
}

/// edid-decode's image size rules, checked on the raw bytes: every DTD's
/// image is at least 100 × 100 mm, no more than 9 mm larger than the display
/// on either axis, and within 9 mm of it on at least one axis.
fn assert_image_sizes_valid(case: usize, edid: &[u8]) {
    let (dw, dh) = (u32::from(edid[21]) * 10, u32::from(edid[22]) * 10);
    // 18-byte descriptors: four in the base block, then each CTA block's
    // DTD area (from its offset byte to the checksum).
    let base = edid[54..126].as_chunks::<18>().0.iter();
    let cta = edid[128..]
        .chunks(128)
        .flat_map(|block| block[usize::from(block[2])..127].as_chunks::<18>().0.iter());
    let dtds = base.chain(cta).filter(|d| d[0] != 0 || d[1] != 0);
    for (n, d) in dtds.enumerate() {
        let w = u32::from(d[12]) | (u32::from(d[14] & 0xF0) << 4);
        let h = u32::from(d[13]) | (u32::from(d[14] & 0x0F) << 8);
        let what = format!(
            "config {case}, DTD {}: image {w}x{h} mm on a {dw}x{dh} mm display",
            n + 1
        );
        assert!(w >= 100 && h >= 100, "{what}: smaller than 100 mm");
        assert!(
            w <= dw + 9 && h <= dh + 9,
            "{what}: larger than the display"
        );
        assert!(
            w + 9 >= dw || h + 9 >= dh,
            "{what}: doesn't fill the display on either axis"
        );
    }
}

#[test]
fn random_configs_round_trip_or_name_the_bad_mode() {
    let mut rng = Rng(0x5eed_ed1d_b111_de70);
    let configs: Vec<Config> = (0..300)
        .map(|_| {
            let n = 1 + rng.below(22) as usize; // includes over-budget lists
            Config {
                modes: (0..n).map(|_| random_mode(&mut rng)).collect(),
                ..Config::default()
            }
        })
        .collect();

    let mut ok = Vec::new();
    let mut rejected = 0;
    let mut reasons = std::collections::BTreeMap::<&str, usize>::new();
    for (i, config) in configs.iter().enumerate() {
        match generate(config) {
            Ok(edid) => ok.push((i, edid)),
            Err(e) => {
                rejected += 1;
                let kind = match &e {
                    Error::InvalidMode { .. } => "invalid",
                    Error::ModeDoesNotFit { .. } => "does not fit a DTD (#5)",
                    Error::DuplicateMode { .. } => "duplicate",
                    Error::OverBudget { .. } => "over budget",
                    _ => "other",
                };
                *reasons.entry(kind).or_default() += 1;
                let index = match e {
                    Error::InvalidMode { index, .. }
                    | Error::ModeDoesNotFit { index, .. }
                    | Error::DuplicateMode { index, .. }
                    | Error::OverBudget { index, .. } => index,
                    other => panic!("config {i}: unexpected error {other:?}"),
                };
                assert!(
                    index < config.modes.len(),
                    "config {i}: error names mode {index}"
                );
                assert!(
                    e.to_string().starts_with(&format!("mode {}", index + 1)),
                    "config {i}: {e}"
                );
            }
        }
    }
    eprintln!("rejections: {reasons:?}");
    // Checked without edid-decode, so it also runs locally.
    for (i, edid) in &ok {
        assert_image_sizes_valid(*i, edid);
    }

    // Make sure the generator isn't just rejecting everything.
    assert!(
        ok.len() > 150,
        "only {} of 300 configs generated ({rejected} rejected)",
        ok.len()
    );

    let Some(bin) = common::edid_decode() else {
        return;
    };
    for (i, edid) in &ok {
        let name = format!("random-{i}");
        let checked = common::check_clean(&bin, &name, edid);
        common::assert_modes_decoded(&name, &configs[*i].modes, &checked);
    }
}
