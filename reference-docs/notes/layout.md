# Layout planning

Implemented in `crates/edid-core/src/layout.rs` (`plan`, `Layout::encode`).
Encoders (`base`, `cta`, `dtd`) never decide placement; the planner never
writes bytes.

## Order

Modes are placed in **the user's list order**, so the first (most important)
modes land in the blocks every parser reads:

1. **Base block (EDID 1.3)**: modes 1–2. Mode 1 is preferred and native.
2. **CTA-861 block 1**: HF-EEODB (when > 1 extension), VCDB, HDMI VSDB,
   [HDMI Forum VSDB], then 6 DTDs (HDMI 1.4) or 5 (HDMI 2.x).
3. **CTA-861 blocks 2+**: DTDs only (offset 4), 6 each. Byte 3 is identical
   to block 1, as edid-decode requires.
4. **DisplayID 2.0 blocks**, for modes that don't fit a DTD: 4 timings in
   the first, 5 in each further one. See `displayid.md`, which also covers
   the native-mode fallback and the duplicate preferred timing.

## More than one extension: HF-EEODB

HDMI requires EDID 1.3, and EDID 1.3 with more than 2 blocks needs a Block Map
unless an HDMI Forum **EDID Extension Override Data Block** (HDMI 2.1
§10.3.6, CTA extended tag 0x78) is present. The base block's extension count
stays 1, and the EEODB, which must be the first data block of block 1, gives
the real count. edid-decode checks both.

- Linux: supported (`edid_hfeeodb_extension_block_count` in `drm_edid.c`).
- Windows: **unverified**. A parser that ignores the EEODB reads only the base
  block and CTA block 1, so it sees the first 7–8 modes. That's why order matters.
  Test on Windows before relying on more than 8 modes there (#13).

## Budget

`DEFAULT_MAX_BLOCKS = 4` (512 bytes): 2 + 6 + 6 + 6 = **20 DTD modes** (HDMI 1.4)
or 19 (HDMI 2.x); DisplayID blocks count against the same budget. EDID allows 256 blocks, but every extra block meets more
parsers and buffers that stop early. A bigger budget is a #14 candidate.

## Errors (all name the 1-based mode)

| Error | When |
| --- | --- |
| `InvalidMode` | zero size, refresh not in (0, 1000] Hz |
| `ModeDoesNotFit` | horizontal rate > 510 kHz or vertical > 510 Hz (EDID range limits), or a native mode with no DTD stand-in |
| `DuplicateMode` | same timing as an earlier mode (e.g. 60 and 60.0001) |
| `OverBudget` | the first mode past the block budget |

Same `Config` ⇒ byte-identical EDID.

## Tests

- `layout::tests`: block counts by mode count, input order kept, EEODB only
  with > 1 extension, over-budget index, duplicates, determinism.
- `tests/random_configs.rs`: 300 seeded configs (1–22 modes, client sizes,
  arbitrary sizes, odd rates). Each either errors naming a real mode, or passes
  edid-decode `--check` cleanly and decodes to exactly its modes in order.
- Fixtures `3-blocks-9-modes` and `4-blocks-20-modes`.
