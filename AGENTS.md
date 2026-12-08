# AGENTS.md

Guidance for coding agents (and humans) working in this repository.

## What this is

Handset mirrors and controls an Android phone from a Mac, inside a realistic phone frame. It is a
small native Rust app that implements the desktop side of the scrcpy protocol and embeds the
**unmodified** scrcpy server. It is tested on macOS and Windows 11; macOS is the primary platform.

## Layout

| Path | What lives there |
|---|---|
| `app/` | The Rust crate (binary `handset`) |
| `app/src/adb.rs`, `server.rs` | Run adb, push and start the server, read its sockets |
| `app/src/stream.rs` | Video thread: read packets, decode H.264, publish the latest frame |
| `app/src/tap.rs` | A copy of the phone's H.264 packets before decoding, for Share (keyframes carry the SPS and PPS; a slow reader loses frames, never the video thread) |
| `app/src/share.rs`, `share_input.rs`, `share_audio.rs` | Share: a small HTTP server hands a browser the viewer page and answers its WebRTC offer; the host approves every viewer (watch or control) first; the phone's H.264 goes out through `str0m` untouched; what a controlling viewer sends is parsed strictly and gated; the phone's raw sound is cut into 20 ms frames and encoded to Opus once for all viewers; the host also serves the frame and the editor's backgrounds to the page and tells it how to draw the phone (the contract is `docs/share-protocol.md`) |
| `app/src/render.rs`, `shader.wgsl` | wgpu renderer: YUV to RGB on the GPU, bezel, overlays, offscreen capture |
| `app/src/mcp.rs`, `json.rs` | `handset mcp`: the control socket's commands as MCP tools over standard input and output; the small JSON reader and writer it uses |
| `app/src/ctl.rs`, `ui.rs`, `helper.rs` | The control socket and `handset ctl` (`docs/agents.md`); reading the screen as text from `uiautomator` XML; the client for the helper on the phone |
| `helper/` | The Java helper that describes the screen quickly on the phone; `helper/build.sh` builds `app/assets/handset-helper.jar` (`docs/runbooks/rebuild-helper.md`) |
| `app/src/app.rs` | winit window, input, toolbar, toast, menu events, recording timer |
| `app/src/control.rs` | Control messages sent to the phone (touch, scroll, keys, text, rotate) |
| `app/src/demo.rs` | The clean status bar (Android's demo mode) for screenshots, with what the phone had before kept in a marker file so it is always put back |
| `app/src/frame.rs`, `overlay.rs`, `toolbar.rs` | Bezel loading, bitmap-font pills, toolbar icons |
| `app/src/audio.rs`, `capture.rs` | Raw PCM audio and playback; screenshots and ffmpeg recording |
| `app/src/ios.rs` | `--ios` (macOS): an iPhone or iPad over USB through AVFoundation screen capture, video and audio, view only |
| `app/src/audio_preview.rs` | Sound for the editor's video preview: ffmpeg decodes the audio and a feeder paces it to the speakers |
| `app/src/connect.rs`, `mirror.rs` | The landing screen drawn in the frame while no phone is ready (USB status, Wi-Fi list, QR pairing, clickable buttons); one mirroring session (scrcpy server or iOS capture, video, audio) |
| `app/src/tilt.rs` | Turning a picture in 3D (yaw, pitch, roll): corners, perspective projection, homography warp |
| `app/src/style.rs`, `restyle.rs` | Capture styling: background, padding, shadow, radius, aspect, tilt (pure pixels); styling saved PNG, MP4 and GIF files (ffmpeg for video) |
| `app/src/trim.rs` | The part of a recording to keep (start and end, clamped), used by the editor's trim handles and the export |
| `app/src/presets.rs` | Named looks (a style saved under a name): built-in ones, yours in `~/.config/handset/looks`, and `--style <name>` |
| `app/src/editor.rs` | `handset --edit <file>`: egui window with live preview and playback, run as its own process |
| `app/src/store.rs`, `editor/store_mode.rs` | Store screenshot sets (`docs/store-screenshots.md`): the target sizes, each shot drawn at a store's exact size with a caption and frame, the checks, the RGB PNG export and `--store-export`; the editor's store mode (`--store`), with the strip, caption cards and autosaved `store.json` |
| `app/src/text.rs` | Text drawn on the CPU in the bundled Inter fonts (measure, wrap, draw), for the connect screen, the drawn menu and store captions |
| `app/src/update.rs`, `install.rs` | Looking for a newer release; how this copy was installed (Homebrew, Scoop, winget, a download) and what the update notice says for each |
| `app/src/updater.rs` | Updating a downloaded install in place: download, verify, unpack, then a helper script swaps the app (with rollback) |
| `app/src/verify.rs` | Release signature and checksum checks (Ed25519 over `SHA256SUMS`), and `--verify-release` |
| `app/src/menu.rs`, `tools.rs` | The right-click menu as data, shown natively on macOS and Windows; tool lookup, error dialogs, default arguments |
| `app/src/popup.rs` | The same menu drawn in the window (Linux, or `HANDSET_DRAWN_MENU=1`): layout, placement at edges, pointer and keys |
| `app/assets/` | Embedded scrcpy server, the on-phone helper jar, the built-in phone frames, the Inter fonts and the Share viewer page |
| `site/` | The website (Vite, React, Tailwind): its own package, never shipped in a release; see `site/README.md` |
| `frames/` | Script that generates the frame PNGs |
| `app/packaging/` | App icon: SVG sources, `AppIcon.icns` and a README PNG (rebuild with `scripts/make-icon.sh`) |
| `scripts/` | Packaging, icon, version-sync, release-branch (`release-branches.sh`, tested by `test-release-branches.sh`), update-key (`update-key.sh`, tested by `test-update-key.sh`) and hook scripts |
| `.changeset/`, `package.json` | Changesets config and the version it bumps (release tooling only, see `docs/runbooks/release.md`) |
| `docs/adr/`, `docs/runbooks/` | Architecture decisions and repeatable procedures |

## Commands

```sh
cd app
cargo run --release -- --audio     # run against a connected phone
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo test -- --ignored clipboard  # changes the real clipboard, run on purpose only
../scripts/package-macos.sh        # builds dist/Handset.app
../scripts/install-hooks.sh        # enable the commit message hook
npm run changeset                  # (repo root) add a changeset for a user-visible change
```

## Conventions

- Commits and PR titles use Conventional Commits. Scopes are in `.commit-scopes`.
- Do not add attribution lines to commit messages or pull request descriptions.
- Rust 2024 edition, `rustfmt.toml` in `app/`, clippy clean with `-D warnings`.
- Comments explain why, not what. Keep them as sparse as the surrounding code.
- `app/packaging/windows/handset.res` holds the exe icon; regenerate it with `scripts/make-windows-res.ps1`.
- Windows-only code is behind `cfg(windows)`; shell out via `tools::command` so no console window flashes.
- macOS-only code is behind `cfg(target_os = "macos")` and must not break other targets.
- Do not commit build output, the local `scrcpy/` checkout, `frames/out/` or personal captures.
- Record architectural decisions as ADRs (see `docs/adr/README.md`) in the same change.

## Testing and safety

- Most behaviour needs a real phone. Check `adb devices` first.
- Do not send synthetic mouse or keyboard events to the developer's machine, or take full-screen
  screenshots of it, without asking. Capture only the app window (`screencapture -l <window id>`).
- Anything that changes the phone (rotation, volume, settings, launched apps) must be restored
  afterwards. Use `--mute` when testing audio so the Mac stays quiet.
- Delete test captures from `~/Pictures/handset` and `~/Movies/handset` when you are done, and do not
  overwrite the user's clipboard without saying so.
- When writing files from a shell, quote heredocs (`<<'EOF'`) so backticks and `$` in Markdown are
  never executed.

## Architecture in one paragraph

adb forwards a local port to the server on the phone. `server.rs` opens the video, optional audio and
control sockets in that order. A video thread decodes H.264 with openh264 and writes the newest
frame into a shared slot, waking the UI thread through an event-loop proxy. The UI thread uploads the
planes to wgpu, draws video then bezel, and writes control messages straight to the control socket.
The toolbar, toast and REC pill are drawn only in the window pass, so screenshots and recordings,
which render offscreen through `Renderer::capture`, never contain them.

## Gotchas

- `SERVER_VERSION` in `server.rs` must equal the embedded server's version exactly.
- A Finder-launched app has a bare `PATH`; always locate `adb` and `ffmpeg` through `tools::find`.
- The window is transparent and borderless when a frame is active; hit-testing uses a quarter-
  resolution alpha mask of the bezel.
- Frame metadata is a sidecar `<name>.frame` file holding `x y w h` of the screen area in pixels.
- wgpu 30 differs from older tutorials (for example `queue.present(frame)`); read the crate source.
