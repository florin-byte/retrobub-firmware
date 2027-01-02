//! GB-437: how the menus are drawn, beside their colors: flat, flat with panels under the text
//! (an older theme over a wallpaper), or with the boxes of a style: gradients, a light line, a
//! shadow. All of it is worked out line by line; nothing is kept in memory.

use super::draw::{corner, Font, Pixel, Rect, Span};
use super::logo::Logo;
use super::widgets::Colors;

pub type Rgb = [u8; 3];

const fn hex(v: u32) -> Rgb {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// Colors from the top to the bottom of a box: at its top, just above the middle, just below it
/// (where gloss breaks) and at its bottom.
pub type Fill = [Rgb; 4];

const fn even(top: u32, bottom: u32) -> Fill {
    let (a, b) = (hex(top), hex(bottom));
    let mid = [((a[0] as u16 + b[0] as u16) / 2) as u8, ((a[1] as u16 + b[1] as u16) / 2) as u8, ((a[2] as u16 + b[2] as u16) / 2) as u8];
    [a, mid, mid, b]
}

const fn flat(color: u32) -> Fill {
    even(color, color)
}

const fn four(a: u32, b: u32, c: u32, d: u32) -> Fill {
    [hex(a), hex(b), hex(c), hex(d)]
}

/// The color of `fill` at `at` of `of`.
pub fn shade(fill: &Fill, at: i32, of: i32) -> Rgb {
    let t = if of > 0 { (at * 256 / of).clamp(0, 256) } else { 0 };
    let (from, to, t) = match t {
        0..=120 => (fill[0], fill[1], t * 256 / 120),
        121..=127 => (fill[1], fill[2], 256),
        _ => (fill[2], fill[3], (t - 128) * 2),
    };
    core::array::from_fn(|i| (from[i] as i32 + (to[i] as i32 - from[i] as i32) * t / 256) as u8)
}

/// How a box is drawn. Every line of it is 1 px.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Paint {
    pub fill: Fill,
    /// How opaque the fill is; the lines around it always are.
    pub alpha: u8,
    pub border: Option<Rgb>,
    /// The light line under the top border.
    pub light: Option<Rgb>,
    /// One line, under the box.
    pub shadow: Option<Rgb>,
    /// Two columns inside the left border.
    pub edge: Option<Rgb>,
    /// A strip along the top.
    pub lid: Option<Rgb>,
    pub radius: i32,
}

impl Paint {
    const fn new(fill: Fill, radius: i32) -> Self {
        Paint { fill, alpha: 255, border: None, light: None, shadow: None, edge: None, lid: None, radius }
    }

    const fn lines(self, border: u32, light: u32) -> Self {
        Paint { border: Some(hex(border)), light: Some(hex(light)), ..self }
    }

    const fn border(self, border: u32) -> Self {
        Paint { border: Some(hex(border)), ..self }
    }

    const fn light(self, light: u32) -> Self {
        Paint { light: Some(hex(light)), ..self }
    }

    const fn shadow(self, shadow: u32) -> Self {
        Paint { shadow: Some(hex(shadow)), ..self }
    }

    const fn edge(self, edge: u32) -> Self {
        Paint { edge: Some(hex(edge)), ..self }
    }

    const fn lid(self, lid: u32) -> Self {
        Paint { lid: Some(hex(lid)), ..self }
    }

    const fn glass(self, alpha: u8) -> Self {
        Paint { alpha, ..self }
    }

    const fn round(self, radius: i32) -> Self {
        Paint { radius, ..self }
    }
}

fn solid<P: Pixel>(c: Rgb) -> P {
    P::from_rgb(c[0], c[1], c[2])
}

/// This line of a box. Its shadow is one line below `rect`.
pub fn draw<P: Pixel>(span: &mut Span<P>, rect: Rect, paint: &Paint) {
    if rect.is_empty() || span.y < rect.y || span.y > rect.bottom() {
        return;
    }
    let radius = paint.radius.min(rect.h / 2).min(rect.w / 2);
    let cut = |line: i32| corner(radius, line.min(rect.h - 1 - line));
    let line = span.y - rect.y;
    let run = |span: &mut Span<P>, x0: i32, x1: i32, color: Rgb| span.fill(Rect::new(x0, span.y, x1 - x0, 1), solid(color));
    if let Some(shadow) = paint.shadow.filter(|_| line > rect.h / 2) {
        // The same shape one line lower, where the box does not cover it.
        let (out, own) = (cut(line - 1), if line < rect.h { cut(line) } else { rect.w / 2 });
        run(span, rect.x + out, rect.x + own, shadow);
        run(span, rect.right() - own, rect.right() - out, shadow);
        if line == rect.h && rect.w % 2 != 0 {
            run(span, rect.x + own, rect.x + own + 1, shadow);
        }
    }
    if line == rect.h {
        return;
    }
    let own = cut(line);
    let (mut left, mut right) = (rect.x + own, rect.right() - own);
    let inset = paint.border.is_some() as i32;
    let edge_line = line.min(rect.h - 1 - line);
    if let Some(border) = paint.border {
        if edge_line == 0 {
            return run(span, left, right, border);
        }
        // As far in as the line nearer to the edge begins, so that the corner is closed.
        let wide = (corner(radius, edge_line - 1) - own).max(1);
        run(span, left, left + wide, border);
        run(span, right - wide, right, border);
        (left, right) = (left + wide, right - wide);
    }
    if let (Some(light), true) = (paint.light, line == inset) {
        return run(span, left, right, light);
    }
    if let (Some(lid), true) = (paint.lid, line < 5) {
        return run(span, left, right, if line == 4 { paint.border.unwrap_or(lid) } else { lid });
    }
    let color = shade(&paint.fill, line - inset, rect.h - 1 - 2 * inset);
    if paint.alpha == 255 {
        run(span, left, right, color);
    } else {
        let part = |c: u8| (c as u16 * paint.alpha as u16 / 255) as u8;
        let over = [part(color[0]), part(color[1]), part(color[2]), paint.alpha];
        let from = (left - span.x).clamp(0, span.px.len() as i32) as usize;
        let to = (right - span.x).clamp(from as i32, span.px.len() as i32) as usize;
        for p in &mut span.px[from..to] {
            *p = p.blend_pre(over);
        }
    }
    if let (Some(edge), true) = (paint.edge, edge_line > inset) {
        run(span, left, left + 2, edge);
    }
}

/// A text's color, and the shadow one pixel right and below it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ink {
    pub text: Rgb,
    pub shadow: Option<Rgb>,
}

const fn ink(text: u32) -> Ink {
    Ink { text: hex(text), shadow: None }
}

