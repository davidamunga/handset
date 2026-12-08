//! Window, input handling and the glue between stream, renderer and control.

use crate::adb;
use crate::audio;
use crate::capture::{self, Recorder};
use crate::connect::{self, Action, LandingEvent, Qr, Status, View};
use crate::control::{Control, Touch, keycode};
use crate::frame::{self, Bezel};
use crate::menu;
use crate::mirror::Mirror;
use crate::overlay;
use crate::popup::{self, Anchor, Outcome, Popup};
use crate::render::Renderer;
use crate::restyle;
use crate::server;
use crate::settings;
use crate::stream::{Slot, UserEvent};
use crate::tilt::Tilt;
use crate::toolbar::{self, Button};
use crate::transfer;
use crate::update;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Cursor, CursorIcon, Window, WindowId};

/// Everything `App` needs from `main`.
pub struct Init {
    pub bezel: Option<Bezel>,
    /// The version this run replaced, when Handset has just been updated.
    pub updated_from: Option<String>,
    pub title: String,
    pub slot: Arc<Mutex<Slot>>,
    pub control: Control,
    pub cap: capture::Settings,
    pub audio_sink: audio::RecSink,
    pub with_audio: bool,
    pub frame_spec: Option<String>,
    /// The running session, or `None` to open on the connect screen and wait for a phone.
    pub mirror: Option<Mirror>,
    pub wait: Option<Wait>,
    pub proxy: EventLoopProxy<UserEvent>,
    pub opts: server::Options,
    pub mute: bool,
    pub sync: Arc<Mutex<crate::clipboard::Sync>>,
    /// `--start-app`: open this app once the phone is mirrored.
    pub start_app: Option<String>,
    /// Take commands from `handset ctl` (`--ctl`, or `ctl=on` in the settings).
    pub ctl: bool,
    /// Show the toolbar at start (a saved setting).
    pub toolbar: bool,
    /// Show touch indicators at start (a saved setting or `--show-touches`).
    pub touches: bool,
    /// How the phone is turned at start (a saved setting or `--tilt`).
    pub tilt: Tilt,
    /// Check for a newer release now and then (a saved setting, off with `--no-update-check`).
    pub update_check: bool,
}

/// What the connect screen is waiting for.
pub struct Wait {
    /// A specific phone, when one was named on the command line.
    pub serial: Option<String>,
    /// Switch the phone to Wi-Fi once it is found (`--wifi` with nothing plugged in yet).
    pub wifi: bool,
}

/// The connect screen's state while waiting.
struct Waiting {
    want: Option<String>,
    wifi: bool,
    status: Status,
    tick: u32,
    tick_at: Instant,
    /// A phone is ready: start mirroring it at this time (after the "connecting" screen has been seen).
    starting: Option<(String, Instant)>,
    /// A phone that failed to start, and when: not retried for a while.
    failed: Option<(String, Instant)>,
    view: View,
    /// Index of the button under the cursor, and the buttons of the picture currently shown.
    hover: Option<usize>,
    buttons: Vec<connect::Button>,
    /// Size of that picture in pixels.
    img: (u32, u32),
    /// Phones announcing themselves on the network.
    nearby: Vec<crate::adb::Service>,
    /// A USB phone that is ready but is not being started because the Wi-Fi view is open.
    usb: Option<String>,
    /// The pairing code on screen, whether a phone has scanned it, and the phone it paired with.
    qr: Option<Qr>,
    pairing: bool,
    paired_ip: Option<(String, Instant)>,
    /// A connection is being made in the background; further connect clicks are ignored.
    busy: bool,
    /// A line of progress or trouble for the Wi-Fi and QR views.
    note: Option<String>,
    /// The doctor's results, `None` while it runs.
    doctor: Option<Vec<crate::doctor::Check>>,
    /// Phones connected to over Wi-Fi before, newest first.
    recent: Vec<crate::recent::Recent>,
    /// After a Wi-Fi phone went away: its address, and when to try connecting to it next.
    retry_addr: Option<String>,
    next_retry: Instant,
    /// Mirroring was ended on purpose: a ready phone is offered, not started.
    paused: bool,
    /// The iOS devices that are plugged in (macOS): capture id and name of each. Offered, never started by itself.
    iphones: Vec<(String, String)>,
    /// The address or pairing code being typed, which takes the keyboard while it is open.
    field: Option<connect::Field>,
}

impl Waiting {
    fn new(want: Option<String>, wifi: bool, status: Status) -> Self {
        Self {
            want,
            wifi,
            status,
            tick: 0,
            tick_at: Instant::now(),
            starting: None,
            failed: None,
            view: View::Home,
            hover: None,
            buttons: Vec::new(),
            img: (0, 0),
            nearby: Vec::new(),
            usb: None,
            qr: None,
            pairing: false,
            paired_ip: None,
            busy: false,
            note: None,
            doctor: None,
            retry_addr: None,
            next_retry: Instant::now() + RECONNECT_EVERY,
            paused: false,
            iphones: Vec::new(),
            field: None,
            recent: crate::recent::load(),
        }
    }
}

/// How often to try `adb connect` again after a Wi-Fi phone went away.
const RECONNECT_EVERY: Duration = Duration::from_secs(4);
/// How long to leave a phone alone after mirroring it failed.
const RETRY_AFTER: Duration = Duration::from_secs(10);
/// Height of the connect screen's picture; the width follows the screen's aspect.
const CONNECT_HEIGHT: u32 = 1560;

pub struct App {
    pub bezel: Option<Bezel>,
    pub title: String,
    pub slot: Arc<Mutex<Slot>>,
    pub control: Control,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    cursor: (f64, f64),
    touching: bool,
    /// A resize by dragging the frame: the edge or corner held and the opposite point that stays put (screen pixels).
    resizing: Option<(winit::window::ResizeDirection, (f64, f64))>,
    /// Where in the window that drag began and the window's size then, when its screen position is unknown (Wayland).
    resize_local: Option<((f64, f64), (f64, f64))>,
    mods: ModifiersState,
    device: (u16, u16),
    debug: bool,
    cap: capture::Settings,
    recorder: Option<Recorder>,
    next_tick: Instant,
    rec_started: Instant,
    audio_sink: audio::RecSink,
    with_audio: bool,
    frame_spec: Option<String>,
    /// `--record-for`: record this long from the first frame, then quit.
    pub auto_record: Option<Duration>,
    /// Screenshots also go, as bare screens, into this store set (the menu or `--store-capture`).
    pub store_capture: Option<std::path::PathBuf>,
    styling: Vec<std::thread::JoinHandle<()>>,
    auto_stop_at: Option<Instant>,
    hover: Option<Button>,
    /// The window is fully covered or minimised: nothing is drawn until it shows again.
    occluded: bool,
    toolbar_key: Option<(u32, Option<Button>, bool, bool, bool)>,
    toast: Option<Toast>,
    /// The menu drawn in the window, while it is open.
    popup: Option<Popup>,
    /// What the renderer's overlay currently shows (text, dot colour).
    overlay_key: Option<(String, Option<[u8; 3]>)>,
    overlay_opacity: f32,
    /// The overlay's text as laid out (wrapped), whether it has a dot, and its font size: what a click hit.
    overlay_layout: Option<(String, bool, u32)>,
    /// The version the update banner is shown for, until it is dismissed or acted on.
    banner: Option<String>,
    /// What the banner currently shows (text, width) and where its close cross begins, in its pixels.
    banner_key: Option<(String, u32)>,
    banner_close_x: u32,
    /// How long the screen has been black, and the message about it while it is.
    black: crate::black::BlackWatch,
    hint: Option<String>,
    notifications_open: bool,
    /// Whether the toolbar starts visible.
    toolbar_start: bool,
    touches_start: bool,
    tilt_start: Tilt,
    /// Degrees a turn snaps to (a saved setting; 0 is free).
    tilt_snap: i32,
    /// A turn by dragging: where the pointer was and the tilt then.
    tilt_drag: Option<((f64, f64), Tilt)>,
    /// Look for newer releases by itself (a saved setting), and the newer release once one is found.
    update_auto: bool,
    /// Whether the first picture of the current iOS device was looked at to pick an iPad frame.
    ipad_frame_checked: bool,
    /// The iOS device being mirrored is an iPad, so it has its own saved frame.
    ipad: bool,
    update: Option<update::Release>,
    /// The version this run has already announced with a toast.
    update_told: Option<String>,
    install: crate::install::Source,
    /// An update is being downloaded or prepared.
    updating: bool,
    /// Set after an update until the first toast has been shown.
    just_updated: Option<String>,
    /// Window height at start (physical pixels), what Default Size returns to.
    home_height: u32,
    mirror: Option<Mirror>,
    /// Someone may be watching the phone in a browser.
    share: Option<crate::share::Share>,
    /// A program may drive the phone through the control socket.
    ctl: Option<crate::ctl::Server>,
    waiting: Option<Waiting>,
    proxy: EventLoopProxy<UserEvent>,
    opts: server::Options,
    mute: bool,
    sync: Arc<Mutex<crate::clipboard::Sync>>,
    start_app: Option<String>,
    /// The phone's apps, and whether they are still being listed.
    apps: Vec<crate::apps::AppEntry>,
    apps_loading: bool,
}

/// A short message pill. With a `path` it is clickable and reveals that file; with a `url` it opens the page.
struct Toast {
    text: String,
    since: Instant,
    ttl: Duration,
    path: Option<std::path::PathBuf>,
    url: Option<String>,
    /// The character where the EDIT part of the text begins (a capture that can be edited).
    edit_at: Option<usize>,
}

const TOAST: Duration = Duration::from_millis(1800);
/// Capture toasts stay long enough to be clicked.
const TOAST_SAVED: Duration = Duration::from_millis(4500);
const TOAST_FADE: Duration = Duration::from_millis(400);
/// Cursor position in window space (0..1) and the device pixel under it, if any.
type Located = ((f32, f32), Option<(i32, i32)>);
/// What the overlay should show: text, optional dot colour, opacity.
type OverlayWant = (String, Option<[u8; 3]>, f32);

const AMBER_DOT: [u8; 3] = [255, 190, 60];
const BLACK_HINT: &str = "BLACK SCREEN: PHONE ASLEEP OR APP BLOCKS CAPTURE";
/// This computer has an address on the open internet: anyone can reach Share's port, not only people nearby.
fn confirm_public_share() -> bool {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
    let answer = MessageDialog::new()
        .set_level(MessageLevel::Warning)
        .set_title("Handset Share")
        .set_description(
            "This computer is directly on the internet, not behind a home or office router.\n\n\
             Anyone who finds the link can ask to watch your phone. You still decide about each person, \
             but their request will interrupt you.",
        )
        .set_buttons(MessageButtons::OkCancelCustom("Share Anyway".into(), "Cancel".into()))
        .show();
    matches!(answer, MessageDialogResult::Custom(s) if s == "Share Anyway")
}

const SHARE_BLUE: [u8; 3] = [80, 160, 255];
const AGENT_VIOLET: [u8; 3] = [170, 120, 255];
const REC_RED: [u8; 3] = [235, 60, 60];
const REC_DIM: [u8; 3] = [110, 35, 35];

impl App {
    pub fn new(init: Init) -> Self {
        let ctl = init.ctl.then(|| {
            let proxy = init.proxy.clone();
            crate::ctl::Server::start(init.slot.clone(), move || {
                let _ = proxy.send_event(UserEvent::Ctl);
            })
            .map_err(|e| eprintln!("could not open the control socket: {e}"))
            .ok()
        });
        let mut app = Self {
            bezel: init.bezel,
            title: init.title,
            slot: init.slot,
            control: init.control,
            window: None,
            renderer: None,
            cursor: (0.0, 0.0),
            touching: false,
            resizing: None,
            resize_local: None,
            mods: ModifiersState::empty(),
            device: (0, 0),
            debug: std::env::var_os("HANDSET_DEBUG").is_some(),
            cap: init.cap,
            recorder: None,
            next_tick: Instant::now(),
            rec_started: Instant::now(),
            audio_sink: init.audio_sink,
            with_audio: init.with_audio,
            frame_spec: init.frame_spec,
            auto_record: None,
            store_capture: None,
            styling: Vec::new(),
            auto_stop_at: None,
            hover: None,
            occluded: false,
            toolbar_key: None,
            toast: None,
            popup: None,
            overlay_key: None,
            overlay_opacity: 1.0,
            overlay_layout: None,
            banner: None,
            banner_key: None,
            banner_close_x: 0,
            black: Default::default(),
            hint: None,
            notifications_open: false,
            toolbar_start: init.toolbar,
            touches_start: init.touches,
            tilt_start: init.tilt,
            tilt_snap: settings::Settings::load().get("tilt-snap").and_then(|v| v.parse().ok()).unwrap_or(0),
            tilt_drag: None,
            update_auto: init.update_check,
            ipad_frame_checked: false,
            ipad: false,
            just_updated: init.updated_from,
            update: None,
            update_told: None,
            install: crate::install::current(),
            updating: false,
            home_height: 0,
            mirror: init.mirror,
            share: None,
            ctl: ctl.flatten(),
            waiting: init.wait.map(|w| Waiting::new(w.serial, w.wifi, Status::Looking)),
            proxy: init.proxy,
            opts: init.opts,
            mute: init.mute,
            sync: init.sync,
            start_app: init.start_app,
            apps: Vec::new(),
            apps_loading: false,
        };
        app.sync_ctl();
        app.recover_demo();
        app
    }

