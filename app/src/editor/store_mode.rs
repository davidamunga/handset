//! The editor's store mode (`handset --store`): a set of screenshots for the App Store and Google Play,
//! shown side by side as the store will show them, each with its caption, all on one look. The set is
//! saved to its file on every change; [`crate::store`] draws the pictures.

use super::{Editor, Source, TOP, card, chip, section_title, segmented, semibold, tab_of, theme};
use crate::frame::{self, Bezel};
use crate::restyle;
use crate::restyle::Control;
use crate::store::{self, Caption, Check, Exported, Issue, Level, Phone, Placement, Set, Shot, TARGETS};
use crate::style::{Img, Style, downscale};
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// Previews are drawn this many pixels tall, whatever the target.
const PREVIEW_H: u32 = 760;
/// Screens are shrunk to this height before they are framed for a preview.
const SOURCE_H: u32 = 1000;

pub fn run_store(files: Vec<PathBuf>, style: Style, frame: Option<String>) -> Result<(), String> {
    let (file, set) = open(files, style, frame)?;
    let first = set.shots.first().ok_or("This set has no screenshots yet.")?.path.clone();
    let source = Source::load(&first)?;
    // the live window captures into the set last opened here
    crate::settings::save("store-set", &file.to_string_lossy());
    let state = StoreState::new(file, set);
    eframe::run_native(
        "Handset Store",
        super::options("Handset Store"),
        Box::new(move |cc| {
            #[cfg(target_os = "macos")]
            crate::dock::set_image(super::ICON);
            let mut ed = Editor::new(&cc.egui_ctx, first, source, state.set.style.clone());
            ed.name = state.title();
            ed.store = Some(state);
            Ok(Box::new(ed))
        }),
    )
    .map_err(|e| e.to_string())
}

/// A set file to open, or pictures to start a new set with (saved beside the first one).
fn open(files: Vec<PathBuf>, style: Style, frame: Option<String>) -> Result<(PathBuf, Set), String> {
    if let [one] = files.as_slice()
        && one.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        return Ok((absolute(one), store::load(one)?));
    }
    let files: Vec<PathBuf> = files.iter().map(|f| absolute(f)).collect();
    check_pictures(&files)?;
    let first = files.first().ok_or("Choose at least one screenshot.")?;
    let file = store::new_file_for(first);
    let shots = files.iter().map(|p| Shot { path: p.clone(), caption: Caption::default() }).collect();
    let set = Set { shots, style, frame, ..Set::default() };
    store::save(&file, &set)?;
    Ok((file, set))
}

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn check_pictures(files: &[PathBuf]) -> Result<(), String> {
    match files.iter().find(|f| restyle::is_video(f)) {
        Some(f) => Err(format!("{} is a recording. Store sets take screenshots only.", file_name(f))),
        None => Ok(()),
    }
}

/// Short names for the preview switch.
fn short(t: &store::Target) -> &'static str {
    match t.id {
        "iphone-6.9" => "iPhone 6.9",
        "iphone-6.5" => "iPhone 6.5",
        "ipad-13" => "iPad",
        _ => "Play",
    }
}

pub(super) struct StoreState {
    file: PathBuf,
    pub(super) set: Set,
    /// The set as last written to its file.
    saved: Set,
    /// Each picture shrunk for previews with how much it was shrunk (full height over preview height), or why
    /// it could not be read.
    screens: HashMap<PathBuf, Result<(Img, f32), String>>,
    /// Each picture framed and turned, for the look in `phones_for`.
    phones: HashMap<PathBuf, Phone>,
    phones_for: Option<(String, u32, bool, Option<String>)>,
    bezel: Option<Bezel>,
    /// The frame `bezel` was loaded for (or tried and failed).
    bezel_for: Option<Option<String>>,
    selected: usize,
    preview: &'static str,
    textures: Vec<Option<egui::TextureHandle>>,
    /// What the textures show, so they are redrawn only when it changes.
    drawn: Option<(Set, &'static str, Option<PathBuf>)>,
    history: Vec<Set>,
    snapshot: Set,
    last_push: Instant,
    error: Option<String>,
    /// What the previewed store would reject or show poorly, worked out with the previews.
    issues: Vec<Issue>,
    export: Option<Running>,
    exported: Option<Result<Exported, String>>,
    /// The shot last brought into view in the strip, so it scrolls only when the selection moves.
    revealed: Option<usize>,
    /// When the set file was last written, by this window or another, and when that was last looked at.
    modified: Option<std::time::SystemTime>,
    looked: Instant,
}

/// An export on its own thread: its answer, and how to follow or stop it.
type Running = (Receiver<Result<Exported, String>>, Arc<Control>);

impl StoreState {
    fn new(file: PathBuf, set: Set) -> Self {
        let preview = set.targets.iter().find_map(|id| store::target(id)).map_or(TARGETS[0].id, |t| t.id);
        let written = modified(&file);
        Self {
            file,
            saved: set.clone(),
            snapshot: set.clone(),
            set,
            screens: HashMap::new(),
            phones: HashMap::new(),
            phones_for: None,
            bezel: None,
            bezel_for: None,
            selected: 0,
            preview,
            textures: Vec::new(),
            drawn: None,
            history: Vec::new(),
            last_push: Instant::now(),
            error: None,
            issues: Vec::new(),
            export: None,
            exported: None,
            revealed: None,
            modified: written,
            looked: Instant::now(),
        }
    }

