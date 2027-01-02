//! GB-316: drawing from Rust, one screen line at a time, with a font kept in flash.
//!
//! A screen drawn with this keeps nothing in memory but its own data: no elements, no bindings, no
//! scene list. The caller composes each line of its rectangle in the line buffer that goes to the
//! FPGA, so there is no picture buffer either, and
//! nothing here allocates.
//!
//! The glyphs are those of the UI's fonts (`FONT12`, `FONT10`), rasterized the way Slint's compiler
//! embeds them, so text looks like the Text elements it replaces. The pixel
//! type is the caller's (`Argb1555` on the console).

/// One glyph of the table: `w` x `h` pixels, each row `(w + 7) / 8` bytes of `BITS` from `at`,
/// leftmost pixel in the top bit. `x` is the offset from the pen, `y` the offset below the top of the
/// line.
pub struct Glyph {
    pub cp: u16,
    pub advance: u8,
    pub w: u8,
    pub h: u8,
    pub x: i8,
    pub y: i8,
    pub at: u16,
}

/// A font of the UI at one size: its glyphs sorted by code point, and their bitmaps.
pub struct Font {
    pub line_height: i32,
    glyphs: &'static [Glyph],
    bits: &'static [u8],
}

mod font12 {
    use super::Glyph;
    include!("font12_data.rs");
}

mod font10 {
    use super::Glyph;
    include!("font10_data.rs");
}

mod font12b {
    use super::Glyph;
    include!("font12b_data.rs");
}

/// The bold face of the UI's font (`font-weight: 800`), for headings and labels.
pub static FONT12B: Font =
    Font { line_height: font12b::LINE_HEIGHT, glyphs: &font12b::GLYPHS, bits: &font12b::BITS };
/// "Ark Pixel 12px Prop latin" at 12 px: the UI's default font.
pub static FONT12: Font =
    Font { line_height: font12::LINE_HEIGHT, glyphs: &font12::GLYPHS, bits: &font12::BITS };
/// "Ark Pixel 10px Prop latin" at 10 px: the small font of the Cheats page.
pub static FONT10: Font =
    Font { line_height: font10::LINE_HEIGHT, glyphs: &font10::GLYPHS, bits: &font10::BITS };

impl Font {
    /// The code points of the table (for the harness's check against Slint).
    pub fn chars(&self) -> impl Iterator<Item = char> + '_ {
        self.glyphs.iter().filter_map(|g| char::from_u32(g.cp as u32))
    }

    /// The glyph of a character; `?` stands in for one the font does not have.
    pub fn glyph(&self, c: char) -> Option<&'static Glyph> {
        let find = |c: char| {
            let cp = u16::try_from(c as u32).ok()?;
            self.glyphs.binary_search_by_key(&cp, |g| g.cp).ok().map(|i| &self.glyphs[i])
        };
        find(c).or_else(|| find('?'))
    }

    pub fn advance(&self, c: char) -> i32 {
        self.glyph(c).map_or(0, |g| g.advance as i32)
    }

    pub fn text_width(&self, text: &str) -> i32 {
        text.chars().map(|c| self.advance(c)).sum()
    }

    /// How much of `text` to draw in `max_width`: all of it, or the longest start that leaves room for
    /// "…" (true: draw the "…" after it).
    pub fn fit<'a>(&self, text: &'a str, max_width: i32) -> (&'a str, bool) {
        if self.text_width(text) <= max_width {
            return (text, false);
        }
        let limit = max_width - self.advance('…');
        let mut used = 0;
        for (at, c) in text.char_indices() {
            used += self.advance(c);
            if used > limit {
                return (&text[..at], true);
            }
        }
        (text, true)
    }

    /// The next line of `text` wrapped at spaces to `max_width`, and the rest. The spaces at the break
    /// belong to neither. A word wider than the line stays whole.
    pub fn wrap<'a>(&self, text: &'a str, max_width: i32) -> (&'a str, &'a str) {
        let mut width = 0;
        // The last place to break: the end of a word, and the start of the next one.
        let mut last: Option<(usize, usize)> = None;
        let mut spaces: Option<usize> = None;
        for (at, c) in text.char_indices() {
            if c == '\n' {
                return (&text[..spaces.unwrap_or(at)], &text[at + 1..]);
            }
            if c == ' ' {
                spaces.get_or_insert(at);
            } else if let Some(end) = spaces.take() {
                if end > 0 {
                    last = Some((end, at));
                }
            }
            width += self.advance(c);
            if c != ' ' && width > max_width {
                if let Some((end, next)) = last {
                    return (&text[..end], &text[next..]);
                }
            }
        }
        (text, "")
    }
}