const fn cast(text: u32, shadow: u32) -> Ink {
    Ink { text: hex(text), shadow: Some(hex(shadow)) }
}

const fn logo(top: u32, bottom: u32, outline: u32, bar: u32) -> Logo {
    Logo { top: hex(top), bottom: hex(bottom), outline: hex(outline), bar: hex(bar) }
}

/// The boxes of a theme with a style of its own.
#[derive(PartialEq, Eq, Debug)]
pub struct Style {
    /// Behind the menus when there is no wallpaper: the sky down to the horizon, then the ground.
    pub land: Fill,
    /// What the wallpaper is mixed with, and how much of it is left, in eighths.
    pub tint: (Rgb, u32),
    pub bar: Paint,
    /// The last line of the status bar.
    pub bar_line: Rgb,
    pub bar_ink: Ink,
    /// Under the picture of a console.
    pub card: Paint,
    pub panel: Paint,
    pub panel_ink: Ink,
    /// Under the name of a console; none: the name is on the card.
    pub caption: Option<(Paint, Ink)>,
    /// The selected row, and the line between two others.
    /// Without a shadow: that is a line lower, in the next row, which is not drawn again with this one.
    pub row: Paint,
    pub row_ink: Ink,
    pub row_line: Option<Rgb>,
    /// Under the console of a row.
    pub tag: Option<Paint>,
    /// A hint of a button, and the name of the button in it; then the same for A.
    pub hint: Paint,
    pub hint_ink: Ink,
    pub key: Rgb,
    pub key_ink: Rgb,
    pub go: Paint,
    pub go_ink: Ink,
    pub go_key: Rgb,
    pub go_key_ink: Rgb,
    /// The scrollbar.
    pub track: Rgb,
    pub thumb: Rgb,
    /// The dots of a row of things, the one that is shown, and what is under them.
    pub dot: Rgb,
    pub dot_on: Rgb,
    pub dots: Option<Paint>,
    /// What is drawn straight on the wallpaper.
    pub arrow: Rgb,
    pub logo: Logo,
    /// It has no colors but its own: not those of the consoles in the Games screen.
    pub mono: bool,
}

/// How the screen is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Flat,
    /// An older theme over a wallpaper.
    Panels,
    Styled(&'static Style),
}

impl Look {
    /// Something is behind the screen: it does not fill its background.
    pub fn backdrop(&self) -> bool {
        *self != Look::Flat
    }

    pub fn style(&self) -> Option<&'static Style> {
        match self {
            Look::Styled(style) => Some(style),
            _ => None,
        }
    }

    /// A box under text, unless the background is plain.
    pub fn panel<P>(&self, c: &Colors<P>) -> Option<Paint> {
        match self {
            Look::Flat => None,
            Look::Panels => Some(Paint { fill: [c.bg_rgb; 4], ..Paint::new(flat(0), 6).glass(PANEL) }),
            Look::Styled(style) => Some(style.panel),
        }
    }

    /// The box under the name of a console, and how the name is written. None: no box of its own.
    pub fn caption<P>(&self, c: &Colors<P>) -> Option<(Paint, Option<Ink>)> {
        match self {
            Look::Flat => None,
            Look::Panels => self.panel(c).map(|paint| (paint, None)),
            Look::Styled(style) => style.caption.map(|(paint, ink)| (paint, Some(ink))),
        }
    }
}

/// How opaque the panels of an older theme are.
const PANEL: u8 = 0xC8;

/// One line of text, cut with "…" to `width`: from `x` (`place` 0), in the middle (1) or up to the
/// right (2).
#[allow(clippy::too_many_arguments)]
pub fn write<P: Pixel>(span: &mut Span<P>, font: &Font, x: i32, width: i32, top: i32, text: &str, ink: &Ink, place: u8, clip: Rect) {
    let put = match place {
        0 => Span::text_fit,
        1 => Span::text_middle,
        _ => Span::text_right,
    };
    if let Some(shadow) = ink.shadow {
        put(span, font, x + 1, width, top + 1, text, solid(shadow), clip);
    }
    put(span, font, x, width, top, text, solid(ink.text), clip);
}

pub fn rgb<P: Pixel>(c: Rgb) -> P {
    solid(c)
}

// The styles were drawn for a green hill under a blue sky; each has a version for the night.

const ROYAL_BLUE: Fill = four(0x498BFF, 0x2A68EE, 0x2160E8, 0x1245BA);
const ROYAL_CREAM: Paint = Paint::new(even(0xFFFDF2, 0xE8DFC8), 4).lines(0x153B83, 0xFFFFFF).shadow(0x102A5C);
const ROYAL_NAVY: Fill = four(0x315BB5, 0x274C98, 0x23458D, 0x172F64);
const ROYAL_SLATE: Paint = Paint::new(even(0x34394A, 0x252B3A), 4).lines(0x101E3B, 0x596278).shadow(0x080F20);

pub static ROYAL: Style = Style {
    land: four(0x2F7BE8, 0xBFE0FF, 0x7CC242, 0x3F8A22),
    tint: ([0; 3], 8),
    bar: Paint { light: Some(hex(0xA9D0FF)), ..Paint::new(ROYAL_BLUE, 0) },
    bar_line: hex(0x153B83),
    bar_ink: cast(0xFFFFFF, 0x102A5C),
    card: ROYAL_CREAM.round(5).edge(0xFF982E),
    panel: ROYAL_CREAM,
    panel_ink: ink(0x17294A),
    caption: None,
    row: Paint::new(ROYAL_BLUE, 2).lines(0x153B83, 0xA9D0FF).edge(0xFF982E),
    row_ink: cast(0xFFFFFF, 0x102A5C),
    row_line: Some(hex(0xC9BEA3)),
    tag: Some(Paint::new(flat(0xC9BEA3), 2).glass(0x8C)),
    hint: ROYAL_CREAM.round(6),
    hint_ink: ink(0x17294A),
    key: hex(0x153B83),
    key_ink: hex(0xFFFFFF),
    go: Paint::new(even(0x91ED58, 0x32951B), 6).lines(0x246A1B, 0xCCFFA0).shadow(0x102A5C),
    go_ink: ink(0x102A17),
    go_key: hex(0x246A1B),
    go_key_ink: hex(0xFFFFFF),
    track: hex(0xC9BEA3),
    thumb: hex(0x2160E8),
    dot: hex(0x43516A),
    dot_on: hex(0xFF982E),
    dots: Some(ROYAL_CREAM),
    arrow: hex(0xFFFFFF),
    logo: logo(0xD9F4FF, 0x2365E8, 0x102956, 0xFFCB52),
    mono: false,
};