    fn title(&self) -> String {
        let n = self.set.shots.len();
        format!("{} \u{b7} {n} screenshot{}", file_name(&self.file), if n == 1 { "" } else { "s" })
    }

    fn screen(&mut self, path: &Path) -> Result<&(Img, f32), String> {
        self.screens
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                let img = restyle::read_png(path)?;
                if img.h <= SOURCE_H {
                    return Ok((img, 1.0));
                }
                let w = ((img.w as f32 * SOURCE_H as f32 / img.h as f32).round() as u32).max(1);
                Ok((downscale(&img, (w, SOURCE_H)), img.h as f32 / SOURCE_H as f32))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Frame and turn every picture that is not already, for the current look.
    fn refresh_phones(&mut self) {
        if self.bezel_for.as_ref() != Some(&self.set.frame) {
            self.bezel = match &self.set.frame {
                Some(name) => frame::load(name).map_err(|e| self.error = Some(e)).ok(),
                None => None,
            };
            self.bezel_for = Some(self.set.frame.clone());
            self.phones.clear();
        }
        let s = &self.set;
        let key = (s.style.tilt.to_spec(), s.style.radius, s.bleed, s.frame.clone());
        if self.phones_for.as_ref() != Some(&key) {
            self.phones.clear();
            self.phones_for = Some(key);
        }
        let paths: Vec<PathBuf> = self.set.shots.iter().map(|s| s.path.clone()).collect();
        for path in paths {
            if self.phones.contains_key(&path) {
                continue;
            }
            let Ok((screen, _)) = self.screen(&path).cloned() else { continue };
            let phone = store::prepare(&screen, self.bezel.as_ref(), &self.set);
            self.phones.insert(path, phone);
        }
    }
}

impl Editor {
    /// Redraw the previews if the set, the previewed store or the background picture changed.
    pub(super) fn render_store(&mut self, ctx: &egui::Context) {
        let image = self.image.as_ref();
        let Some(st) = self.store.as_mut() else { return };
        st.set.style = self.style.clone();
        // the previewed store is one being exported, when there is one
        if !st.set.targets.iter().any(|id| id == st.preview)
            && let Some(t) = st.set.targets.first().and_then(|id| store::target(id))
        {
            st.preview = t.id;
        }
        let key = (st.set.clone(), st.preview, image.map(|(p, _)| p.clone()));
        if st.drawn.as_ref() == Some(&key) {
            return;
        }
        st.refresh_phones();
        let Some(full) = store::target(st.preview) else { return };
        let t = store::preview_of(full, PREVIEW_H);
        let sizes: Vec<(u32, u32)> =
            st.set.shots.iter().filter_map(|s| st.phones.get(&s.path)).map(|p| (p.img.w, p.img.h)).collect();
        let h = store::phone_height(&sizes, &t, &st.set);
        // the full-size phone height, from each picture's full size, for how much the export enlarges it
        let shrunk = |p: &Path| st.screens.get(p).and_then(|s| s.as_ref().ok()).map_or(1.0, |s| s.1);
        let full_sizes: Vec<(u32, u32)> = st
            .set
            .shots
            .iter()
            .filter_map(|s| st.phones.get(&s.path).map(|p| (p, shrunk(&s.path))))
            .map(|(p, k)| ((p.img.w as f32 * k) as u32, (p.img.h as f32 * k) as u32))
            .collect();
        let full_h = store::phone_height(&full_sizes, full, &st.set);
        let android = store::android_frame(&st.set);
        let (mut checks, mut missing) = (Vec::new(), Vec::new());
        let n = st.set.shots.len();
        st.textures.resize_with(n, || None);
        for (i, shot) in st.set.shots.iter().enumerate() {
            let Some(phone) = st.phones.get(&shot.path) else {
                st.textures[i] = None;
                missing.push(i);
                // a stand-in with nothing wrong, so later shots keep their numbers and the set-wide checks
                // (counts, the frame) still run; the missing file has its own error below
                checks.push(Check {
                    size: full.size,
                    opaque: true,
                    upscale: 1.0,
                    title_lines: 0,
                    subtitle_lines: 0,
                    contrast: f32::INFINITY,
                    own_frame: false,
                    android,
                });
                continue;
            };
            let r = store::render(phone, &shot.caption, &st.set, (i, n), &t, h, image.map(|(_, img)| img));
            checks.push(Check {
                size: full.size,
                opaque: true,
                upscale: full_h as f32 / (phone.img.h as f32 * shrunk(&shot.path)),
                ..Check::of(&r, phone.own_frame, android)
            });
            let pic = egui::ColorImage::from_rgba_unmultiplied([r.img.w as usize, r.img.h as usize], &r.img.rgba);
            match &mut st.textures[i] {
                Some(tex) => tex.set(pic, egui::TextureOptions::LINEAR),
                slot => *slot = Some(ctx.load_texture(format!("shot-{i}"), pic, egui::TextureOptions::LINEAR)),
            }
        }
        let mut issues: Vec<Issue> = missing
            .iter()
            .map(|&i| Issue {
                level: Level::Error,
                shot: Some(i),
                text: format!("Shot {} can't be opened ({}).", i + 1, file_name(&st.set.shots[i].path)),
            })
            .collect();
        issues.extend(store::validate(full, &checks));
        // the other stores' counts, which the preview does not show
        let others: Vec<_> =
            st.set.targets.iter().filter_map(|id| store::target(id)).filter(|t| t.id != full.id).collect();
        for t in &others {
            issues.extend(store::count_issue(t, n));
        }
        // nor the App Store's frame warning while Play is previewed
        if full.store != store::Store::AppStore
            && store::android_frame(&st.set)
            && others.iter().any(|t| t.store == store::Store::AppStore)
        {
            let text = store::ANDROID_FRAME.to_string();
            issues.push(Issue { level: Level::Warning, shot: None, text });
        }
        st.issues = issues;
        st.drawn = Some(key);
    }

