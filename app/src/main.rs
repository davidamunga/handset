#![cfg_attr(windows, windows_subsystem = "windows")]

mod adb;
mod app;
mod apps;
mod audio;
mod audio_preview;
mod black;
mod capture;
mod clipboard;
mod connect;
mod control;
mod ctl;
mod demo;
mod discover;
mod dock;
#[cfg(test)]
mod docs_tests;
mod doctor;
mod editor;
mod frame;
mod helper;
mod install;
#[cfg(target_os = "macos")]
mod ios;
mod json;
mod mcp;
mod menu;
mod mirror;
mod overlay;
mod popup;
mod presets;
mod recent;
mod render;
mod restyle;
mod server;
mod settings;
mod share;
mod share_audio;
mod share_input;
mod shortcuts;
mod shortcuts_ui;
mod store;
mod stream;
mod style;
mod tap;
mod text;
mod tilt;
mod toolbar;
mod tools;
mod transfer;
mod trim;
mod ui;
mod update;
mod updater;
mod verify;

use std::sync::{Arc, Mutex};
use winit::event_loop::EventLoop;

fn usage() -> ! {
    eprintln!(
        "usage: handset [--frame <name|path|none>] [--max-size <px>]\n\
         \x20                  [--connect <ip[:port]> | --last | --wifi] [--start-app <package>] [serial]\n\
         \x20      handset --pair <ip:port> <code>\n\
         \x20      handset --restyle <png|mp4|gif> [--style <look name|style>]\n\
         \x20      handset --edit [png|mp4|gif]\n\
         \x20      handset --store [store.json | png...]   (screenshots for the App Store and Google Play)\n\
         \x20      handset --store-add <png>   (add a screenshot to the set in its folder)\n\
         \x20      handset --store-export <store.json> [--out <folder>]\n\
         \x20      handset --store-capture <store.json> [serial]   (screenshots go into the set, with a clean status bar)\n\
         \x20      handset --verify-release <folder>\n\
         \x20      handset ctl <command>   (drive a running Handset started with --ctl; `handset ctl help`)\n\
         \x20      handset mcp              (the same as tools for an AI agent, over MCP; see docs/agents.md)\n\
         \x20      handset --doctor\n\
         \x20                  [--audio [--mute] [--gain <dB>] [--no-normalize]] [--no-clipboard] [--no-clipboard-sync] [--show-touches] [--tilt <yaw,pitch,roll>] [--ctl] [--shortcuts] [--style <look>] [--style-captures] [--no-update-check] [--record-for <seconds>] [--record-format mp4|gif] [--record-size <px>] [--record-bg #rrggbb] [serial]\n\
         built-in frames: {}\n\
         right-click the phone for the menu; keys: Cmd/Ctrl+S screenshot, Cmd/Ctrl+E record, Cmd/Ctrl+R rotate (--shortcuts changes them)",
        frame::builtin_names().collect::<Vec<_>>().join(", ")
    );
    std::process::exit(2)
}