pub static ROYAL_NIGHT: Style = Style {
    land: four(0x0B1A3A, 0x2A4A7C, 0x2C4A2A, 0x14261A),
    tint: (hex(0x102A5C), 4),
    bar: Paint { light: Some(hex(0x688CCA)), ..Paint::new(ROYAL_NAVY, 0) },
    bar_line: hex(0x101E3B),
    bar_ink: cast(0xF2EBD9, 0x080F20),
    card: ROYAL_SLATE.round(5).edge(0xEFA04B),
    panel: ROYAL_SLATE,
    panel_ink: ink(0xF2EBD9),
    caption: None,
    row: Paint::new(ROYAL_NAVY, 2).lines(0x101E3B, 0x688CCA).edge(0xEFA04B),
    row_ink: cast(0xF2EBD9, 0x080F20),
    row_line: Some(hex(0x485166)),
    tag: Some(Paint::new(flat(0x485166), 2).glass(0x8C)),
    hint: ROYAL_SLATE.round(6),
    hint_ink: ink(0xF2EBD9),
    key: hex(0x101E3B),
    key_ink: hex(0xF2EBD9),
    go: Paint::new(even(0x6DAA42, 0x315F28), 6).lines(0x1A3521, 0xA0CF75).shadow(0x080F20),
    go_ink: cast(0xFFFFFF, 0x1A3521),
    go_key: hex(0x1A3521),
    go_key_ink: hex(0xF2EBD9),
    track: hex(0x485166),
    thumb: hex(0x688CCA),
    dot: hex(0x8E98AC),
    dot_on: hex(0xEFA04B),
    dots: Some(ROYAL_SLATE),
    arrow: hex(0xF2EBD9),
    logo: logo(0xAECDF2, 0x3459AF, 0x101C3B, 0xFFBE5C),
    mono: false,
};

const GLASS_DARK: Paint = Paint::new(even(0x326D86, 0x164B64), 0);
const GLASS_PALE: Paint = Paint::new(even(0xF4FDFF, 0xD5EFF7), 5).lines(0x497E95, 0xF4FDFF).glass(0xC2);
const GLASS_AQUA: Paint = Paint::new(four(0x8FE3EC, 0x3FB9C9, 0x1F97A8, 0x147F92), 4).lines(0x164B64, 0xF4FDFF);
const GLASS_DEEP: Paint = Paint::new(even(0x1D3D56, 0x102A40), 0);
const GLASS_SMOKE: Paint = Paint::new(even(0x40667D, 0x24465E), 5).lines(0x668CA0, 0xD5EAF4).glass(0xDC);
const GLASS_SEA: Paint = Paint::new(four(0x539FAE, 0x317C90, 0x225C74, 0x18495F), 4).lines(0x668CA0, 0xD5EAF4);

pub static GLASS: Style = Style {
    land: four(0x3A9CE8, 0xD6F2FF, 0x9AD45A, 0x4C9A38),
    tint: ([0; 3], 8),
    bar: Paint { light: Some(hex(0xB7F6FA)), ..GLASS_DARK.glass(0xE0) },
    bar_line: hex(0x103346),
    bar_ink: cast(0xF4FDFF, 0x103346),
    card: GLASS_PALE.round(6).glass(0xB8),
    panel: GLASS_PALE,
    panel_ink: ink(0x103346),
    caption: Some((GLASS_DARK.round(4).lines(0x164B64, 0xB7F6FA).glass(0xE0), cast(0xF4FDFF, 0x103346))),
    row: GLASS_AQUA.edge(0x8BD34F),
    row_ink: cast(0xFFFFFF, 0x103346),
    row_line: None,
    tag: None,
    hint: GLASS_AQUA.round(6).shadow(0x103346),
    hint_ink: cast(0xFFFFFF, 0x103346),
    key: hex(0x164B64),
    key_ink: hex(0xF4FDFF),
    go: GLASS_AQUA.round(6).shadow(0x103346),
    go_ink: cast(0xFFFFFF, 0x103346),
    go_key: hex(0x164B64),
    go_key_ink: hex(0xF4FDFF),
    track: hex(0x326D86),
    thumb: hex(0x8BD34F),
    dot: hex(0xF4FDFF),
    dot_on: hex(0x8BD34F),
    dots: Some(GLASS_DARK.round(4).glass(0xC0)),
    arrow: hex(0xF4FDFF),
    logo: logo(0xDCF9FA, 0x168C9D, 0x124451, 0x9FF0F6),
    mono: false,
};

pub static GLASS_NIGHT: Style = Style {
    land: four(0x071626, 0x24465E, 0x2A4A34, 0x102418),
    tint: (hex(0x081C32), 4),
    bar: Paint { light: Some(hex(0x668CA0)), ..GLASS_DEEP.glass(0xF0) },
    bar_line: hex(0x071626),
    bar_ink: cast(0xD5EAF4, 0x071626),
    card: GLASS_SMOKE.round(6),
    panel: GLASS_SMOKE,
    panel_ink: ink(0xD5EAF4),
    caption: Some((GLASS_DEEP.round(4).lines(0x668CA0, 0x668CA0).glass(0xE8), cast(0xD5EAF4, 0x071626))),
    row: GLASS_SEA.edge(0x9FCF70),
    row_ink: cast(0xFFFFFF, 0x071626),
    row_line: None,
    tag: None,
    hint: GLASS_SEA.round(6).shadow(0x071626),
    hint_ink: cast(0xFFFFFF, 0x071626),
    key: hex(0x102A40),
    key_ink: hex(0xD5EAF4),
    go: GLASS_SEA.round(6).shadow(0x071626),
    go_ink: cast(0xFFFFFF, 0x071626),
    go_key: hex(0x102A40),
    go_key_ink: hex(0xD5EAF4),
    track: hex(0x102A40),
    thumb: hex(0x9FCF70),
    dot: hex(0x668CA0),
    dot_on: hex(0x9FCF70),
    dots: Some(GLASS_DEEP.round(4).glass(0xC0)),
    arrow: hex(0xF4FDFF),
    logo: logo(0xE6FBFD, 0x4FC4D2, 0x071626, 0x69DFEA),
    mono: false,
};

const PICNIC_CREAM: Paint = Paint::new(even(0xFFF3D1, 0xE8D8AC), 4).border(0x243E34).shadow(0x243E34);
const PICNIC_APRICOT: Paint = Paint::new(even(0xFFD879, 0xF0B855), 2).lines(0x243E34, 0xFFFBE8);
const PICNIC_PINE: Paint = Paint::new(even(0x304A40, 0x23392F), 4).border(0x8EA588).shadow(0x13271F);
const PICNIC_HONEY: Paint = Paint::new(even(0xD7B466, 0xB78B48), 2).lines(0x8EA588, 0xF2D591);

