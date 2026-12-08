//! A clean status bar for screenshots: Android's system UI demo mode, which shows 9:41, a full battery, full
//! Wi-Fi and signal, and no notification icons.
//!
//! It changes the phone, so it is always put back: when turned off, when the session ends and when Handset
//! quits. A marker file in `~/.config/handset` remembers it while it is on, so a Handset that was killed
//! turns it off the next time it connects to that phone. The menu, `handset ctl demo-mode` and the MCP tool
//! all go through here, so whichever turned it on, the others see it.

use std::path::PathBuf;
use std::sync::Mutex;

/// The phone demo mode is on for, and what `sysui_demo_allowed` was before (`null` when it was not set).
struct On {
    serial: String,
    allowed_before: String,
}

static ON: Mutex<Option<On>> = Mutex::new(None);

/// The broadcasts that set the status bar. Each is one `am broadcast` in a single `adb shell` call.
const ENTER: &[&str] = &[
    "command enter",
    "command clock -e hhmm 0941",
    "command battery -e level 100 -e plugged false",
    "command network -e wifi show -e level 4",
    "command network -e mobile show -e datatype none -e level 4",
    "command notifications -e visible false",
];

fn script(commands: &[&str]) -> String {
    commands
        .iter()
        .map(|c| format!("am broadcast -a com.android.systemui.demo -e {c} >/dev/null"))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The value to put back: `settings delete` for a key that was not set, else `settings put`.
fn restore(allowed_before: &str) -> String {
    match allowed_before {
        "0" | "1" => format!("settings put global sysui_demo_allowed {allowed_before}"),
        _ => "settings delete global sysui_demo_allowed".to_string(),
    }
}

fn marker(serial: &str) -> PathBuf {
    let safe: String = serial.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    crate::settings::dir().join(format!("demo-{safe}"))
}

fn shell(serial: &str, script: &str) -> Result<String, String> {
    crate::adb::run(serial, &["shell", script]).map_err(|e| e.to_string())
}

/// Demo mode is on for this phone (or, with no serial, for any).
pub fn is_on(serial: Option<&str>) -> bool {
    ON.lock().unwrap().as_ref().is_some_and(|on| serial.is_none_or(|s| s == on.serial))
}

/// Turn the clean status bar on. Turning it on again only sets the bar again.
pub fn enable(serial: &str) -> Result<(), String> {
    let mut on = ON.lock().unwrap();
    if on.as_ref().is_some_and(|o| o.serial != serial) {
        // one phone at a time: put the other one back first
        let other = on.take().unwrap();
        let _ = put_back(&other);
    }
    let allowed_before = match on.as_ref() {
        Some(o) => o.allowed_before.clone(),
        None => shell(serial, "settings get global sysui_demo_allowed")?,
    };
    // remembered before the phone changes, so a crash in between still puts it back
    let _ = std::fs::create_dir_all(crate::settings::dir());
    std::fs::write(marker(serial), &allowed_before).map_err(|e| e.to_string())?;
    shell(serial, &format!("settings put global sysui_demo_allowed 1; {}", script(ENTER)))?;
    *on = Some(On { serial: serial.to_string(), allowed_before });
    Ok(())
}

/// Turn it off, if it is on, and put the phone's setting back.
pub fn disable() -> Result<(), String> {
    let Some(on) = ON.lock().unwrap().take() else { return Ok(()) };
    put_back(&on)
}

fn put_back(on: &On) -> Result<(), String> {
    // the status bar keeps the demo battery after `exit` until the level next changes: show the real one first
    let battery = shell(&on.serial, "dumpsys battery").ok().and_then(|t| real_battery(&t));
    let mut commands = Vec::new();
    let real;
    if let Some((level, plugged)) = battery {
        real = format!("command battery -e level {level} -e plugged {plugged}");
        commands.push(real.as_str());
    }
    commands.push("command exit");
    let result = shell(&on.serial, &format!("{}; {}", script(&commands), restore(&on.allowed_before)));
    // a phone that went away keeps the marker, so it is put back when it returns
    if result.is_ok() {
        let _ = std::fs::remove_file(marker(&on.serial));
    }
    result.map(|_| ())
}

/// The battery level and whether it is charging, from `dumpsys battery`.
fn real_battery(dump: &str) -> Option<(u8, bool)> {
    let mut level = None;
    let mut plugged = false;
    for line in dump.lines().map(str::trim) {
        if let Some(v) = line.strip_prefix("level:") {
            level = v.trim().parse().ok();
        } else if line.ends_with("powered: true") {
            plugged = true;
        }
    }
    level.map(|l: u8| (l.min(100), plugged))
}

/// A phone has connected: if an earlier Handset left demo mode on for it, turn it off.
pub fn recover(serial: &str) {
    // held throughout, so an `enable` at the same moment cannot be undone by this
    let on = ON.lock().unwrap();
    if on.as_ref().is_some_and(|o| o.serial == serial) {
        return;
    }
    let Ok(allowed_before) = std::fs::read_to_string(marker(serial)) else { return };
    let on = On { serial: serial.to_string(), allowed_before: allowed_before.trim().to_string() };
    match put_back(&on) {
        Ok(()) => eprintln!("turned off the clean status bar an earlier Handset left on"),
        Err(e) => eprintln!("could not turn off the clean status bar left on earlier: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_is_put_back_as_it_was() {
        assert_eq!(restore("0"), "settings put global sysui_demo_allowed 0");
        assert_eq!(restore("1"), "settings put global sysui_demo_allowed 1");
        assert_eq!(restore("null"), "settings delete global sysui_demo_allowed");
        assert_eq!(restore(""), "settings delete global sysui_demo_allowed");
    }

    #[test]
    fn every_command_is_a_demo_broadcast() {
        let s = script(ENTER);
        assert_eq!(s.matches("am broadcast -a com.android.systemui.demo -e command ").count(), ENTER.len());
        assert!(s.contains("hhmm 0941"));
        assert!(s.contains("notifications -e visible false"));
    }

    #[test]
    fn the_real_battery_is_read_back() {
        let dump = "Current Battery Service state:\n  AC powered: false\n  USB powered: true\n  Wireless powered: false\n  status: 2\n  level: 47\n  scale: 100\n";
        assert_eq!(real_battery(dump), Some((47, true)));
        assert_eq!(real_battery("  AC powered: false\n  level: 80\n"), Some((80, false)));
        assert_eq!(real_battery("nothing"), None);
    }

    #[test]
    fn a_serial_makes_a_safe_file_name() {
        let m = marker("192.168.1.20:5555");
        assert_eq!(m.file_name().unwrap(), "demo-192_168_1_20_5555");
    }
}