/// A short text built without the heap (`write!`); what does not fit is left out.
pub struct StackStr<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackStr<N> {
    pub const fn new() -> Self {
        StackStr { buf: [0; N], len: 0 }
    }

    pub fn as_str(&self) -> &str {
        // Only whole characters are ever copied in.
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl<const N: usize> core::fmt::Write for StackStr<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for c in s.chars() {
            let n = c.len_utf8();
            if self.len + n > N {
                break;
            }
            c.encode_utf8(&mut self.buf[self.len..self.len + n]);
            self.len += n;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn inset(&self, by: i32) -> Rect {
        Rect::new(self.x + by, self.y + by, self.w - 2 * by, self.h - 2 * by)
    }

    pub fn intersect(&self, other: &Rect) -> Rect {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        Rect::new(x, y, self.right().min(other.right()) - x, self.bottom().min(other.bottom()) - y)
    }

    pub fn has_line(&self, y: i32) -> bool {
        y >= self.y && y < self.bottom()
    }
}

/// A pixel that colors can be mixed into: for the few things that are not drawn in the theme's own
/// colors (pictures with soft edges, marks in a fixed color).
pub trait Pixel: Copy {
    fn from_rgb(r: u8, g: u8, b: u8) -> Self;
    /// This pixel with a color put over it: red, green and blue already multiplied by the
    /// opacity, which comes last (0..=255).
    fn blend_pre(self, rgba: [u8; 4]) -> Self;
    /// This pixel with a color put over it, `alpha` (0..=255) opaque.
    fn blend(self, rgb: [u8; 3], alpha: u8) -> Self {
        let part = |c: u8| (c as u16 * alpha as u16 / 255) as u8;
        self.blend_pre([part(rgb[0]), part(rgb[1]), part(rgb[2]), alpha])
    }
}

/// For the tests: the color's red, when it is more opaque than not.
#[cfg(test)]
impl Pixel for u8 {
    fn from_rgb(r: u8, _: u8, _: u8) -> Self {
        r
    }

    fn blend_pre(self, rgba: [u8; 4]) -> Self {
        if rgba[3] >= 128 {
            rgba[0]
        } else {
            self
        }
    }
}

/// A rectangle with round corners on this line: `radius` of its top left, top right, bottom right
/// and bottom left corners, a border `border` pixels wide (0: none) and what is inside it, both as
/// colors for `Pixel::blend_pre` (an opacity of 0: nothing).
///
/// The edges are softened exactly as the software renderer of Slint 1.12 did
/// (`draw_rounded_rectangle_line`, i-slint-core, GPL-3.0), from which this is taken, so that what
/// Slint used to draw here looks the same.
pub fn rounded<P: Pixel>(span: &mut Span<P>, rect: Rect, radius: [i32; 4], border: i32, border_color: [u8; 4], inner: [u8; 4]) {
    if rect.is_empty() || !rect.has_line(span.y) {
        return;
    }
    // Lengths in sixteenths of a pixel.
    const ONE: u32 = 1 << 4;
    let sh = |v: i32| (v.max(0) as u32) << 4;
    let floor = |v: u32| (v >> 4) as i32;
    let ceil = |v: u32| ((v + ONE - 1) >> 4) as i32;
    let width = rect.w;
    let y1 = span.y - rect.y;
    let y2 = rect.bottom() - span.y - 1;
    let y = y1.min(y2);
    let b = sh(border);
    let mut put = |span: &mut Span<P>, x: i32, color: [u8; 4]| {
        let at = rect.x + x - span.x;
        if x >= 0 && x < width && at >= 0 && (at as usize) < span.px.len() {
            let p = &mut span.px[at as usize];
            *p = p.blend_pre(color);
        }
    };
    let scale = |c: [u8; 4], by: u32| c.map(|v| (v as u32 * by / 255) as u8);
    // From the first color (0) to the second (255).
    let mix = |a: u32, c1: [u8; 4], c2: [u8; 4]| {
        let b = 255 - a;
        let m = a * c2[3] as u32 + b * c1[3] as u32;
        if m == 0 {
            return [0; 4];
        }
        let part = |i: usize| ((b * c1[i] as u32 + a * c2[i] as u32) / 255) as u8;
        [part(0), part(1), part(2), (m / 255) as u8]
    };
    // Where the curve crosses the top and the bottom of this line, for the outer edge (x1, x2) and
    // the inner edge of the border (x3, x4), from the side of the corner.
    let curve = |r: i32, y: i32| {
        let r = sh(r);
        let y = r - sh(y);
        // The whole part of a square root.
        let root = |v: u32| {
            let (mut rest, mut root, mut bit) = (v, 0u32, 1u32 << 30);
            while bit > v {
                bit >>= 2;
            }
            while bit != 0 {
                if rest >= root + bit {
                    rest -= root + bit;
                    root = (root >> 1) + bit;
                } else {
                    root >>= 1;
                }
                bit >>= 2;
            }
            root
        };
        let x2 = r - root((r * r).saturating_sub(y * y));
        let x1 = r - root((r * r).saturating_sub((y - ONE) * (y - ONE)));
        let r2 = r.saturating_sub(b);
        let x4 = r - root((r2 * r2).saturating_sub(y * y));
        let x3 = r - root((r2 * r2).saturating_sub((y - ONE) * (y - ONE)));
        (x1, x2, x3, x4)
    };
    let rev = |x: u32| sh(width).saturating_sub(x);
    let [top_left, top_right, bottom_right, bottom_left] = radius;
    let flat = (0, 0, b, b);
    let (x1, x2, x3, x4, x5, x6, x7, x8) = if radius.iter().all(|&r| r == top_left) {
        let (x1, x2, x3, x4) = if y < top_left { curve(top_left, y) } else { flat };
        (x1, x2, x3, x4, rev(x4), rev(x3), rev(x2), rev(x1))
    } else {
        let (x1, x2, x3, x4) = if y1 < top_left {
            curve(top_left, y)
        } else if y2 < bottom_left {
            curve(bottom_left, y)
        } else {
            flat
        };
        let right = if y1 < top_right {
            curve(top_right, y)
        } else if y2 < bottom_right {
            curve(bottom_right, y)
        } else {
            flat
        };
        (x1, x2, x3, x4, rev(right.3), rev(right.2), rev(right.1), rev(right.0))
    };
    // How much of each pixel between two crossings is covered (0..=255), going linearly.
    let soft = |span: &mut Span<P>, from: u32, to: u32, color: &dyn Fn(u32) -> [u8; 4], put: &mut dyn FnMut(&mut Span<P>, i32, [u8; 4])| {
        for x in floor(from)..ceil(to) {
            let cover = ((ONE + sh(x) - from) << 8) / (ONE + to - from);
            put(span, x, color(cover));
        }
    };
    let solid = |span: &mut Span<P>, from: i32, to: i32, color: [u8; 4], put: &mut dyn FnMut(&mut Span<P>, i32, [u8; 4])| {
        for x in from.max(0)..to.min(width) {
            put(span, x, color);
        }
    };
    let edge = if border == 0 { inner } else { border_color };
    soft(span, x1, x2, &|cover| scale(edge, cover), &mut put);
    if y < border {
        solid(span, ceil(x2), floor(x7), border_color, &mut put);
    } else {
        if border > 0 {
            if ONE + x2 <= x3 {
                solid(span, ceil(x2), floor(x3), border_color, &mut put);
            }
            soft(span, x3, x4, &|cover| mix(cover, border_color, inner), &mut put);
        }
        if inner[3] > 0 {
            solid(span, ceil(x4), floor(x5), inner, &mut put);
        }
        if border > 0 {
            soft(span, x5, x6, &|cover| mix(cover, inner, border_color), &mut put);
            if ONE + x6 <= x7 {
                solid(span, ceil(x6), floor(x7), border_color, &mut put);
            }
        }
    }
    soft(span, x7, x8, &|cover| scale(edge, 255 - cover.min(255)), &mut put);
}

/// A piece of one screen line: `px[0]` is the pixel at column `x` of line `y`.
/// How far a round corner of `radius` cuts into the row `d` rows from the edge. No mixing with what
/// is under it: a pixel is in or out, as the rest of the pixel font.
pub fn corner(radius: i32, d: i32) -> i32 {
    if d < 0 || d >= radius {
        return 0;
    }
    let (r, dy) = (radius as f32, (radius - d) as f32 - 0.5);
    (r - (r * r - dy * dy).sqrt()).round() as i32
}

pub struct Span<'a, P> {
    pub y: i32,
    pub x: i32,
    pub px: &'a mut [P],
}

impl<P: Copy> Span<'_, P> {
    /// Columns `x0 .. x1` of this line.
    fn run(&mut self, x0: i32, x1: i32, color: P) {
        let a = (x0 - self.x).max(0);
        let b = (x1 - self.x).min(self.px.len() as i32);
        if a < b {
            self.px[a as usize..b as usize].fill(color);
        }
    }