pub static PICNIC: Style = Style {
    land: four(0x5AA9E6, 0xD8F0FF, 0x9CCB5A, 0x5C9A3C),
    tint: ([0; 3], 8),
    bar: Paint { light: Some(hex(0xFFFBE8)), ..Paint::new(even(0xFFF3D1, 0xE8D8AC), 0) },
    bar_line: hex(0x243E34),
    bar_ink: ink(0x243E34),
    card: PICNIC_CREAM.lid(0xFFD879),
    panel: PICNIC_CREAM,
    panel_ink: ink(0x243E34),
    caption: None,
    row: PICNIC_APRICOT,
    row_ink: ink(0x243E34),
    row_line: Some(hex(0xC6C9A0)),
    tag: None,
    hint: PICNIC_CREAM.round(6),
    hint_ink: ink(0x243E34),
    key: hex(0x243E34),
    key_ink: hex(0xFFF3D1),
    go: PICNIC_APRICOT.round(6).shadow(0x243E34),
    go_ink: ink(0x243E34),
    go_key: hex(0x243E34),
    go_key_ink: hex(0xFFF3D1),
    track: hex(0xC6C9A0),
    thumb: hex(0x456651),
    dot: hex(0xA3AC86),
    dot_on: hex(0xE08A1E),
    dots: Some(PICNIC_CREAM),
    arrow: hex(0xFFD879),
    logo: logo(0xFFF2BF, 0xE9AD39, 0x684722, 0xB4560F),
    mono: false,
};

pub static PICNIC_NIGHT: Style = Style {
    land: four(0x0E1F2E, 0x36566A, 0x2F4A30, 0x15281C),
    tint: (hex(0x13271F), 4),
    bar: Paint { light: Some(hex(0x587160)), ..Paint::new(even(0x304A40, 0x23392F), 0) },
    bar_line: hex(0x13271F),
    bar_ink: ink(0xF5E9C9),
    card: PICNIC_PINE.lid(0xD7B466),
    panel: PICNIC_PINE,
    panel_ink: ink(0xF5E9C9),
    caption: None,
    row: PICNIC_HONEY,
    row_ink: ink(0x172C23),
    row_line: Some(hex(0x456651)),
    tag: None,
    hint: PICNIC_PINE.round(6),
    hint_ink: ink(0xF5E9C9),
    key: hex(0xF5E9C9),
    key_ink: hex(0x23392F),
    go: PICNIC_HONEY.round(6).shadow(0x13271F),
    go_ink: ink(0x172C23),
    go_key: hex(0x172C23),
    go_key_ink: hex(0xF5E9C9),
    track: hex(0x1B3028),
    thumb: hex(0xA8BD97),
    dot: hex(0x8EA588),
    dot_on: hex(0xD7B466),
    dots: Some(PICNIC_PINE),
    arrow: hex(0xD7B466),
    logo: logo(0xF5E2B0, 0xC79C48, 0x13271F, 0xD7B466),
    mono: false,
};
pub static GAME_BUB: Style = Style {
    land: four(0xECECEC, 0xF6F6F6, 0xDEDEDE, 0xCBCBCB),
    tint: (hex(0xECECEC), 8),
    bar: Paint::new(four(0xE4E4E4, 0xDEDEDE, 0xD6D6D6, 0xCECECE), 0).light(0xFFFFFF),
    bar_line: hex(0x59207E),
    bar_ink: ink(0x161616),
    card: Paint::new(four(0xFFFFFF, 0xF8F8F8, 0xF0F0F0, 0xE7E7E7), 2).lines(0xA8A8A8, 0xFFFFFF).shadow(0x555555).edge(0x59207E),
    panel: Paint::new(four(0xFFFFFF, 0xF8F8F8, 0xF0F0F0, 0xE7E7E7), 2).lines(0xA8A8A8, 0xFFFFFF).shadow(0x555555),
    panel_ink: ink(0x161616),
    caption: Some((Paint::new(four(0xFFFFFF, 0xF8F8F8, 0xF0F0F0, 0xE7E7E7), 2).lines(0xA8A8A8, 0xFFFFFF).shadow(0x555555), ink(0x161616))),
    row: Paint::new(four(0x672A91, 0x602487, 0x59207E, 0x501A72), 0).edge(0xFFFFFF),
    row_ink: ink(0xFFFFFF),
    row_line: Some(hex(0xD2D2D2)),
    tag: None,
    hint: Paint::new(four(0xFFFFFF, 0xF8F8F8, 0xF0F0F0, 0xE7E7E7), 2).lines(0xA8A8A8, 0xFFFFFF).shadow(0x555555),
    hint_ink: ink(0x161616),
    key: hex(0x161616),
    key_ink: hex(0xFFFFFF),
    go: Paint::new(four(0x672A91, 0x602487, 0x59207E, 0x501A72), 2).lines(0x501A72, 0xB784D0).shadow(0x3D1259),
    go_ink: ink(0xFFFFFF),
    go_key: hex(0xFFFFFF),
    go_key_ink: hex(0x59207E),
    track: hex(0xD2D2D2),
    thumb: hex(0x59207E),
    dot: hex(0x444444),
    dot_on: hex(0x59207E),
    dots: None,
    arrow: hex(0x161616),
    logo: logo(0xC77BE0, 0x59207E, 0x24082F, 0x810F97),
    mono: false,
};

pub static GAME_BUB_NIGHT: Style = Style {
    land: four(0x161616, 0x232323, 0x1C1C1C, 0x101010),
    tint: (hex(0x161616), 5),
    bar: Paint::new(four(0x333333, 0x303030, 0x2B2B2B, 0x262626), 0).light(0x505050),
    bar_line: hex(0xB784D0),
    bar_ink: ink(0xF2F2F2),
    card: Paint::new(four(0x333333, 0x303030, 0x2C2C2C, 0x262626), 2).lines(0x606060, 0x505050).shadow(0x080808).edge(0xB784D0),
    panel: Paint::new(four(0x333333, 0x303030, 0x2C2C2C, 0x262626), 2).lines(0x606060, 0x505050).shadow(0x080808),
    panel_ink: ink(0xF2F2F2),
    caption: Some((Paint::new(four(0x333333, 0x303030, 0x2C2C2C, 0x262626), 2).lines(0x606060, 0x505050).shadow(0x080808), ink(0xF2F2F2))),
    row: Paint::new(four(0x672A91, 0x602487, 0x59207E, 0x501A72), 0).edge(0xD4B4E5),
    row_ink: ink(0xFFFFFF),
    row_line: Some(hex(0x484848)),
    tag: None,
    hint: Paint::new(four(0x333333, 0x303030, 0x2C2C2C, 0x262626), 2).lines(0x606060, 0x505050).shadow(0x080808),
    hint_ink: ink(0xF2F2F2),
    key: hex(0xF2F2F2),
    key_ink: hex(0x161616),
    go: Paint::new(four(0x672A91, 0x602487, 0x59207E, 0x501A72), 2).lines(0xB784D0, 0xB784D0).shadow(0x080808),
    go_ink: ink(0xFFFFFF),
    go_key: hex(0xFFFFFF),
    go_key_ink: hex(0x59207E),
    track: hex(0x484848),
    thumb: hex(0xD4B4E5),
    dot: hex(0xB0B0B0),
    dot_on: hex(0xD4B4E5),
    dots: None,
    arrow: hex(0xF2F2F2),
    logo: logo(0xF2DCFF, 0xA565C8, 0x0C0610, 0xD4A0EE),
    mono: false,
};