    /// After the panel: remember the set before a change (a burst of edits counting as one) and save it.
    pub(super) fn track_store_changes(&mut self) {
        let Some(st) = self.store.as_mut() else { return };
        st.set.style = self.style.clone();
        // another window may have added to the file: take that in before saving over it
        let about_to_save = st.set != st.saved;
        if about_to_save || st.looked.elapsed() >= Duration::from_secs(1) {
            st.looked = Instant::now();
            let now = modified(&st.file);
            if now != st.modified {
                st.modified = now;
                if let Ok(theirs) = store::load(&st.file) {
                    let merged = merge_outside(&st.set, &st.saved, theirs.clone());
                    let restyled = merged.style != st.set.style;
                    st.saved = theirs;
                    st.set = merged;
                    if restyled {
                        self.style = st.set.style.clone();
                        self.tab = tab_of(&self.style.background);
                        self.ensure_image();
                        self.style_dirty = true;
                    }
                }
            }
        }
        let Some(st) = self.store.as_mut() else { return };
        if st.set != st.snapshot {
            if st.last_push.elapsed() > Duration::from_millis(400) {
                st.history.push(st.snapshot.clone());
                st.history.truncate(200);
            }
            st.last_push = Instant::now();
            st.snapshot = st.set.clone();
        }
        if st.set != st.saved {
            match store::save(&st.file, &st.set) {
                Ok(()) => {
                    st.saved = st.set.clone();
                    st.modified = modified(&st.file);
                    st.error = None;
                }
                Err(e) => st.error = Some(e),
            }
        }
        self.name = st.title();
    }

    pub(super) fn undo_store(&mut self) {
        let Some(st) = self.store.as_mut() else { return };
        let Some(prev) = st.history.pop() else { return };
        st.set = prev.clone();
        st.snapshot = prev;
        st.selected = st.selected.min(st.set.shots.len().saturating_sub(1));
        self.style = st.set.style.clone();
        self.tab = tab_of(&self.style.background);
        self.ensure_image();
        self.style_dirty = true;
    }

    /// Add pictures to the end of the set; recordings are refused.
    pub(super) fn add_shots(&mut self, files: Vec<PathBuf>) {
        let Some(st) = self.store.as_mut() else { return };
        let files: Vec<PathBuf> = files.iter().map(|f| absolute(f)).collect();
        if let Err(e) = check_pictures(&files) {
            st.error = Some(e);
            return;
        }
        for path in files {
            st.set.shots.push(Shot { path, caption: Caption::default() });
        }
        st.selected = st.set.shots.len() - 1;
    }

    /// The cards above the look's own: the selected shot, where things go, and which stores.
    pub(super) fn store_cards(&mut self, ui: &mut egui::Ui) {
        self.shot_card(ui);
        self.placement_card(ui);
    }

    fn shot_card(&mut self, ui: &mut egui::Ui) {
        let Some(st) = self.store.as_mut() else { return };
        let n = st.set.shots.len();
        let i = st.selected.min(n.saturating_sub(1));
        let mut moved: Option<usize> = None;
        let mut remove = false;
        card(ui, |ui| {
            section_title(ui, &format!("SCREENSHOT {} OF {n}", i + 1));
            let name = st.set.shots.get(i).map(|s| file_name(&s.path)).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(name).size(11.5).color(theme::weak()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(n > 1, egui::Button::new("Remove")).clicked() {
                        remove = true;
                    }
                    if ui.add_enabled(i + 1 < n, egui::Button::new("\u{2192}")).on_hover_text("Move right").clicked() {
                        moved = Some(i + 1);
                    }
                    if ui.add_enabled(i > 0, egui::Button::new("\u{2190}")).on_hover_text("Move left").clicked() {
                        moved = Some(i - 1);
                    }
                });
            });
            let Some(shot) = st.set.shots.get_mut(i) else { return };
            if let Some(Err(e)) = st.screens.get(&shot.path) {
                ui.colored_label(theme::error(), e);
            }
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Title").color(theme::weak()));
            ui.add(
                egui::TextEdit::singleline(&mut shot.caption.title)
                    .hint_text("Pay in seconds")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Subtitle").color(theme::weak()));
            ui.add(
                egui::TextEdit::singleline(&mut shot.caption.subtitle)
                    .hint_text("Send money with one tap")
                    .desired_width(f32::INFINITY),
            );
        });
        if let Some(to) = moved {
            st.set.shots.swap(i, to);
            st.selected = to;
        }
        if remove && n > 1 {
            st.set.shots.remove(i);
            st.selected = i.min(n - 2);
        }
    }