fn main() {
    // `handset mcp` is started by an AI agent and talks over its pipes: nothing else may touch the console or
    // standard output
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        std::process::exit(mcp::run());
    }
    #[cfg(windows)]
    tools::attach_console();
    // `handset ctl ...` talks to a running Handset and never opens a window
    if std::env::args().nth(1).as_deref() == Some("ctl") {
        let rest: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(ctl::client(&rest));
    }
    // what was changed in the menus last time; the command line below overrides it
    let saved = settings::Settings::load();
    shortcuts::reload();
    let mut frame_spec = match saved.get("frame") {
        Some("none") => None,
        Some(spec) => Some(spec.to_string()),
        None => Some("obsidian".to_string()),
    };
    let mut opts = server::Options { audio: saved.get_bool("audio").unwrap_or(false), ..Default::default() };
    let mut serial = None;
    let mut cap = capture::Settings::default();
    if let Some(f) = saved.get("format").and_then(capture::Format::parse) {
        cap.format = f;
    }
    cap.normalize = saved.get_bool("normalize").unwrap_or(cap.normalize);
    cap.clipboard = saved.get_bool("clipboard").unwrap_or(cap.clipboard);
    if let Some(s) = saved.get("style").and_then(style::Style::parse) {
        cap.style = s;
    }
    cap.auto_style = saved.get_bool("auto-style").unwrap_or(cap.auto_style);
    let mut restyle: Option<String> = None;
    let mut edit: Option<String> = None;
    let mut store_set: Option<Vec<String>> = None;
    let mut store_add: Option<String> = None;
    let mut store_capture: Option<std::path::PathBuf> = None;
    let mut mute = saved.get_bool("mute").unwrap_or(false);
    let mut record_for: Option<f32> = None;
    let mut connect: Option<String> = None;
    let mut wifi = false;
    let mut last = false;
    let mut ios = false;
    let mut frame_given = false;
    let mut update_check = saved.get_bool("update-check").unwrap_or(true);
    let mut touches = saved.get_bool("touches").unwrap_or(false);
    let mut tilt = saved.get("tilt").and_then(tilt::Tilt::parse).unwrap_or_default();
    let mut sync_clipboard = saved.get_bool("sync-clipboard").unwrap_or(true);
    let mut start_app: Option<String> = None;
    let mut ctl = saved.get_bool("ctl").unwrap_or(false);
    // no arguments: use the saved defaults (and `--audio` inside the app bundle)
    let given: Vec<String> = std::env::args().skip(1).collect();
    let mut args = if given.is_empty() { tools::default_args() } else { given }.into_iter().peekable();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--frame" => {
                let v = args.next().unwrap_or_else(|| usage());
                frame_spec = (v != "none").then_some(v);
                frame_given = true;
            }
            "--max-size" => opts.max_size = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage()),
            "--record-format" => {
                cap.format = args.next().and_then(|v| capture::Format::parse(&v)).unwrap_or_else(|| usage())
            }
            "--record-size" => cap.rec_size = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage()),
            "--record-bg" => cap.rec_bg = args.next().and_then(|v| capture::parse_color(&v)).unwrap_or_else(|| usage()),
            "--style" => {
                // a saved look's name, or a style written out
                cap.style = args.next().and_then(|v| presets::resolve(&v, &presets::load())).unwrap_or_else(|| usage());
            }
            "--style-captures" => cap.auto_style = true,
            "--edit" => edit = Some(args.next().unwrap_or_default()),
            "--store" => {
                // a set file, or pictures to start a set with; none: ask
                let mut files = Vec::new();
                while let Some(f) = args.next_if(|a| !a.starts_with('-')) {
                    files.push(f);
                }
                store_set = Some(files);
            }
            "--store-add" => store_add = Some(args.next().unwrap_or_else(|| usage())),
            "--store-capture" => {
                let set = args.next().unwrap_or_else(|| usage());
                store_capture = Some(std::path::absolute(&set).unwrap_or_else(|_| set.into()));
            }
            "--store-export" => {
                let file = args.next().unwrap_or_else(|| usage());
                let out = match args.next().as_deref() {
                    None => None,
                    Some("--out") => Some(args.next().unwrap_or_else(|| usage())),
                    Some(_) => usage(),
                };
                std::process::exit(store::run_export(file.as_ref(), out.as_deref().map(std::path::Path::new)));
            }
            "--shortcuts" => {
                if let Err(e) = shortcuts_ui::run() {
                    tools::die(&e);
                }
                return;
            }
            "--restyle" => restyle = Some(args.next().unwrap_or_else(|| usage())),
            "--audio" => opts.audio = true,
            "--ios" => ios = true,
            "--gain" => cap.gain_db = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage()),
            "--no-normalize" => cap.normalize = false,
            "--no-clipboard" => cap.clipboard = false,
            "--no-clipboard-sync" => sync_clipboard = false,
            "--show-touches" => touches = true,
            "--ctl" => ctl = true,
            "--tilt" => tilt = args.next().and_then(|v| tilt::Tilt::parse(&v)).unwrap_or_else(|| usage()),
            "--no-update-check" => update_check = false,
            "--version" => {
                println!("handset {}", update::CURRENT);
                return;
            }
            "--mute" => mute = true,
            "--record-for" => record_for = Some(args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage())),
            "--connect" => connect = Some(args.next().unwrap_or_else(|| usage())),
            "--wifi" => wifi = true,
            "--last" => last = true,
            "--start-app" => start_app = Some(args.next().unwrap_or_else(|| usage())),
            "--pair" => {
                let addr = args.next().unwrap_or_else(|| usage());
                let code = args.next().unwrap_or_else(|| usage());
                match adb::pair(&addr, &code) {
                    Ok(msg) => {
                        println!("{msg}\nNow run: handset --connect <ip:port> (the address under Wireless debugging)");
                        return;
                    }
                    Err(e) => tools::die(&e.to_string()),
                }
            }
            "--doctor" => std::process::exit(doctor::run()),
            "--verify-release" => {
                let dir = args.next().unwrap_or_else(|| usage());
                std::process::exit(verify::run(std::path::Path::new(&dir)));
            }
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => usage(),
            s => serial = Some(s.to_string()),
        }
    }

    if let Some(png) = store_add {
        // from the menu or the editor: the picture joins the set in its folder
        let opened = store::add_to_set(png.as_ref(), &cap.style, frame_spec.clone())
            .and_then(|file| editor::run_store(vec![file], cap.style.clone(), frame_spec.clone()));
        if let Err(e) = opened {
            tools::die(&e);
        }
        return;
    }
    if let Some(files) = store_set {
        let files: Vec<std::path::PathBuf> = if files.is_empty() {
            let picked = rfd::FileDialog::new()
                .set_title("Choose screenshots, or a store set")
                .add_filter("Screenshots or a set", &["png", "json"])
                .pick_files();
            let Some(picked) = picked else { return };
            picked
        } else {
            files.into_iter().map(Into::into).collect()
        };
        if let Err(e) = editor::run_store(files, cap.style.clone(), frame_spec.clone()) {
            tools::die(&e);
        }
        return;
    }
    if let Some(file) = edit {
        // no file given: ask for one
        let file = if file.is_empty() {
            let picked = rfd::FileDialog::new().add_filter("Captures", &["png", "mp4", "gif"]).pick_file();
            let Some(picked) = picked else { return };
            picked
        } else {
            file.into()
        };
        if let Err(e) = editor::run(file, cap.style.clone()) {
            tools::die(&e);
        }
        return;
    }
    if let Some(file) = restyle {
        match restyle::export(std::path::Path::new(&file), &cap.style) {
            Ok(out) => {
                println!("{}", out.display());
                return;
            }
            Err(e) => tools::die(&e),
        }
    }

    // an iOS device has its own saved frame, and only Apple-shaped built-in ones (a custom PNG is kept)
    if ios && !frame_given {
        frame_spec = match saved.get("frame-ios") {
            Some("none") => None,
            Some(spec) => Some(spec.to_string()),
            None => Some(frame::IOS_DEFAULT.to_string()),
        };
    }
    if ios && frame_spec.as_deref().is_some_and(|s| frame::builtin_names().any(|n| n == s) && !frame::is_ios(s)) {
        frame_spec = Some(frame::IOS_DEFAULT.to_string());
    }
    let bezel = frame_spec
        .as_deref()
        .map(|s| frame::load(s).unwrap_or_else(|e| tools::die(&format!("Cannot load the frame: {e}"))));

    std::thread::spawn(capture::prune_mattes);
    std::thread::spawn(updater::clean_stale);
    let event_loop = EventLoop::<stream::UserEvent>::with_user_event().build().unwrap();
    menu::install(event_loop.create_proxy());
    let slot = Arc::new(Mutex::new(stream::Slot::default()));
    let audio_sink: audio::RecSink = Arc::new(Mutex::new(None));
    let sync = Arc::new(Mutex::new(clipboard::Sync::new(sync_clipboard)));

    // Which phone: `--connect` makes its own; otherwise one that is ready now (the one asked for, or the
    // first). With none, the window opens on the connect screen and waits for a phone.
    if last {
        let recent = recent::load();
        let Some(r) = recent.first() else {
            tools::die("No phone to reconnect to yet. Connect one over Wi-Fi first, then --last will remember it.");
        };
        connect = Some(r.addr.clone());
    }
    #[cfg(target_os = "macos")]
    let ios_mirror = ios.then(|| {
        let found = ios::devices(std::time::Duration::from_secs(4));
        let device = match &serial {
            Some(want) => found.iter().find(|d| d.uid == *want || d.name == *want),
            None if found.len() > 1 => {
                let names: Vec<_> = found.iter().map(|d| format!("  {} ({})", d.name, d.uid)).collect();
                tools::die(&format!(
                    "More than one iPhone or iPad is connected. Name the one to mirror, for example `handset --ios \"{}\"`:\n{}",
                    found[0].name,
                    names.join("\n")
                ))
            }
            None => found.first(),
        }
        .unwrap_or_else(|| {
            tools::die("No iPhone or iPad found. Connect it with a cable, unlock it and tap Trust if it asks.")
        });
        mirror::Mirror::start_ios(device, opts.audio, mute, event_loop.create_proxy(), slot.clone(), audio_sink.clone())
            .unwrap_or_else(|e| tools::die(&e))
    });
    #[cfg(not(target_os = "macos"))]
    let ios_mirror: Option<mirror::Mirror> = ios.then(|| tools::die("Mirroring an iPhone or iPad needs macOS."));

    let ready: Option<String> = if ios_mirror.is_some() {
        None
    } else if let Some(addr) = &connect {
        Some(adb::connect(addr).unwrap_or_else(|e| tools::die(&e.to_string())))
    } else {
        let skip = connect::skipped();
        adb::devices().ok().and_then(|d| match &serial {
            Some(want) => d.into_iter().find(|s| s == want),
            None => d.into_iter().find(|s| skip.as_ref() != Some(s)),
        })
    };

    let mut wifi_pending = wifi && connect.is_none();
    let mut mirror = None;
    let mut control = control::Control::disconnected();
    let mut title = "Handset".to_string();
    let mut with_audio = false;
    if let Some(mut serial) = ready {
        if std::mem::take(&mut wifi_pending) {
            serial = adb::wifi(&serial).unwrap_or_else(|e| tools::die(&e.to_string()));
            eprintln!("on Wi-Fi as {serial}: you can unplug the cable");
        }
        let (m, c) = mirror::Mirror::start(
            &serial,
            &opts,
            mute,
            event_loop.create_proxy(),
            slot.clone(),
            audio_sink.clone(),
            sync.clone(),
        )
        .unwrap_or_else(|e| tools::die(&e));
        title = m.device_name().to_string();
        with_audio = m.with_audio();
        control = c;
        mirror = Some(m);
    }
    if let Some(m) = ios_mirror {
        title = m.device_name().to_string();
        with_audio = m.with_audio();
        mirror = Some(m);
    }
    let waiting = mirror.is_none();

    // after an update, the first run says so; every run remembers its version
    let updated_from = update::updated_from(saved.get("last-version"), update::CURRENT);
    if saved.get("last-version") != Some(update::CURRENT) {
        settings::save("last-version", update::CURRENT);
    }
    let mut app = app::App::new(app::Init {
        bezel,
        title,
        slot,
        control,
        cap,
        audio_sink,
        with_audio,
        frame_spec,
        mirror,
        wait: waiting.then(|| app::Wait { serial: serial.clone(), wifi: wifi_pending }),
        proxy: event_loop.create_proxy(),
        opts,
        mute,
        sync,
        start_app,
        ctl,
        toolbar: saved.get_bool("toolbar").unwrap_or(true),
        touches,
        tilt,
        update_check,
        updated_from,
    });
    app.auto_record = record_for.map(std::time::Duration::from_secs_f32);
    if let Some(set) = store_capture {
        app.start_store_capture(set);
    }
    if waiting {
        connect::spawn_poll(event_loop.create_proxy());
    }
    event_loop.run_app(&mut app).unwrap();
    connect::stop_poll();
    // `app` drops here, and with it the mirroring session: that kills the server process and removes
    // the adb forward.
}
