# Plan: store screenshot sets

Status: phases 1 to 3 done; phase 4 items ship one at a time.

Turn a few captures into screenshots ready for the App Store and Google Play: exact sizes, no alpha,
a caption on each, one look across the set, written in a folder layout the stores and fastlane expect.
It is a second mode of the editor (`handset --edit`), not a new window.

## What already exists

- `Style` and `Layout` (`style.rs`) draw at any size. `Layout`'s fields are public, so a fixed canvas
  can be built by hand and drawn with `backdrop()` and `compose_over()`. Background, shadow, corner
  radius and tilt work unchanged.
- `connect.rs` has `ab_glyph`, Inter Regular and SemiBold, `measure()` and `wrap()`.
- Looks (`presets.rs`) and `--style <name>` already act as a brand kit.
- `restyle::Control` gives progress and cancel for exports; `json.rs` reads and writes JSON.
- The generic device frames (ADR 0021) can be drawn around a bare screen.

What is missing: text drawn into an `Img`, upscaling (`downscale()` only shrinks), a table of store
targets, validation, and an editor that holds more than one picture.

## Decisions

- **One mode of the editor.** `Editor` gains `store: Option<StoreSet>`. `None` keeps today's single-file
  editor exactly as it is.
- **A shot is a bare screen.** `render` draws the device frame itself, so every shot in a set has the same
  frame at the same size. A capture saved with a frame is detected by its alpha and used as it is, with a
  validation warning that frames may not match.
- **Every shot in a set uses the same phone height**, not each its own fit, so mixed devices still line up.
- **Pictures only.** Recordings are refused with "Videos aren't supported in store sets yet."
- **Android captures for App Store targets: warn, do not block.** Apple wants the app on iOS; `--ios`
  captures are the right source.
- **Target sizes live in one table** in `store.rs`. Checked against Apple's and Google's pages on
  2026-12-08; the comment above the table records what they said.

## New code

### `app/src/text.rs` (moved out of `connect.rs`)

Move `font()`, `measure()` and `wrap()` here and add:

```rust
pub fn draw(img: &mut Img, x: f32, y: f32, weight: Weight, px: f32, color: [u8; 3], text: &str);
```

`connect.rs` and `popup.rs` import it. No behaviour change; its own commit.

Limit: `ab_glyph` does no shaping and Inter covers Latin, Greek and Cyrillic only. Right-to-left
scripts, CJK and Devanagari are out of scope until phase 4 (see there).

### `app/src/store.rs` (pixels only, no UI)

```rust
pub enum Store { AppStore, Play }
pub struct Target { id: &'static str, store: Store, label: &'static str,
                    size: (u32, u32), min: usize, max: usize, max_bytes: Option<u64> }
pub const TARGETS: &[Target] = &[ /* iPhone 6.9, iPhone 6.5, iPad 13, Play phone */ ];

pub struct Caption { pub title: String, pub subtitle: String }
pub enum Placement { Top, Bottom }
pub struct Shot { pub path: PathBuf, pub caption: Caption }
pub struct Set { pub shots: Vec<Shot>, pub style: Style, pub placement: Placement,
                 pub bleed: bool, pub panorama: bool, pub targets: Vec<&'static str> }

pub fn render(src: &Img, set: &Set, index: usize, t: &Target, phone_h: u32, image: Option<&Img>) -> Img;
pub fn phone_height(srcs: &[(u32, u32)], t: &Target, set: &Set) -> u32;
pub fn validate(set: &Set, srcs: &[(u32, u32)], t: &Target) -> Vec<Issue>;
pub fn export(dir: &Path, set: &Set, control: &restyle::Control) -> Result<Exported, String>;
pub fn load(path: &Path) -> Result<Set, String>;   // store.json
pub fn save(path: &Path, set: &Set) -> Result<(), String>;
```

`render`, in order:

1. Canvas at the target's exact size.
2. Caption band of about 22% of the height, at the top or the bottom.
3. Frame the screen, then scale it to `phone_h`. Bleed lets the phone run off the far edge by about 12%.
   Upscaling uses a new bilinear `resize`; `downscale` stays for shrinking.