    pub fn fill(&mut self, rect: Rect, color: P) {
        if rect.has_line(self.y) {
            self.run(rect.x, rect.right(), color);
        }
    }

    /// A 1 px frame just inside `rect`.
    pub fn frame(&mut self, rect: Rect, color: P) {
        if rect.is_empty() || !rect.has_line(self.y) {
            return;
        }
        if self.y == rect.y || self.y == rect.bottom() - 1 {
            self.run(rect.x, rect.right(), color);
        } else {
            self.run(rect.x, rect.x + 1, color);
            self.run(rect.right() - 1, rect.right(), color);
        }
    }

    /// GB-437: this line has a part of a text at `top`. Measuring a text on every line of the screen
    /// took longer than drawing it.
    fn has_text(&self, font: &Font, top: i32, clip: Rect) -> bool {
        (top..top + font.line_height).contains(&self.y) && clip.has_line(self.y)
    }

    /// `text` cut with "…" to `width` and centered in it, its line box starting at `top`.
    pub fn text_centered(&mut self, font: &Font, x: i32, width: i32, top: i32, text: &str, color: P, clip: Rect) {
        if !self.has_text(font, top, clip) {
            return;
        }
        let (start, cut) = font.fit(text, width);
        let used = font.text_width(start) + if cut { font.advance('…') } else { 0 };
        let pen = self.text(font, x + (width - used) / 2, top, start, color, clip);
        if cut {
            self.text(font, pen, top, "…", color, clip);
        }
    }

