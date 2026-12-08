//! Store screenshot sets: captures laid out at the exact sizes the App Store and Google Play ask for, each
//! with a caption, on one look. Pixels only: the editor draws these, and the export writes them.
//!
//! A shot goes through two steps. [`prepare`] puts the bare screen in a device frame and turns it by the
//! look's tilt, once per shot. [`render`] then lays the phone on a target's canvas at a height shared by
//! the whole set ([`phone_height`]), draws the background and the caption, and leaves no transparency,
//! which neither store accepts. [`validate`] says what would be rejected or look poor.

use crate::frame::Bezel;
use crate::json::{Json, obj};
use crate::style::{Background, DARK, Img, Layout, Style, downscale, rounded_cover};
use crate::text::{self, Weight};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Store {
    AppStore,
    Play,
}

impl Store {
    pub fn name(self) -> &'static str {
        match self {
            Self::AppStore => "App Store",
            Self::Play => "Google Play",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub id: &'static str,
    pub store: Store,
    pub label: &'static str,
    pub size: (u32, u32),
    /// How many screenshots the store takes for this size.
    pub min: usize,
    pub max: usize,
    /// Largest file the store takes, when it says.
    pub max_bytes: Option<u64>,
    /// Fewer than this and the store may not feature the app (0: no such rule).
    pub featured: usize,
}

// Checked on 2026-12-08 against Apple's "Screenshot specifications" (6.9" is 1320 x 2868, also 1290 x 2796
// and 1260 x 2736; 6.5" is 1284 x 2778 or 1242 x 2688, needed only without 6.9"; iPad 13" is 2064 x 2752;
// 1 to 10 each, no alpha) and Google's "Add preview assets" (2 to 8 phone shots, 8 MB, sides 320 to 3840 px
// and at most 2.3:1, no alpha; at least 4 of 1080 px or more to be featured). Check again before a release.
pub const TARGETS: &[Target] = &[
    Target {
        id: "iphone-6.9",
        store: Store::AppStore,
        label: "iPhone 6.9 in",
        size: (1320, 2868),
        min: 1,
        max: 10,
        max_bytes: None,
        featured: 0,
    },
    Target {
        id: "iphone-6.5",
        store: Store::AppStore,
        label: "iPhone 6.5 in",
        size: (1284, 2778),
        min: 1,
        max: 10,
        max_bytes: None,
        featured: 0,
    },
    Target {
        id: "ipad-13",
        store: Store::AppStore,
        label: "iPad 13 in",
        size: (2064, 2752),
        min: 1,
        max: 10,
        max_bytes: None,
        featured: 0,
    },
    Target {
        id: "play-phone",
        store: Store::Play,
        label: "Phone",
        size: (1080, 1920),
        min: 2,
        max: 8,
        max_bytes: Some(8 * 1024 * 1024),
        featured: 4,
    },
];

pub fn target(id: &str) -> Option<&'static Target> {
    TARGETS.iter().find(|t| t.id == id)
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Caption {
    pub title: String,
    pub subtitle: String,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Placement {
    #[default]
    Top,
    Bottom,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Shot {
    pub path: PathBuf,
    pub caption: Caption,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Set {
    pub shots: Vec<Shot>,
    pub style: Style,
    /// The device frame drawn around bare screens: a built-in name or a path, as for `--frame`.
    pub frame: Option<String>,
    pub placement: Placement,
    /// The phone runs off the canvas edge away from the caption. Tilt is ignored while it does.
    pub bleed: bool,
    /// One background across the whole set, each shot a slice of it.
    pub panorama: bool,
    /// [`Target::id`]s to export.
    pub targets: Vec<String>,
}

impl Default for Set {
    fn default() -> Self {
        Self {
            shots: Vec::new(),
            style: Style::default(),
            frame: None,
            placement: Placement::Top,
            bleed: false,
            panorama: false,
            targets: TARGETS.iter().filter(|t| t.id != "ipad-13").map(|t| t.id.to_string()).collect(),
        }
    }
}

/// The same target drawn smaller, `height` pixels tall, for a preview. Captions and margins are proportions
/// of the canvas, so it looks the same.
pub fn preview_of(t: &Target, height: u32) -> Target {
    let w = (t.size.0 as f32 * height as f32 / t.size.1 as f32).round() as u32;
    Target { size: (w.max(1), height.max(1)), ..*t }
}

// ---- the set file -------------------------------------------------------------------------------------

/// The name a new set is saved under, in the folder of its first picture.
pub const FILE_NAME: &str = "store.json";

/// Read a set file. Shot paths are relative to the file's folder unless written in full.
pub fn load(path: &Path) -> Result<Set, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let bad = |what: &str| format!("{}: {what}", path.display());
    let j = Json::parse(&text).map_err(|e| bad(&e))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let str_of = |v: &Json, key: &str| v.get(key).and_then(Json::as_str).unwrap_or_default().to_string();
    let shots = j
        .get("shots")
        .and_then(Json::as_array)
        .ok_or_else(|| bad("no \"shots\" list"))?
        .iter()
        .map(|v| {
            let p = PathBuf::from(v.get("path").and_then(Json::as_str).ok_or_else(|| bad("a shot has no path"))?);
            let path = if p.is_absolute() { p } else { dir.join(p) };
            Ok(Shot { path, caption: Caption { title: str_of(v, "title"), subtitle: str_of(v, "subtitle") } })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut set = Set { shots, ..Set::default() };
    if let Some(spec) = j.get("style").and_then(Json::as_str) {
        set.style = Style::parse(spec).ok_or_else(|| bad("the style can't be read"))?;
    }
    set.frame = j.get("frame").and_then(Json::as_str).map(str::to_string);
    set.placement =
        if j.get("placement").and_then(Json::as_str) == Some("bottom") { Placement::Bottom } else { Placement::Top };
    set.bleed = j.get("bleed").and_then(Json::as_bool).unwrap_or(false);
    set.panorama = j.get("panorama").and_then(Json::as_bool).unwrap_or(false);
    if let Some(ts) = j.get("targets").and_then(Json::as_array) {
        set.targets =
            ts.iter().filter_map(Json::as_str).filter(|id| target(id).is_some()).map(str::to_string).collect();
    }
    Ok(set)
}

/// Write a set file, replacing it whole so a crash never leaves half a file.
pub fn save(path: &Path, set: &Set) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let shot = |s: &Shot| {
        let p = s.path.strip_prefix(dir).unwrap_or(&s.path);
        obj([
            ("path", p.to_string_lossy().into_owned().into()),
            ("title", s.caption.title.clone().into()),
            ("subtitle", s.caption.subtitle.clone().into()),
        ])
    };
    let doc = obj([
        ("version", 1i64.into()),
        ("shots", Json::Arr(set.shots.iter().map(shot).collect())),
        ("style", set.style.to_spec().into()),
        ("frame", set.frame.clone().map_or(Json::Null, Json::from)),
        ("placement", if set.placement == Placement::Bottom { "bottom" } else { "top" }.into()),
        ("bleed", set.bleed.into()),
        ("panorama", set.panorama.into()),
        ("targets", Json::Arr(set.targets.iter().map(|t| t.clone().into()).collect())),
    ]);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, doc.write())
        .and_then(|_| std::fs::rename(&tmp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Where a new set for these pictures is saved: beside the first one, never over another set.
pub fn new_file_for(first: &Path) -> PathBuf {
    let dir = first.parent().unwrap_or(Path::new("."));
    let mut path = dir.join(FILE_NAME);
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("store-{n}.json"));
        n += 1;
    }
    path
}

// Proportions of the canvas.
/// Height of the caption band.
const BAND: f32 = 0.22;
/// Margin left and right of the phone and the caption.
const SIDE: f32 = 0.07;
/// Space between the phone and the band, and between the phone and the far edge, of the height.
const GAP: f32 = 0.035;
/// Part of a bleeding phone that is off the canvas.
const BLEED: f32 = 0.12;
/// Caption sizes, of the width.
const TITLE: f32 = 0.06;
const SUBTITLE: f32 = 0.034;
const MAX_LINES: usize = 2;
/// How far the caption sits from the middle of its band towards the phone, of the band's height.
const NEAR: f32 = 0.15;

/// Enlarging a screen more than this makes it visibly soft.
pub const MAX_UPSCALE: f32 = 1.25;
/// WCAG AA for normal text.
pub const MIN_CONTRAST: f32 = 4.5;
const DARK_TEXT: [u8; 3] = [18, 18, 22];
const LIGHT_TEXT: [u8; 3] = [255, 255, 255];

/// A shot ready to be laid out: framed and turned, at the screen's own resolution.
#[derive(Clone)]
pub struct Phone {
    pub img: Img,
    /// Corner radius still to round, as a fraction of the shorter side (bare, flat screens only).
    pub radius: f32,
    /// The capture came with a frame or surroundings of its own, so no frame was added.
    pub own_frame: bool,
}

/// A capture saved with its frame (or any transparent surroundings) has see-through corners; a bare
/// screenshot is opaque edge to edge.
pub fn has_own_frame(img: &Img) -> bool {
    if img.w == 0 || img.h == 0 {
        return false;
    }
    let a = |x: u32, y: u32| img.rgba[((y * img.w + x) * 4 + 3) as usize];
    [(0, 0), (img.w - 1, 0), (0, img.h - 1), (img.w - 1, img.h - 1)].iter().all(|&(x, y)| a(x, y) < 16)
}

pub fn prepare(screen: &Img, bezel: Option<&Bezel>, set: &Set) -> Phone {
    let own_frame = has_own_frame(screen);
    let (img, framed) = match bezel {
        Some(b) if !own_frame => (frame(screen, b), true),
        _ => (screen.clone(), own_frame),
    };
    let radius = if framed { 0 } else { set.style.radius };
    if !set.bleed && !set.style.tilt.is_flat() {
        let turn = Style { radius, ..set.style.clone() };
        if let Some(turned) = turn.tilted(&img) {
            return Phone { img: turned, radius: 0.0, own_frame };
        }
    }
    Phone { img, radius: radius as f32 / 100.0, own_frame }
}

/// The screen inside a device frame, at the screen's own resolution: the frame is scaled to it, so the
/// screen keeps every pixel.
pub fn frame(screen: &Img, bezel: &Bezel) -> Img {
    let [hx, hy, hw, hh] = bezel.hole;
    let ow = ((screen.w as f32 / hw).round() as u32).max(1);
    let oh = ((ow as f32 * bezel.height as f32 / bezel.width as f32).round() as u32).max(1);
    let mut out = Img { w: ow, h: oh, rgba: vec![0; (ow * oh * 4) as usize] };
    // a pixel past the hole on every side: the bezel covers it, and no seam of background shows
    let sx = ((hx * ow as f32).floor() as u32).saturating_sub(1);
    let sy = ((hy * oh as f32).floor() as u32).saturating_sub(1);
    let sw = (((hx + hw) * ow as f32).ceil() as u32 + 1).min(ow).saturating_sub(sx).max(1);
    let sh = (((hy + hh) * oh as f32).ceil() as u32 + 1).min(oh).saturating_sub(sy).max(1);
    over(&mut out, &cover(screen, (sw, sh)), sx as i64, sy as i64);
    let art = Img { w: bezel.width, h: bezel.height, rgba: bezel.rgba.clone() };
    over(&mut out, &resize(&art, (ow, oh)), 0, 0);
    out
}

/// The phone height every shot in a set is drawn at: the largest that fits every one of them, so phones
/// from different devices line up.
pub fn phone_height(phones: &[(u32, u32)], t: &Target, set: &Set) -> u32 {
    let (cw, ch) = (t.size.0 as f32, t.size.1 as f32);
    let room = ch * (1.0 - BAND - GAP);
    let tall = if set.bleed { room / (1.0 - BLEED) } else { room - GAP * ch };
    let wide = cw * (1.0 - 2.0 * SIDE);
    let fit = |&(w, h): &(u32, u32)| tall.min(wide * h as f32 / w.max(1) as f32);
    let h = if phones.is_empty() { tall } else { phones.iter().map(fit).fold(f32::MAX, f32::min) };
    (h.floor() as u32).max(1)
}

/// A shot drawn for one target, with what [`validate`] needs to know about it.
pub struct Rendered {
    pub img: Img,
    /// How much the screen was enlarged; below 1 it was shrunk.
    pub upscale: f32,
    pub title_lines: usize,
    pub subtitle_lines: usize,
    /// The caption's contrast against the least favourable part of what is behind it.
    pub contrast: f32,
}

/// Lay out shot `index` of `count` on `t`'s canvas, the phone `phone_h` tall. `image` is the decoded
/// background picture when the look uses one.
pub fn render(
    phone: &Phone,
    caption: &Caption,
    set: &Set,
    (index, count): (usize, usize),
    t: &Target,
    phone_h: u32,
    image: Option<&Img>,
) -> Rendered {
    let (cw, ch) = t.size;
    let ph = phone_h.max(1);
    let pw = ((ph as f32 * phone.img.w as f32 / phone.img.h.max(1) as f32).round() as u32).clamp(1, cw);
    let upscale = ph as f32 / phone.img.h.max(1) as f32;
    let mut scaled = resize(&phone.img, (pw, ph));
    if phone.radius > 0.0 {
        // round before cutting, so a bleeding phone keeps square corners where it leaves the canvas
        let r = phone.radius * pw.min(ph) as f32;
        for y in 0..ph {
            for x in 0..pw {
                let a = &mut scaled.rgba[((y * pw + x) * 4 + 3) as usize];
                *a = (*a as f32 * rounded_cover(x, y, pw, ph, r)).round() as u8;
            }
        }
    }

    let band = (BAND * ch as f32).round() as i64;
    let gap = (GAP * ch as f32).round() as i64;
    let top = match set.placement {
        Placement::Top => band + gap,
        Placement::Bottom => ch as i64 - band - gap - ph as i64,
    };
    let (y0, y1) = ((-top).max(0) as u32, ((ch as i64 - top).min(ph as i64)).max(1) as u32);
    let visible = crop_rows(&scaled, y0, y1.max(y0 + 1));

    let mut style = Style { tilt: Default::default(), ..set.style.clone() };
    if style.background == Background::None {
        style.background = Background::Color(DARK);
    }
    let l = Layout {
        out: (cw, ch),
        x: (cw - visible.w) / 2,
        y: top.max(0) as u32,
        w: visible.w,
        h: visible.h,
        radius: 0.0,
        span: if set.panorama { (index as u32 * cw, count.max(1) as u32 * cw) } else { (0, cw) },
    };
    let backdrop = style.backdrop(&l, Some(&visible), image);
    let mut img = style.compose_over(&backdrop, &l, &visible);

    let band_y = match set.placement {
        Placement::Top => 0,
        Placement::Bottom => ch - band as u32,
    };
    let (title_lines, subtitle_lines, contrast) = draw_caption(&mut img, caption, band_y, band as u32);
    flatten(&mut img);
    Rendered { img, upscale, title_lines, subtitle_lines, contrast }
}

/// Draw the caption centred in the band; returns the title's and subtitle's line counts before cutting
/// to [`MAX_LINES`], and the contrast it ended with.
fn draw_caption(img: &mut Img, cap: &Caption, band_y: u32, band_h: u32) -> (usize, usize, f32) {
    let cw = img.w as f32;
    let max_w = cw * (1.0 - 2.0 * SIDE);
    let (tpx, spx) = (TITLE * cw, SUBTITLE * cw);
    let title = text::wrap(Weight::Semibold, tpx, max_w, &cap.title);
    let subtitle = text::wrap(Weight::Regular, spx, max_w, &cap.subtitle);
    let (tl, sl) = (title.len(), subtitle.len());
    let lines: Vec<(Weight, f32, f32, &str)> = title
        .iter()
        .take(MAX_LINES)
        .map(|l| (Weight::Semibold, tpx, tpx * 1.15, l.as_str()))
        .chain(subtitle.iter().take(MAX_LINES).map(|l| (Weight::Regular, spx, spx * 1.35, l.as_str())))
        .collect();
    if lines.is_empty() {
        return (tl, sl, f32::INFINITY);
    }
    let between = if tl > 0 && sl > 0 { tpx * 0.3 } else { 0.0 };
    let total: f32 = lines.iter().map(|l| l.2).sum::<f32>() + between;
    // a little towards the phone, so caption and phone read as one
    let lean = if band_y == 0 { NEAR } else { -NEAR } * band_h as f32;
    let top = band_y as f32 + (band_h as f32 - total) / 2.0 + lean;
    let widest = lines.iter().map(|l| text::measure(l.0, l.1, l.3)).fold(0.0, f32::max);

    let pad = cw * 0.03;
    let rect = [
        ((cw - widest) / 2.0 - pad).max(0.0) as u32,
        (top - pad).max(0.0) as u32,
        ((cw + widest) / 2.0 + pad).min(cw) as u32,
        ((top + total + pad) as u32).min(img.h),
    ];
    let (lo, hi) = luminance_range(img, rect);
    let on_light = contrast(lo, luminance(DARK_TEXT));
    let on_dark = contrast(luminance(LIGHT_TEXT), hi);
    let (colour, mut worst) = if on_light >= on_dark { (DARK_TEXT, on_light) } else { (LIGHT_TEXT, on_dark) };
    // a busy background gets a soft band behind the text, made stronger until the text reads
    let behind = if colour == LIGHT_TEXT { [0, 0, 0] } else { [255, 255, 255] };
    let mut strength = 0.35;
    let mut base: Option<Img> = None;
    while worst < MIN_CONTRAST && strength <= 0.95 {
        let mut banded = base.get_or_insert_with(|| img.clone()).clone();
        fill_rounded(&mut banded, rect, cw * 0.025, behind, strength);
        let (lo, hi) = luminance_range(&banded, rect);
        worst = if colour == LIGHT_TEXT { contrast(1.0, hi) } else { contrast(lo, luminance(DARK_TEXT)) };
        *img = banded;
        strength += 0.15;
    }

    let mut y = top;
    for (i, &(weight, px, height, line)) in lines.iter().enumerate() {
        if i == title.len().min(MAX_LINES) {
            y += between;
        }
        let w = text::measure(weight, px, line);
        text::draw(img, (cw - w) / 2.0, y, weight, px, colour, line);
        y += height;
    }
    (tl, sl, worst)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Error,
    Warning,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Issue {
    pub level: Level,
    /// The shot it is about, counted from 0; `None` for the set as a whole.
    pub shot: Option<usize>,
    pub text: String,
}

/// What is known about one shot of a set, for [`validate`].
#[derive(Clone, Copy, Debug)]
pub struct Check {
    pub size: (u32, u32),
    /// Every pixel is opaque.
    pub opaque: bool,
    pub upscale: f32,
    pub title_lines: usize,
    pub subtitle_lines: usize,
    pub contrast: f32,
    pub own_frame: bool,
    /// Shown in an Android phone's frame.
    pub android: bool,
}

impl Check {
    pub fn of(r: &Rendered, own_frame: bool, android: bool) -> Self {
        Self {
            size: (r.img.w, r.img.h),
            opaque: r.img.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255),
            upscale: r.upscale,
            title_lines: r.title_lines,
            subtitle_lines: r.subtitle_lines,
            contrast: r.contrast,
            own_frame,
            android,
        }
    }
}

/// The store takes between `min` and `max` screenshots of a size.
pub fn count_issue(t: &Target, n: usize) -> Option<Issue> {
    let range = if t.min == t.max { t.min.to_string() } else { format!("{} to {}", t.min, t.max) };
    if !(t.min..=t.max).contains(&n) {
        let text = format!("{} {} needs {range} screenshots; this set has {n}.", t.store.name(), t.label);
        return Some(Issue { level: Level::Error, shot: None, text });
    }
    (n < t.featured).then(|| Issue {
        level: Level::Warning,
        shot: None,
        text: format!("{} features apps with at least {} screenshots; this set has {n}.", t.store.name(), t.featured),
    })
}

/// Said once for an App Store target when the set's frame is an Android phone.
pub const ANDROID_FRAME: &str = "The phone frame is an Android phone; Apple expects the app running on iOS.";

/// What would be rejected (errors) or look poor (warnings) in a set drawn for `t`.
pub fn validate(t: &Target, shots: &[Check]) -> Vec<Issue> {
    let mut out: Vec<Issue> = count_issue(t, shots.len()).into_iter().collect();
    let mut add = |level, shot: Option<usize>, text: String| out.push(Issue { level, shot, text });
    for (i, c) in shots.iter().enumerate() {
        let n = i + 1;
        let s = Some(i);
        if c.size != t.size {
            add(Level::Error, s, format!("Shot {n} is {} × {}, not {} × {}.", c.size.0, c.size.1, t.size.0, t.size.1));
        }
        if !c.opaque {
            add(Level::Error, s, format!("Shot {n} has see-through pixels, which the stores don't accept."));
        }
        if c.upscale > MAX_UPSCALE {
            add(
                Level::Warning,
                s,
                format!(
                    "Shot {n} is enlarged {:.1}×, so it may look soft. Capture on a sharper phone, or without --max-size.",
                    c.upscale
                ),
            );
        }
        if c.title_lines > MAX_LINES {
            add(Level::Warning, s, format!("Shot {n}'s title doesn't fit in two lines."));
        }
        if c.subtitle_lines > MAX_LINES {
            add(Level::Warning, s, format!("Shot {n}'s subtitle doesn't fit in two lines."));
        }
        if c.contrast < MIN_CONTRAST {
            add(Level::Warning, s, format!("Shot {n}'s caption is hard to read (contrast {:.1}:1).", c.contrast));
        }
        if c.own_frame {
            add(Level::Warning, s, format!("Shot {n} was saved with its own frame, so it may not match the others."));
        }
    }
    // the set's frame, so said once rather than for every shot
    if t.store == Store::AppStore && shots.iter().any(|c| c.android) {
        let text = ANDROID_FRAME.to_string();
        add(Level::Warning, None, text);
    }
    out
}

// ---- export -------------------------------------------------------------------------------------------

/// What an export wrote, and what to tell about it, per target.
pub struct Exported {
    pub dir: PathBuf,
    pub files: Vec<PathBuf>,
    pub issues: Vec<(&'static Target, Issue)>,
}

/// Where a set's pictures go when no folder is given: a folder named after the set file, beside it.
pub fn export_dir(file: &Path) -> PathBuf {
    file.with_extension("")
}

fn store_folder(s: Store) -> &'static str {
    match s {
        Store::AppStore => "app-store",
        Store::Play => "google-play",
    }
}

/// The set's frame looks like an Android phone.
pub fn android_frame(set: &Set) -> bool {
    set.frame.as_deref().is_some_and(|f| !crate::frame::is_ios(f))
}

/// Draw every shot for every chosen target at full size and write them as
/// `<dir>/<app-store|google-play>/<target>/01.png ...`, replacing an earlier export there.
pub fn export(set: &Set, dir: &Path, control: &crate::restyle::Control) -> Result<Exported, String> {
    use std::sync::atomic::Ordering;
    let targets: Vec<&'static Target> = set.targets.iter().filter_map(|id| target(id)).collect();
    if targets.is_empty() {
        return Err("Choose at least one store to export for.".into());
    }
    if set.shots.is_empty() {
        return Err("This set has no screenshots yet.".into());
    }
    let bezel = set.frame.as_deref().map(crate::frame::load).transpose()?;
    let image = crate::restyle::load_background(&set.style)?;
    let n = set.shots.len();
    let steps = (n + targets.len() * n) as u32;
    let mut done = 0u32;
    let mut step = || {
        done += 1;
        control.progress.store(done * 1000 / steps, Ordering::Relaxed);
        if control.cancel.load(Ordering::Relaxed) { Err("Cancelled".to_string()) } else { Ok(()) }
    };
    let mut phones = Vec::with_capacity(n);
    for shot in &set.shots {
        let screen = crate::restyle::read_png(&shot.path)?;
        phones.push(prepare(&screen, bezel.as_ref(), set));
        step()?;
    }
    let sizes: Vec<(u32, u32)> = phones.iter().map(|p| (p.img.w, p.img.h)).collect();
    let android = android_frame(set);
    let mut out = Exported { dir: dir.to_path_buf(), files: Vec::new(), issues: Vec::new() };
    for t in targets {
        let folder = dir.join(store_folder(t.store)).join(t.id);
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        clear_numbered(&folder)?;
        let h = phone_height(&sizes, t, set);
        let mut checks = Vec::with_capacity(n);
        for (i, (shot, phone)) in set.shots.iter().zip(&phones).enumerate() {
            let r = render(phone, &shot.caption, set, (i, n), t, h, image.as_ref());
            let path = folder.join(format!("{:02}.png", i + 1));
            write_rgb_png(&path, &r.img)?;
            let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
            if let Some(max) = t.max_bytes.filter(|&max| bytes > max) {
                let mb = |b: u64| b as f64 / (1024.0 * 1024.0);
                let text = format!("Shot {} is {:.1} MB, over the {:.0} MB limit.", i + 1, mb(bytes), mb(max));
                out.issues.push((t, Issue { level: Level::Error, shot: Some(i), text }));
            }
            checks.push(Check::of(&r, phone.own_frame, android));
            out.files.push(path);
            step()?;
        }
        out.issues.extend(validate(t, &checks).into_iter().map(|i| (t, i)));
    }
    Ok(out)
}

/// Remove `01.png`, `02.png` ... left by an earlier export, so a shorter set leaves no strays. Nothing else.
fn clear_numbered(folder: &Path) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Ok(()) };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let numbered = name.len() == 6 && name.ends_with(".png") && name[..2].bytes().all(|b| b.is_ascii_digit());
        if numbered {
            std::fs::remove_file(e.path()).map_err(|err| format!("{}: {err}", e.path().display()))?;
        }
    }
    Ok(())
}

/// `handset --store-export <set> [--out <folder>]`: export without a window, for scripts and CI. Prints each
/// file, then the issues; exits 1 when the stores would reject something.
pub fn run_export(file: &Path, out: Option<&Path>) -> i32 {
    let result = load(file).and_then(|set| {
        let dir = out.map_or_else(|| export_dir(file), Path::to_path_buf);
        export(&set, &dir, &crate::restyle::Control::default())
    });
    let done = match result {
        Ok(done) => done,
        Err(e) => {
            eprintln!("handset: {e}");
            return 1;
        }
    };
    for f in &done.files {
        println!("{}", f.display());
    }
    let mut failed = false;
    for (t, issue) in &done.issues {
        let level = match issue.level {
            Level::Error => "error",
            Level::Warning => "warning",
        };
        failed |= issue.level == Level::Error;
        eprintln!("{level}: {}: {}", t.id, issue.text);
    }
    i32::from(failed)
}

/// Add a screenshot to the set beside it (`store.json`), starting one with `style` and `frame` if there is
/// none. A picture already in the set is not added twice. Returns the set's file.
pub fn add_to_set(png: &Path, style: &Style, frame: Option<String>) -> Result<PathBuf, String> {
    let png = std::path::absolute(png).map_err(|e| format!("{}: {e}", png.display()))?;
    let file = png.parent().unwrap_or(Path::new(".")).join(FILE_NAME);
    add_to(&file, &png, style, frame)?;
    Ok(file)
}

/// Add a screenshot to the set in `file`, starting one with `style` and `frame` if there is none. Returns
/// the shot's number, counting from 1 (an existing one's, if the picture is in the set already).
pub fn add_to(file: &Path, png: &Path, style: &Style, frame: Option<String>) -> Result<usize, String> {
    let mut set = if file.exists() { load(file)? } else { Set { style: style.clone(), frame, ..Set::default() } };
    let at = match set.shots.iter().position(|s| s.path == png) {
        Some(i) => i,
        None => {
            set.shots.push(Shot { path: png.to_path_buf(), caption: Caption::default() });
            set.shots.len() - 1
        }
    };
    save(file, &set)?;
    Ok(at + 1)
}

/// The set the live window captures into: the one last opened in the editor, or `store/store.json` in the
/// captures folder.
pub fn default_set() -> PathBuf {
    crate::settings::Settings::load()
        .get("store-set")
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .unwrap_or_else(|| crate::capture::pictures_dir().join("store").join(FILE_NAME))
}

/// The stores turn away PNGs with an alpha channel, even a fully opaque one: write RGB.
fn write_rgb_png(path: &Path, img: &Img) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.w, img.h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let rgb: Vec<u8> = img.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&rgb).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())
}

