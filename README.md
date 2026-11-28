# EDID Builder

Generate EDID files with custom resolutions for game streaming.

When you stream games (Sunshine, Apollo, Moonlight, Steam Link, etc.) the host
should render at the client's exact resolution and refresh rate: 2560×1600 for
a laptop, 1280×800 for a Steam Deck, 2732×2048 for an iPad. That means the host
GPU has to believe a display supporting those modes is attached. Usually that
needs a dummy plug or a real monitor that happens to support them, or hand-editing
an EDID with tools that are Windows-only and assume you know how CTA-861 and
DisplayID extension blocks work.

EDID Builder works like this: **list the resolutions and refresh rates you want,
tick HDR and/or VRR, and download an EDID that advertises them.**

It runs entirely in the browser (Rust compiled to WASM, Svelte UI, static site).
Nothing gets uploaded.

> **Status:** planning / scaffolding. See the
> [issues](https://github.com/iKadmium/edid-builder/issues) for the roadmap.

## Scope

In scope:

- A list of modes: width × height @ refresh rate. The first one is the preferred (native) mode.
- HDR on/off (HDR10/PQ and HLG, BT.2020 colorimetry, 10-bit).
- VRR on/off with a min–max refresh range.

Out of scope, on purpose:

- Timing knobs. You never type porches, sync widths or pixel clocks. Timings
  are derived with VESA CVT-RB2 (reduced blanking v2), the right choice for
  digital and virtual displays.
- An opt-in "Advanced" section (e.g. a different timing formula or custom
  luminance) may come later, on top of the automatic defaults.
- General-purpose EDID editing or decoding. Use `edid-decode` or CRU for that.

## How the EDID is put together

One mode list can land in several places in the EDID, depending on what each
mode needs:

| Where | What goes there |
| --- | --- |
| Base block (EDID 1.4) | Preferred mode as a Detailed Timing Descriptor, Display Range Limits, monitor name |
| CTA-861 extension | More DTDs (pixel clock ≤ 655.35 MHz), CTA VICs when a mode matches a standard one exactly, HDR Static Metadata, Colorimetry, HDMI/AMD vendor blocks |
| DisplayID 2.x extension | Modes beyond DTD limits (e.g. 4K@240, 5K, 8K) as Type VII timings, Adaptive-Sync |

The generator adds extension blocks as needed. If the list doesn't fit, it
reports an error instead of quietly dropping modes.

## Is VRR an EDID thing?

Yes. VRR is advertised in the EDID, but each display link has its own way of
doing it, so the generator writes all the relevant ones:

- **DisplayPort Adaptive-Sync / G-SYNC Compatible:** the base block's Display
  Range Limits descriptor (min/max vertical rate) with the EDID 1.4
  "continuous frequency" flag set. A DisplayID 2.1 Adaptive-Sync data block
  can also carry it.
- **AMD FreeSync over HDMI:** an AMD vendor-specific data block in the CTA extension, with the range.
- **HDMI 2.1 VRR:** VRRmin/VRRmax fields in the HDMI Forum vendor-specific data block.

Caveat: the EDID only *advertises* VRR. Whether the host actually runs variable
refresh also depends on the driver and the output path. With a virtual display
driver or an EDID override on a port with nothing connected, the result depends
on the platform. Testing this is tracked as its own issue.

## Using the EDID

- **Linux:** put the `.bin` in `/lib/firmware/edid/` and boot with
  `drm.edid_firmware=<connector>:edid/<name>.bin` (plus `video=<connector>:e`
  to force the connector on with nothing plugged in).
- **Windows:** load it into a virtual display driver that accepts a custom
  EDID, or use a registry EDID override on a real output.

Full per-platform guides are planned.

## Development

Requirements: Rust (stable) with the `wasm32-unknown-unknown` target, Node 22+, pnpm (`corepack enable` picks up the pinned version).
For the integration tests you also need a recent `edid-decode`. It has no
release binaries and distro packages are often years old, so build it from
the pinned [v4l-utils](https://git.linuxtv.org/v4l-utils.git) release, which
is where edid-decode lives now (needs curl, meson, ninja, a C/C++ compiler):

```sh
scripts/build-edid-decode.sh          # installs to .tools/bin/edid-decode
export PATH="$PWD/.tools/bin:$PATH"
```

Specs and reference sources are indexed in [`reference-docs/`](reference-docs/README.md).

```sh
# Rust core
cargo test
cargo clippy --all-targets -- -D warnings

# WASM build
cargo build -p edid-wasm --target wasm32-unknown-unknown --release

# Frontend
cd frontend
pnpm install
pnpm dev
pnpm check
```

Repository layout:

```
crates/edid-core   EDID generation library (pure Rust, no I/O)
crates/edid-wasm   wasm-bindgen bindings used by the frontend
frontend/          Svelte 5 + Vite SPA, built to a static site
reference-docs/    spec index, fetch script for reference sources, our notes
```

## Testing philosophy

The goal is a full generation test suite checked against real EDID consumers,
not only against our own parser:

- **edid-decode `--check`**: every generated EDID must decode with zero
  failures and zero warnings, and every requested mode must show up in the
  decoded output.
- **Linux kernel DRM EDID parser** (KUnit): the modes the kernel probes from our
  EDID must match the modes requested.
- **CVT-RB2 timings** are checked against `edid-decode --cvt`.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