4. `backdrop()` with a hand-built `Layout`, then `compose_over()`. With `panorama`, the background is
   drawn once across `N × width` and each shot takes its slice, offset by `index`.
5. Caption with `text::draw`, wrapped to two lines at most. Text colour from the background's brightness
   under the caption; if contrast is below 4.5:1, a soft band is drawn behind the text.
6. Flatten alpha. `Background::None` falls back to `DARK`: neither store takes transparency.

Bleed and tilt together: tilt is turned off while Bleed is on (the tilt controls are greyed out with a
reason), rather than clipping turned corners and shadows unpredictably.

`validate` reports:

| Issue | Level |
|---|---|
| Fewer than `min` or more than `max` shots | error |
| Output not the exact target size, or alpha present | error (a bug, but checked) |
| Screen upscaled more than 1.25× | warning, says to use a higher-resolution phone or drop `--max-size` |
| Caption longer than two lines | warning |
| Caption contrast below 4.5:1 after the band | warning |
| Android capture on an App Store target | warning |
| Shot saved with its own frame | warning |
| File over `max_bytes` after writing | handled: rewritten as JPEG at quality 92, noted |

The noise `backdrop()` adds to gradients compresses badly in PNG, so the size check happens after writing
each file, not by estimate.

`export` writes `<out>/<store>/<target>/01.png …` and a `store.json` beside them, and returns the folder
and a file count.

### `store.json`

The shots (paths, in order), captions, placement, bleed, panorama, targets and the style spec
(`Style::to_spec()`). Written with `json.rs`. **Saved on every change**, not only on export, so closing
the window loses nothing.

## Editor changes (`app/src/editor.rs`)

- **State:** `store: Option<StoreSet>` with the `Set`, each shot's preview `Img` and texture, the selected
  shot, a dirty flag per shot, and one shared backdrop per target (drawn once, as the single-file
  preview does today).
- **Undo** covers the whole set, not only the style: `history` becomes a list of set snapshots in store
  mode (style, captions, order, shots added and removed), burst-grouped like today.
- **Keyboard:** Escape (close), Cmd+Z (undo) and Space (play) are skipped while
  `ctx.wants_keyboard_input()`, so typing a caption never closes the window or undoes the look. This also
  fixes the same latent issue for the look-name field.
- **Left panel in store mode:**
  1. Targets card: a checkbox per target, replacing Aspect ratio.
  2. Caption card: title and subtitle for the selected shot, Top or Bottom, Bleed, Panorama.
  3. Presets and Background as today. Layout keeps Corner radius and Shadow, hides Padding; Tilt is
     greyed out while Bleed is on.
- **Centre panel:** a horizontal strip of previews about 360 px tall in place of the single preview.
  Click to select, drag to reorder, a "+" tile at the end. Only dirty shots are redrawn.
- **Dropped files** are added to the set in store mode instead of opening a new editor.
- **Export area:** validation lines (passed, warnings, errors), "Export N files", progress and cancel
  through `restyle::Control`. `Export` changes from `Receiver<Result<PathBuf, String>>` to carry the folder
  and count; the "Saved" box says "16 files" and "Show in folder" opens the folder.

## Ways in

- **From the app:** **Recent Captures > (a PNG) > Add to Store Set...** runs `handset --store-add <png>`,
  which adds the picture to `store.json` in its folder (starting one if needed) and opens the editor.
- **From the single-file editor:** an "Add to a store screenshot set" link under Export does the same.
- **CLI:** `handset --store a.png b.png …` or `handset --store <dir>/store.json`.
- **Headless:** `handset --store-export <store.json> [--out <dir>]`, which calls `store::export` with no UI,
  for CI and agents. Add a matching MCP tool and `handset ctl` command if agents should build sets from
  live captures.

## Clean status bar (in the live app, not the editor)

Demo mode has to be on when the screenshot is taken, so it lives in the mirroring app: a menu toggle
"Clean status bar" and `handset ctl demo-mode on|off`. It enables Android's system UI demo mode (9:41,
full battery, full signal, no notifications) and **always turns it off again** when toggled off, on
disconnect and on quit, per the rule that changes to the phone are restored.