    fn placement_card(&mut self, ui: &mut egui::Ui) {
        let Some(st) = self.store.as_mut() else { return };
        card(ui, |ui| {
            section_title(ui, "CAPTION AND PHONE");
            let at = if st.set.placement == Placement::Top { 0 } else { 1 };
            match segmented(ui, "placement", &["Caption above", "Caption below"], Some(at)) {
                Some(0) => st.set.placement = Placement::Top,
                Some(1) => st.set.placement = Placement::Bottom,
                _ => {}
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let w = ((ui.available_width() - 6.0) / 2.0).floor();
                if chip(ui, "Run off the edge", egui::vec2(w, 30.0), st.set.bleed, theme::bg()) {
                    st.set.bleed = !st.set.bleed;
                }
                if chip(ui, "One background", egui::vec2(w, 30.0), st.set.panorama, theme::bg()) {
                    st.set.panorama = !st.set.panorama;
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Frame").color(theme::weak()));
                let shown = st.set.frame.clone().unwrap_or_else(|| "None".into());
                egui::ComboBox::from_id_salt("store-frame")
                    .selected_text(shown)
                    .width(ui.available_width() - 8.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut st.set.frame, None, "None");
                        for name in frame::builtin_names() {
                            ui.selectable_value(&mut st.set.frame, Some(name.to_string()), name);
                        }
                    });
            });
        });
    }

    /// What the previewed store would say, the export, and where the set is saved.
    pub(super) fn store_status(&mut self, ui: &mut egui::Ui) {
        let Some(st) = self.store.as_mut() else { return };
        if let Some((rx, _)) = &st.export {
            match rx.try_recv() {
                // a cancelled export is not an error worth showing
                Ok(result) => {
                    st.exported = result.map_or_else(|e| (e != "Cancelled").then_some(Err(e)), |x| Some(Ok(x)));
                    st.export = None;
                }
                Err(_) => ui.ctx().request_repaint_after(Duration::from_millis(100)),
            }
        }
        if let Some(e) = &st.error {
            ui.colored_label(theme::error(), e);
        }
        export_for(ui, &mut st.set.targets);
        ui.add_space(6.0);
        let shown = 4;
        let preview = store::target(st.preview).map_or("", |t| short(t));
        if st.issues.is_empty() {
            ui.label(egui::RichText::new(format!("Ready for {preview}.")).size(11.5).color(theme::weak()));
        }
        for issue in st.issues.iter().take(shown) {
            let colour = if issue.level == Level::Error { theme::error() } else { theme::weak() };
            let text = egui::RichText::new(&issue.text).size(11.5).color(colour);
            match issue.shot {
                // a shot's issue is a link to that shot
                Some(i) => {
                    let resp = ui.add(egui::Label::new(text.underline()).wrap().sense(egui::Sense::click()));
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        st.selected = i;
                    }
                }
                None => {
                    ui.add(egui::Label::new(text).wrap());
                }
            }
        }
        if st.issues.len() > shown {
            let more = format!("and {} more", st.issues.len() - shown);
            ui.label(egui::RichText::new(more).size(11.5).color(theme::weak()));
        }
        ui.add_space(6.0);

        let files = st.set.shots.len() * st.set.targets.len();
        let busy = st.export.is_some();
        let label = if busy { "Exporting..." } else { "Export" };
        let button =
            egui::Button::new(egui::RichText::new(label).size(14.5).family(semibold()).color(theme::on_accent()))
                .fill(theme::accent())
                .corner_radius(11)
                .min_size(egui::vec2(ui.available_width(), 40.0));
        let hint = if files == 0 {
            "Choose a store to export for".to_string()
        } else {
            format!("{files} pictures, into the folder {}", file_name(&store::export_dir(&st.file)))
        };
        ui.label(egui::RichText::new(hint).size(11.5).color(theme::weak()));
        if ui.add_enabled(!busy && files > 0, button).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            let (tx, rx) = channel();
            let control = Arc::new(Control::default());
            let (set, dir, job, ctx) = (st.set.clone(), store::export_dir(&st.file), control.clone(), ui.ctx().clone());
            std::thread::spawn(move || {
                let _ = tx.send(store::export(&set, &dir, &job));
                ctx.request_repaint();
            });
            st.export = Some((rx, control));
            st.exported = None;
        }
        if let Some((_, control)) = &st.export {
            ui.horizontal(|ui| {
                let p = control.progress.load(Ordering::Relaxed) as f32 / 1000.0;
                ui.add(egui::ProgressBar::new(p).desired_width(ui.available_width() - 64.0).fill(theme::accent()));
                if ui.link("Cancel").clicked() {
                    control.cancel.store(true, Ordering::Relaxed);
                }
            });
        }
        match &st.exported {
            Some(Ok(x)) => {
                egui::Frame::new()
                    .fill(theme::accent_dim())
                    .corner_radius(10)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(egui::RichText::new("Exported").family(semibold()).color(theme::accent()));
                        ui.label(egui::RichText::new(format!("{} pictures", x.files.len())).size(12.0));
                        for (t, issue) in x.issues.iter().filter(|(_, i)| i.level == Level::Error).take(3) {
                            let text = format!("{}: {}", short(t), issue.text);
                            ui.add(egui::Label::new(egui::RichText::new(text).size(11.5).color(theme::error())).wrap());
                        }
                        if ui.link("Show in folder").clicked() {
                            crate::capture::reveal(&x.dir);
                        }
                    });
            }
            Some(Err(e)) => {
                ui.colored_label(theme::error(), e);
            }
            None => {}
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let saved = format!("Saved as you go to {}", file_name(&st.file));
            ui.label(egui::RichText::new(saved).size(11.5).color(theme::weak()));
            if ui.link("Show").clicked() {
                crate::capture::reveal(&st.file);
            }
        });
    }

    /// The middle of the window: which store to preview, the selected shot large, and the whole set below.
    pub(super) fn store_central(&mut self, ui: &mut egui::Ui) {
        let Some(st) = self.store.as_mut() else { return };
        let area = ui.max_rect();
        let margin = 28.0;
        let film_h = (area.height() * 0.22).clamp(130.0, 200.0);
        let mut top = area.min.y + TOP;

        // only the stores being exported; with none chosen, say where to choose
        let chosen: Vec<&'static store::Target> = st.set.targets.iter().filter_map(|id| store::target(id)).collect();
        let switch = egui::Rect::from_center_size(
            egui::pos2(area.center().x, top + 17.0),
            egui::vec2((chosen.len().max(1) as f32 * 110.0).min(area.width() - 2.0 * margin), 34.0),
        );
        if chosen.is_empty() {
            ui.painter().text(
                switch.center(),
                egui::Align2::CENTER_CENTER,
                "Choose a store under Export for",
                egui::FontId::new(12.0, egui::FontFamily::Proportional),
                theme::weak(),
            );
        } else {
            let labels: Vec<&str> = chosen.iter().map(|t| short(t)).collect();
            let at = chosen.iter().position(|t| t.id == st.preview);
            let picked = ui.scope_builder(egui::UiBuilder::new().max_rect(switch), |ui| {
                segmented(ui, "preview-target", &labels, at)
            });
            if let Some(i) = picked.inner {
                st.preview = chosen[i].id;
            }
        }
        top += 34.0 + 14.0;

        // the selected shot as large as fits, so captions can be read
        let big = egui::Rect::from_min_max(
            egui::pos2(area.min.x + margin, top),
            egui::pos2(area.max.x - margin, area.max.y - film_h - 16.0),
        );
        let i = st.selected.min(st.set.shots.len().saturating_sub(1));
        if let Some(tex) = st.textures.get(i).and_then(Option::as_ref) {
            let size = tex.size_vec2();
            let scale = (big.width() / size.x).min(big.height() / size.y).min(1.0);
            let rect = egui::Rect::from_center_size(big.center(), size * scale);
            egui::Image::new((tex.id(), rect.size())).corner_radius(10.0).paint_at(ui, rect);
            ui.painter().rect_stroke(rect, 10.0, egui::Stroke::new(1.0, theme::line()), egui::StrokeKind::Outside);
        } else if !st.set.shots.is_empty() {
            let name = file_name(&st.set.shots[i].path);
            ui.painter().text(
                big.center(),
                egui::Align2::CENTER_CENTER,
                format!("Can't open {name}"),
                egui::FontId::new(13.0, egui::FontFamily::Proportional),
                theme::error(),
            );
        }

        let film = egui::Rect::from_min_max(egui::pos2(area.min.x, area.max.y - film_h), area.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(film), |ui| self.strip(ui));
    }

    /// The set side by side at the previewed store's shape, with a tile to add more.
    fn strip(&mut self, ui: &mut egui::Ui) {
        let Some(st) = self.store.as_mut() else { return };
        let Some(t) = store::target(st.preview) else { return };
        let area = ui.max_rect();
        let aspect = t.size.0 as f32 / t.size.1 as f32;
        let n = st.set.shots.len();
        let (gap, margin, label_h) = (12.0, 28.0, 20.0);
        // room for the label and the scroll bar under the tiles
        let avail = egui::vec2(area.width() - 2.0 * margin, area.height() - label_h - 16.0);
        let (tile, add_w, fits) = strip_layout(avail, aspect, n, gap);
        let total = n as f32 * (tile.x + gap) + add_w;
        let mut add = false;
        let worst = shot_levels(&st.issues, n);
        let bar = if fits {
            egui::scroll_area::ScrollBarVisibility::AlwaysHidden
        } else {
            egui::scroll_area::ScrollBarVisibility::AlwaysVisible
        };
        // when the selection moves, scroll just enough to show it; the last shot brings the add tile with it.
        // Set as the strip's own offset: scroll_to_rect would also scroll the side panel.
        let lead = margin + ((avail.x - total) / 2.0).max(0.0);
        let id_salt = "store-strip";
        let offset = egui::scroll_area::State::load(ui.ctx(), ui.make_persistent_id(id_salt))
            .map_or(0.0, |s| s.clamped_offset().x);
        let mut scroll = egui::ScrollArea::horizontal().id_salt(id_salt);
        if st.revealed != Some(st.selected)
            && let Some(x) = reveal_offset(st.selected, n, lead, tile.x, gap, total, margin, area.width(), offset)
        {
            scroll = scroll.horizontal_scroll_offset(x);
        }
        st.revealed = Some(st.selected);
        // egui's floating bars are invisible until hovered; this one must say there is more
        ui.style_mut().spacing.scroll = egui::style::ScrollStyle {
            dormant_handle_opacity: 0.6,
            dormant_background_opacity: 0.3,
            ..egui::style::ScrollStyle::solid()
        };
        scroll.scroll_bar_visibility(bar).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(lead);
                ui.spacing_mut().item_spacing.x = gap;
                for (i, worst) in worst.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(tile + egui::vec2(0.0, label_h), egui::Sense::click());
                    let pic = egui::Rect::from_min_size(rect.min, tile);
                    match st.textures.get(i).and_then(Option::as_ref) {
                        Some(tex) => {
                            egui::Image::new((tex.id(), tile)).corner_radius(8.0).paint_at(ui, pic);
                        }
                        None => {
                            ui.painter().rect_filled(pic, 8.0, theme::card());
                            // the file's name is in the tooltip; the tile is too narrow for it
                            let font = egui::FontId::new(11.0, egui::FontFamily::Proportional);
                            ui.painter().text(
                                pic.center(),
                                egui::Align2::CENTER_CENTER,
                                "Can't\nopen",
                                font,
                                theme::error(),
                            );
                        }
                    }
                    let on = i == st.selected;
                    let stroke = if on {
                        egui::Stroke::new(2.0, theme::accent())
                    } else {
                        egui::Stroke::new(1.0, theme::line())
                    };
                    ui.painter().rect_stroke(pic, 8.0, stroke, egui::StrokeKind::Outside);
                    if let Some(level) = *worst {
                        let colour = if level == Level::Error { theme::error() } else { theme::warning() };
                        let at = egui::pos2(pic.max.x - 9.0, pic.min.y + 9.0);
                        ui.painter().circle(at, 5.0, colour, egui::Stroke::new(1.5, theme::bg()));
                    }
                    ui.painter().text(
                        egui::pos2(pic.center().x, pic.max.y + label_h / 2.0 + 2.0),
                        egui::Align2::CENTER_CENTER,
                        (i + 1).to_string(),
                        egui::FontId::new(12.0, egui::FontFamily::Proportional),
                        if on { theme::accent() } else { theme::weak() },
                    );
                    let tip =
                        st.issues.iter().filter(|x| x.shot == Some(i)).map(|x| x.text.as_str()).collect::<Vec<_>>();
                    let resp = if tip.is_empty() { resp } else { resp.on_hover_text(tip.join("\n")) };
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        st.selected = i;
                        // clicked, so already in view
                        st.revealed = Some(i);
                    }
                }
                let add_size = egui::vec2(add_w, tile.y);
                let (rect, resp) = ui.allocate_exact_size(add_size + egui::vec2(0.0, label_h), egui::Sense::click());
                let pic = egui::Rect::from_min_size(rect.min, add_size);
                let hover = resp.hovered();
                ui.painter().rect_filled(pic, 8.0, if hover { theme::card_hi() } else { theme::card() });
                let painter = ui.painter();
                let font = |size| egui::FontId::new(size, egui::FontFamily::Proportional);
                painter.text(
                    pic.center() - egui::vec2(0.0, 14.0),
                    egui::Align2::CENTER_CENTER,
                    "+",
                    font(if tile.y < 160.0 { 22.0 } else { 28.0 }),
                    theme::weak(),
                );
                painter.text(
                    pic.center() + egui::vec2(0.0, 16.0),
                    egui::Align2::CENTER_CENTER,
                    if add_w < 110.0 { "Add" } else { "Add screenshots" },
                    font(12.0),
                    theme::weak(),
                );
                add = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            });
        });
        if add && let Some(files) = rfd::FileDialog::new().add_filter("Screenshots", &["png"]).pick_files() {
            self.add_shots(files);
        }
    }
}

