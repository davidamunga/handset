# 0052. Clean the status bar with Android's demo mode, and always put it back

- Status: accepted
- Date: 2026-12-08

## Context

Store screenshots show the phone's status bar. A real one shows the time of day, a half-empty battery and
notification icons from other apps, which look careless in a listing and can show what else is on the phone.
Painting over the bar in the picture would not match each phone's own icons and font. Android has a demo
mode for this: the system UI shows a set time, full battery and signal, and hides notification icons.

Turning it on changes the phone, and the project's rule is that anything that changes the phone is put back.

## Decision

- `demo.rs` turns demo mode on with `settings put global sysui_demo_allowed 1` and the
  `com.android.systemui.demo` broadcasts (9:41, battery 100 and unplugged, full Wi-Fi and mobile signal,
  notifications hidden), in one `adb shell` call.
- It keeps what `sysui_demo_allowed` was before, and turning it off sends `exit` and puts that value back
  (or deletes the key if it was not set).
- It is turned off when chosen again, when a session ends and when Handset quits. Before the phone is
  changed, a marker file `~/.config/handset/demo-<serial>` records the earlier value, so if Handset is killed,
  the next connection to that phone turns demo mode off. The file is removed only once the phone has been put
  back.
- One phone at a time. The menu, `handset ctl demo-mode on|off` and the MCP tool `phone_clean_status_bar` all
  go through `demo.rs`, so each sees what the others did.
- Capturing into a store set turns it on, and stopping turns it off.

## Consequences

- iPhones and iPads have no demo mode; the menu item is disabled for them.
- A phone unplugged while demo mode is on keeps it until it connects to Handset again (or is restarted, which
  also ends demo mode on most phones).
- Some phone makers' system UIs ignore parts of the demo broadcasts; the screenshot shows whatever the phone
  draws.