    /// As `text_centered`, with an odd pixel left over put to the left of the text: where Slint's
    /// Text elements of the main UI put it.
    pub fn text_middle(&mut self, font: &Font, x: i32, width: i32, top: i32, text: &str, color: P, clip: Rect) {
        if !self.has_text(font, top, clip) {
            return;
        }
        let (start, cut) = font.fit(text, width);
        let used = font.text_width(start) + if cut { font.advance('…') } else { 0 };
        let pen = self.text(font, x + (width - used + 1).div_euclid(2), top, start, color, clip);
        if cut {
            self.text(font, pen, top, "…", color, clip);
        }
    }

    /// `text` cut with "…" to `width`, from `x`.
    pub fn text_fit(&mut self, font: &Font, x: i32, width: i32, top: i32, text: &str, color: P, clip: Rect) {
        if !self.has_text(font, top, clip) {
            return;
        }
        let (start, cut) = font.fit(text, width);
        let pen = self.text(font, x, top, start, color, clip);
        if cut {
            self.text(font, pen, top, "…", color, clip);
        }
    }

    /// `text` cut with "…" to `width`, ending at `x + width`.
    pub fn text_right(&mut self, font: &Font, x: i32, width: i32, top: i32, text: &str, color: P, clip: Rect) {
        if !self.has_text(font, top, clip) {
            return;
        }
        let (start, cut) = font.fit(text, width);
        let used = font.text_width(start) + if cut { font.advance('…') } else { 0 };
        let pen = self.text(font, x + width - used, top, start, color, clip);
        if cut {
            self.text(font, pen, top, "…", color, clip);
        }
    }

