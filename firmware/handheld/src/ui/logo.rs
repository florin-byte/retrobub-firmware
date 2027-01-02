//! GB-437: the "Retro Bub" lettering, in the colors of the theme: in the middle of the main menu, or
//! small in the status bar, where a wallpaper has the screen for itself.

use super::draw::{Pixel, Span};
use super::logo_data::{BAR, CENTER, CENTER_LARGE};
use super::look::Rgb;

/// For each pixel 4 bits of how much of it the letters cover with their outline, and 4 bits of how
/// much their face does.
pub struct Lettering {
    pub w: i32,
    pub h: i32,
    pub px: &'static [u8],
}

impl Lettering {
    /// (letters with outline, face), 0 to 255.
    fn at(&self, x: i32, line: i32) -> (u8, u8) {
        if !(0..self.h).contains(&line) {
            return (0, 0);
        }
        let v = self.px[(line * self.w + x) as usize];
        ((v >> 4) * 17, (v & 15) * 17)
    }
}

/// Where the main menu has it (a setting).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    /// In the status bar over a wallpaper, else in the middle.
    Auto,
    Center,
    Bar,
}

impl Place {
    pub const NAMES: &'static [&'static str] = &["Auto", "Center", "Top Bar"];

    pub fn of(setting: i32) -> Place {
        match setting {
            1 => Place::Center,
            2 => Place::Bar,
            _ => Place::Auto,
        }
    }

    pub fn in_bar(self, wallpaper: bool) -> bool {
        self == Place::Bar || (self == Place::Auto && wallpaper)
    }
}

/// The colors of the lettering.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Logo {
    /// In the middle of the menu: the face from its top to its bottom, and the outline.
    pub top: Rgb,
    pub bottom: Rgb,
    pub outline: Rgb,
    /// In the status bar.
    pub bar: Rgb,
}

/// For the tests of the screens.
#[cfg(test)]
pub const PLAIN: Logo = Logo { top: [30, 0, 0], bottom: [30, 0, 0], outline: [31, 0, 0], bar: [32, 0, 0] };

/// All of the lettering is there; less while it appears.
pub const FULL: i32 = 256;

/// `k` of 256 of the way from `a` to `b`.
fn mix(a: Rgb, b: Rgb, k: i32) -> Rgb {
    core::array::from_fn(|i| (a[i] as i32 + (b[i] as i32 - a[i] as i32) * k / 256) as u8)
}

/// How much light a color gives, 0 to 10000 (with a gamma of 2).
fn light(c: Rgb) -> u32 {
    let sq = |v: u8| v as u32 * v as u32;
    (sq(c[0]) * 2126 + sq(c[1]) * 7152 + sq(c[2]) * 722) / 65025
}

/// The contrast of two colors, in tenths (10 to 210).
pub fn contrast(a: Rgb, b: Rgb) -> u32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 500) * 10 / (a.min(b) + 500)
}

/// `color`, made lighter or darker only as far as it needs to be read on `on`.
fn readable(color: Rgb, on: Rgb) -> Rgb {
    const ENOUGH: u32 = 30;
    let end = if contrast([255; 3], on) >= ENOUGH { [255; 3] } else { [0; 3] };
    (0..=32).map(|k| mix(color, end, k * 8)).find(|c| contrast(*c, on) >= ENOUGH).unwrap_or(end)
}

impl Logo {
    /// For a theme that only says the colors of a face and a shadow (one of the card).
    pub fn of(face: Rgb, shadow: Rgb, bar: Rgb) -> Logo {
        Logo { top: mix(face, [255; 3], 140), bottom: face, outline: mix(shadow, [0; 3], 128), bar: readable(face, bar) }
    }
}

/// The lettering for the middle of a screen this high.
pub fn center(height: i32) -> &'static Lettering {
    if height >= 240 { &CENTER_LARGE } else { &CENTER }
}

/// This line of the lettering at `x`, `top`, `shown` of `FULL`. It has a shadow of one line.
pub fn draw<P: Pixel>(span: &mut Span<P>, art: &Lettering, x: i32, top: i32, c: &Logo, shown: i32) {
    let line = span.y - top;
    if !(0..=art.h).contains(&line) || shown <= 0 {
        return;
    }
    let t = line * 256 / art.h;
    let face = mix(c.top, c.bottom, t);
    each(span, art, x, shown, |p, at, part| {
        let (full, lit) = art.at(at, line);
        let shadow = (art.at(at, line - 1).0 as i32 * 115 / 256) as u8;
        for (color, alpha) in [([4, 12, 36], shadow), (c.outline, full), (face, lit)] {
            put(p, color, part(alpha));
        }
    });
}