/// The stores to export for, as four toggles always in view above the Export button.
fn export_for(ui: &mut egui::Ui, targets: &mut Vec<String>) {
    ui.label(egui::RichText::new("EXPORT FOR").size(11.0).family(semibold()).color(theme::weak()));
    let w = (ui.available_width() - 6.0) / 2.0;
    for row in TARGETS.chunks(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for t in row {
                let on = targets.iter().any(|id| id == t.id);
                let label = format!("{}{}", if on { "\u{2713} " } else { "" }, short(t));
                let (clicked, resp) = chip_with_response(ui, &label, egui::vec2(w, 28.0), on);
                resp.on_hover_text(format!("{} {}, {} \u{d7} {} px", t.store.name(), t.label, t.size.0, t.size.1));
                if clicked {
                    if on {
                        targets.retain(|id| id != t.id);
                    } else {
                        targets.push(t.id.to_string());
                        // keep the stores' order, whatever order they were ticked in
                        targets.sort_by_key(|id| TARGETS.iter().position(|x| x.id == id));
                    }
                }
            }
        });
    }
}

/// `chip`, also handing back the response for a tooltip.
fn chip_with_response(ui: &mut egui::Ui, label: &str, size: egui::Vec2, on: bool) -> (bool, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if on {
        theme::accent_dim()
    } else if resp.hovered() {
        theme::card_hi()
    } else {
        theme::bg()
    };
    ui.painter().rect_filled(rect, 9.0, fill);
    let color = if on { theme::accent() } else { theme::weak() };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::new(11.5, semibold()), color);
    (resp.clicked(), resp)
}

