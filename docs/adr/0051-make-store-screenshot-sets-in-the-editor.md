# 0051. Make store screenshot sets in the editor

- Status: accepted
- Date: 2026-12-08

## Context

People who mirror their phone with Handset often need screenshots for the App Store and Google Play. The
stores ask for exact pixel sizes and a set number of pictures, and they refuse PNGs with an alpha channel.
Most listings also put a short caption over each phone, with one look across the set. Doing this by hand
means a design tool and a lot of resizing. The editor already has backgrounds, frames, shadows and looks,
so it can do most of the work.

## Decision

- A **store set** is a list of screenshots with a caption each, one look, one device frame, and the stores
  to export for. It is saved as `store.json` beside the pictures, with paths relative to the set file, and
  saved again after every change.
- It is a **second mode of the editor** (`src/editor/store_mode.rs`), not a new program. The single-file
  editor does not change.
- The pixels are drawn in **`store.rs`**, which has no UI. The editor, the export and the tests all call it.
  Text is drawn on the CPU with the Inter fonts already in the app (`text.rs`, moved out of `connect.rs`).
- **Each shot is a bare screen.** `store.rs` draws the device frame, and every shot in a set uses the same
  phone height, so a set looks like one design. A capture that already has a frame is used as it is.
- **Target sizes are in one table** in `store.rs`: iPhone 6.9", iPhone 6.5", iPad 13" and Play phone.
  They were checked against Apple's and Google's pages on 2026-12-08, and the comment above the table
  records what those pages said. Check them again before a release that relies on them.
- **The export writes RGB PNGs** to `<set name>/<app-store|google-play>/<target>/01.png ...` beside the
  set. It removes only files named `NN.png` left by an earlier export, so a shorter set leaves no strays
  and other files stay.
- **Checks, not blocks.** The same rules run on the previews and on the export: picture count, file size
  (Play's 8 MB), caption too long, text that is hard to read, a screen enlarged too much, frames that do
  not match, and an Android frame in an App Store set. Errors are things a store would reject; warnings
  are things that would look poor. The export still writes the files and lists them.
- **Ways in:** `handset --store [store.json | png...]`; **Recent Captures > (a PNG) > Add to Store Set...**
  and a link in the single-file editor, which both run `handset --store-add <png>`; and
  `handset --store-export <store.json> [--out <folder>]` with no window, which exits 1 when there are
  errors.

## Consequences

- There is no JPEG fallback. A 1080 x 1920 RGB picture is at most about 6.2 MB before compression, under
  Play's 8 MB limit. The size check stays in case the table changes.
- Captions in right-to-left scripts, CJK and Devanagari are drawn wrong until text shaping is added.
- Sets are pictures only. App Previews and Play promo videos are not covered.
- The Play feature graphic, captions per language, the fastlane folder layout and a clean status bar on
  the live phone are left for later changes (see `docs/plans/store-screenshots.md`).