pub static DMG: Style = Style {
    land: four(0xA8B85A, 0xE0E8A8, 0xA8B85A, 0x506838),
    tint: (hex(0xA8B85A), 4),
    bar: Paint::new(flat(0xA8B85A), 0).light(0xE0E8A8),
    bar_line: hex(0x182818),
    bar_ink: ink(0x182818),
    card: Paint::new(flat(0xE0E8A8), 0).lines(0x182818, 0xA8B85A).shadow(0x506838).lid(0x506838),
    panel: Paint::new(flat(0xE0E8A8), 0).lines(0x182818, 0xA8B85A).shadow(0x506838),
    panel_ink: ink(0x182818),
    caption: Some((Paint::new(flat(0x182818), 0).border(0x506838), ink(0xE0E8A8))),
    row: Paint::new(flat(0x182818), 0).edge(0xA8B85A),
    row_ink: ink(0xE0E8A8),
    row_line: Some(hex(0xA8B85A)),
    tag: None,
    hint: Paint::new(flat(0xE0E8A8), 0).border(0x506838).shadow(0x182818),
    hint_ink: ink(0x182818),
    key: hex(0x182818),
    key_ink: hex(0xE0E8A8),
    go: Paint::new(flat(0x182818), 0).border(0x506838).shadow(0x182818),
    go_ink: ink(0xE0E8A8),
    go_key: hex(0xE0E8A8),
    go_key_ink: hex(0x182818),
    track: hex(0xA8B85A),
    thumb: hex(0x182818),
    dot: hex(0xA8B85A),
    dot_on: hex(0xE0E8A8),
    dots: Some(Paint::new(flat(0x182818), 0).border(0x506838)),
    arrow: hex(0x182818),
    logo: logo(0x506838, 0x182818, 0x0C140C, 0x182818),
    mono: true,
};

pub static DMG_NIGHT: Style = Style {
    land: four(0x182818, 0x182818, 0x182818, 0x182818),
    tint: (hex(0x182818), 4),
    bar: Paint::new(flat(0x182818), 0).light(0x506838),
    bar_line: hex(0xA8B85A),
    bar_ink: ink(0xE0E8A8),
    card: Paint::new(flat(0x182818), 0).lines(0xA8B85A, 0x506838).shadow(0x182818).lid(0x506838),
    panel: Paint::new(flat(0x182818), 0).lines(0xA8B85A, 0x506838).shadow(0x182818),
    panel_ink: ink(0xE0E8A8),
    caption: Some((Paint::new(flat(0x182818), 0).border(0x506838), ink(0xE0E8A8))),
    row: Paint::new(flat(0xA8B85A), 0).edge(0x182818),
    row_ink: ink(0x182818),
    row_line: Some(hex(0x506838)),
    tag: None,
    hint: Paint::new(flat(0x182818), 0).border(0x506838).shadow(0x182818),
    hint_ink: ink(0xE0E8A8),
    key: hex(0xE0E8A8),
    key_ink: hex(0x182818),
    go: Paint::new(flat(0xA8B85A), 0).lines(0x506838, 0xE0E8A8).shadow(0x182818),
    go_ink: ink(0x182818),
    go_key: hex(0x182818),
    go_key_ink: hex(0xE0E8A8),
    track: hex(0x506838),
    thumb: hex(0xA8B85A),
    dot: hex(0x506838),
    dot_on: hex(0xE0E8A8),
    dots: Some(Paint::new(flat(0x182818), 0).border(0x506838)),
    arrow: hex(0xE0E8A8),
    logo: logo(0xE0E8A8, 0xA8B85A, 0x0A100A, 0xC8D880),
    mono: true,
};

pub static GBC: Style = Style {
    land: four(0x087D94, 0xA9EDF0, 0x71CDD0, 0x218B98),
    tint: (hex(0x000000), 8),
    bar: Paint::new(four(0x116A7D, 0x0D6073, 0x0B586A, 0x084B5D), 0).light(0x99F2ED),
    bar_line: hex(0x073A47),
    bar_ink: ink(0xFFFFFF),
    card: Paint::new(four(0xDCFDFC, 0xBAF3ED, 0x99E4DD, 0x76D2CD), 6).lines(0x126875, 0xF0FFFD).shadow(0x0A5665).edge(0x168E9E),
    panel: Paint::new(four(0xDCFDFC, 0xC6F5EE, 0xB2EDE6, 0x9CE2DB), 4).lines(0x126875, 0xF0FFFD).shadow(0x0A5665),
    panel_ink: ink(0x073A47),
    caption: Some((Paint::new(four(0xDCFDFC, 0xD2F9F5, 0xC6F5EE, 0xBAF3ED), 4).lines(0x126875, 0xF0FFFD).shadow(0x0A5665), ink(0x073A47))),
    row: Paint::new(four(0x116A7D, 0x0D6073, 0x0B586A, 0x084B5D), 4).lines(0x126875, 0x99F2ED).edge(0x62EEE0),
    row_ink: ink(0xFFFFFF),
    row_line: Some(hex(0x3F8C91)),
    tag: Some(Paint::new(flat(0xBAF3ED), 2).border(0x3F8C91)),
    hint: Paint::new(four(0xDCFDFC, 0xD2F9F5, 0xC6F5EE, 0xBAF3ED), 6).lines(0x126875, 0xF0FFFD).shadow(0x0A5665),
    hint_ink: ink(0x073A47),
    key: hex(0x073A47),
    key_ink: hex(0xFFFFFF),
    go: Paint::new(four(0x117589, 0x0D6B80, 0x086478, 0x07546A), 6).lines(0x073A47, 0x62EEE0).shadow(0x0A5665),
    go_ink: ink(0xFFFFFF),
    go_key: hex(0xDCFDFC),
    go_key_ink: hex(0x073A47),
    track: hex(0x50B8B8),
    thumb: hex(0x126875),
    dot: hex(0x126875),
    dot_on: hex(0x073A47),
    dots: Some(Paint::new(four(0xDCFDFC, 0xD2F9F5, 0xC6F5EE, 0xBAF3ED), 3).lines(0x126875, 0xF0FFFD).shadow(0x0A5665)),
    arrow: hex(0xFFFFFF),
    logo: logo(0xF0FFFD, 0x62D0CC, 0x073A47, 0x62EEE0),
    mono: false,
};