fn modified(file: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}

/// The set after another window changed its file. With no changes of our own, theirs is taken whole;
/// otherwise ours is kept and only shots that are new to both (not ones we removed) are added at the end.
fn merge_outside(mine: &Set, saved: &Set, theirs: Set) -> Set {
    if mine == saved {
        return theirs;
    }
    let mut out = mine.clone();
    let known = |p: &Path| mine.shots.iter().chain(&saved.shots).any(|s| s.path == p);
    out.shots.extend(theirs.shots.into_iter().filter(|s| !known(&s.path)));
    out
}

/// The worst issue each shot has, for the dots on the strip.
fn shot_levels(issues: &[Issue], n: usize) -> Vec<Option<Level>> {
    let mut worst = vec![None; n];
    for issue in issues {
        if let Some(slot) = issue.shot.and_then(|i| worst.get_mut(i)) {
            *slot = match (*slot, issue.level) {
                (Some(Level::Error), _) | (_, Level::Error) => Some(Level::Error),
                _ => Some(Level::Warning),
            };
        }
    }
    worst
}

/// The size of a shot's tile, the add tile's width, and whether everything fits in `avail` without
/// scrolling. Tiles shrink to fit down to a height still worth reading; past that the strip scrolls.
fn strip_layout(avail: egui::Vec2, aspect: f32, n: usize, gap: f32) -> (egui::Vec2, f32, bool) {
    const MIN_H: f32 = 220.0;
    // the add tile is narrower than a shot: it only holds a "+"
    const ADD: f32 = 0.6;
    let fit_w = (avail.x - n as f32 * gap) / (n as f32 + ADD);
    let h = avail.y.min(fit_w / aspect).max(MIN_H.min(avail.y)).max(80.0).round();
    let tile = egui::vec2((h * aspect).round(), h);
    let add_w = (tile.x * ADD).round();
    let fits = n as f32 * (tile.x + gap) + add_w <= avail.x + 0.5;
    (tile, add_w, fits)
}

