# AGENTS.md

Guidance for AI coding agents (and humans) working in this repo.

## What this project is

A static web app that generates EDID binaries advertising user-chosen
resolutions/refresh rates, optionally with HDR and VRR, for game-streaming
hosts. Read `README.md` first for scope.

**Product rule: keep it minimal.** Users choose modes (W×H@Hz), HDR on/off and
a VRR range. Nothing else. Never expose porches, sync polarity, pixel clocks,
or raw data blocks in the default UI. An opt-in "Advanced" section may come
later (see the issues), but only on top of good automatic defaults, never
instead of them. If something seems to need a new user option, open an
issue instead of adding one.

## Layout

```
Cargo.toml          workspace root
crates/edid-core    all EDID logic; pure Rust, no I/O, no wasm deps
crates/edid-wasm    wasm-bindgen glue only; no EDID logic
frontend/           Svelte 5 + Vite + TypeScript SPA (static build)
reference-docs/     spec index, fetch script, our own notes (see its README)
```

## Reference docs

Before implementing or changing any block encoder, read the relevant entry in
`reference-docs/README.md`. Run `reference-docs/fetch.sh` to get the kernel
and edid-decode sources into `reference-docs/vendor/`, and check
`reference-docs/specs/` for local spec PDFs. Use vendored code only to
understand behaviour; never copy it into `crates/`. Record what you learn in
`reference-docs/notes/<topic>.md`, with spec section citations.

## edid-decode

edid-decode is now part of v4l-utils (`utils/edid-decode`); the standalone
repo is retired. There are no release binaries and distro packages are stale
(Ubuntu 24.04 ships a 2022 snapshot), so build it with
`scripts/build-edid-decode.sh` from the pinned v4l-utils release tarball
(installs to `.tools/bin/`). All external pins (v4l-utils version + sha256,
kernel tag) live in `pins.env`; bump them in their own commit. Use
`--skip-sha` when capturing edid-decode output for fixtures so the text does
not embed the edid-decode build SHA.

## Commands

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
cargo build -p edid-wasm --target wasm32-unknown-unknown --release

cd frontend && pnpm check && pnpm build
```

Run the relevant checks before every commit. CI (`.github/workflows/ci.yml`)
enforces the same set and deploys `main` to GitHub Pages.

## edid-core conventions

- Public API: `Config` in, `Result<Vec<u8>, Error>` out. Errors must be
  specific and actionable, e.g. "mode 7 (7680×4320@120) does not fit:
  needs DisplayID, extension budget exhausted". Never silently drop a mode.
- Keep encoders (`fn encode(&self) -> [u8; N]`) separate from layout/planning
  (which mode goes in which block). Unit-test each encoder byte by byte against
  spec examples or `edid-decode` output.
- Timings come from CVT-RB2 (`timing::cvt_rb2`, VESA CVT 2.0 §5.4) for every
  mode, even ones matching a CTA-861 VIC. See `reference-docs/notes/cvt-rb2.md`.
- Every block's checksum must be correct. Assert this in a shared test helper.
- No `unsafe`, no panics on user input, no floating-point surprises: compute
  timings in integer/fixed-point where the spec allows and document rounding.
- Cite the spec section in a comment next to each byte layout
  (e.g. `// VESA E-EDID 1.4 §3.10.2`, `// CTA-861-I §7.5.13`,
  `// DisplayID 2.1a §4.4`).

## Testing

Three layers. New features need all that apply:

1. **Unit tests** in `edid-core`, covering byte layouts and planning decisions.
2. **edid-decode integration tests:** generated EDIDs must pass
   `edid-decode --check` with no failures *and no warnings*, and each
   requested mode must appear in the decoded timings. These tests are skipped
   with a clear message if `edid-decode` isn't on `PATH`, unless
   `EDID_DECODE_REQUIRED=1` is set, in which case they must fail. CI sets it.
3. **Linux kernel DRM parser tests** (KUnit): the probed mode list must match
   the request.

Snapshots live in `crates/edid-core/tests/fixtures/`: `<case>.bin` plus its
`edid-decode --check --skip-sha` output as `<case>.txt`, so every change to the
bytes or to how edid-decode reads them shows up in review. Cases are listed in
`tests/fixtures.rs`; add one for every new generator feature. Regenerate with
`UPDATE_FIXTURES=1 cargo test -p edid-core --test fixtures` and review the
diff. Without edid-decode, only `.bin` files are written; when the `.txt`
files are stale, CI uploads a regenerated set as the `fixtures` artifact.

## Frontend conventions

- Svelte 5 runes (`$state`, `$derived`, `$props`). No legacy stores for new code.
- TypeScript strict. `pnpm check` must pass.
- Use pnpm only (pinned via `packageManager`). Never commit `package-lock.json`/`yarn.lock`.
- The WASM package is generated into `frontend/src/lib/wasm/` (gitignored).
- Static output only: no server, no network calls, no telemetry.

## Git

- Default branch is `main`.
- Small, focused commits. Reference the issue number (`Refs #12`, `Fixes #12`).
