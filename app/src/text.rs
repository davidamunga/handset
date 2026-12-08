//! Inter, rasterized on the CPU: measuring, wrapping and drawing lines of text. Used by the connect screen
//! and the drawn menu.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use std::sync::OnceLock;

static REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
static SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Weight {
    Regular,
    Semibold,
}

pub(crate) fn font(weight: Weight) -> &'static FontRef<'static> {
    static FONTS: OnceLock<[FontRef<'static>; 2]> = OnceLock::new();
    let fonts = FONTS.get_or_init(|| {
        [
            FontRef::try_from_slice(REGULAR).expect("bundled Inter Regular"),
            FontRef::try_from_slice(SEMIBOLD).expect("bundled Inter SemiBold"),
        ]
    });
    &fonts[weight as usize]
}

/// Height from the top of a line box to its baseline, at `px` size.
pub(crate) fn ascent(weight: Weight, px: f32) -> f32 {
    font(weight).as_scaled(PxScale::from(px)).ascent()
}

/// Width of `text` in pixels at `px` size.
pub(crate) fn measure(weight: Weight, px: f32, text: &str) -> f32 {
    let scaled = font(weight).as_scaled(PxScale::from(px));
    let mut width = 0.0;
    let mut prev = None;
    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        if let Some(p) = prev {
            width += scaled.kern(p, id);
        }
        width += scaled.h_advance(id);
        prev = Some(id);
    }
    width
}

/// Break `text` into lines no wider than `max_w` pixels, on spaces. A single word wider than that stays whole.
pub(crate) fn wrap(weight: Weight, px: f32, max_w: f32, text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if !line.is_empty() && measure(weight, px, &candidate) > max_w {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Rasterize one line with its baseline at `baseline`, handing each covered pixel and its coverage (0 to 1)
/// to `plot`. Returns the line's advance width.
pub(crate) fn glyphs(
    weight: Weight,
    px: f32,
    x: f32,
    baseline: f32,
    text: &str,
    mut plot: impl FnMut(i64, i64, f32),
) -> f32 {
    let f = font(weight);
    let scaled = f.as_scaled(PxScale::from(px));
    let mut caret = x;
    let mut prev = None;
    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        if let Some(p) = prev {
            caret += scaled.kern(p, id);
        }
        if let Some(outline) = f.outline_glyph(id.with_scale_and_position(PxScale::from(px), point(caret, baseline))) {
            let b = outline.px_bounds();
            outline.draw(|gx, gy, cov| plot(b.min.x as i64 + gx as i64, b.min.y as i64 + gy as i64, cov));
        }
        caret += scaled.h_advance(id);
        prev = Some(id);
    }
    caret - x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_to_a_pixel_width() {
        let text = "Turn on USB debugging in Developer options";
        let narrow = wrap(Weight::Regular, 32.0, 200.0, text);
        assert!(narrow.len() > 1);
        assert!(narrow.iter().all(|l| measure(Weight::Regular, 32.0, l) <= 200.0 || !l.contains(' ')));
        assert_eq!(narrow.join(" "), text);
        assert_eq!(wrap(Weight::Regular, 32.0, 10_000.0, text), vec![text]);
        assert!(wrap(Weight::Regular, 32.0, 100.0, "").is_empty());
        // bold text is wider than regular at the same size
        assert!(measure(Weight::Semibold, 32.0, "Connect") > measure(Weight::Regular, 32.0, "Connect"));
    }
}