    /// A box with round corners (`radius` at most half its smaller side).
    pub fn pill(&mut self, rect: Rect, radius: i32, color: P) {
        if rect.has_line(self.y) {
            let cut = corner(radius, (self.y - rect.y).min(rect.bottom() - 1 - self.y));
            self.run(rect.x + cut, rect.right() - cut, color);
        }
    }

    /// A box: `fill` with a 1 px frame of `border`.
    pub fn panel(&mut self, rect: Rect, fill: P, border: P) {
        self.fill(rect, fill);
        self.frame(rect, border);
    }

    /// A bitmap of up to 16 columns, one word per row, leftmost pixel in the top bit.
    pub fn bitmap16(&mut self, x: i32, top: i32, width: i32, rows: &[u16], color: P, clip: Rect) {
        let row = self.y - top;
        if row < 0 || row >= rows.len() as i32 || !clip.has_line(self.y) {
            return;
        }
        let bits = rows[row as usize];
        for i in 0..width.min(16) {
            if bits & (0x8000 >> i) != 0 && x + i >= clip.x && x + i < clip.right() {
                self.run(x + i, x + i + 1, color);
            }
        }
    }

    /// A bitmap of up to 8 columns, one byte per row, leftmost pixel in the top bit.
    pub fn bitmap(&mut self, x: i32, top: i32, width: i32, rows: &[u8], color: P, clip: Rect) {
        let row = self.y - top;
        if row < 0 || row >= rows.len() as i32 || !clip.has_line(self.y) {
            return;
        }
        let bits = rows[row as usize];
        for i in 0..width.min(8) {
            if bits & (0x80 >> i) != 0 && x + i >= clip.x && x + i < clip.right() {
                self.run(x + i, x + i + 1, color);
            }
        }
    }

    /// GB-391: one character `scale` times its size, in the middle of `rect`.
    pub fn glyph_big(&mut self, font: &Font, c: char, scale: i32, rect: Rect, color: P) {
        let Some(g) = font.glyph(c) else { return };
        let (w, h) = (g.w as i32 * scale, g.h as i32 * scale);
        let (left, top) = (rect.x + (rect.w - w) / 2, rect.y + (rect.h - h) / 2);
        if scale <= 0 || self.y < top || self.y >= top + h {
            return;
        }
        let at = g.at as usize + ((self.y - top) / scale) as usize * ((g.w as usize + 7) / 8);
        for i in 0..g.w as i32 {
            if font.bits[at + (i as usize >> 3)] & (0x80 >> (i & 7)) != 0 {
                self.fill(Rect::new(left + i * scale, self.y, scale, 1), color);
            }
        }
    }