pub static GBC_NIGHT: Style = Style {
    land: four(0x03141F, 0x123F4C, 0x0B303D, 0x041923),
    tint: (hex(0x03141F), 5),
    bar: Paint::new(four(0x103D4B, 0x0C3441, 0x092D39, 0x062531), 0).light(0x237487),
    bar_line: hex(0x020E16),
    bar_ink: ink(0xC9FCF4),
    card: Paint::new(four(0x164D59, 0x12434F, 0x0F3B47, 0x0B303C), 6).lines(0x42B8BF, 0x2D8791).shadow(0x020E16).edge(0x42B8BF),
    panel: Paint::new(four(0x123E49, 0x103844, 0x0D323E, 0x0A2B37), 4).lines(0x287582, 0x245E6B).shadow(0x020E16),
    panel_ink: ink(0xC9FCF4),
    caption: Some((Paint::new(four(0x123E49, 0x103844, 0x0D323E, 0x0A2B37), 4).lines(0x287582, 0x245E6B).shadow(0x020E16), ink(0xC9FCF4))),
    row: Paint::new(four(0x0C6575, 0x0A5869, 0x084C5C, 0x073D4B), 4).lines(0x42B8BF, 0x55CAD0).edge(0x62EEE0),
    row_ink: ink(0xFFFFFF),
    row_line: Some(hex(0x245E6B)),
    tag: Some(Paint::new(flat(0x164652), 2).border(0x287582)),
    hint: Paint::new(four(0x123E49, 0x103844, 0x0D323E, 0x0A2B37), 6).lines(0x287582, 0x245E6B).shadow(0x020E16),
    hint_ink: ink(0xC9FCF4),
    key: hex(0xC9FCF4),
    key_ink: hex(0x073A47),
    go: Paint::new(four(0x0C6575, 0x0A5869, 0x084C5C, 0x073D4B), 6).lines(0x42B8BF, 0x62EEE0).shadow(0x020E16),
    go_ink: ink(0xFFFFFF),
    go_key: hex(0xC9FCF4),
    go_key_ink: hex(0x073A47),
    track: hex(0x245E6B),
    thumb: hex(0x62EEE0),
    dot: hex(0x5E949B),
    dot_on: hex(0x62EEE0),
    dots: Some(Paint::new(four(0x123E49, 0x103844, 0x0D323E, 0x0A2B37), 3).lines(0x287582, 0x245E6B).shadow(0x020E16)),
    arrow: hex(0xC9FCF4),
    logo: logo(0xF0FFFD, 0x42B8BF, 0x020E16, 0x62EEE0),
    mono: false,
};

pub static GBA: Style = Style {
    land: four(0x302465, 0xAFA3E2, 0x8D80C0, 0x40336F),
    tint: (hex(0x000000), 8),
    bar: Paint::new(four(0x493784, 0x3D2D75, 0x332567, 0x281C56), 0).light(0xBAA9F0),
    bar_line: hex(0x281C56),
    bar_ink: ink(0xFFFFFF),
    card: Paint::new(four(0xB9AAEC, 0xA393DE, 0x8D7BCD, 0x7866BA), 2).lines(0x30205D, 0xE6DCFF).shadow(0x1C123D).lid(0x493784),
    panel: Paint::new(four(0xF2ECFF, 0xE7DDFC, 0xDCD0F5, 0xCFBFEB), 2).lines(0x30205D, 0xFFFFFF).shadow(0x1C123D),
    panel_ink: ink(0x251747),
    caption: Some((Paint::new(four(0xF2ECFF, 0xE7DDFC, 0xDCD0F5, 0xCFBFEB), 2).lines(0x30205D, 0xFFFFFF).shadow(0x1C123D), ink(0x251747))),
    row: Paint::new(four(0x493784, 0x3D2D75, 0x332567, 0x281C56), 1).lines(0x30205D, 0xBAA9F0).edge(0x9BF3F6),
    row_ink: ink(0xFFFFFF),
    row_line: Some(hex(0xAA94D0)),
    tag: Some(Paint::new(flat(0xC3B1E4), 1)),
    hint: Paint::new(four(0xF2ECFF, 0xE7DDFC, 0xDCD0F5, 0xCFBFEB), 2).lines(0x30205D, 0xFFFFFF).shadow(0x1C123D),
    hint_ink: ink(0x251747),
    key: hex(0x251747),
    key_ink: hex(0xFFFFFF),
    go: Paint::new(four(0x493784, 0x3D2D75, 0x332567, 0x281C56), 2).lines(0x30205D, 0xBAA9F0).shadow(0x1C123D),
    go_ink: ink(0xFFFFFF),
    go_key: hex(0xE7DDFC),
    go_key_ink: hex(0x251747),
    track: hex(0xAA94D0),
    thumb: hex(0x493784),
    dot: hex(0xE7DDFC),
    dot_on: hex(0x9BF3F6),
    dots: None,
    arrow: hex(0xFFFFFF),
    logo: logo(0xF2ECFF, 0xA48FE0, 0x1C123D, 0xC6ABEF),
    mono: false,
};