// ---- pixels ---------------------------------------------------------------------------------------

/// Any size to any size: averaged when shrinking, bilinear when enlarging, premultiplied either way so
/// see-through edges do not darken.
pub fn resize(src: &Img, (w, h): (u32, u32)) -> Img {
    let (w, h) = (w.max(1), h.max(1));
    if w <= src.w && h <= src.h {
        return downscale(src, (w, h));
    }
    let (fx, fy) = (src.w as f32 / w as f32, src.h as f32 / h as f32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    crate::style::par_rows(&mut rgba, w, |y, row| {
        let sy = ((y as f32 + 0.5) * fy - 0.5).clamp(0.0, src.h as f32 - 1.0);
        let (y0, ty) = (sy.floor() as u32, sy.fract());
        let y1 = (y0 + 1).min(src.h - 1);
        for x in 0..w {
            let sx = ((x as f32 + 0.5) * fx - 0.5).clamp(0.0, src.w as f32 - 1.0);
            let (x0, tx) = (sx.floor() as u32, sx.fract());
            let x1 = (x0 + 1).min(src.w - 1);
            let mut acc = [0.0f32; 4];
            for (px, py, wt) in [
                (x0, y0, (1.0 - tx) * (1.0 - ty)),
                (x1, y0, tx * (1.0 - ty)),
                (x0, y1, (1.0 - tx) * ty),
                (x1, y1, tx * ty),
            ] {
                let p = &src.rgba[((py * src.w + px) * 4) as usize..][..4];
                let a = p[3] as f32 / 255.0 * wt;
                for k in 0..3 {
                    acc[k] += p[k] as f32 * a;
                }
                acc[3] += a;
            }
            let o = &mut row[(x * 4) as usize..][..4];
            for k in 0..3 {
                o[k] = if acc[3] > 0.0 { (acc[k] / acc[3]).round().clamp(0.0, 255.0) as u8 } else { 0 };
            }
            o[3] = (acc[3] * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    });
    Img { w, h, rgba }
}

/// Scale to fill `size` exactly, cutting the overflow evenly from both sides.
fn cover(src: &Img, (w, h): (u32, u32)) -> Img {
    let target = w as f32 / h as f32;
    let (cw, ch) = if (src.w as f32 / src.h as f32) > target {
        (((src.h as f32 * target).round() as u32).clamp(1, src.w), src.h)
    } else {
        (src.w, ((src.w as f32 / target).round() as u32).clamp(1, src.h))
    };
    let (x0, y0) = ((src.w - cw) / 2, (src.h - ch) / 2);
    let mut cut = Vec::with_capacity((cw * ch * 4) as usize);
    for y in y0..y0 + ch {
        cut.extend_from_slice(&src.rgba[((y * src.w + x0) * 4) as usize..((y * src.w + x0 + cw) * 4) as usize]);
    }
    resize(&Img { w: cw, h: ch, rgba: cut }, (w, h))
}

fn crop_rows(src: &Img, y0: u32, y1: u32) -> Img {
    let (y0, y1) = (y0.min(src.h), y1.min(src.h));
    Img { w: src.w, h: y1 - y0, rgba: src.rgba[(y0 * src.w * 4) as usize..(y1 * src.w * 4) as usize].to_vec() }
}

/// `src` over `dst` at (`x`, `y`), straight alpha, clipped to `dst`.
fn over(dst: &mut Img, src: &Img, x: i64, y: i64) {
    for sy in 0..src.h as i64 {
        let dy = y + sy;
        if dy < 0 || dy >= dst.h as i64 {
            continue;
        }
        for sx in 0..src.w as i64 {
            let dx = x + sx;
            if dx < 0 || dx >= dst.w as i64 {
                continue;
            }
            let s = &src.rgba[((sy * src.w as i64 + sx) * 4) as usize..][..4];
            let sa = s[3] as f32 / 255.0;
            if sa <= 0.0 {
                continue;
            }
            let d = &mut dst.rgba[((dy * dst.w as i64 + dx) * 4) as usize..][..4];
            let da = d[3] as f32 / 255.0;
            let ra = sa + da * (1.0 - sa);
            for k in 0..3 {
                d[k] = ((s[k] as f32 * sa + d[k] as f32 * da * (1.0 - sa)) / ra).round() as u8;
            }
            d[3] = (ra * 255.0).round() as u8;
        }
    }
}

/// A rounded rectangle of `c` at `alpha` over the picture.
fn fill_rounded(img: &mut Img, [x0, y0, x1, y1]: [u32; 4], r: f32, c: [u8; 3], alpha: f32) {
    let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    for y in 0..h {
        for x in 0..w {
            let a = alpha * rounded_cover(x, y, w, h, r);
            let p = &mut img.rgba[(((y0 + y) * img.w + x0 + x) * 4) as usize..][..4];
            for k in 0..3 {
                p[k] = (p[k] as f32 * (1.0 - a) + c[k] as f32 * a).round() as u8;
            }
        }
    }
}

/// No see-through pixels: anything not fully opaque is laid over the dark fallback.
fn flatten(img: &mut Img) {
    for p in img.rgba.as_chunks_mut::<4>().0 {
        let a = p[3] as f32 / 255.0;
        for k in 0..3 {
            p[k] = (p[k] as f32 * a + DARK[k] as f32 * (1.0 - a)).round() as u8;
        }
        p[3] = 255;
    }
}

/// Relative luminance (WCAG) of an sRGB colour.
fn luminance(c: [u8; 3]) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The 5th and 95th percentile luminance in a rectangle: the darkest and lightest parts that matter,
/// without a stray pixel of noise deciding.
fn luminance_range(img: &Img, [x0, y0, x1, y1]: [u32; 4]) -> (f32, f32) {
    let mut ls = Vec::new();
    for y in (y0..y1.min(img.h)).step_by(2) {
        for x in (x0..x1.min(img.w)).step_by(2) {
            let p = &img.rgba[((y * img.w + x) * 4) as usize..][..3];
            ls.push(luminance([p[0], p[1], p[2]]));
        }
    }
    if ls.is_empty() {
        return (0.0, 1.0);
    }
    ls.sort_by(f32::total_cmp);
    let at = |q: f32| ls[((ls.len() - 1) as f32 * q).round() as usize];
    (at(0.05), at(0.95))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small canvas so the tests stay quick; the store sizes are checked separately.
    const SMALL: Target = Target {
        id: "test",
        store: Store::AppStore,
        label: "Test",
        size: (240, 520),
        min: 1,
        max: 3,
        max_bytes: None,
        featured: 0,
    };

    fn screen(w: u32, h: u32, c: [u8; 3]) -> Img {
        Img { w, h, rgba: [c[0], c[1], c[2], 255].repeat((w * h) as usize) }
    }

    fn set(style: Style) -> Set {
        Set { style, ..Set::default() }
    }

    fn plain(bg: Background) -> Style {
        Style { background: bg, shadow: 0, radius: 0, ..Style::default() }
    }

    fn caption(title: &str) -> Caption {
        Caption { title: title.into(), subtitle: "Send money with one tap".into() }
    }

    fn draw(s: &Set, phone: &Phone, cap: &Caption, at: (usize, usize)) -> Rendered {
        let h = phone_height(&[(phone.img.w, phone.img.h)], &SMALL, s);
        render(phone, cap, s, at, &SMALL, h, None)
    }

    fn px(img: &Img, x: u32, y: u32) -> [u8; 4] {
        img.rgba[((y * img.w + x) * 4) as usize..][..4].try_into().unwrap()
    }

    #[test]
    fn the_store_sizes_are_sane() {
        for t in TARGETS {
            assert!(t.min >= 1 && t.min <= t.max, "{}", t.id);
            assert!(t.size.0 > 0 && t.size.1 > t.size.0, "{} is portrait", t.id);
            assert_eq!(target(t.id).map(|x| x.id), Some(t.id));
            if t.store == Store::Play {
                // Play: each side 320 to 3840, the long side at most twice the short one
                assert!(t.size.0 >= 320 && t.size.1 <= 3840 && t.size.1 <= 2 * t.size.0, "{}", t.id);
            }
        }
        let mut ids: Vec<_> = TARGETS.iter().map(|t| t.id).collect();
        ids.dedup();
        assert_eq!(ids.len(), TARGETS.len());
    }

    #[test]
    fn a_shot_is_the_exact_size_and_opaque_even_with_no_background() {
        let s = set(Style { background: Background::None, ..Style::default() });
        let phone = prepare(&screen(216, 480, [30, 140, 220]), None, &s);
        let r = draw(&s, &phone, &caption("Pay in seconds"), (0, 1));
        assert_eq!((r.img.w, r.img.h), SMALL.size);
        assert!(r.img.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        assert!(validate(&SMALL, &[Check::of(&r, false, false)]).is_empty());
    }

    #[test]
    fn the_phone_sits_under_a_top_caption_and_above_a_bottom_one() {
        let blue = [30, 140, 220];
        let mut s = set(plain(Background::Color([240, 240, 240])));
        let phone = prepare(&screen(108, 240, blue), None, &s);
        let top = draw(&s, &phone, &Caption::default(), (0, 1));
        s.placement = Placement::Bottom;
        let bottom = draw(&s, &phone, &Caption::default(), (0, 1));
        let (cx, h) = (SMALL.size.0 / 2, SMALL.size.1);
        assert_eq!(px(&top.img, cx, h * 3 / 4)[..3], blue);
        assert_ne!(px(&top.img, cx, h / 10)[..3], blue);
        assert_eq!(px(&bottom.img, cx, h / 4)[..3], blue);
        assert_ne!(px(&bottom.img, cx, h - h / 10)[..3], blue);
    }

    #[test]
    fn a_bleeding_phone_runs_off_the_edge_with_square_corners_there() {
        let blue = [30, 140, 220];
        let mut s = set(plain(Background::Color([240, 240, 240])));
        s.style.radius = 20;
        s.bleed = true;
        let phone = prepare(&screen(108, 240, blue), None, &s);
        let r = draw(&s, &phone, &Caption::default(), (0, 1));
        let (cx, h) = (SMALL.size.0 / 2, SMALL.size.1);
        assert_eq!(px(&r.img, cx, h - 1)[..3], blue);
        // the bottom corners are cut by the canvas edge, not rounded
        let extent = |y: u32| {
            let blue_at = |x: &u32| px(&r.img, *x, y)[..3] == blue;
            ((0..SMALL.size.0).find(blue_at), (0..SMALL.size.0).rfind(blue_at))
        };
        assert_eq!(extent(h - 1), extent(h - 60));
    }

    #[test]
    fn shots_from_different_phones_share_one_height_and_fit() {
        let s = set(Style::default());
        let tall = (108, 240);
        let wide = (200, 240);
        let h = phone_height(&[tall, wide], &SMALL, &s);
        assert!(h < phone_height(&[tall], &SMALL, &s), "the wide phone sets the height");
        let pw = (h as f32 * wide.0 as f32 / wide.1 as f32).round() as u32;
        assert!(pw <= SMALL.size.0);
    }

    #[test]
    fn a_long_title_and_an_enlarged_screen_are_warned_about() {
        let s = set(plain(Background::Color([240, 240, 240])));
        let phone = prepare(&screen(40, 90, [30, 140, 220]), None, &s);
        let long = "Send, receive, split and schedule payments with everyone you know in seconds";
        let r = draw(&s, &phone, &caption(long), (0, 1));
        assert!(r.title_lines > MAX_LINES);
        assert!(r.upscale > MAX_UPSCALE);
        let issues = validate(&SMALL, &[Check::of(&r, false, true)]);
        let warned = |needle: &str| issues.iter().any(|i| i.level == Level::Warning && i.text.contains(needle));
        assert!(warned("title doesn't fit"), "{issues:?}");
        assert!(warned("enlarged"), "{issues:?}");
        assert!(warned("an Android phone"), "{issues:?}");
        assert!(issues.iter().all(|i| i.level == Level::Warning));
    }

    #[test]
    fn the_caption_colour_reads_on_light_and_dark_backgrounds() {
        for bg in [[245, 245, 245], [20, 20, 30]] {
            let s = set(plain(Background::Color(bg)));
            let phone = prepare(&screen(108, 240, [30, 140, 220]), None, &s);
            let r = draw(&s, &phone, &caption("Pay in seconds"), (0, 1));
            assert!(r.contrast >= MIN_CONTRAST, "{bg:?}: {}", r.contrast);
        }
    }

    #[test]
    fn a_busy_background_gets_a_band_behind_the_caption() {
        let stripes = Img {
            w: 64,
            h: 64,
            rgba: (0..64 * 64).flat_map(|i| if (i % 64 / 4) % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] }).collect(),
        };
        let s = set(plain(Background::Image("stripes.png".into())));
        let phone = prepare(&screen(108, 240, [30, 140, 220]), None, &s);
        let h = phone_height(&[(108, 240)], &SMALL, &s);
        let r = render(&phone, &caption("Pay in seconds"), &s, (0, 1), &SMALL, h, Some(&stripes));
        assert!(r.contrast >= MIN_CONTRAST, "{}", r.contrast);
    }

    #[test]
    fn panorama_slices_continue_one_background() {
        let g = Background::Gradient(0);
        let mut s = set(plain(g));
        s.panorama = true;
        let phone = prepare(&screen(108, 240, [30, 140, 220]), None, &s);
        let none = Caption::default();
        let a = draw(&s, &phone, &none, (0, 2));
        let b = draw(&s, &phone, &none, (1, 2));
        let alone = draw(&set(plain(Background::Gradient(0))), &phone, &none, (0, 1));
        let y = SMALL.size.1 - 2;
        let last = px(&a.img, SMALL.size.0 - 1, y);
        let first = px(&b.img, 0, y);
        assert!((0..3).all(|k| last[k].abs_diff(first[k]) <= 4), "{last:?} then {first:?}");
        assert_ne!(px(&b.img, 0, y), px(&alone.img, 0, y), "the second slice is not the whole background again");
    }

    #[test]
    fn tilt_is_ignored_while_the_phone_bleeds() {
        let mut s = set(Style::default());
        s.style.tilt = crate::tilt::Tilt::parse("20,10,0").unwrap();
        let shot = screen(108, 240, [30, 140, 220]);
        assert!(prepare(&shot, None, &s).img.rgba != shot.rgba, "turned");
        s.bleed = true;
        assert!(prepare(&shot, None, &s).img.rgba == shot.rgba, "left flat");
    }

    #[test]
    fn a_capture_with_its_own_frame_is_left_alone_and_flagged() {
        let mut framed = screen(100, 200, [30, 140, 220]);
        for (x, y) in [(0, 0), (99, 0), (0, 199), (99, 199)] {
            framed.rgba[((y * 100 + x) * 4 + 3) as usize] = 0;
        }
        assert!(has_own_frame(&framed));
        assert!(!has_own_frame(&screen(100, 200, [0, 0, 0])));
        let bezel = crate::frame::load("obsidian").unwrap();
        let p = prepare(&framed, Some(&bezel), &set(Style::default()));
        assert!(p.own_frame);
        assert_eq!((p.img.w, p.img.h), (100, 200));
    }

    #[test]
    fn a_bare_screen_is_put_in_the_frame_at_its_own_resolution() {
        let bezel = crate::frame::load("obsidian").unwrap();
        let shot = screen(540, 1200, [30, 140, 220]);
        let p = prepare(&shot, Some(&bezel), &set(Style::default()));
        assert!(!p.own_frame && p.radius == 0.0);
        let [hx, hy, hw, hh] = bezel.hole;
        assert!(((hw * p.img.w as f32) - 540.0).abs() <= 1.0, "the screen keeps its width");
        let centre = px(&p.img, ((hx + hw / 2.0) * p.img.w as f32) as u32, ((hy + hh / 2.0) * p.img.h as f32) as u32);
        assert_eq!(centre, [30, 140, 220, 255]);
        assert!(px(&p.img, 0, 0)[3] < 16, "outside the frame stays clear");
        // no background shows between the screen and the frame on either side
        let y = ((hy + hh / 2.0) * p.img.h as f32) as u32;
        let (l, r) = ((hx * p.img.w as f32) as u32, ((hx + hw) * p.img.w as f32) as u32);
        assert!((l.saturating_sub(3)..r + 3).all(|x| px(&p.img, x, y)[3] >= 250), "a seam at row {y}");
    }

    #[test]
    fn resizing_keeps_colour_both_ways() {
        let s = screen(10, 20, [200, 100, 50]);
        for size in [(5, 10), (30, 60), (7, 41)] {
            let r = resize(&s, size);
            assert_eq!((r.w, r.h), size);
            assert!(r.rgba.as_chunks::<4>().0.iter().all(|p| *p == [200, 100, 50, 255]), "{size:?}");
        }
    }

    #[test]
    fn too_few_or_too_many_shots_is_an_error() {
        let s = set(plain(Background::Color([240, 240, 240])));
        let phone = prepare(&screen(108, 240, [30, 140, 220]), None, &s);
        let r = draw(&s, &phone, &Caption::default(), (0, 1));
        let check = || Check::of(&r, false, false);
        let none = validate(&SMALL, &[]);
        assert!(none.iter().any(|i| i.level == Level::Error && i.shot.is_none()), "{none:?}");
        let many: Vec<_> = (0..4).map(|_| check()).collect();
        assert!(validate(&SMALL, &many).iter().any(|i| i.level == Level::Error && i.text.contains("1 to 3")));
    }

    #[test]
    fn a_set_file_round_trips_with_paths_relative_to_it() {
        let dir = std::env::temp_dir().join(format!("handset-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE_NAME);
        // a path with no drive letter is not absolute on Windows
        let elsewhere = if cfg!(windows) { r"C:\elsewhere\b.png" } else { "/elsewhere/b.png" };
        let set = Set {
            shots: vec![
                Shot { path: dir.join("a.png"), caption: caption("Pay \"fast\"") },
                Shot { path: elsewhere.into(), caption: Caption::default() },
            ],
            style: Style { background: Background::Wallpaper(0), padding: 0, ..Style::default() },
            frame: Some("obsidian".into()),
            placement: Placement::Bottom,
            bleed: true,
            panorama: true,
            targets: vec!["play-phone".into()],
        };
        save(&file, &set).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"path\":\"a.png\""), "{text}");
        assert_eq!(load(&file).unwrap(), set);
        assert_eq!(new_file_for(&dir.join("a.png")), dir.join("store-2.json"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_set_file_says_what_is_wrong() {
        let dir = std::env::temp_dir().join(format!("handset-store-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE_NAME);
        std::fs::write(&file, "{\"shots\": 3}").unwrap();
        assert!(load(&file).unwrap_err().contains("shots"));
        std::fs::write(&file, "{\"shots\": [], \"targets\": [\"nope\", \"ipad-13\"]}").unwrap();
        assert_eq!(load(&file).unwrap().targets, vec!["ipad-13".to_string()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_export_writes_rgb_pictures_of_the_exact_size_and_clears_old_ones() {
        let dir = std::env::temp_dir().join(format!("handset-store-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut shots = Vec::new();
        for name in ["a.png", "b.png", "c.png"] {
            let path = dir.join(name);
            crate::restyle::write_png(&path, &screen(540, 1200, [30, 140, 220])).unwrap();
            shots.push(Shot { path, caption: caption("Pay in seconds") });
        }
        let mut set =
            Set { shots, targets: vec!["play-phone".into()], frame: Some("obsidian".into()), ..Set::default() };
        let out_dir = dir.join("store");
        let control = crate::restyle::Control::default();
        let first = export(&set, &out_dir, &control).unwrap();
        assert_eq!(first.files.len(), 3);
        let file = &first.files[0];
        assert!(file.ends_with("google-play/play-phone/01.png"), "{}", file.display());
        let reader =
            png::Decoder::new(std::io::BufReader::new(std::fs::File::open(file).unwrap())).read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (1080, 1920));
        assert_eq!(reader.info().color_type, png::ColorType::Rgb);
        assert_eq!(control.progress.load(std::sync::atomic::Ordering::Relaxed), 1000);
        let errors: Vec<_> =
            first.issues.iter().filter(|(_, i)| i.level == Level::Error).map(|(_, i)| &i.text).collect();
        assert!(errors.is_empty(), "{errors:?}");

        // a file of the user's stays; a numbered one from a longer set goes
        let folder = file.parent().unwrap().to_path_buf();
        std::fs::write(folder.join("notes.txt"), "mine").unwrap();
        set.shots.truncate(1);
        export(&set, &out_dir, &control).unwrap();
        let mut left: Vec<String> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, vec!["01.png", "notes.txt"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_export_needs_a_store_and_can_be_cancelled() {
        let control = crate::restyle::Control::default();
        let none = Set {
            shots: vec![Shot { path: "/nowhere.png".into(), caption: Caption::default() }],
            targets: vec![],
            ..Set::default()
        };
        assert!(export(&none, Path::new("/nowhere"), &control).err().unwrap().contains("at least one store"));
        let dir = std::env::temp_dir().join(format!("handset-store-cancel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        crate::restyle::write_png(&path, &screen(54, 120, [1, 2, 3])).unwrap();
        let set = Set { shots: vec![Shot { path, caption: Caption::default() }], ..Set::default() };
        control.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(export(&set, &dir.join("out"), &control).err().as_deref(), Some("Cancelled"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn adding_a_screenshot_starts_or_extends_the_set_beside_it_once() {
        let dir = std::env::temp_dir().join(format!("handset-store-add-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.png"), dir.join("b.png"));
        let style = Style::default();
        let file = add_to_set(&a, &style, Some("obsidian".into())).unwrap();
        assert_eq!(file, dir.join(FILE_NAME));
        add_to_set(&b, &style, None).unwrap();
        add_to_set(&a, &style, None).unwrap();
        let set = load(&file).unwrap();
        assert_eq!(set.shots.iter().map(|s| s.path.clone()).collect::<Vec<_>>(), vec![a, b]);
        assert_eq!(set.frame.as_deref(), Some("obsidian"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn play_warns_below_four_shots_and_refuses_one() {
        let play = target("play-phone").unwrap();
        assert_eq!(count_issue(play, 1).unwrap().level, Level::Error);
        let few = count_issue(play, 3).unwrap();
        assert_eq!(few.level, Level::Warning);
        assert!(few.text.contains("at least 4"), "{}", few.text);
        assert!(count_issue(play, 4).is_none());
        assert!(count_issue(target("iphone-6.9").unwrap(), 1).is_none());
    }
}