    /// One line of `text`, its line box starting at (`x`, `top`). Returns the pen position after it.
    pub fn text(&mut self, font: &Font, x: i32, top: i32, text: &str, color: P, clip: Rect) -> i32 {
        self.text_with(font, x, top, text, clip, |p| *p = color)
    }

    /// As `text`, with each pixel of the text changed by `put` (to mix a color into what is there).
    pub fn text_with(&mut self, font: &Font, x: i32, top: i32, text: &str, clip: Rect, mut put: impl FnMut(&mut P)) -> i32 {
        let row = self.y - top;
        let mut pen = x;
        if row < 0 || row >= font.line_height || !clip.has_line(self.y) {
            return pen + font.text_width(text);
        }
        let left = clip.x.max(self.x);
        let right = clip.right().min(self.x + self.px.len() as i32);
        for c in text.chars() {
            let Some(g) = font.glyph(c) else { continue };
            let gx = pen + g.x as i32;
            let gy = row - g.y as i32;
            pen += g.advance as i32;
            if gy < 0 || gy >= g.h as i32 || gx >= right || gx + g.w as i32 <= left {
                continue;
            }
            let row_bytes = (g.w as usize + 7) / 8;
            let at = g.at as usize + gy as usize * row_bytes;
            for i in 0..g.w as i32 {
                let px = gx + i;
                if px >= left && px < right && font.bits[at + (i as usize >> 3)] & (0x80 >> (i & 7)) != 0 {
                    put(&mut self.px[(px - self.x) as usize]);
                }
            }
        }
        pen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rounded_line(rect: Rect, radius: [i32; 4], border: i32, y: i32) -> [u8; 32] {
        let mut px = [0u8; 32];
        rounded(&mut Span { y, x: 0, px: &mut px }, rect, radius, border, [1, 0, 0, 255], [2, 0, 0, 255]);
        px
    }

    #[test]
    fn a_rounded_rectangle_without_corners_is_a_frame() {
        let rect = Rect::new(4, 2, 10, 6);
        assert_eq!(rounded_line(rect, [0; 4], 1, 1), [0; 32]);
        assert_eq!(rounded_line(rect, [0; 4], 1, 8), [0; 32]);
        for y in [2, 7] {
            let row = rounded_line(rect, [0; 4], 1, y);
            assert_eq!(row[3..15], [0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0]);
        }
        let row = rounded_line(rect, [0; 4], 1, 4);
        assert_eq!(row[3..15], [0, 1, 2, 2, 2, 2, 2, 2, 2, 2, 1, 0]);
    }

    #[test]
    fn round_corners_are_cut_and_mirror_each_other() {
        let rect = Rect::new(4, 2, 16, 16);
        let top = rounded_line(rect, [6; 4], 1, 2);
        assert_eq!(top[4], 0);
        assert_eq!(top[19], 0);
        assert_ne!(top[11], 0);
        let mut back = top;
        back[4..20].reverse();
        assert_eq!(top, back);
        assert_eq!(top, rounded_line(rect, [6; 4], 1, 17));
        // Only the corners named are round.
        let top = rounded_line(rect, [6, 0, 0, 0], 1, 2);
        assert_eq!((top[4], top[19]), (0, 1));
        let bottom = rounded_line(rect, [6, 0, 0, 0], 1, 17);
        assert_eq!((bottom[4], bottom[19]), (1, 1));
    }

    #[test]
    fn a_rounded_rectangle_draws_only_its_part_of_a_piece_of_a_line() {
        let rect = Rect::new(4, 2, 16, 16);
        let whole = rounded_line(rect, [6; 4], 1, 9);
        let mut px = [0u8; 8];
        rounded(&mut Span { y: 9, x: 10, px: &mut px }, rect, [6; 4], 1, [1, 0, 0, 255], [2, 0, 0, 255]);
        assert_eq!(px, whole[10..18]);
    }
}