pub static GBA_NIGHT: Style = Style {
    land: four(0x0E0820, 0x35254F, 0x291C42, 0x100A23),
    tint: (hex(0x100A23), 5),
    bar: Paint::new(four(0x281C50, 0x231745, 0x1C123B, 0x160D30), 0).light(0x624C91),
    bar_line: hex(0x080510),
    bar_ink: ink(0xF2ECFF),
    card: Paint::new(four(0x39285F, 0x302152, 0x281B47, 0x21163D), 2).lines(0x8F73BE, 0x6C539A).shadow(0x080510).lid(0x21153F),
    panel: Paint::new(four(0x30234F, 0x2B1F47, 0x251A40, 0x201638), 2).lines(0x6D5595, 0x5D467F).shadow(0x080510),
    panel_ink: ink(0xE9DDFF),
    caption: Some((Paint::new(four(0x30234F, 0x2B1F47, 0x251A40, 0x201638), 2).lines(0x6D5595, 0x5D467F).shadow(0x080510), ink(0xE9DDFF))),
    row: Paint::new(four(0x624894, 0x533D83, 0x443170, 0x362452), 1).lines(0x9F80CE, 0xAC91DD).edge(0x9BF3F6),
    row_ink: ink(0xFFFFFF),
    row_line: Some(hex(0x594370)),
    tag: Some(Paint::new(flat(0x493360), 1)),
    hint: Paint::new(four(0x30234F, 0x2B1F47, 0x251A40, 0x201638), 2).lines(0x6D5595, 0x5D467F).shadow(0x080510),
    hint_ink: ink(0xE9DDFF),
    key: hex(0xE9DDFF),
    key_ink: hex(0x251747),
    go: Paint::new(four(0x624894, 0x533D83, 0x443170, 0x362452), 2).lines(0x9F80CE, 0xAC91DD).shadow(0x080510),
    go_ink: ink(0xFFFFFF),
    go_key: hex(0xE9DDFF),
    go_key_ink: hex(0x251747),
    track: hex(0x594370),
    thumb: hex(0xC6ABEF),
    dot: hex(0x9984B6),
    dot_on: hex(0x9BF3F6),
    dots: None,
    arrow: hex(0xE9DDFF),
    logo: logo(0xF2ECFF, 0xAB8AD8, 0x080510, 0xC6ABEF),
    mono: false,
};

pub static NES: Style = Style {
    land: four(0xC9C9C1, 0xECECE6, 0xB6B7AE, 0x96998F),
    tint: (hex(0x000000), 8),
    bar: Paint::new(four(0x444640, 0x393B36, 0x30322D, 0x292B27), 0).light(0x74766E),
    bar_line: hex(0x171915),
    bar_ink: ink(0xF7F7EF),
    card: Paint::new(four(0xF1F1EB, 0xE4E4DD, 0xDDDDD5, 0xCACBC2), 0).lines(0x575A51, 0xFFFFFF).shadow(0x34362F).edge(0xB71924),
    panel: Paint::new(four(0xF1F1EB, 0xE4E4DD, 0xDDDDD5, 0xCACBC2), 0).lines(0x575A51, 0xFFFFFF).shadow(0x34362F),
    panel_ink: ink(0x252821),
    caption: None,
    row: Paint::new(four(0xC62731, 0xB51E29, 0xA71A24, 0x94151E), 0).lines(0x751019, 0xF47C7C).edge(0xFFDAD6),
    row_ink: ink(0xFFFFFF),
    row_line: Some(hex(0xADB0A4)),
    tag: None,
    hint: Paint::new(four(0xF1F1EB, 0xE4E4DD, 0xDDDDD5, 0xCACBC2), 0).lines(0x575A51, 0xFFFFFF).shadow(0x34362F),
    hint_ink: ink(0x252821),
    key: hex(0x30322D),
    key_ink: hex(0xFFFFFF),
    go: Paint::new(four(0xC62731, 0xB51E29, 0xA71A24, 0x94151E), 0).lines(0x751019, 0xF47C7C).shadow(0x34362F),
    go_ink: ink(0xFFFFFF),
    go_key: hex(0x751019),
    go_key_ink: hex(0xFFFFFF),
    track: hex(0xADB0A4),
    thumb: hex(0x94151E),
    dot: hex(0xECECE6),
    dot_on: hex(0xF06469),
    dots: Some(Paint::new(four(0x444640, 0x393B36, 0x30322D, 0x292B27), 0).border(0x575A51).shadow(0x34362F)),
    arrow: hex(0x252821),
    logo: logo(0xF0565C, 0xA51620, 0x2A0A0C, 0xFF6A5C),
    mono: false,
};

pub static NES_NIGHT: Style = Style {
    land: four(0x22251F, 0x30332B, 0x1D2019, 0x10130E),
    tint: (hex(0x171A14), 5),
    bar: Paint::new(four(0xB8212B, 0xA81A25, 0x981621, 0x83131D), 0).light(0xF06469),
    bar_line: hex(0x510C13),
    bar_ink: ink(0xFFFFFF),
    card: Paint::new(four(0x373A32, 0x31342C, 0x2C2F27, 0x272A22), 0).lines(0x777B6A, 0x606653).shadow(0x0A0C08).edge(0xF06469),
    panel: Paint::new(four(0x373A32, 0x31342C, 0x2C2F27, 0x272A22), 0).lines(0x777B6A, 0x606653).shadow(0x0A0C08),
    panel_ink: ink(0xF1F1E7),
    caption: None,
    row: Paint::new(four(0xC62731, 0xB51E29, 0xA71A24, 0x94151E), 0).lines(0xF06469, 0xF47C7C).edge(0xFFDAD6),
    row_ink: ink(0xFFFFFF),
    row_line: Some(hex(0x555B4A)),
    tag: None,
    hint: Paint::new(four(0x373A32, 0x31342C, 0x2C2F27, 0x272A22), 0).lines(0x777B6A, 0x606653).shadow(0x0A0C08),
    hint_ink: ink(0xF1F1E7),
    key: hex(0xF1F1E7),
    key_ink: hex(0x252821),
    go: Paint::new(four(0xC62731, 0xB51E29, 0xA71A24, 0x94151E), 0).lines(0xF06469, 0xF47C7C).shadow(0x0A0C08),
    go_ink: ink(0xFFFFFF),
    go_key: hex(0x751019),
    go_key_ink: hex(0xFFFFFF),
    track: hex(0x555B4A),
    thumb: hex(0xF06469),
    dot: hex(0xBABFAE),
    dot_on: hex(0xF06469),
    dots: Some(Paint::new(four(0x373A32, 0x31342C, 0x2C2F27, 0x272A22), 0).border(0x777B6A).shadow(0x0A0C08)),
    arrow: hex(0xF1F1E7),
    logo: logo(0xFFB0B0, 0xE0404A, 0x0A0C08, 0xFFFFFF),
    mono: false,
};