## Phases

| Phase | Work | Done when |
|---|---|---|
| 1 | `text.rs` split; `store.rs` with `render`, `resize`, `phone_height`, `validate`; unit tests | Tests pass: exact size, no alpha, two-line wrap, upscale and contrast warnings, panorama slices line up, mixed devices share a phone height |
| 2 | Editor store mode: strip, caption and targets cards, keyboard focus fix, whole-set undo, autosaved `store.json` | A three-shot set can be built, edited, closed and reopened with `--edit --store` |
| 3 | Export with file-size fallback, validation in the UI, ways in (menu item, editor link, CLI, headless export), ADR 0051, changeset, `docs/store-screenshots.md`, AGENTS.md layout rows for `text.rs` and `store.rs` | Exported files pass every validation rule; the flow works from a Finder-launched app |
| 4 | Each ships separately: Play feature graphic (1024×500); captions per language (Latin scripts first); fastlane folder layout; clean status bar in the live app; shaping (`rustybuzz`) and fallback fonts for other scripts | Per item |

## Notes from phase 1

- `Layout` gained `span`, so a panorama's background is drawn as slices of one wide background without
  drawing the wide one.
- `downscale` moved from `editor.rs` to `style.rs`; `store::resize` uses it to shrink and is bilinear to
  enlarge.
- The screen is drawn one pixel past the frame's hole on every side, which the bezel hides: without it a
  hairline of background showed between screen and frame.
- The caption sits 15% of the band towards the phone rather than in the band's middle.
- `store.rs` carries `#![allow(dead_code)]` until the editor uses it in phase 2; remove it then.

## Notes from phase 2

- The flag is `handset --store [store.json | png...]`, not `--edit --store`: `--edit` takes one file and
  this takes several. With nothing after it, a file picker asks for pictures or a set file. Update the ways-in
  section to match.
- Shots are reordered with arrow buttons on the selected shot, not by dragging; dragging can come later.
- The store-mode code is a child module, `src/editor/store_mode.rs`, so `editor.rs` keeps only small hooks.
- Previews are drawn 760 px tall from screens shrunk to 1000 px, and only redrawn when the set, the previewed
  store or the background picture changes.
- The bottom of the panel says where the set is saved; the Export button arrives in phase 3.
- `json::Json::as_array` is no longer test-only.

## Notes from phase 3

- No JPEG fallback: a 1080 x 1920 RGB picture is about 6.2 MB before compression, under Play's 8 MB. The size
  check stays as an error.
- Export goes to `<set name>/<app-store|google-play>/<target>/01.png ...` beside the set, and removes only
  `NN.png` files from an earlier export.
- The checks run on the previews (with full-size enlargement) and again on export; nothing blocks an export.
- `--store-add <png>` is how the menu and the editor link start or extend a set; the set lives in the
  picture's folder, so captures from the app go to `~/Pictures/handset/store.json`.
- `--store-export` exits 1 on errors. No MCP tool or `handset ctl` command yet.
- `store.rs` no longer needs `#![allow(dead_code)]`.
- The target table was checked against both stores' pages on 2026-12-08: every size and count matched.
  Play's "at least 4 screenshots to be featured" was added as a warning.

## Tests

- `store.rs`: unit tests on small synthetic `Img`s for every row of the validation table, panorama offsets,
  shared phone height, alpha flattening and the JPEG fallback.
- `text.rs`: the existing connect-screen rendering is unchanged (compare against a stored PNG).
- `editor.rs`: tests in the style of the existing `editor()` helper for reordering, caption edits in undo
  history, and shortcuts being ignored while a text field has focus.
- Manual: export a set from real captures and upload it to App Store Connect and the Play Console as a
  draft to confirm both accept it. Delete the test captures afterwards.

## Known limits

- Captions in right-to-left scripts, CJK and Devanagari render wrong until shaping lands in phase 4.
- Store sets are pictures only; App Preview and Play promo videos are not covered.
- Target sizes must be checked against the stores' current rules before each release that changes them.