/// This line of the small lettering in the middle of the status bar, whose color is `on`: with a
/// dark outline where it is lighter than the bar, else with a light line under the letters.
pub fn draw_bar<P: Pixel>(span: &mut Span<P>, width: i32, height: i32, c: &Logo, on: Rgb, shown: i32) {
    let art = &BAR;
    small(span, (width - art.w) / 2, (height - art.h + 1) / 2, c.bar, on, shown);
}

/// The same anywhere on a plain color.
pub fn small<P: Pixel>(span: &mut Span<P>, x: i32, top: i32, color: Rgb, on: Rgb, shown: i32) {
    let art = &BAR;
    let line = span.y - top;
    if !(0..=art.h).contains(&line) || shown <= 0 {
        return;
    }
    let bright = light(color) > light(on);
    let (up, down) = if bright { (mix(color, [255; 3], 140), mix(color, [0; 3], 26)) } else { (mix(color, [255; 3], 56), mix(color, [0; 3], 77)) };
    let t = line * 256 / art.h;
    let face = if t < 128 { mix(up, color, t * 2) } else { mix(color, down, t * 2 - 256) };
    let under = if bright { mix(on, [0; 3], 169) } else { mix(on, [255; 3], 154) };
    each(span, art, x, shown, |p, at, part| {
        let (full, lit) = art.at(at, line);
        put(p, under, part(if bright { full } else { (art.at(at, line - 1).1 as i32 * 230 / 256) as u8 }));
        put(p, face, part(lit));
    });
}

pub const SMALL: (i32, i32) = (BAR.w, BAR.h);

fn put<P: Pixel>(p: &mut P, color: Rgb, alpha: u8) {
    if alpha > 0 {
        *p = p.blend(color, alpha);
    }
}

/// The pixels of the span that `art` has, each with its column; `part` is an opacity while the
/// lettering appears.
fn each<P: Pixel>(span: &mut Span<P>, art: &Lettering, x: i32, shown: i32, mut f: impl FnMut(&mut P, i32, &dyn Fn(u8) -> u8)) {
    let part = move |alpha: u8| (alpha as i32 * shown.min(FULL) / FULL) as u8;
    let from = x.max(span.x);
    let to = (x + art.w).min(span.x + span.px.len() as i32);
    for at in from..to {
        f(&mut span.px[(at - span.x) as usize], at - x, &part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::look;
    use crate::ui::themes::{built_in, theme_at, THEME_NAMES};

    #[test]
    fn a_color_is_changed_only_where_it_cannot_be_read() {
        let purple = [0x81, 0x0F, 0x97];
        assert_eq!(readable(purple, [0xE8; 3]), purple);
        for on in [[0x10, 0x10, 0x20], [0x21, 0x60, 0xE8], [0x81, 0x0F, 0x97], [0x80; 3], [0xFF, 0xD0, 0x00]] {
            assert!(contrast(readable(purple, on), on) >= 30, "{on:?}");
        }
    }

    #[test]
    fn every_theme_has_a_bar_the_logo_is_read_in_and_rows_of_their_own_lines() {
        for place in 0..THEME_NAMES.len() as i32 {
            for dark in [false, true] {
                let style: &look::Style = built_in(theme_at(place), dark).1;
                // `look::Style::row`.
                assert!(style.row.shadow.is_none());
                let on = style.bar.fill[1];
                assert!(contrast(style.logo.bar, on) >= 30, "{} {dark}: {}", THEME_NAMES[place as usize], contrast(style.logo.bar, on));
            }
        }
    }

    #[test]
    fn the_lettering_is_whole() {
        for art in [&CENTER, &CENTER_LARGE, &BAR] {
            assert_eq!(art.px.len() as i32, art.w * art.h);
            // The face lies inside the letters.
            assert!(art.px.iter().all(|v| v & 15 <= (v >> 4) + 3));
        }
        assert!(BAR.h < crate::ui::widgets::STATUS);
    }
}