pub static SKY: Style = Style {
    land: four(0x81C9ED, 0xDFF5FF, 0xB4DEEF, 0x8FC5E0),
    tint: (hex(0xCBEAFA), 8),
    bar: Paint::new(four(0x216A98, 0x1D638F, 0x195D87, 0x15557D), 0).light(0x71BDE7),
    bar_line: hex(0x124669),
    bar_ink: ink(0xFFFFFF),
    card: Paint::new(four(0xFFFFFF, 0xF7FDFF, 0xEAF7FE, 0xD9EFFA), 8).shadow(0x4B88AA).lid(0xFFFFFF),
    panel: Paint::new(four(0xFFFFFF, 0xF7FDFF, 0xEAF7FE, 0xD9EFFA), 5).lines(0x8FC5E0, 0xFFFFFF).shadow(0x4B88AA),
    panel_ink: ink(0x15354B),
    caption: None,
    row: Paint::new(four(0xFFE785, 0xFFDF65, 0xFFD849, 0xF6CE32), 4).light(0xFFF5BD),
    row_ink: ink(0x15354B),
    row_line: Some(hex(0xB5D9EA)),
    tag: None,
    hint: Paint::new(four(0xFFFFFF, 0xF7FDFF, 0xEAF7FE, 0xD9EFFA), 5).light(0xFFFFFF).shadow(0x4B88AA),
    hint_ink: ink(0x15354B),
    key: hex(0x15557D),
    key_ink: hex(0xFFFFFF),
    go: Paint::new(four(0xC82C3D, 0xBC2637, 0xAF2131, 0x9F1D2B), 5).light(0xF77B85).shadow(0x752333),
    go_ink: ink(0xFFFFFF),
    go_key: hex(0x7A1422),
    go_key_ink: hex(0xFFFFFF),
    track: hex(0xB5D9EA),
    thumb: hex(0x15557D),
    dot: hex(0xFFFFFF),
    dot_on: hex(0xFFE064),
    dots: Some(Paint::new(four(0x216A98, 0x1D638F, 0x195D87, 0x15557D), 3).shadow(0x4B88AA)),
    arrow: hex(0x15354B),
    logo: logo(0xFFF0A8, 0xF2C21E, 0x124669, 0xFFD849),
    mono: false,
};

pub static SKY_NIGHT: Style = Style {
    land: four(0x0B3557, 0x185F8A, 0x164E71, 0x0C3654),
    tint: (hex(0x0B3557), 5),
    bar: Paint::new(four(0x124669, 0x104060, 0x0D3857, 0x0B304D), 0).light(0x4A89AD),
    bar_line: hex(0x06243B),
    bar_ink: ink(0xFFFFFF),
    card: Paint::new(four(0x205C80, 0x1C5578, 0x184E70, 0x144565), 8).shadow(0x06243B).lid(0x31769C),
    panel: Paint::new(four(0x205C80, 0x1C5578, 0x184E70, 0x144565), 5).lines(0x31769C, 0x4A89AD).shadow(0x06243B),
    panel_ink: ink(0xFFFFFF),
    caption: None,
    row: Paint::new(four(0xFFE785, 0xFFDF65, 0xFFD849, 0xF6CE32), 4).light(0xFFF5BD),
    row_ink: ink(0x15354B),
    row_line: Some(hex(0x3A7294)),
    tag: None,
    hint: Paint::new(four(0x205C80, 0x1C5578, 0x184E70, 0x144565), 5).light(0x4A89AD).shadow(0x06243B),
    hint_ink: ink(0xFFFFFF),
    key: hex(0xFFE064),
    key_ink: hex(0x15354B),
    go: Paint::new(four(0xC82C3D, 0xBC2637, 0xAF2131, 0x9F1D2B), 5).light(0xF77B85).shadow(0x06243B),
    go_ink: ink(0xFFFFFF),
    go_key: hex(0x7A1422),
    go_key_ink: hex(0xFFFFFF),
    track: hex(0x3A7294),
    thumb: hex(0xFFE064),
    dot: hex(0xB8DFF3),
    dot_on: hex(0xFFE064),
    dots: Some(Paint::new(four(0x124669, 0x104060, 0x0D3857, 0x0B304D), 3).shadow(0x06243B)),
    arrow: hex(0xFFFFFF),
    logo: logo(0xFFF0A8, 0xF2C21E, 0x06243B, 0xFFD849),
    mono: false,
};



// GB-438: bright gloss above flat, quantized window surfaces.
const DESKTOP_BLUE: Fill = four(0x3A82F0, 0x245EDC, 0x1C50C8, 0x1941A5);
const DESKTOP_DEEP: Fill = four(0x73859D, 0x4A5E7B, 0x394F70, 0x293E5E);
const DESKTOP_BODY: Paint = Paint::new(flat(0xE8E8D8), 2).lines(0x718DB5, 0xFFFFFF);
const DESKTOP_LIST: Paint = Paint::new(flat(0xFFFFFF), 2).border(0x8CA6C6);
const DESKTOP_GRAPHITE: Paint = Paint::new(flat(0x29313E), 2).lines(0x71849B, 0x8C9EB5);
pub static DESKTOP: Style = Style {
    bar: Paint::new(DESKTOP_BLUE, 0).light(0x9CCFFF),
    bar_line: hex(0x103B94),
    bar_ink: cast(0xFFFFFF, 0x10285A),
    row: Paint::new(flat(0x316AC5), 1),
    row_ink: cast(0xFFFFFF, 0x10285A),
    row_line: Some(hex(0xD6E7F7)),
    panel: DESKTOP_LIST,
    panel_ink: ink(0x172640),
    card: DESKTOP_BODY.round(3),
    hint: DESKTOP_BODY,
    hint_ink: ink(0x172640),
    go: Paint::new(even(0x347D3A, 0x1B572A), 4).lines(0x1B572A, 0xB5EF9C),
    go_ink: cast(0xFFFFFF, 0x16421E),
    go_key: hex(0x16421E), go_key_ink: hex(0xFFFFFF),
    key: hex(0x172640), key_ink: hex(0xFFFFFF),
    track: hex(0xDEE7F7), thumb: hex(0x9CBDEF),
    arrow: hex(0x316AC5),
    dots: Some(DESKTOP_LIST), dot: hex(0x718DB5), dot_on: hex(0x316AC5),
    logo: logo(0xFFFFFF, 0xE7F7FF, 0x10316B, 0xFFFFFF),
    tag: None, caption: None, mono: true,
    ..ROYAL
};
pub static DESKTOP_NIGHT: Style = Style {
    bar: Paint::new(DESKTOP_DEEP, 0).light(0xBDCEE7),
    bar_line: hex(0x172638),
    panel: DESKTOP_GRAPHITE,
    panel_ink: ink(0xF5F4E9),
    card: DESKTOP_GRAPHITE.round(3),
    hint: DESKTOP_GRAPHITE,
    hint_ink: ink(0xF5F4E9),
    key: hex(0xF5F4E9), key_ink: hex(0x242E3C),
    row_line: Some(hex(0x43516A)),
    land: ROYAL_NIGHT.land, tint: ROYAL_NIGHT.tint,
    dots: Some(DESKTOP_GRAPHITE), dot: hex(0x8C9EB5),
    track: hex(0x43516A), thumb: hex(0xADC7EE), arrow: hex(0xADC7EE),
    ..DESKTOP
};