    /// An earlier Handset may have been killed with the clean status bar on: put this phone back.
    fn recover_demo(&self) {
        let Some(m) = self.mirror.as_ref().filter(|m| !m.is_ios()) else { return };
        let serial = m.serial().to_string();
        std::thread::spawn(move || crate::demo::recover(&serial));
    }

    /// Tell the control socket which phone it now drives (or that there is none).
    fn sync_ctl(&mut self) {
        let Some(ctl) = &self.ctl else { return };
        ctl.set_target(self.mirror.as_ref().map(|m| crate::ctl::Target {
            control: m.control_clone(),
            name: m.device_name().to_string(),
            serial: m.serial().to_string(),
        }));
        if self.ctl.is_some() && self.mirror.is_some() {
            eprintln!("control socket ready: handset ctl help");
        }
    }

    /// Fetch the phone's app list in the background, for the Open App menu.
    fn list_apps(&mut self, serial: String) {
        self.apps.clear();
        self.apps_loading = true;
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result = crate::server::list_apps(&serial).map_err(|e| e.to_string());
            let _ = proxy.send_event(UserEvent::Apps(result));
        });
    }

    /// Draw the landing screen into the phone's screen area.
    fn draw_connect(&mut self) {
        let (Some(wt), Some(r), Some(w)) = (self.waiting.as_mut(), self.renderer.as_mut(), self.window.as_ref()) else {
            return;
        };
        let aspect = r.content_aspect().unwrap_or(9.0 / 20.0);
        let (pw, ph) = (((CONNECT_HEIGHT as f32 * aspect).round() as u32) & !1, CONNECT_HEIGHT);
        let screen = {
            let model = connect::Model {
                status: &wt.status,
                view: wt.view,
                tick: wt.tick,
                hover: wt.hover,
                nearby: &wt.nearby,
                usb: wt.usb.as_deref(),
                qr: wt.qr.as_ref(),
                recent: &wt.recent,
                note: wt.note.as_deref(),
                doctor: wt.doctor.as_deref(),
                ios: cfg!(target_os = "macos"),
                iphones: &wt.iphones,
                field: wt.field.as_ref(),
            };
            connect::render(pw, ph, &model)
        };
        wt.buttons = screen.buttons;
        wt.img = (pw, ph);
        if self.debug {
            eprintln!(
                "landing picture {pw}x{ph}, buttons {:?}",
                wt.buttons.iter().map(|b| (b.rect, b.label.clone())).collect::<Vec<_>>()
            );
        }
        // drawn like a phone frame: uploaded only when the window draws (`upload_latest`)
        let mut slot = self.slot.lock().unwrap();
        slot.yuv = connect::to_yuv(&screen.rgb, pw, ph);
        slot.fresh = true;
        drop(slot);
        w.request_redraw();
    }

    /// The landing screen button under the cursor.
    fn landing_hit(&self) -> Option<usize> {
        let (wt, r, w) = (self.waiting.as_ref()?, self.renderer.as_ref()?, self.window.as_ref()?);
        let s = w.inner_size();
        let p = ((self.cursor.0 / s.width as f64) as f32, (self.cursor.1 / s.height as f64) as f32);
        let p = r.untilt(p)?;
        let v = r.video_rect;
        if p.0 < v[0] || p.0 >= v[0] + v[2] || p.1 < v[1] || p.1 >= v[1] + v[3] {
            return None;
        }
        let ix = ((p.0 - v[0]) / v[2] * wt.img.0 as f32) as u32;
        let iy = ((p.1 - v[1]) / v[3] * wt.img.1 as f32) as u32;
        wt.buttons.iter().position(|b| {
            ix >= b.rect[0] && ix < b.rect[0] + b.rect[2] && iy >= b.rect[1] && iy < b.rect[1] + b.rect[3]
        })
    }

    /// New `adb devices` result while waiting: update what the screen says, or start mirroring.
    fn on_adb(&mut self, result: Result<Vec<(String, String)>, String>) {
        let Some(wt) = self.waiting.as_mut() else { return };
        // a window opened from another one leaves that one's phone alone
        let skip = connect::skipped();
        let result = result.map(|list| list.into_iter().filter(|(s, _)| skip.as_ref() != Some(s)).collect::<Vec<_>>());
        if wt.starting.is_some() {
            return;
        }
        let mut usb = None;
        let next = match result {
            Err(_) => Status::AdbMissing,
            Ok(list) => match connect::pick(&list, wt.want.as_deref()) {
                // with the Wi-Fi view open, a USB phone is offered for switching instead of started
                Some(serial) if wt.paused || (wt.view == View::Wifi && !connect::is_wireless(&serial)) => {
                    usb = Some(serial);
                    wt.status.clone()
                }
                Some(serial) => {
                    let recently_failed =
                        wt.failed.as_ref().is_some_and(|(s, at)| *s == serial && at.elapsed() < RETRY_AFTER);
                    if recently_failed {
                        return;
                    }
                    wt.starting = Some((serial.clone(), Instant::now() + Duration::from_millis(300)));
                    Status::Connecting(serial)
                }
                None => {
                    wt.failed = None; // the phone went away; a replug gets a fresh try
                    let found = connect::status_from(&list, wt.want.as_deref());
                    // an iPhone that could not be mirrored: keep saying why rather than going back to "Looking"
                    if found == Status::Looking && matches!(wt.status, Status::Lost(_) | Status::Failed(_)) {
                        wt.status.clone()
                    } else {
                        found
                    }
                }
            },
        };
        // an iOS device is looked for on the same beat as adb (and must be, on the main thread)
        #[cfg(target_os = "macos")]
        let iphones: Vec<_> = crate::ios::connected().into_iter().map(|d| (d.uid, d.name)).collect();
        #[cfg(not(target_os = "macos"))]
        let iphones = Vec::new();
        let changed = next != wt.status || wt.usb != usb || wt.iphones != iphones;
        wt.usb = usb;
        wt.iphones = iphones;
        wt.status = next;
        if changed {
            self.draw_connect();
        }
    }

    /// Something started from the landing screen finished.
    fn on_landing(&mut self, event: LandingEvent) {
        let proxy = self.proxy.clone();
        let Some(wt) = self.waiting.as_mut() else { return };
        // first line of an error, short enough for the screen
        let brief = |e: &str| e.lines().next().unwrap_or_default().chars().take(90).collect::<String>();
        let mut redraw = true;
        match event {
            LandingEvent::Nearby(list) => {
                // a phone that scanned our code announces a pairing service named after it
                if let Some(qr) = wt.qr.as_ref().filter(|_| !wt.pairing)
                    && let Some(p) =
                        list.iter().find(|s| s.kind == crate::adb::ServiceKind::Pairing && s.name == qr.name)
                {
                    wt.pairing = true;
                    wt.note = Some("Pairing...".into());
                    connect::pair_async(proxy.clone(), p.addr.clone(), qr.password.clone());
                }
                // adb usually connects to a paired phone by itself; if it has not after a few seconds, do it
                if let Some((ip, at)) = wt.paired_ip.as_ref().filter(|(_, at)| at.elapsed() > Duration::from_secs(4))
                    && !wt.busy
                    && let Some(c) = list
                        .iter()
                        .find(|s| s.kind == crate::adb::ServiceKind::Connect && s.addr.starts_with(&format!("{ip}:")))
                {
                    let _ = at;
                    wt.busy = true;
                    connect::connect_async(proxy.clone(), c.addr.clone());
                }
                redraw = list != wt.nearby;
                // nothing answered the code for a while: say what usually gets in the way
                if wt.view == View::Qr
                    && wt.note.is_none()
                    && !wt.pairing
                    && wt.qr.as_ref().is_some_and(|q| q.at.elapsed() > connect::QR_HINT_AFTER)
                {
                    wt.note = Some(connect::QR_HINT.into());
                    redraw = true;
                }
                wt.nearby = list;
            }
            LandingEvent::Paired(Ok(ip)) => {
                wt.paired_ip = Some((ip, Instant::now()));
                wt.note = Some("Paired. Connecting...".into());
            }
            LandingEvent::Paired(Err(e)) => {
                // the phone's scan window has closed: show a fresh code to try again
                wt.pairing = false;
                wt.note = Some(format!("Pairing failed: {}", brief(&e)));
                wt.qr = Qr::new().ok();
            }
            LandingEvent::Connected(Ok(serial)) => {
                wt.busy = false;
                wt.note = None;
                wt.wifi = false;
                wt.starting = Some((serial.clone(), Instant::now() + Duration::from_millis(300)));
                wt.status = Status::Connecting(serial);
            }
            LandingEvent::Connected(Err(e)) => {
                wt.busy = false;
                wt.note = Some(brief(&e));
            }
            LandingEvent::Typed(addr) => {
                wt.field = None;
                wt.busy = true;
                wt.note = Some(format!("Connecting to {}...", crate::adb::normalize_addr(&addr)));
                connect::connect_async(proxy, addr);
            }
            LandingEvent::Code(code) => {
                // the phone's own pairing screen, not the one our QR code made
                let ours = wt.qr.as_ref().map(|q| q.name.as_str());
                match wt
                    .nearby
                    .iter()
                    .find(|s| s.kind == crate::adb::ServiceKind::Pairing && Some(s.name.as_str()) != ours)
                {
                    Some(p) => {
                        wt.field = None;
                        wt.pairing = true;
                        wt.note = Some("Pairing...".into());
                        connect::pair_async(proxy, p.addr.clone(), code);
                    }
                    None => {
                        wt.note =
                            Some("No phone is showing a pairing code. Open Pair device with pairing code on it.".into())
                    }
                }
            }
            LandingEvent::Doctor(checks) => wt.doctor = Some(checks),
        }
        if redraw {
            self.draw_connect();
        }
    }

    /// A key pressed while the connect screen's text field is open goes to the field. Returns whether it did.
    fn on_field_key(&mut self, event: &winit::event::KeyEvent) -> bool {
        let cmd = self.mods.super_key() || self.mods.control_key();
        let Some(field) = self.waiting.as_mut().and_then(|wt| wt.field.as_mut()) else { return false };
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => self.on_action(Action::Cancel),
            Key::Named(NamedKey::Enter) => self.on_action(Action::Submit),
            Key::Named(NamedKey::Backspace) => {
                field.backspace();
                self.draw_connect();
            }
            Key::Character(c) if cmd && c.eq_ignore_ascii_case("v") => {
                if let Some(clip) = crate::clipboard::read_mac() {
                    field.paste(&clip);
                    self.draw_connect();
                }
            }
            // other shortcuts (zoom, for one) keep working while the field is open
            _ if cmd => return false,
            _ => {
                if let Some(t) = &event.text {
                    field.insert(t);
                    self.draw_connect();
                }
            }
        }
        true
    }

    /// A landing screen button was clicked.
    fn on_action(&mut self, action: Action) {
        if let Action::MirrorIos(uid) = &action {
            #[cfg(target_os = "macos")]
            self.begin_ios(uid.clone());
            #[cfg(not(target_os = "macos"))]
            let _ = uid;
            return;
        }
        let proxy = self.proxy.clone();
        let Some(wt) = self.waiting.as_mut() else { return };
        match action {
            Action::Open(View::Wifi) => {
                wt.view = View::Wifi;
                wt.field = None;
                wt.note = None;
                connect::want_mdns(true);
            }
            Action::Open(View::Qr) => {
                wt.view = View::Qr;
                wt.field = None;
                wt.note = None;
                wt.pairing = false;
                wt.paired_ip = None;
                wt.qr = Qr::new().ok();
                connect::want_mdns(true);
            }
            Action::Open(View::Doctor) | Action::RunChecks => {
                wt.view = View::Doctor;
                wt.note = None;
                wt.doctor = None;
                connect::doctor_async(proxy);
            }
            Action::Open(View::Home) | Action::Back => {
                wt.view = View::Home;
                wt.field = None;
                wt.note = None;
                wt.qr = None;
                connect::want_mdns(false);
            }
            Action::Connect(addr) if !wt.busy => {
                wt.busy = true;
                wt.note = Some(format!("Connecting to {addr}..."));
                connect::connect_async(proxy, addr);
            }
            Action::TypeAddress if !wt.busy => wt.field = Some(connect::Field::new(connect::FieldKind::Address)),
            Action::PairWithCode if !wt.busy && !wt.pairing => {
                wt.field = Some(connect::Field::new(connect::FieldKind::Code));
            }
            Action::Submit => {
                // the field stays open (with what was typed) until connecting or pairing actually starts
                if let Some(event) = wt.field.as_ref().and_then(|f| f.submit()) {
                    wt.hover = None;
                    self.on_landing(event);
                }
                return;
            }
            Action::Cancel => wt.field = None,
            Action::Mirror(serial) => {
                wt.paused = false;
                wt.starting = Some((serial.clone(), Instant::now() + Duration::from_millis(300)));
                wt.status = Status::Connecting(serial);
            }
            Action::SwitchToWifi(usb) if !wt.busy => {
                wt.busy = true;
                wt.note = Some("Switching to Wi-Fi...".into());
                connect::wifi_async(proxy, usb);
            }
            _ => {}
        }
        wt.hover = None;
        self.draw_connect();
    }

    /// Stop mirroring and return the frame to its idle state. Returns the serial that was mirrored.
    fn end_session(&mut self) -> Option<String> {
        let mirror = self.mirror.take()?;
        self.share = None;
        if let Some(c) = &self.ctl {
            c.set_target(None);
        }
        let serial = mirror.serial().to_string();
        self.stop_recording();
        if let Err(e) = crate::demo::disable() {
            eprintln!("could not turn off the clean status bar: {e}");
        }
        drop(mirror); // kills the server and removes the adb forward
        self.control = Control::disconnected();
        self.notifications_open = false;
        self.with_audio = false;
        self.touching = false;
        self.device = (0, 0);
        self.slot.lock().unwrap().fresh = false;
        self.title = "Handset".to_string();
        if let Some(w) = &self.window {
            w.set_title("Handset");
        }
        // the connect screen is portrait: turn the frame back if the phone was in landscape
        if let (Some(r), Some(w)) = (self.renderer.as_mut(), self.window.as_ref())
            && r.landscape()
        {
            let new_h = (r.bezel_rect()[2] * w.inner_size().width as f32).round() as u32;
            r.set_landscape(false);
            if let Some(a) = r.window_aspect() {
                let _ = w.request_inner_size(winit::dpi::PhysicalSize::new((new_h as f32 * a).round() as u32, new_h));
            }
        }
        Some(serial)
    }

    /// The stream ended. Quit if there is nothing to recover; otherwise go back to the connect screen and
    /// wait for the phone to return, retrying the connection for a phone that was on Wi-Fi.
    fn on_disconnected(&mut self, el: &ActiveEventLoop) {
        // the stream of a session ended on purpose (Phone menu) reports its end late: the connect screen is up
        if self.mirror.is_none() && self.waiting.is_some() && self.auto_record.is_none() {
            return;
        }
        // an iOS device: back to the connect screen in the Android frame, unless `--record-for` is done
        if self.is_ios() {
            eprintln!("the iOS device was disconnected");
            self.end_session();
            if self.auto_record.is_some() {
                el.exit();
                return;
            }
            self.switch_frame_family(false);
            self.waiting = Some(Waiting::new(None, false, Status::Looking));
            connect::spawn_poll(self.proxy.clone());
            self.draw_connect();
            return;
        }
        if self.mirror.is_none() || self.auto_record.is_some() {
            // nothing to recover, or `--record-for`, which ends with its session
            el.exit();
            return;
        }
        let Some(serial) = self.end_session() else { return };
        eprintln!("connection to {serial} lost; waiting for it to come back");
        let mut wt = Waiting::new(None, false, Status::Lost(serial.clone()));
        wt.retry_addr = connect::retry_addr(&serial);
        self.waiting = Some(wt);
        connect::spawn_poll(self.proxy.clone());
        self.draw_connect();
    }

    /// Mirror the iOS device `uid`, offered on the connect screen.
    #[cfg(target_os = "macos")]
    fn begin_ios(&mut self, uid: String) {
        let Some(wt) = self.waiting.as_mut() else { return };
        let name = wt.iphones.iter().find(|(u, _)| *u == uid).map_or("iPhone".to_string(), |(_, n)| n.clone());
        wt.status = Status::Connecting(name.clone());
        self.draw_connect();
        let device = crate::ios::Device { uid, name };
        match Mirror::start_ios(
            &device,
            self.opts.audio,
            self.mute,
            self.proxy.clone(),
            self.slot.clone(),
            self.audio_sink.clone(),
        ) {
            Ok(mirror) => {
                self.with_audio = mirror.with_audio();
                self.control = Control::disconnected();
                self.title = mirror.device_name().to_string();
                if let Some(w) = &self.window {
                    w.set_title(&self.title);
                    w.set_cursor(Cursor::Icon(CursorIcon::Default));
                }
                self.mirror = Some(mirror);
                self.sync_ctl();
                self.black = Default::default();
                self.hint = None;
                self.waiting = None;
                connect::stop_poll();
                connect::want_mdns(false);
                self.ipad_frame_checked = false;
                self.ipad = false;
                self.switch_frame_family(true);
            }
            Err(e) => {
                eprintln!("{e}");
                if let Some(wt) = self.waiting.as_mut() {
                    wt.status = Status::Failed(e);
                }
                self.draw_connect();
            }
        }
    }

    /// The first picture of an iOS device shows whether it is an iPad. An iPad has its own saved frame
    /// (an iPhone's would squeeze its picture into a narrow screen), the iPad one until it is changed.
    fn use_ipad_frame(&mut self) {
        if !frame::is_tablet_shape(self.device.0 as u32, self.device.1 as u32) {
            return;
        }
        self.ipad = true;
        if self.frame_spec.as_deref().is_some_and(|s| !frame::builtin_names().any(|n| n == s)) {
            return;
        }
        let saved = settings::Settings::load();
        let want = match saved.get("frame-ipad") {
            Some("none") => None,
            Some(spec) => Some(spec.to_string()),
            None => Some(frame::IPAD_DEFAULT.to_string()),
        };
        if want != self.frame_spec {
            self.apply_frame(want, false);
        }
    }

    /// Going between an iOS device and Android: put on that family's saved frame. A frame of your own
    /// (`--frame` with a PNG) stays.
    fn switch_frame_family(&mut self, ios: bool) {
        if self.frame_spec.as_deref().is_some_and(|s| !frame::builtin_names().any(|n| n == s)) {
            return;
        }
        let saved = settings::Settings::load();
        let want = match saved.get(if ios { "frame-ios" } else { "frame" }) {
            Some("none") => None,
            Some(spec) => Some(spec.to_string()),
            None => Some(if ios { frame::IOS_DEFAULT } else { "obsidian" }.to_string()),
        };
        if want != self.frame_spec {
            self.set_frame(want);
        }
    }

    /// The Phone menu: end mirroring on purpose and open the connect screen, on `view`, without
    /// restarting by itself. Returns the serial that was mirrored.
    fn leave_session(&mut self, view: View) -> Option<String> {
        let was_ios = self.is_ios();
        let serial = self.end_session()?;
        if was_ios {
            self.switch_frame_family(false);
        }
        let mut wt = Waiting::new(None, false, Status::Disconnected);
        wt.paused = true;
        self.waiting = Some(wt);
        connect::spawn_poll(self.proxy.clone());
        match view {
            View::Home => self.draw_connect(),
            other => self.on_action(Action::Open(other)),
        }
        Some(serial)
    }

    /// Animate the connect screen and start mirroring once its "connecting" frame has been shown.
    /// Returns when this wants to run again.
    fn tick_connect(&mut self) -> Option<Instant> {
        let now = Instant::now();
        let wt = self.waiting.as_mut()?;
        let mut redraw = false;
        if now.duration_since(wt.tick_at) >= Duration::from_millis(500) {
            wt.tick += 1;
            wt.tick_at = now;
            redraw = true;
        }
        let start = wt.starting.as_ref().filter(|(_, at)| now >= *at).map(|(s, _)| s.clone());
        if let Some(addr) = wt.retry_addr.clone().filter(|_| !wt.busy && wt.starting.is_none() && now >= wt.next_retry)
        {
            wt.busy = true;
            wt.next_retry = now + RECONNECT_EVERY;
            connect::connect_async(self.proxy.clone(), addr);
        }
        let next = wt.tick_at + Duration::from_millis(500);
        if redraw {
            self.draw_connect();
        }
        if let Some(serial) = start {
            self.begin_mirroring(serial);
        }
        self.waiting.as_ref().map(|_| next)
    }

    fn begin_mirroring(&mut self, usb_serial: String) {
        let Some(wt) = self.waiting.as_mut() else { return };
        wt.starting = None;
        let mut serial = usb_serial.clone();
        if wt.wifi {
            match adb::wifi(&usb_serial) {
                Ok(s) => {
                    eprintln!("on Wi-Fi as {s}: you can unplug the cable");
                    serial = s;
                }
                Err(e) => eprintln!("could not switch to Wi-Fi ({e}); mirroring over USB"),
            }
        }
        match Mirror::start(
            &serial,
            &self.opts,
            self.mute,
            self.proxy.clone(),
            self.slot.clone(),
            self.audio_sink.clone(),
            self.sync.clone(),
        ) {
            Ok((mirror, control)) => {
                self.with_audio = mirror.with_audio();
                self.control = control;
                self.list_apps(mirror.serial().to_string());
                if let Some(name) = self.start_app.take() {
                    let _ = self.control.start_app(&name);
                }
                if let Some(w) = &self.window {
                    w.set_title(mirror.device_name());
                }
                self.title = mirror.device_name().to_string();
                self.mirror = Some(mirror);
                self.sync_ctl();
                self.recover_demo();
                // `--store-capture` given before the phone was ready
                if let Some(set) = self.store_capture.clone() {
                    self.start_store_capture(set);
                }
                self.black = Default::default();
                self.hint = None;
                self.waiting = None;
                connect::stop_poll();
                connect::want_mdns(false);
                if let Some(w) = &self.window {
                    w.set_cursor(Cursor::Icon(CursorIcon::Default));
                }
            }
            Err(e) => {
                eprintln!("{e}");
                if let Some(wt) = self.waiting.as_mut() {
                    wt.failed = Some((usb_serial, Instant::now()));
                    wt.status = Status::Failed(e);
                }
                self.draw_connect();
            }
        }
    }

    /// Cursor in window space (0..1), plus the device pixel under it if it is
    /// on the video.
    fn locate(&self) -> Option<Located> {
        let (w, r) = (self.window.as_ref()?, self.renderer.as_ref()?);
        let s = w.inner_size();
        let p = ((self.cursor.0 / s.width as f64) as f32, (self.cursor.1 / s.height as f64) as f32);
        let v = r.video_rect;
        let (dw, dh) = self.device;
        // the phone may be turned: find where the cursor is on the flat layout
        let Some(fp) = r.untilt(p) else { return Some((p, None)) };
        let inside = dw > 0 && fp.0 >= v[0] && fp.0 < v[0] + v[2] && fp.1 >= v[1] && fp.1 < v[1] + v[3];
        let dev =
            inside.then(|| (((fp.0 - v[0]) / v[2] * dw as f32) as i32, ((fp.1 - v[1]) / v[3] * dh as f32) as i32));
        Some((p, dev))
    }

    /// Re-rasterize the toolbar when its size, hover or recording state changed.
    fn refresh_toolbar(&mut self) {
        let ios = self.is_ios();
        let (Some(r), Some(w)) = (self.renderer.as_mut(), self.window.as_ref()) else { return };
        if !r.toolbar_visible() {
            self.toolbar_key = None;
            return;
        }
        let wh = w.inner_size().height;
        let key = (wh, self.hover, self.recorder.is_some(), ios, self.update.is_some());
        if self.toolbar_key != Some(key) {
            let order = toolbar::order(ios, self.update.is_some());
            r.set_toolbar_image(
                Some(&toolbar::raster(wh as f32, &order, self.hover, self.recorder.is_some())),
                order.len(),
            );
            self.toolbar_key = Some(key);
            w.request_redraw();
        }
    }

    /// Mirroring an iOS device: view only, and its own frames.
    fn is_ios(&self) -> bool {
        self.mirror.as_ref().is_some_and(|m| m.is_ios())
    }

    /// Copy the newest frame to the GPU, right before something is drawn. Never when it arrives: wgpu
    /// keeps each upload until the next submit, and a hidden or minimised window draws nothing, so
    /// frames (megabytes each, up to 60 a second) would pile up.
    fn upload_latest(&mut self) {
        let Some(r) = self.renderer.as_mut() else { return };
        let mut s = self.slot.lock().unwrap();
        if s.fresh {
            r.upload(&s.yuv);
            s.fresh = false;
        }
    }

    fn toolbar_button(&self) -> Option<Button> {
        let (r, w) = (self.renderer.as_ref()?, self.window.as_ref()?);
        if !r.toolbar_visible() {
            return None;
        }
        let s = w.inner_size();
        let order = toolbar::order(self.is_ios(), self.update.is_some());
        toolbar::button_at(s.width as f32, s.height as f32, self.cursor.0 as f32, self.cursor.1 as f32, &order)
    }

    fn on_button(&mut self, el: &ActiveEventLoop, b: Button) {
        if self.debug {
            eprintln!("toolbar: {b:?}");
        }
        match b {
            Button::Back => {
                let _ = self.control.key(keycode::BACK);
            }
            Button::Home => {
                let _ = self.control.key(keycode::HOME);
            }
            Button::Recents => {
                let _ = self.control.key(keycode::APP_SWITCH);
            }
            Button::Power => {
                let _ = self.control.key(keycode::POWER);
            }
            Button::VolumeUp => {
                let _ = self.control.key(keycode::VOLUME_UP);
            }
            Button::VolumeDown => {
                let _ = self.control.key(keycode::VOLUME_DOWN);
            }
            Button::Notifications => {
                // the phone does not tell us whether the shade is open, so this toggles what we last asked for
                self.notifications_open = !self.notifications_open;
                let _ = if self.notifications_open {
                    self.control.expand_notifications()
                } else {
                    self.control.collapse_panels()
                };
            }
            Button::Screenshot => self.on_menu(el, "shot"),
            Button::Record => self.on_menu(el, "rec"),
            Button::Rotate => self.on_menu(el, "rotate"),
            Button::Update => self.act_on_update(),
            Button::More => {
                let (ww, wh) = self
                    .window
                    .as_ref()
                    .map(|w| w.inner_size())
                    .map_or((0.0, 0.0), |s| (s.width as f32, s.height as f32));
                let order = toolbar::order(self.is_ios(), self.update.is_some());
                match toolbar::button_rect(ww, wh, &order, Button::More) {
                    Some(r) => self.show_menu(Anchor::Beside(r)),
                    None => self.show_menu(Anchor::Point(self.cursor.0 as f32, self.cursor.1 as f32)),
                }
            }
            Button::Quit => el.exit(),
            Button::NextFrame => {
                // None -> each built-in frame (only the iOS ones for an iOS device) -> back to None
                let names = frame::names_for(self.is_ios());
                let next = match self.frame_spec.as_deref().and_then(|s| names.iter().position(|n| *n == s)) {
                    None if self.frame_spec.is_none() => names.first().map(|n| n.to_string()),
                    None => names.first().map(|n| n.to_string()), // a custom frame: restart the cycle
                    Some(i) => names.get(i + 1).map(|n| n.to_string()),
                };
                self.set_frame(next);
            }
        }
    }

    /// Window size for a given height, following the current layout.
    fn size_for_height(&self, height: u32) -> Option<winit::dpi::PhysicalSize<u32>> {
        let aspect = self.renderer.as_ref()?.window_aspect()?;
        Some(winit::dpi::PhysicalSize::new((height as f32 * aspect).round() as u32, height))
    }

    /// Open the menu: the native one at the pointer, or the drawn one at `anchor`.
    fn show_menu(&mut self, anchor: Anchor) {
        let Some(w) = self.window.clone() else { return };
        let ios = self.is_ios();
        let frames = frame::names_for(ios);
        let builtin = |s: &str| frame::builtin_names().any(|n| n == s);
        let state = menu::State {
            ios,
            frame: self.frame_spec.clone().filter(|s| frames.contains(&s.as_str())),
            frames,
            custom_frame: self.frame_spec.as_deref().is_some_and(|s| !builtin(s)),
            recording: self.recorder.is_some(),
            gif: self.cap.format == capture::Format::Gif,
            normalize: self.cap.normalize,
            audio: self.with_audio,
            muted: audio::is_muted(),
            toolbar: self.renderer.as_ref().is_some_and(|r| r.toolbar_visible()),
            touches: self.renderer.as_ref().is_some_and(|r| r.show_touches()),
            tilt: self.renderer.as_ref().map(|r| r.tilt()).unwrap_or_default(),
            tilt_snap: self.tilt_snap,
            update_auto: self.update_auto,
            update: self.update.as_ref().map(|u| u.version.clone()),
            update_command: self.install.upgrade_command(),
            update_install: crate::updater::os_for(self.install).is_some(),
            clipboard: self.cap.clipboard,
            auto_style: self.cap.auto_style,
            mirroring: self.mirror.is_some(),
            usb: self.mirror.as_ref().is_some_and(|m| !connect::is_wireless(m.serial())),
            sync: self.sync.lock().unwrap().enabled,
            sharing: self.share.as_ref().map(|s| s.viewers()),
            apps: self.apps.clone(),
            apps_loading: self.apps_loading,
            recent: capture::recent_captures(5),
            clean_bar: crate::demo::is_on(self.mirror.as_ref().map(|m| m.serial())),
            store_capture: self.store_capture.is_some(),
        };
        if !menu::drawn() {
            menu::show(&w, &state);
            return;
        }
        let s = w.inner_size();
        self.popup =
            Some(Popup::new(menu::build(&state), anchor, (s.width as f32, s.height as f32), w.scale_factor() as f32));
        // the menu covers the toolbar's hint
        if self.hover.take().is_some() {
            self.refresh_toolbar();
            self.refresh_overlay();
        }
        if let Some(p) = self.popup.as_mut() {
            p.pointer_moved(self.cursor.0 as f32, self.cursor.1 as f32);
        }
        self.refresh_popup();
    }

    /// Show the drawn menu as it is now, or take it away once it is closed.
    fn refresh_popup(&mut self) {
        let panels = self.popup.as_ref().map(|p| p.raster()).unwrap_or_default();
        if let Some(r) = self.renderer.as_mut() {
            r.set_menu(&panels);
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn close_popup(&mut self) {
        if self.popup.take().is_some() {
            self.refresh_popup();
        }
    }

    /// While the drawn menu is open it takes the pointer and the keyboard. True when it used `event`.
    fn popup_event(&mut self, el: &ActiveEventLoop, event: &WindowEvent) -> bool {
        let Some(p) = self.popup.as_mut() else { return false };
        let (x, y) = (self.cursor.0 as f32, self.cursor.1 as f32);
        let outcome = match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x, position.y);
                let changed = p.pointer_moved(position.x as f32, position.y as f32);
                if let Some(w) = &self.window {
                    w.set_cursor(Cursor::Icon(CursorIcon::Default));
                }
                if changed {
                    self.refresh_popup();
                }
                return true;
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => match p.click(x, y) {
                // a right-click elsewhere opens the menu again there
                Outcome::Closed if *button == MouseButton::Right => {
                    self.close_popup();
                    return false;
                }
                o => o,
            },
            WindowEvent::MouseInput { .. } => return true,
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, dy) => -dy * 3.0 * p.row_height(),
                    MouseScrollDelta::PixelDelta(d) => -d.y as f32,
                };
                if p.scroll(x, y, dy) {
                    self.refresh_popup();
                }
                return true;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return true;
                }
                let key = match &event.logical_key {
                    Key::Named(NamedKey::Escape) => popup::Key::Escape,
                    Key::Named(NamedKey::ArrowUp) => popup::Key::Up,
                    Key::Named(NamedKey::ArrowDown) => popup::Key::Down,
                    Key::Named(NamedKey::ArrowLeft) => popup::Key::Left,
                    Key::Named(NamedKey::ArrowRight) => popup::Key::Right,
                    Key::Named(NamedKey::Enter | NamedKey::Space) => popup::Key::Enter,
                    // nothing reaches the phone while the menu is open
                    _ => return true,
                };
                p.key(key)
            }
            // the menu was laid out for the window as it was
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Focused(false) => {
                self.close_popup();
                return false;
            }
            _ => return false,
        };
        match outcome {
            Outcome::Open => self.refresh_popup(),
            Outcome::Closed => self.close_popup(),
            Outcome::Chose(id) => {
                self.close_popup();
                self.on_menu(el, &id);
            }
        }
        true
    }

    /// Switch the frame while running (`None` = no frame).
    fn set_frame(&mut self, spec: Option<String>) {
        self.apply_frame(spec, true);
    }

    /// `remember` keeps the choice for next time; the iPad frame picked for you is not a choice.
    fn apply_frame(&mut self, spec: Option<String>, remember: bool) {
        let bezel = match spec.as_deref().map(frame::load).transpose() {
            Ok(b) => b,
            Err(e) => {
                eprintln!("cannot load frame: {e}");
                self.show_toast("FRAME FAILED");
                return;
            }
        };
        let (Some(r), Some(w)) = (self.renderer.as_mut(), self.window.as_ref()) else { return };
        r.replace_bezel(bezel.as_ref());
        // a framed window is borderless and transparent, an unframed one is a normal window
        w.set_decorations(bezel.is_none());
        w.set_transparent(bezel.is_some());
        self.bezel = bezel.map(|mut b| {
            b.rgba = Vec::new(); // already on the GPU
            b
        });
        // an iOS device keeps its own frame, so going back to Android finds the phone's frame
        if remember {
            let key = match (self.is_ios(), self.ipad) {
                (true, true) => "frame-ipad",
                (true, false) => "frame-ios",
                _ => "frame",
            };
            settings::save(key, self.frame_spec_name(&spec));
        }
        if let Some(share) = &self.share {
            share.set_frame(spec.as_deref().and_then(|s| frame::art(s).ok()));
        }
        self.frame_spec = spec;
        // keep the height, follow the new aspect ratio
        let height = w.inner_size().height;
        if let Some(size) = self.size_for_height(height) {
            let _ = self.window.as_ref().unwrap().request_inner_size(size);
        }
        self.toolbar_key = None;
        self.window.as_ref().unwrap().request_redraw();
    }

    /// How a frame choice is written in the settings file.
    fn frame_spec_name<'a>(&self, spec: &'a Option<String>) -> &'a str {
        spec.as_deref().unwrap_or("none")
    }

    /// Scale the window by `k`, never past the screen, where the edges could not be reached again.
    fn zoom(&mut self, k: f64) {
        let Some(w) = &self.window else { return };
        let s = w.inner_size();
        let max_h = w.current_monitor().map_or(f64::MAX, |m| m.size().height as f64 * 0.95);
        let k = k.min((max_h / s.height as f64).max(1.0));
        let _ = w.request_inner_size(winit::dpi::PhysicalSize::new(
            (s.width as f64 * k).max(100.0),
            (s.height as f64 * k).max(100.0),
        ));
    }

    fn on_menu(&mut self, el: &ActiveEventLoop, id: &str) {
        match id {
            "shot" => self.screenshot(),
            "rec" => {
                if self.recorder.is_some() {
                    self.stop_recording();
                } else {
                    self.start_recording();
                }
            }
            "fmt:mp4" => {
                self.cap.format = capture::Format::Mp4;
                settings::save("format", "mp4");
            }
            "fmt:gif" => {
                self.cap.format = capture::Format::Gif;
                settings::save("format", "gif");
            }
            "norm" => {
                self.cap.normalize = !self.cap.normalize;
                settings::save_bool("normalize", self.cap.normalize);
            }
            "clip" => {
                self.cap.clipboard = !self.cap.clipboard;
                settings::save_bool("clipboard", self.cap.clipboard);
            }
            "style" => {
                self.cap.auto_style = !self.cap.auto_style;
                settings::save_bool("auto-style", self.cap.auto_style);
            }
            "sync" => {
                let mut s = self.sync.lock().unwrap();
                s.enabled = !s.enabled;
                let on = s.enabled;
                drop(s);
                settings::save_bool("sync-clipboard", on);
                self.show_toast(if on { "CLIPBOARD SYNC ON" } else { "CLIPBOARD SYNC OFF" });
            }
            "toolbar" => {
                if let Some(r) = self.renderer.as_mut() {
                    let on = !r.toolbar_visible();
                    r.set_toolbar_visible(on);
                    settings::save_bool("toolbar", on);
                }
                self.toolbar_key = None;
                if let Some(h) = self.window.as_ref().map(|w| w.inner_size().height)
                    && let Some(size) = self.size_for_height(h)
                {
                    let _ = self.window.as_ref().unwrap().request_inner_size(size);
                }
            }
            "update" => self.check_for_update(true),
            "update-open" => match self.install.upgrade_command() {
                Some(cmd) => {
                    crate::clipboard::write_text(cmd);
                    self.show_toast(&format!("COPIED: {}", cmd.to_uppercase()));
                }
                None => crate::tools::open_url(self.update.as_ref().map_or(update::RELEASES, |u| u.url.as_str())),
            },
            "update-install" => self.start_update(),
            "update-notes" => crate::tools::open_url(self.update.as_ref().map_or(update::RELEASES, |u| u.url.as_str())),
            "update-skip" => {
                if let Some(u) = self.update.take() {
                    settings::save("update-skip", &u.version);
                    self.show_toast(&format!("SKIPPING {}", u.version));
                }
                self.refresh_toolbar();
                self.refresh_banner();
            }
            "update-later" => {
                settings::save("update-remind", &(update::now() + update::SNOOZE).to_string());
                self.update = None;
                self.show_toast("WILL REMIND YOU IN 3 DAYS");
                self.refresh_toolbar();
                self.refresh_banner();
            }
            "update-auto" => {
                self.update_auto = !self.update_auto;
                settings::save_bool("update-check", self.update_auto);
            }
            "touches" => {
                if let Some(r) = self.renderer.as_mut() {
                    let on = !r.show_touches();
                    r.set_show_touches(on);
                    settings::save_bool("touches", on);
                }
            }
            "mute" => {
                audio::set_muted(!audio::is_muted());
                settings::save_bool("mute", audio::is_muted());
            }
            // audio is chosen when the server starts, so turning it on restarts the session
            "audio:on" => {
                self.opts.audio = true;
                settings::save_bool("audio", true);
                if let Some(serial) = self.leave_session(View::Home) {
                    self.on_action(Action::Mirror(serial));
                }
            }
            "conn:disconnect" => {
                self.leave_session(View::Home);
            }
            "win:new" => self.new_window(),
            "conn:another" => {
                self.leave_session(View::Wifi);
            }
            "conn:wifi" => {
                if let Some(serial) = self.leave_session(View::Wifi) {
                    self.on_action(Action::SwitchToWifi(serial));
                }
            }
            "zoom:in" => self.zoom(1.1),
            "zoom:out" => self.zoom(1.0 / 1.1),
            "zoom:reset" => {
                if let (Some(w), Some(size)) = (&self.window, self.size_for_height(self.home_height)) {
                    let _ = w.request_inner_size(size);
                }
            }
            "rotate" => {
                let _ = self.control.rotate_device();
            }
            "store:clean" => self.toggle_clean_bar(),
            "store:capture" => self.toggle_store_capture(),
            "store:open" => {
                let set = self.store_capture.clone().unwrap_or_else(crate::store::default_set);
                let exe = std::env::current_exe().unwrap_or_else(|_| "handset".into());
                let _ = crate::tools::command(exe).arg("--store").arg(set).spawn();
            }
            "share:start" => self.start_share(),
            "share:copy" => {
                if let Some(s) = &self.share {
                    crate::clipboard::write_text(s.url());
                    self.show_toast("LINK COPIED");
                }
            }
            "share:stop" => {
                self.share = None;
                self.show_toast("SHARING STOPPED");
            }
            "quit" => el.exit(),
            // the drawn menu's About: there is no About window to open
            "about" => {
                self.show_toast(&format!("HANDSET {} - GITHUB.COM/DAVIDAMUNGA/HANDSET", env!("CARGO_PKG_VERSION")));
                if let Some(t) = self.toast.as_mut() {
                    t.url = Some("https://github.com/davidamunga/handset".into());
                    t.ttl = TOAST_SAVED;
                }
            }
            "frame:none" => self.set_frame(None),
            other if other.starts_with("recent:") => {
                // recent:<action>:<absolute path>
                let rest = &other["recent:".len()..];
                if let Some((action, path)) = rest.split_once(':') {
                    let path = std::path::PathBuf::from(path);
                    match action {
                        "open" => capture::open_file(&path),
                        "reveal" => capture::reveal(&path),
                        "style" => self.style_in_background(path),
                        "edit" => self.edit_capture(&path),
                        "store" => self.add_to_store_set(&path),
                        "copy" => {
                            let ok = capture::copy_to_clipboard(&path);
                            self.show_toast(if ok { "COPIED" } else { "COPY FAILED" });
                        }
                        _ => {}
                    }
                }
            }
            other if other.starts_with("app:") => {
                let package = &other["app:".len()..];
                let name = self.apps.iter().find(|a| a.package == package).map_or(package, |a| a.name.as_str());
                let toast = format!("OPENING {}", name.to_uppercase());
                let _ = self.control.start_app(package);
                self.show_toast(&toast);
            }
            "tilt:next" => {
                let current = self.renderer.as_ref().map(|r| r.tilt()).unwrap_or_default();
                let presets = &Tilt::PRESETS;
                let next = presets.iter().position(|(_, t)| *t == current).map_or(1, |i| (i + 1) % presets.len());
                self.on_menu(el, &format!("tilt:{}", presets[next].1.to_spec()));
                self.show_toast(&presets[next].0.to_uppercase());
            }
            "tilt:flat" => self.set_tilt(Tilt::default(), true),
            "tilt:left" | "tilt:right" | "tilt:up" | "tilt:down" | "tilt:ccw" | "tilt:cw" => {
                let step = if self.tilt_snap > 0 { self.tilt_snap } else { 5 };
                let (yaw, pitch, roll) = match id {
                    "tilt:left" => (-step, 0, 0),
                    "tilt:right" => (step, 0, 0),
                    "tilt:up" => (0, step, 0),
                    "tilt:down" => (0, -step, 0),
                    "tilt:ccw" => (0, 0, -step),
                    _ => (0, 0, step),
                };
                let current = self.renderer.as_ref().map(|r| r.tilt()).unwrap_or_default();
                // from a tilt off the grid the first nudge lands on it
                let next = current.nudged(yaw, pitch, roll);
                let next = if self.tilt_snap > 0 { next.snapped(self.tilt_snap) } else { next };
                self.set_tilt(next, true);
            }
            other if other.starts_with("tiltsnap:") => {
                self.tilt_snap = other["tiltsnap:".len()..].parse().unwrap_or(0);
                settings::save("tilt-snap", &self.tilt_snap.to_string());
            }
            "shortcuts" => {
                let exe = std::env::current_exe().unwrap_or_else(|_| "handset".into());
                let _ = crate::tools::command(exe).arg("--shortcuts").spawn();
            }
            other => {
                if let Some(name) = other.strip_prefix("frame:") {
                    self.set_frame(Some(name.to_string()));
                } else if let Some(tilt) = other.strip_prefix("tilt:").and_then(Tilt::parse) {
                    self.set_tilt(tilt, true);
                }
            }
        }
    }

    /// Turn the phone; `save` keeps it for the next run (a drag saves only where it ends).
    fn set_tilt(&mut self, tilt: Tilt, save: bool) {
        let Some(r) = self.renderer.as_mut() else { return };
        r.set_tilt(tilt);
        if save {
            settings::save("tilt", &tilt.to_spec());
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// The step a turn snaps to now: the saved one, or 15 degrees while Shift is held.
    fn snap_step(&self) -> i32 {
        match (self.tilt_snap, self.mods.shift_key()) {
            (0, true) => 15,
            (n, _) => n,
        }
    }

    /// The window got focus: if the Mac's clipboard changed since the last sync, send it to the phone.
    fn send_clipboard(&mut self) {
        if self.mirror.is_none() || !self.sync.lock().unwrap().enabled {
            return;
        }
        let Some(current) = crate::clipboard::read_mac() else { return };
        let to_send = self.sync.lock().unwrap().mac_changed(&current);
        if let Some(text) = to_send {
            let _ = self.control.set_clipboard(&text);
        }
    }

    /// Show or hide the "black screen" message.
    fn set_black_hint(&mut self, on: bool) {
        if self.debug {
            eprintln!("black screen hint: {}", if on { "shown" } else { "cleared" });
        }
        self.hint = on.then(|| BLACK_HINT.to_string());
        self.refresh_overlay();
    }

    /// Mark a touch on the screen for the touch indicator (device pixels in, fractions of the video out).
    fn show_touch(&mut self, phase: Touch, x: i32, y: i32) {
        let (dw, dh) = (self.device.0.max(1) as f32, self.device.1.max(1) as f32);
        let Some(r) = self.renderer.as_mut() else { return };
        match phase {
            Touch::Down => r.touch_down(x as f32 / dw, y as f32 / dh),
            Touch::Move => r.touch_move(x as f32 / dw, y as f32 / dh),
            Touch::Up => r.touch_up(),
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// Ask GitHub for the latest release in the background.
    fn check_for_update(&self, manual: bool) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let _ = proxy.send_event(UserEvent::Update(update::latest(), manual));
        });
    }

    fn on_update(&mut self, result: Result<update::Release, String>, manual: bool) {
        match result {
            Ok(rel) => {
                let saved = settings::Settings::load();
                let skipped = saved.get("update-skip");
                let remind = saved.get("update-remind").and_then(|t| t.parse().ok());
                if update::is_newer(&rel.version, &update::current()) {
                    // the menu always offers the update; the toast only when it is welcome
                    let speak = update::announce(
                        &rel.version,
                        &update::current(),
                        skipped,
                        remind,
                        update::now(),
                        self.update_told.as_deref(),
                        manual,
                    );
                    if speak {
                        self.update_told = Some(rel.version.clone());
                        self.banner = Some(rel.version.clone());
                    }
                    self.update = Some(rel);
                    self.refresh_toolbar();
                    self.refresh_banner();
                } else if manual {
                    self.show_toast(&format!("UP TO DATE ({})", update::current()));
                }
            }
            Err(e) => {
                eprintln!("update check failed: {e}");
                if manual {
                    self.show_toast("COULD NOT CHECK FOR UPDATES");
                }
            }
        }
    }

    /// Download, check and unpack the waiting update in the background; when it is ready the app quits and a
    /// helper swaps it in and starts it (see `updater.rs`).
    /// Show the update banner while an announced update waits, as wide as the phone's screen.
    fn refresh_banner(&mut self) {
        let want = match (&self.banner, &self.update) {
            (Some(v), Some(rel)) if *v == rel.version && !self.updating => {
                // what is new on one line, what a click does on the next
                Some(crate::install::notice(self.install, &rel.version, &rel.url).text.replacen(" - ", "\n", 1))
            }
            _ => None,
        };
        let (Some(r), Some(w)) = (self.renderer.as_mut(), self.window.as_ref()) else { return };
        let key = want.map(|text| (text, r.overlay_max_width()));
        if self.banner_key != key {
            match &key {
                Some((text, width)) => {
                    let s = ((w.scale_factor() * 1.5).round() as u32).max(1);
                    let (pill, close_x) = overlay::banner(text, s, *width);
                    r.set_banner(Some(&pill));
                    self.banner_close_x = close_x;
                }
                None => r.set_banner(None),
            }
            self.banner_key = key;
            w.request_redraw();
        }
    }

    /// Where on the update banner the pointer is, in the banner's pixels.
    fn banner_at(&self) -> Option<(f32, f32)> {
        self.renderer.as_ref()?.banner_point(self.cursor.0 as f32, self.cursor.1 as f32)
    }

    /// The banner's close cross: hide it and stay quiet for a few days; the toolbar button still offers the update.
    fn dismiss_banner(&mut self) {
        settings::save("update-remind", &(update::now() + update::SNOOZE).to_string());
        self.banner = None;
        self.refresh_banner();
        self.show_toast("UPDATE STAYS IN THE TOOLBAR");
    }

    /// The toolbar's update button: what the update notice offers for this install (install in place, copy the
    /// package manager's command, or open the release page).
    fn act_on_update(&mut self) {
        let Some(rel) = &self.update else { return };
        let n = crate::install::notice(self.install, &rel.version, &rel.url);
        if n.install {
            self.start_update();
        } else if let Some(cmd) = n.copy {
            crate::clipboard::write_text(&cmd);
            self.show_toast(&format!("COPIED: {}", cmd.to_uppercase()));
        } else if let Some(url) = n.url {
            crate::tools::open_url(&url);
        }
    }

    fn start_update(&mut self) {
        let Some(rel) = self.update.clone() else { return };
        if self.updating {
            return;
        }
        if self.recorder.is_some() {
            self.show_toast("STOP RECORDING FIRST");
            return;
        }
        if crate::updater::os_for(self.install).is_none() {
            crate::tools::open_url(&rel.url);
            return;
        }
        self.updating = true;
        self.refresh_banner();
        self.show_toast("DOWNLOADING UPDATE...");
        let (proxy, source) = (self.proxy.clone(), self.install);
        std::thread::spawn(move || {
            let work = std::env::temp_dir().join(format!("handset-update-{}", std::process::id()));
            let exe = std::env::current_exe().unwrap_or_default();
            let tell = proxy.clone();
            let result = crate::updater::prepare(
                &rel.version,
                source,
                &exe,
                &work,
                &crate::verify::trusted_keys(),
                true,
                &|p| {
                    let _ = tell.send_event(UserEvent::UpdateProgress(p));
                },
            );
            let _ = proxy.send_event(UserEvent::UpdateReady(result.map(|swap| (swap, work)), rel.url));
        });
    }

    fn on_update_ready(
        &mut self,
        el: &ActiveEventLoop,
        result: Result<(crate::updater::Swap, std::path::PathBuf), crate::updater::Failure>,
        page: String,
    ) {
        use crate::updater::Failure;
        self.updating = false;
        match result {
            Ok((swap, work)) => match crate::updater::spawn_helper(&swap, &work) {
                Ok(()) => {
                    eprintln!("update: restarting to install it");
                    el.exit();
                }
                Err(e) => {
                    eprintln!("update failed: {e}");
                    self.show_toast("UPDATE FAILED");
                }
            },
            Err(Failure::Unsigned) => {
                eprintln!("update: the release is not signed, so it is not installed in place");
                crate::tools::open_url(&page);
                self.show_toast("NOT SIGNED - OPENING DOWNLOAD PAGE");
            }
            Err(Failure::NotWritable(dir)) => {
                eprintln!("update: Handset cannot write to {dir}, so it cannot replace itself there");
                crate::tools::open_url(&page);
                self.show_toast("NO PERMISSION TO UPDATE HERE - OPENING DOWNLOAD PAGE");
            }
            Err(Failure::Other(e)) => {
                eprintln!("update failed: {e}");
                self.show_toast("UPDATE FAILED - SEE THE LOG");
            }
        }
    }

    /// Install a dropped APK or copy another file to the phone's Downloads.
    fn drop_file(&mut self, path: std::path::PathBuf) {
        let Some(serial) = self.mirror.as_ref().map(|m| m.serial().to_string()) else {
            self.show_toast("CONNECT A PHONE FIRST");
            return;
        };
        if self.is_ios() {
            self.show_toast("NOT AVAILABLE ON IOS YET");
            return;
        }
        let verb = if transfer::kind(&path) == transfer::Kind::Install { "INSTALLING" } else { "COPYING" };
        self.show_toast(&format!("{verb} {}...", transfer::name(&path).to_uppercase()));
        if let Some(t) = self.toast.as_mut() {
            t.ttl = Duration::from_secs(600);
        }
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let _ = proxy.send_event(UserEvent::Transfer(transfer::send(&serial, &path)));
        });
    }

    /// Let people on this network watch the phone in a browser. Each one is asked about first.
    fn start_share(&mut self) {
        let Some(m) = self.mirror.as_ref() else { return self.show_toast("CONNECT A PHONE FIRST") };
        let (Some(tap), Some(control)) = (m.tap().cloned(), m.control_clone()) else {
            return self.show_toast("NOT AVAILABLE ON IOS YET");
        };
        let device = m.device_name().to_string();
        if !crate::share::network_is_private() && !confirm_public_share() {
            return;
        }
        let name = device.clone();
        let proxy = self.proxy.clone();
        let sound = tap.clone();
        let approve: crate::share::Approve = Arc::new(move |ip| crate::share::ask_host(&device, ip, sound.has_audio()));
        let changed = Arc::new(move || {
            let _ = proxy.send_event(UserEvent::Share);
        });
        match crate::share::Share::start(tap, control, name, approve, changed) {
            Ok(share) => {
                share.set_frame(self.frame_spec.as_deref().and_then(|s| frame::art(s).ok()));
                eprintln!("sharing at {}", share.url());
                crate::clipboard::write_text(share.url());
                self.share = Some(share);
                self.show_toast("SHARING - LINK COPIED");
            }
            Err(e) => {
                eprintln!("could not start sharing: {e}");
                self.show_toast("SHARING FAILED");
            }
        }
    }

    fn show_toast(&mut self, text: &str) {
        self.toast = Some(Toast {
            text: text.to_string(),
            since: Instant::now(),
            ttl: TOAST,
            path: None,
            url: None,
            edit_at: None,
        });
        self.refresh_overlay();
    }

    /// Announce a saved capture; clicking the toast shows it in Finder. The
    /// capture is also copied to the clipboard unless that is switched off.
    fn show_saved(&mut self, what: &str, path: std::path::PathBuf) {
        let copied = self.cap.clipboard && capture::copy_to_clipboard(&path);
        if self.cap.clipboard {
            eprintln!("clipboard: {}", if copied { "copied" } else { "copy failed" });
        }
        let mut text = format!("{what} {} - SHOW", if copied { "COPIED" } else { "SAVED" });
        // a styled copy is the result of editing; everything else can be edited
        let edit_at = (what != "STYLED COPY").then(|| {
            let at = text.chars().count() + 1;
            text.push_str(" | EDIT");
            at
        });
        self.toast =
            Some(Toast { text, since: Instant::now(), ttl: TOAST_SAVED, path: Some(path), url: None, edit_at });
        self.refresh_overlay();
    }

    /// Is the cursor on a clickable capture toast?
    fn toast_hit(&self) -> bool {
        self.toast.as_ref().is_some_and(|t| t.path.is_some() || t.url.is_some())
            && self.renderer.as_ref().is_some_and(|r| r.overlay_contains(self.cursor.0 as f32, self.cursor.1 as f32))
    }

    /// Bring the window-only overlay (toast, else REC indicator) up to date.
    /// Returns true while something is animating and needs regular redraws.
    fn refresh_overlay(&mut self) -> bool {
        let now = Instant::now();
        if self.toast.as_ref().is_some_and(|t| now.duration_since(t.since) >= t.ttl) {
            self.toast = None;
        }
        let desired: Option<OverlayWant> = if let Some(t) = &self.toast {
            let left = t.ttl.saturating_sub(now.duration_since(t.since));
            let opacity = (left.as_secs_f32() / TOAST_FADE.as_secs_f32()).min(1.0);
            Some((t.text.clone(), None, opacity))
        } else if let Some(b) = self.hover {
            // what the toolbar button under the pointer does
            let label = match (&self.update, b) {
                (Some(rel), Button::Update) => format!("UPDATE TO {}", rel.version),
                _ => b.label().to_string(),
            };
            Some((label, None, 1.0))
        } else if self.recorder.is_none()
            && let Some(h) = &self.hint
        {
            Some((h.clone(), Some(AMBER_DOT), 1.0))
        } else if self.recorder.is_some() {
            let e = now.duration_since(self.rec_started);
            let dot = if (e.as_millis() / 500).is_multiple_of(2) { REC_RED } else { REC_DIM };
            let secs = e.as_secs();
            Some((format!("REC {}:{:02}", secs / 60, secs % 60), Some(dot), 1.0))
        } else if self.ctl.as_ref().is_some_and(|c| c.active()) {
            Some(("AUTOMATION ACTIVE".to_string(), Some(AGENT_VIOLET), 1.0))
        } else {
            self.share.as_ref().map(|s| {
                let text = match s.controllers() {
                    0 => format!("SHARING - {} WATCHING", s.viewers()),
                    c => format!("SHARING - {} WATCHING, {c} CONTROLLING", s.viewers()),
                };
                (text, Some(SHARE_BLUE), 1.0)
            })
        };

        let (Some(r), Some(w)) = (self.renderer.as_mut(), self.window.as_ref()) else { return false };
        match desired {
            None => {
                if self.overlay_key.take().is_some() {
                    r.set_overlay(None);
                    w.request_redraw();
                }
                false
            }
            Some((text, dot, opacity)) => {
                let key = Some((text, dot));
                let mut dirty = false;
                if self.overlay_key != key {
                    let s = ((w.scale_factor() * 1.5).round() as u32).max(1);
                    let (text, dot) = key.clone().unwrap();
                    // the pill sits on the phone's screen: wrap long messages to fit it, and shrink only if they must
                    let (laid, s) = overlay::fit(&text, dot.is_some(), s, r.overlay_max_width());
                    r.set_overlay(Some(&overlay::pill(&laid, dot, s)));
                    self.overlay_layout = Some((laid, dot.is_some(), s));
                    self.overlay_key = key;
                    dirty = true;
                }
                if (opacity - self.overlay_opacity).abs() > 0.004 || dirty {
                    self.overlay_opacity = opacity;
                    r.set_overlay_opacity(opacity);
                    w.request_redraw();
                }
                true
            }
        }
    }

    fn screenshot(&mut self) {
        if self.store_capture.is_some() {
            self.capture_into_set();
            return;
        }
        self.upload_latest();
        let Some(r) = self.renderer.as_mut() else { return };
        let Some((w, h)) = r.capture_size(self.cap.rec_size.max(1800)) else { return };
        match r
            .capture((w, h), None)
            .ok_or_else(|| "no video yet".to_string())
            .and_then(|rgba| capture::save_png(&rgba, w, h))
        {
            Ok(p) => {
                eprintln!("screenshot saved: {}", p.display());
                if self.cap.auto_style {
                    self.style_in_background(p.clone());
                }
                self.show_saved("SCREENSHOT", p);
            }
            Err(e) => {
                eprintln!("screenshot failed: {e}");
                self.show_toast("SCREENSHOT FAILED");
            }
        }
    }

    /// The clean status bar, on or off. Off also when the session ends or Handset quits (see `demo`).
    fn toggle_clean_bar(&mut self) {
        let Some(serial) = self.mirror.as_ref().filter(|m| !m.is_ios()).map(|m| m.serial().to_string()) else {
            return;
        };
        let on = !crate::demo::is_on(Some(&serial));
        let result = if on { crate::demo::enable(&serial) } else { crate::demo::disable() };
        match result {
            Ok(()) => self.show_toast(if on { "CLEAN STATUS BAR ON" } else { "CLEAN STATUS BAR OFF" }),
            Err(e) => {
                eprintln!("clean status bar: {e}");
                self.show_toast("CLEAN STATUS BAR FAILED");
            }
        }
    }

    /// Send screenshots into a store set, or stop. Turning it on also cleans the status bar, and turning it
    /// off puts the bar back.
    fn toggle_store_capture(&mut self) {
        if self.store_capture.take().is_some() {
            if let Err(e) = crate::demo::disable() {
                eprintln!("clean status bar: {e}");
            }
            self.show_toast("STORE CAPTURE OFF");
            return;
        }
        self.start_store_capture(crate::store::default_set());
    }

    /// Screenshots go into `set` from now on, with a clean status bar on an Android phone.
    pub fn start_store_capture(&mut self, set: std::path::PathBuf) {
        if let Some(serial) = self.mirror.as_ref().filter(|m| !m.is_ios()).map(|m| m.serial().to_string())
            && let Err(e) = crate::demo::enable(&serial)
        {
            eprintln!("clean status bar: {e}");
        }
        let name = set.parent().and_then(|d| d.file_name()).map_or(String::new(), |n| n.to_string_lossy().into());
        self.show_toast(&format!("SCREENSHOTS GO INTO {}", name.to_uppercase()));
        self.store_capture = Some(set);
    }

    /// Save the phone's bare screen (no frame, its own size) beside the set and add it as the next shot.
    fn capture_into_set(&mut self) {
        let Some(set) = self.store_capture.clone() else { return };
        let (rgba, w, h) = {
            let slot = self.slot.lock().unwrap();
            (crate::ctl::rgba(&slot.yuv), slot.yuv.width, slot.yuv.height)
        };
        let dir = set.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
        let added = if w == 0 || h == 0 {
            Err("no video yet".to_string())
        } else {
            capture::save_png_in(dir, "shot", &rgba, w, h).and_then(|p| {
                let n = crate::store::add_to(&set, &p, &self.cap.style, self.frame_spec.clone())?;
                Ok((p, n))
            })
        };
        match added {
            Ok((path, n)) => {
                eprintln!("added to {} as shot {n}: {}", set.display(), path.display());
                self.toast = Some(Toast {
                    text: format!("ADDED AS SHOT {n} - SHOW"),
                    since: Instant::now(),
                    ttl: TOAST_SAVED,
                    path: Some(path),
                    url: None,
                    edit_at: None,
                });
                self.refresh_overlay();
            }
            Err(e) => {
                eprintln!("could not add the screenshot to the store set: {e}");
                self.show_toast("STORE SET FAILED");
            }
        }
    }

    /// Another Handset window, in its own process, for a second phone. It starts on the connect screen and
    /// does not pick up the phone this window shows.
    fn new_window(&mut self) {
        let exe = std::env::current_exe().unwrap_or_else(|_| "handset".into());
        let mut cmd = crate::tools::command(exe);
        if let Some(m) = &self.mirror {
            cmd.env(connect::SKIP_ENV, m.serial());
        }
        if cmd.spawn().is_err() {
            self.show_toast("NEW WINDOW FAILED");
        }
    }

    /// Open the style editor on a saved capture, in its own process.
    fn edit_capture(&self, path: &std::path::Path) {
        let exe = std::env::current_exe().unwrap_or_else(|_| "handset".into());
        let _ = crate::tools::command(exe).arg("--edit").arg(path).spawn();
    }

    fn add_to_store_set(&self, path: &std::path::Path) {
        let exe = std::env::current_exe().unwrap_or_else(|_| "handset".into());
        let _ = crate::tools::command(exe).arg("--store-add").arg(path).spawn();
    }

    /// Save a styled copy of a capture beside it, off the UI thread; the result arrives as `UserEvent::Styled`.
    fn style_in_background(&mut self, path: std::path::PathBuf) {
        let style = self.cap.style.clone();
        let proxy = self.proxy.clone();
        self.show_toast("STYLING...");
        self.styling.push(std::thread::spawn(move || {
            let _ = proxy.send_event(UserEvent::Styled(restyle::export(&path, &style)));
        }));
    }

    fn start_recording(&mut self) {
        let Some(r) = self.renderer.as_ref() else { return };
        let Some(size) = r.capture_size(self.cap.rec_size) else {
            eprintln!("cannot record: no video yet");
            self.show_toast("NO VIDEO YET");
            return;
        };
        match Recorder::start(size, &self.cap, "handset", self.with_audio) {
            Ok(rec) => {
                eprintln!(
                    "recording to {} ({}x{}) - press the shortcut again to stop",
                    rec.path.display(),
                    size.0,
                    size.1
                );
                // the phone's outline, so a styled copy can cut the phone out of the recording's backdrop
                self.upload_latest();
                if let Some(rgba) = self.renderer.as_mut().and_then(|r| r.capture(size, None)) {
                    let _ = restyle::save_matte(&rec.path, &rgba, size.0, size.1);
                }
                *self.audio_sink.lock().unwrap() = rec.audio_sender();
                self.recorder = Some(rec);
                self.next_tick = Instant::now();
                self.rec_started = Instant::now();
                self.refresh_overlay();
            }
            Err(e) => {
                eprintln!("cannot record: {e}");
                self.show_toast("RECORDING FAILED");
            }
        }
    }

    fn stop_recording(&mut self) {
        if let Some(rec) = self.recorder.take() {
            // stop feeding audio first, so the recorder's audio channel can close
            *self.audio_sink.lock().unwrap() = None;
            let path = rec.finish();
            eprintln!("recording saved: {}", path.display());
            if self.cap.auto_style {
                self.style_in_background(path.clone());
            }
            self.show_saved("RECORDING", path);
        }
    }

    /// Which corner of the phone the pointer is on, for resizing the borderless frame by dragging.
    /// The window's own edge is transparent (the system lets clicks fall through it), so the band lies
    /// inside the bezel: a point counts as an edge when the bezel ends within a few pixels of it.
    fn resize_zone(&self) -> Option<winit::window::ResizeDirection> {
        use winit::window::ResizeDirection::*;
        self.bezel.as_ref()?;
        let s = self.window.as_ref()?.inner_size();
        let (w, h) = (s.width as f64, s.height as f64);
        // only the corners resize; the rest of the bezel moves the window
        let m = (w.min(h) * 0.012).clamp(4.0, 12.0);
        let at = |dx: f64, dy: f64| {
            let (x, y) = (self.cursor.0 + dx, self.cursor.1 + dy);
            self.on_bezel(((x / w) as f32, (y / h) as f32))
        };
        if !at(0.0, 0.0) {
            return None;
        }
        let c = m * 3.0;
        let (cl, cr, ct, cb) = (!at(-c, 0.0), !at(c, 0.0), !at(0.0, -c), !at(0.0, c));
        match () {
            _ if cl && ct => Some(NorthWest),
            _ if cr && ct => Some(NorthEast),
            _ if cl && cb => Some(SouthWest),
            _ if cr && cb => Some(SouthEast),
            _ => None,
        }
    }

    /// Where the pointer is on the screen, in pixels.
    fn screen_cursor(&self) -> Option<(f64, f64)> {
        let p = self.window.as_ref()?.outer_position().ok()?;
        Some((p.x as f64 + self.cursor.0, p.y as f64 + self.cursor.1))
    }

    /// Start resizing by dragging (the platform's own drag-resize is not available on macOS).
    fn begin_resize(&mut self, d: winit::window::ResizeDirection) {
        use winit::window::ResizeDirection::*;
        self.resize_local = None;
        let Some(w) = &self.window else { return };
        // Wayland never tells a window where it is: size it by how far the pointer moves and leave it in place.
        // The top-left stays put, so dragging a west or north corner outward grows the window away from the pointer.
        let Ok(p) = w.outer_position() else {
            let s = w.inner_size();
            self.resize_local = Some((self.cursor, (s.width as f64, s.height as f64)));
            self.resizing = Some((d, (0.0, 0.0)));
            return;
        };
        let s = w.outer_size();
        let (x, y, r, b) = (p.x as f64, p.y as f64, p.x as f64 + s.width as f64, p.y as f64 + s.height as f64);
        let ax = if matches!(d, West | NorthWest | SouthWest) { r } else { x };
        let ay = if matches!(d, North | NorthWest | NorthEast) { b } else { y };
        self.resizing = Some((d, (ax, ay)));
    }

    fn drag_resize(&mut self) {
        use winit::window::ResizeDirection::*;
        let Some((d, (ax, ay))) = self.resizing else { return };
        let Some(a) = self.renderer.as_ref().and_then(|r| r.window_aspect()) else { return };
        let Some(w) = &self.window else { return };
        let max_h = w.current_monitor().map_or(f64::MAX, |m| m.size().height as f64 * 0.95);
        let (west, north) = (matches!(d, West | NorthWest | SouthWest), matches!(d, North | NorthWest | NorthEast));
        let (span_w, span_h) = if let Some(((cx, cy), (sw, sh))) = self.resize_local {
            let (dx, dy) = (self.cursor.0 - cx, self.cursor.1 - cy);
            (if west { sw - dx } else { sw + dx }, if north { sh - dy } else { sh + dy })
        } else {
            let Some((gx, gy)) = self.screen_cursor() else { return };
            (if west { ax - gx } else { gx - ax }, if north { ay - gy } else { gy - ay })
        };
        let (nw, nh) =
            if matches!(d, North | South) { (span_h * a as f64, span_h) } else { (span_w, span_w / a as f64) };
        let k = (max_h / nh).min(1.0);
        let (nw, nh) = ((nw * k).max(100.0).round(), (nh * k).max(100.0 / a as f64).round());
        if self.resize_local.is_none() {
            let x = if west { ax - nw } else { ax };
            let y = if north { ay - nh } else { ay };
            w.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
        }
        let _ = w.request_inner_size(winit::dpi::PhysicalSize::new(nw as u32, nh as u32));
    }

    fn on_bezel(&self, p: (f32, f32)) -> bool {
        let (Some(r), Some(b)) = (self.renderer.as_ref(), self.bezel.as_ref()) else { return false };
        let Some(p) = r.untilt(p) else { return false };
        let br = r.bezel_rect();
        let (fx, fy) = ((p.0 - br[0]) / br[2], (p.1 - br[1]) / br[3]);
        // the bezel image is drawn rotated 90 degrees clockwise in landscape
        if r.landscape() { b.opaque_at(fy, 1.0 - fx) } else { b.opaque_at(fx, fy) }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let side = if self.toolbar_start { toolbar::SIDE_FRAC } else { 0.0 };
        let aspect = (self.bezel.as_ref().map_or(9.0 / 20.0, |b| b.aspect()) + side) as f64;
        // fit the screen (leaving room for a taskbar or menu bar) rather than a fixed size
        let monitor = el.primary_monitor().or_else(|| el.available_monitors().next());
        let scale = monitor.as_ref().map_or(1.0, |m| m.scale_factor());
        let area = work_area()
            .or_else(|| monitor.as_ref().map(|m| (m.position().x, m.position().y, m.size().width, m.size().height)));
        let height_at = |scale: f64| {
            area.map_or(820.0, |(_, _, _, h)| {
                (h as f64 / scale * if cfg!(windows) { 0.95 } else { 0.8 }).clamp(400.0, 1000.0)
            })
        };
        let height = height_at(scale);
        let mut attrs = Window::default_attributes()
            .with_title(self.title.clone())
            .with_window_icon(if cfg!(target_os = "macos") { None } else { window_icon() })
            .with_inner_size(LogicalSize::new(height * aspect, height))
            .with_min_inner_size(LogicalSize::new(200.0 * aspect, 200.0));
        #[cfg(windows)]
        if let Some((x, y, w, h)) = area {
            let (win_w, win_h) = ((height * aspect * scale) as i32, (height * scale) as i32);
            attrs = attrs.with_position(winit::dpi::PhysicalPosition::new(
                x + (w as i32 - win_w) / 2,
                y + (h as i32 - win_h) / 2,
            ));
        }
        // desktops match the window to its `handset.desktop` entry (icon, taskbar grouping) by this class
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
        {
            use winit::platform::wayland::WindowAttributesExtWayland;
            use winit::platform::x11::WindowAttributesExtX11;
            attrs = WindowAttributesExtWayland::with_name(attrs, "handset", "handset");
            attrs = WindowAttributesExtX11::with_name(attrs, "handset", "handset");
        }
        if self.bezel.is_some() {
            attrs = attrs.with_transparent(true).with_decorations(false);
            // the window's own (white) backing bitmap would show through the composition swapchain
            #[cfg(windows)]
            {
                use winit::platform::windows::WindowAttributesExtWindows;
                attrs = attrs.with_no_redirection_bitmap(true);
            }
        }
        let window = Arc::new(el.create_window(attrs).expect("create window"));
        // Wayland reports a monitor's scale rounded up (2 for 110%), so size again by the window's real one
        let real = window.scale_factor();
        let mut home_height = window.inner_size().height;
        if (real - scale).abs() > 0.01 {
            let height = height_at(real);
            let _ = window.request_inner_size(LogicalSize::new(height * aspect, height));
            home_height = (height * real).round() as u32;
        }
        match Renderer::new(window.clone(), self.bezel.as_ref()) {
            Ok(mut r) => {
                r.set_toolbar_visible(self.toolbar_start);
                r.set_show_touches(self.touches_start);
                r.set_tilt(self.tilt_start);
                if update::check_on_start(self.update_auto, self.auto_record.is_some()) {
                    self.check_for_update(false);
                }
                self.renderer = Some(r);
            }
            Err(e) => {
                eprintln!("renderer: {e}");
                el.exit();
                return;
            }
        }
        // The CPU copy of the bezel is on the GPU now; drop the big RGBA buffer.
        if let Some(b) = self.bezel.as_mut() {
            b.rgba = Vec::new();
        }
        self.home_height = home_height;
        self.window = Some(window);
        if let Some(serial) = self.mirror.as_ref().filter(|m| !m.is_ios()).map(|m| m.serial().to_string()) {
            self.list_apps(serial);
            if let Some(name) = self.start_app.take() {
                let _ = self.control.start_app(&name);
            }
        }
        if self.waiting.is_some() {
            // HANDSET_LANDING=wifi|qr|address|code opens that view (or field) first, for looking at it without clicking
            match std::env::var("HANDSET_LANDING").as_deref() {
                Ok("wifi") => self.on_action(Action::Open(View::Wifi)),
                Ok("qr") => self.on_action(Action::Open(View::Qr)),
                Ok("address") => {
                    self.on_action(Action::Open(View::Wifi));
                    self.on_action(Action::TypeAddress);
                }
                Ok("code") => {
                    self.on_action(Action::Open(View::Qr));
                    self.on_action(Action::PairWithCode);
                }
                _ => self.draw_connect(),
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.renderer.is_some()
            && let Some(from) = self.just_updated.take()
        {
            eprintln!("updated from {from} to {}", update::CURRENT);
            self.show_toast(&format!("UPDATED TO {}", update::CURRENT));
        }
        if self.auto_stop_at.is_some_and(|t| Instant::now() >= t) {
            self.auto_stop_at = None;
            self.auto_record = None;
            self.stop_recording();
            // a run that ends by itself must not leave a styled copy half made
            for job in self.styling.drain(..) {
                let _ = job.join();
            }
            el.exit();
            return;
        }
        let connect_wake = self.tick_connect();
        if let Some(on) = self.black.tick(Instant::now()) {
            self.set_black_hint(on);
        }
        let connecting =
            self.waiting.as_ref().is_some_and(|w| w.starting.is_some() || matches!(w.status, Status::Connecting(_)));
        if let Some(w) = &self.window {
            crate::dock::set(crate::dock::state_for(self.recorder.is_some(), self.mirror.is_some(), connecting), w);
        }
        self.refresh_toolbar();
        let fading = self.renderer.as_ref().is_some_and(|r| r.touches_animating());
        if fading && let Some(w) = &self.window {
            w.request_redraw();
        }
        let animating = self.refresh_overlay() || fading;
        let Some(rec) = &self.recorder else {
            let mut next = animating.then(|| Instant::now() + Duration::from_millis(33));
            if let Some(t) = connect_wake {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
            el.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
            return;
        };
        let period = Duration::from_micros(1_000_000 / self.cap.fps.max(1) as u64);
        let now = Instant::now();
        if now >= self.next_tick {
            self.next_tick = (self.next_tick + period).max(now.checked_sub(period).unwrap_or(now));
            let size = rec.size;
            let bg = Some(self.cap.rec_bg);
            self.upload_latest();
            if let Some(r) = self.renderer.as_mut() {
                if r.capture_size(self.cap.rec_size) != Some(size) {
                    // the phone rotated: continue in a new file with the new size
                    self.stop_recording();
                    self.start_recording();
                } else if let Some(rgba) = r.capture(size, bg) {
                    self.recorder.as_ref().unwrap().push(rgba);
                }
            }
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.next_tick));
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        self.stop_recording();
        if let Err(e) = crate::demo::disable() {
            eprintln!("could not turn off the clean status bar: {e}");
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Disconnected => self.on_disconnected(el),
            UserEvent::Failed(msg) => {
                eprintln!("handset: {msg}");
                el.exit();
            }
            UserEvent::Menu(id) => self.on_menu(el, &id),
            UserEvent::Apps(result) => {
                self.apps_loading = false;
                match result {
                    Ok(apps) => {
                        if self.debug {
                            eprintln!("{} apps listed", apps.len());
                        }
                        self.apps = apps;
                    }
                    Err(e) => eprintln!("could not list the phone's apps: {e}"),
                }
            }
            UserEvent::Update(result, manual) => self.on_update(result, manual),
            UserEvent::UpdateProgress(p) => {
                if self.updating {
                    self.show_toast(&format!("DOWNLOADING UPDATE {}%", (p * 100.0).round() as u32));
                }
            }
            UserEvent::UpdateReady(result, page) => self.on_update_ready(el, result, page),
            UserEvent::Transfer(result) => match result {
                Ok(text) => self.show_toast(&text.to_uppercase()),
                Err(e) => {
                    eprintln!("drop failed: {e}");
                    self.show_toast(&format!("FAILED: {}", e.to_uppercase()));
                }
            },
            UserEvent::Styled(result) => match result {
                Ok(path) => self.show_saved("STYLED COPY", path),
                Err(e) => {
                    eprintln!("styling failed: {e}");
                    self.show_toast("STYLING FAILED");
                }
            },
            UserEvent::Adb(result) => self.on_adb(result),
            UserEvent::Landing(event) => self.on_landing(event),
            UserEvent::Share | UserEvent::Ctl => {
                self.refresh_overlay();
            }
            UserEvent::Frame => {
                if self.renderer.is_none() || self.window.is_none() {
                    return;
                }
                // the frame itself goes to the GPU when it is drawn (`upload_latest`)
                let s = self.slot.lock().unwrap();
                let black = s.black;
                if s.fresh {
                    self.device = (s.yuv.width as u16, s.yuv.height as u16);
                }
                let fresh = s.fresh;
                drop(s);
                if fresh && !self.ipad_frame_checked && self.is_ios() {
                    self.ipad_frame_checked = true;
                    self.use_ipad_frame();
                }
                let (Some(r), Some(w)) = (self.renderer.as_mut(), self.window.as_ref()) else { return };

                let landscape = self.device.0 > self.device.1;
                if landscape != r.landscape() {
                    // turn the phone: its current width becomes the new height
                    let s = w.inner_size();
                    let new_h = (r.bezel_rect()[2] * s.width as f32).round() as u32;
                    r.set_landscape(landscape);
                    let size = r
                        .window_aspect()
                        .map(|a| winit::dpi::PhysicalSize::new((new_h as f32 * a).round() as u32, new_h));
                    if let Some(size) = size {
                        let _ = w.request_inner_size(size);
                    }
                    if self.debug {
                        eprintln!("orientation: {}", if landscape { "landscape" } else { "portrait" });
                    }
                }
                w.request_redraw();
                if let Some(on) = self.black.frame(black, Instant::now()) {
                    self.set_black_hint(on);
                }
                // `--record-for`: start once the first frame is on screen
                if let (Some(d), None) = (self.auto_record, self.auto_stop_at) {
                    self.start_recording();
                    if self.recorder.is_some() {
                        self.auto_stop_at = Some(Instant::now() + d);
                    }
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if self.popup_event(el, &event) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(s.width, s.height);
                }
                self.refresh_toolbar();
                if let Some(w) = &self.window {
                    // a dragged edge gives any shape: snap back to the frame's proportions
                    if let Some(a) = self.renderer.as_ref().and_then(|r| r.window_aspect()) {
                        let want_w = (s.height as f32 * a).round() as u32;
                        if want_w.abs_diff(s.width) > 2 && s.height > 0 {
                            let _ = w.request_inner_size(winit::dpi::PhysicalSize::new(want_w, s.height));
                        }
                    }
                    w.request_redraw();
                }
            }
            WindowEvent::Occluded(o) => {
                self.occluded = o;
                if !o && let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            // a covered window cannot be drawn to; leave the newest frame in the slot for when it shows
            WindowEvent::RedrawRequested if self.occluded => {}
            WindowEvent::RedrawRequested => {
                self.refresh_banner();
                self.upload_latest();
                if let Some(r) = self.renderer.as_mut() {
                    r.render();
                }
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::HoveredFile(path) => {
                let verb = if transfer::kind(&path) == transfer::Kind::Install { "INSTALL" } else { "COPY" };
                self.show_toast(&format!("DROP TO {verb} {}", transfer::name(&path).to_uppercase()));
            }
            WindowEvent::HoveredFileCancelled => {
                self.toast = None;
                self.refresh_overlay();
            }
            WindowEvent::DroppedFile(path) => self.drop_file(path),
            WindowEvent::Focused(true) => {
                // the shortcuts window is its own process: pick up what it saved
                crate::shortcuts::reload();
                self.send_clipboard();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x, position.y);
                if let Some((from, start)) = self.tilt_drag {
                    let t = start.dragged(self.cursor.0 - from.0, self.cursor.1 - from.1);
                    let step = self.snap_step();
                    self.set_tilt(t.snapped(step), false);
                    return;
                }
                if self.resizing.is_some() {
                    self.drag_resize();
                    return;
                }
                let hover = self.toolbar_button();
                if hover != self.hover {
                    self.hover = hover;
                    self.refresh_toolbar();
                    self.refresh_overlay();
                }
                if let Some(w) = &self.window
                    && self.waiting.is_none()
                {
                    use winit::window::{CursorIcon as C, ResizeDirection as D};
                    w.set_cursor(Cursor::Icon(match self.resize_zone() {
                        Some(D::North | D::South) => C::NsResize,
                        Some(D::East | D::West) => C::EwResize,
                        Some(D::NorthWest | D::SouthEast) => C::NwseResize,
                        Some(D::NorthEast | D::SouthWest) => C::NeswResize,
                        None => C::Default,
                    }));
                }
                if self.waiting.is_some() {
                    let over = self.landing_hit();
                    if over != self.waiting.as_ref().and_then(|wt| wt.hover) {
                        if let Some(wt) = self.waiting.as_mut() {
                            wt.hover = over;
                        }
                        if let Some(w) = &self.window {
                            w.set_cursor(Cursor::Icon(if over.is_some() {
                                CursorIcon::Pointer
                            } else {
                                CursorIcon::Default
                            }));
                        }
                        self.draw_connect();
                    }
                }
                if self.touching
                    && let Some((_, Some((x, y)))) = self.locate()
                {
                    if self.debug {
                        eprintln!("move -> device ({x}, {y})");
                    }
                    let _ = self.control.touch(Touch::Move, x, y, self.device.0, self.device.1);
                    self.show_touch(Touch::Move, x, y);
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => {
                if self.touching {
                    self.touching = false;
                    let _ = self.control.touch(Touch::Up, 0, 0, self.device.0, self.device.1);
                    self.show_touch(Touch::Up, 0, 0);
                }
                self.show_menu(Anchor::Point(self.cursor.0 as f32, self.cursor.1 as f32));
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. }
                if self.resizing.is_some() =>
            {
                self.resizing = None;
                self.resize_local = None;
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. }
                if self.resize_zone().is_some() && self.toolbar_button().is_none() =>
            {
                if let Some(d) = self.resize_zone() {
                    self.begin_resize(d);
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. }
                if self.banner_at().is_some() =>
            {
                if self.banner_at().is_some_and(|(x, _)| x >= self.banner_close_x as f32) {
                    self.dismiss_banner();
                } else {
                    self.act_on_update();
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. }
                if self.toast_hit() =>
            {
                let on_edit = self.toast.as_ref().and_then(|t| t.edit_at).is_some_and(|at| {
                    let hit = self
                        .renderer
                        .as_ref()
                        .and_then(|r| r.overlay_point(self.cursor.0 as f32, self.cursor.1 as f32));
                    match (hit, &self.overlay_layout) {
                        (Some((x, y)), Some((laid, dot, s))) => overlay::char_at(laid, *dot, *s, x, y) >= at,
                        _ => false,
                    }
                });
                if let Some(t) = self.toast.take() {
                    if let Some(path) = t.path {
                        if on_edit {
                            self.edit_capture(&path);
                        } else {
                            capture::reveal(&path);
                        }
                    } else if let Some(url) = t.url {
                        crate::tools::open_url(&url);
                    }
                }
                self.refresh_overlay();
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. }
                if self.mods.alt_key() && self.mirror.is_some() && self.waiting.is_none() =>
            {
                let t = self.renderer.as_ref().map(|r| r.tilt()).unwrap_or_default();
                self.tilt_drag = Some((self.cursor, t));
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. }
                if self.tilt_drag.is_some() =>
            {
                self.tilt_drag = None;
                if let Some(r) = &self.renderer {
                    settings::save("tilt", &r.tilt().to_spec());
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. }
                if self.toolbar_button().is_some() =>
            {
                if let Some(b) = self.toolbar_button() {
                    self.on_button(el, b);
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. }
                if self.waiting.is_some() =>
            {
                if let Some(i) = self.landing_hit() {
                    let action = self.waiting.as_ref().map(|wt| wt.buttons[i].action.clone());
                    if let Some(a) = action {
                        self.on_action(a);
                    }
                } else if let Some((p, _)) = self.locate()
                    && self.on_bezel(p)
                    && let Some(w) = &self.window
                {
                    let _ = w.drag_window();
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let Some((p, dev)) = self.locate() else { return };
                if self.debug {
                    eprintln!("click {state:?} at {p:?} -> device {dev:?} (device size {:?})", self.device);
                }
                match (state, dev) {
                    (ElementState::Pressed, Some((x, y))) => {
                        self.touching = true;
                        let _ = self.control.touch(Touch::Down, x, y, self.device.0, self.device.1);
                        self.show_touch(Touch::Down, x, y);
                    }
                    (ElementState::Pressed, None) => {
                        if self.on_bezel(p)
                            && let Some(w) = &self.window
                        {
                            let _ = w.drag_window();
                        }
                    }
                    (ElementState::Released, _) if self.touching => {
                        self.touching = false;
                        // release at the last known position inside the screen
                        let (x, y) = dev.unwrap_or((0, 0));
                        let _ = self.control.touch(Touch::Up, x, y, self.device.0, self.device.1);
                        self.show_touch(Touch::Up, x, y);
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x, y),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32 / 40.0, p.y as f32 / 40.0),
                };
                if dx == 0.0 && dy == 0.0 {
                    // trackpad phase events carry no movement
                } else if self.mods.alt_key() && self.mirror.is_some() {
                    // Alt + scroll rolls the phone in its plane
                    let t = self.renderer.as_ref().map(|r| r.tilt()).unwrap_or_default();
                    let step = self.snap_step().max(1);
                    let by = if self.snap_step() > 0 { dy.signum() as i32 * step } else { dy.round() as i32 };
                    let next = t.nudged(0, 0, by);
                    self.set_tilt(if step > 1 { next.snapped(step) } else { next }, true);
                } else if self.mods.super_key() || self.mods.control_key() {
                    // Cmd/Ctrl + scroll resizes the window
                    self.zoom(1.0 + (dy as f64 * 0.04));
                } else if let Some((_, Some((x, y)))) = self.locate() {
                    if self.debug {
                        eprintln!("scroll ({dx}, {dy}) at device ({x}, {y})");
                    }
                    let _ = self.control.scroll(x, y, self.device.0, self.device.1, dx, dy);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if self.debug {
                    eprintln!("key {:?} text {:?}", event.logical_key, event.text);
                }
                if self.on_field_key(&event) {
                    return;
                }
                let code = match &event.logical_key {
                    Key::Named(NamedKey::Escape) => Some(keycode::BACK),
                    Key::Named(NamedKey::Home) => Some(keycode::HOME),
                    Key::Named(NamedKey::End) => Some(keycode::APP_SWITCH),
                    Key::Named(NamedKey::Enter) => Some(keycode::ENTER),
                    Key::Named(NamedKey::Backspace) => Some(keycode::DEL),
                    Key::Named(NamedKey::Tab) => Some(keycode::TAB),
                    Key::Named(NamedKey::ArrowUp) => Some(keycode::DPAD_UP),
                    Key::Named(NamedKey::ArrowDown) => Some(keycode::DPAD_DOWN),
                    Key::Named(NamedKey::ArrowLeft) => Some(keycode::DPAD_LEFT),
                    Key::Named(NamedKey::ArrowRight) => Some(keycode::DPAD_RIGHT),
                    _ => None,
                };
                let bound = crate::shortcuts::Combo::from_event(&event, self.mods)
                    .and_then(|combo| crate::shortcuts::lookup(&combo));
                if let Some(id) = bound {
                    self.on_menu(el, id);
                } else if let Some(c) = code {
                    let _ = self.control.key(c);
                } else if !self.mods.super_key()
                    && !self.mods.control_key()
                    && let Some(t) = &event.text
                {
                    let _ = self.control.text(t);
                }
            }
            _ => {}
        }
    }
}

/// The app icon for the title bar and taskbar (macOS takes it from the bundle instead).
fn window_icon() -> Option<winit::window::Icon> {
    static ICON: &[u8] = include_bytes!("../packaging/icon/handset-icon-512.png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(ICON)).read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buf.truncate(info.buffer_size());
    winit::window::Icon::from_rgba(buf, info.width, info.height).ok()
}

/// The desktop area not covered by the taskbar, as (x, y, width, height) in pixels.
#[cfg(windows)]
fn work_area() -> Option<(i32, i32, u32, u32)> {
    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut Rect, flags: u32) -> i32;
    }
    let mut r = Rect::default();
    // SAFETY: SPI_GETWORKAREA fills a RECT
    let ok = unsafe { SystemParametersInfoW(0x30, 0, &mut r, 0) };
    (ok != 0).then(|| (r.left, r.top, (r.right - r.left) as u32, (r.bottom - r.top) as u32))
}

#[cfg(not(windows))]
fn work_area() -> Option<(i32, i32, u32, u32)> {
    None
}