/// The strip's new offset to show shot `i` (the last one with the add tile after it), or None when it is
/// in view already. `lead` is the space before the first tile, `total` the tiles' width with the add tile.
#[allow(clippy::too_many_arguments)]
fn reveal_offset(
    i: usize,
    n: usize,
    lead: f32,
    tile_w: f32,
    gap: f32,
    total: f32,
    margin: f32,
    view: f32,
    offset: f32,
) -> Option<f32> {
    if n == 0 {
        return None;
    }
    let i = i.min(n - 1);
    let a = lead + i as f32 * (tile_w + gap);
    let b = if i + 1 == n { lead + total } else { a + tile_w };
    if a - margin < offset {
        Some((a - margin).max(0.0))
    } else if b + margin > offset + view {
        Some(b + margin - view)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_fits_a_few_shots_and_scrolls_for_many() {
        let avail = egui::vec2(800.0, 600.0);
        let play = 1080.0 / 1920.0;
        for n in 1..=4 {
            let (tile, add_w, fits) = strip_layout(avail, play, n, 18.0);
            assert!(fits, "{n} shots should fit");
            assert!(n as f32 * (tile.x + 18.0) + add_w <= 800.5, "{n}");
        }
        let (tile, _, fits) = strip_layout(avail, play, 10, 18.0);
        assert!(!fits);
        assert_eq!(tile.y, 220.0);
    }

    #[test]
    fn shots_added_from_outside_join_without_losing_our_changes() {
        let shot = |p: &str| Shot { path: p.into(), caption: Caption::default() };
        let saved = Set { shots: vec![shot("/a.png"), shot("/b.png")], ..Set::default() };
        let theirs = Set { shots: vec![shot("/a.png"), shot("/b.png"), shot("/c.png")], ..Set::default() };
        // nothing of ours unsaved: theirs as it is
        assert_eq!(merge_outside(&saved, &saved, theirs.clone()), theirs);
        // we removed b and captioned a: both kept, and c added
        let mut mine = Set { shots: vec![shot("/a.png")], ..Set::default() };
        mine.shots[0].caption.title = "Mine".into();
        let merged = merge_outside(&mine, &saved, theirs);
        let paths: Vec<_> = merged.shots.iter().map(|s| s.path.to_string_lossy().into_owned()).collect();
        assert_eq!(paths, ["/a.png", "/c.png"]);
        assert_eq!(merged.shots[0].caption.title, "Mine");
    }

    #[test]
    fn a_shot_shows_its_worst_issue() {
        let issue = |level, shot| Issue { level, shot, text: String::new() };
        let issues = [
            issue(Level::Warning, Some(0)),
            issue(Level::Error, Some(0)),
            issue(Level::Warning, Some(2)),
            issue(Level::Error, None),
            issue(Level::Error, Some(9)),
        ];
        assert_eq!(shot_levels(&issues, 3), vec![Some(Level::Error), None, Some(Level::Warning)]);
    }

    #[test]
    fn selecting_the_last_shot_brings_the_add_tile_into_view() {
        // ten 100 px tiles with 10 px gaps, a 60 px add tile, in a 500 px wide view
        let (tile_w, gap, lead, margin, view) = (100.0, 10.0, 28.0, 28.0, 500.0);
        let total = 10.0 * (tile_w + gap) + 60.0;
        let x = reveal_offset(9, 10, lead, tile_w, gap, total, margin, view, 0.0).unwrap();
        assert!(lead + total + margin <= x + view + 0.5, "the add tile is past the right edge");
        // one in view stays put; one scrolled off to the left comes back
        assert_eq!(reveal_offset(1, 10, lead, tile_w, gap, total, margin, view, 0.0), None);
        assert_eq!(reveal_offset(0, 10, lead, tile_w, gap, total, margin, view, x), Some(0.0));
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("handset-store-ui-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn picture(path: &Path) {
        let img = Img { w: 54, h: 120, rgba: [30, 140, 220, 255].repeat(54 * 120) };
        restyle::write_png(path, &img).unwrap();
    }

    fn editor(d: &Path) -> Editor {
        let (a, b) = (d.join("a.png"), d.join("b.png"));
        picture(&a);
        picture(&b);
        let (file, set) = open(vec![a.clone(), b], Style::default(), Some("obsidian".into())).unwrap();
        let ctx = egui::Context::default();
        let mut ed = Editor::new(&ctx, a.clone(), Source::load(&a).unwrap(), set.style.clone());
        ed.store = Some(StoreState::new(file, set));
        ed
    }

    fn st(ed: &Editor) -> &StoreState {
        ed.store.as_ref().unwrap()
    }

    #[test]
    fn a_new_set_is_saved_beside_its_first_picture_and_recordings_are_refused() {
        let d = dir("new");
        let ed = editor(&d);
        assert_eq!(st(&ed).file, d.join(store::FILE_NAME));
        assert_eq!(store::load(&st(&ed).file).unwrap().shots.len(), 2);
        let err = open(vec![d.join("clip.mp4")], Style::default(), None).unwrap_err();
        assert!(err.contains("clip.mp4") && err.contains("screenshots only"), "{err}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn edits_are_saved_as_they_happen_and_undone_as_a_whole() {
        let d = dir("undo");
        let mut ed = editor(&d);
        ed.store.as_mut().unwrap().set.shots[0].caption.title = "Pay in seconds".into();
        ed.track_store_changes();
        assert_eq!(store::load(&st(&ed).file).unwrap().shots[0].caption.title, "Pay in seconds");

        // a later change, after a pause, is its own step
        ed.store.as_mut().unwrap().last_push = Instant::now() - Duration::from_secs(1);
        ed.style.shadow = 0;
        ed.store.as_mut().unwrap().set.shots.swap(0, 1);
        ed.track_store_changes();
        ed.undo_store();
        let s = &st(&ed).set;
        assert_eq!(s.shots[0].caption.title, "Pay in seconds", "the order is back");
        assert_ne!(ed.style.shadow, 0, "and the look with it");
        ed.track_store_changes();
        assert_eq!(store::load(&st(&ed).file).unwrap(), st(&ed).set);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn previews_are_drawn_for_every_shot_at_the_store_shape_and_only_when_something_changed() {
        let d = dir("render");
        let mut ed = editor(&d);
        let ctx = egui::Context::default();
        ed.render_store(&ctx);
        let tex = |ed: &Editor| st(ed).textures.iter().flatten().map(|t| t.size()).collect::<Vec<_>>();
        let t = store::preview_of(store::target("iphone-6.9").unwrap(), PREVIEW_H);
        assert_eq!(tex(&ed), vec![[t.size.0 as usize, t.size.1 as usize]; 2]);
        let drawn = st(&ed).drawn.clone();
        ed.render_store(&ctx);
        assert!(st(&ed).drawn == drawn);
        ed.store.as_mut().unwrap().preview = "play-phone";
        ed.render_store(&ctx);
        let p = store::preview_of(store::target("play-phone").unwrap(), PREVIEW_H);
        assert_eq!(tex(&ed)[0], [p.size.0 as usize, p.size.1 as usize]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_missing_picture_leaves_a_gap_not_a_failure() {
        let d = dir("missing");
        let mut ed = editor(&d);
        std::fs::remove_file(d.join("b.png")).unwrap();
        ed.store.as_mut().unwrap().screens.clear();
        ed.store.as_mut().unwrap().phones.clear();
        ed.render_store(&egui::Context::default());
        assert!(st(&ed).textures[0].is_some() && st(&ed).textures[1].is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
