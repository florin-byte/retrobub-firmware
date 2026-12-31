//! GB-344: the Setup screen (the tutorial shown at the first start), held and drawn by the
//! firmware, as the other screens: nine pages, from the logo to the address of the user guide.

use core::cell::RefCell;

use super::draw::{Pixel, Rect, Span, FONT12, FONT12B};
use super::game_screen::Key;
use super::list::thumb;
use super::main_menu_screen::{LOGO_FACE, LOGO_H, LOGO_SHADOW, LOGO_W};
use super::widgets::{self, Colors, Dirty, BTN_A, BTN_DPAD_DOWN, BTN_HOME, HINT, LINE};

/// A picture of one color: `(w + 7) / 8` bytes a line, leftmost pixel in the top bit.
pub struct Picture {
    pub w: i32,
    pub h: i32,
    pub bits: &'static [u8],
}

/// A black picture with soft edges: how opaque each pixel is.
pub struct Shade {
    pub w: i32,
    pub h: i32,
    pub alpha: &'static [u8],
}

mod data {
    include!("setup_data.rs");
}

const LEGAL_TITLE: &str = "Legal & Regulatory Information";
const LEGAL: &str = "Game Bub™ is a trademark of Second Bedroom LLC. All rights reserved. All other trademarks are the property of their respective owners.\n\nGame Bub is open-source: the software is licensed under GPLv3, and the hardware and gateware is licensed under CERN-OHL-S.\nSource code is available on the Game Bub website: gamebub.net\n\nGame Bub is built on top of numerous open-source libraries and components. For a complete listing including licenses, please see the User Guide at docs.gamebub.net. \n\nPlease note that while Game Bub is designed to be open and extensible, unofficial modifications to the hardware or software are performed at your own risk. Such changes may cause the device to behave in unintended ways, void your legal authority to operate the equipment, or lead to permanent hardware damage. The manufacturer’s warranty does not cover damage due to unofficial modifications.\n\nManufacturer: Second Bedroom LLC\nContact: support@gamebub.net\nProduct Model: BUB-HANDHELD-01\nContains FCC ID: 2AC7Z-ESPS3MINI1\n\nThis device complies with part 15 of the FCC Rules. Operation is subject to the following two conditions: (1) this device may not cause harmful interference, and (2) this device must accept any interference received, including interference that may cause undesired operation.\n\nThis device complies with all essential requirements of the CE directives 2011/65/EU (RoHS), 2014/53/EU (RED), and 2023/1542/EU (BATTERY).\n\nPlease carefully read the printed safety information and regulatory compliance information included with the device in order to understand how to operate this device safely.";
/// More lines than the legal text has at the narrowest screen.
const MAX_LINES: usize = 128;
const LEGAL_ICONS: [&Shade; 4] = [&data::LEGAL_CE, &data::LEGAL_UKCA, &data::LEGAL_WEEE, &data::LEGAL_FCC];
const ICON_H: i32 = 45;
const ICON_GAP: i32 = 16;

const PAD: i32 = 4;
const LOGO_PAGE: u8 = 0;
const FIRST_CONTROL: u8 = 1;
const LAST_CONTROL: u8 = 6;
const LEGAL_PAGE: u8 = 7;
const LAST_PAGE: u8 = 8;
/// What blinks on the pages of the controls steps this often, ten steps to a round.
pub const TICK_MS: u32 = 200;
const SCROLL: i32 = 16;
/// The color of what is pointed at on the console's drawing, and of the logo on it.
const MARK: [u8; 3] = [0x76, 0x1C, 0x92];
const LOGO_FACE_RGB: [u8; 3] = [129, 15, 151];
const LOGO_SHADOW_RGB: [u8; 3] = [91, 11, 106];

/// What the firmware has to do after a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// The tutorial was read to its end: remember it and show the main menu.
    Complete,
}

/// A mark on the console's drawing: its place in the drawing, its size, and whether it is round.
#[derive(Clone, Copy)]
struct Mark {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    round: bool,
}

const fn mark(x: i32, y: i32, w: i32, h: i32, round: bool) -> Mark {
    Mark { x, y, w, h, round }
}

/// The marks of a drawing: A, B, Power, Home, and the two volume buttons.
struct Marks {
    a: Mark,
    b: Mark,
    power: Mark,
    home: Mark,
    volume: [Mark; 2],
}

/// rev2 is held upright (its own drawing): volume on the left side, power at the top right.
const MARKS_REV2: Marks = Marks {
    a: mark(65, 72, 7, 7, true),
    b: mark(59, 78, 7, 7, true),
    power: mark(78, 12, 2, 6, false),
    home: mark(38, 84, 5, 5, true),
    volume: [mark(0, 22, 2, 6, false), mark(0, 30, 2, 6, false)],
};
const MARKS: Marks = Marks {
    a: mark(181, 30, 8, 8, true),
    b: mark(173, 38, 8, 8, true),
    power: mark(135, 1, 4, 2, false),
    home: mark(29, 68, 5, 5, true),
    volume: [mark(145, 1, 6, 2, false), mark(155, 1, 6, 2, false)],
};

pub struct SetupScreen {
    active: bool,
    screen: Rect,
    /// The console is a rev2: its own drawing, and shorter words where the long ones do not fit.
    rev2: bool,
    page: u8,
    /// The step of what blinks (0..10), and the time since it was taken.
    tick: u8,
    tick_ms: u32,
    /// How far the legal page is scrolled, and where its wrapped lines start and end in `LEGAL`.
    scroll: i32,
    lines: [(u16, u16); MAX_LINES],
    line_count: usize,
    dirty: Dirty,
}

impl SetupScreen {
    pub const fn new() -> Self {
        SetupScreen {
            active: false,
            screen: Rect::new(0, 0, 0, 0),
            rev2: false,
            page: LOGO_PAGE,
            tick: 0,
            tick_ms: 0,
            scroll: 0,
            lines: [(0, 0); MAX_LINES],
            line_count: 0,
            dirty: Dirty::new(),
        }
    }

    /// The Setup screen is the one shown, or not any more. Shown anew, it starts at its first page.
    pub fn set_active(&mut self, active: bool, screen: Rect, rev2: bool) {
        if active == self.active && (!active || (screen == self.screen && rev2 == self.rev2)) {
            return;
        }
        let entered = active && !self.active;
        self.active = active;
        self.screen = screen;
        self.rev2 = rev2;
        self.dirty.take();
        if !active {
            return;
        }
        if entered {
            self.page = LOGO_PAGE;
        }
        self.open_page(self.page);
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn page(&self) -> u8 {
        self.page
    }

    /// Something on the page blinks: `tick` wants the time.
    pub fn animating(&self) -> bool {
        self.active && (FIRST_CONTROL..=LAST_CONTROL).contains(&self.page)
    }

    /// `elapsed_ms` have passed.
    pub fn tick(&mut self, elapsed_ms: u32) {
        if !self.animating() {
            return;
        }
        self.tick_ms = self.tick_ms.saturating_add(elapsed_ms);
        let before = self.marks_shown();
        while self.tick_ms >= TICK_MS {
            self.tick_ms -= TICK_MS;
            self.tick = (self.tick + 1) % 10;
        }
        // Only the lines of the marks that came or went are drawn again.
        let device = self.device_rect();
        for ((mark, was), (_, is)) in before.into_iter().zip(self.marks_shown()) {
            if was != is {
                let top = device.y + mark.y;
                self.dirty.mark(top.max(0), (top + mark.h).min(self.screen.h));
            }
        }
    }

    /// The marks of the drawing, and which of them are shown now.
    fn marks_shown(&self) -> [(Mark, bool); 6] {
        let (_, marks) = self.device();
        let step = self.page.wrapping_sub(FIRST_CONTROL);
        let on = self.tick % 5 < 3;
        [
            (marks.a, step == 0 && on),
            (marks.b, step == 1 && on),
            (marks.power, step == 2 && on),
            // With Home held for the brightness, Home stays marked.
            (marks.home, (step == 3 && on) || step == 5),
            (marks.volume[0], (step == 4 || step == 5) && self.tick < 4),
            (marks.volume[1], (step == 4 || step == 5) && (5..9).contains(&self.tick)),
        ]
    }

    /// A button was pressed (`repeat`: it is held) or released.
    pub fn button(&mut self, key: Key, pressed: bool, repeat: bool) -> Option<Action> {
        if !self.active {
            return None;
        }
        if !pressed {
            // Out of the tutorial only from its last page.
            return (key == Key::Home && self.page == LAST_PAGE).then_some(Action::Complete);
        }
        if self.page == LEGAL_PAGE {
            match key {
                Key::Up => self.scroll_by(-SCROLL),
                Key::Down => self.scroll_by(SCROLL),
                _ => {}
            }
        }
        if repeat {
            return None;
        }
        match key {
            // Not past the legal page before all of it was shown.
            Key::A if self.page == LEGAL_PAGE && !self.at_end() => {}
            Key::A if self.page < LAST_PAGE => self.open_page(self.page + 1),
            Key::B if self.page > LOGO_PAGE => self.open_page(self.page - 1),
            _ => {}
        }
        None
    }

    fn open_page(&mut self, page: u8) {
        let control = |p: u8| (FIRST_CONTROL..=LAST_CONTROL).contains(&p);
        // The pages of the controls are one page with six texts: what blinks goes on from one to
        // the next, and starts anew when they are come to from outside.
        if !(control(page) && control(self.page)) || page == self.page {
            self.tick = 0;
            self.tick_ms = 0;
        }
        self.page = page;
        self.scroll = 0;
        if page == LEGAL_PAGE {
            self.wrap_legal();
        }
        self.dirty.mark(0, self.screen.h);
    }

    fn scroll_by(&mut self, by: i32) {
        let to = (self.scroll + by).clamp(0, self.scroll_max());
        if to != self.scroll {
            self.scroll = to;
            // The box, and the hints under it ("Continue" changes at the end): their text ends 2
            // lines under the page.
            let bottom = self.area().bottom() + (LINE - HINT) / 2;
            self.dirty.mark(self.legal_box().y.max(0), bottom.min(self.screen.h));
        }
    }

    /// The lines to have drawn again, end exclusive.
    pub fn take_dirty(&mut self) -> Option<(i32, i32)> {
        self.dirty.take().filter(|_| self.active)
    }

    /// Nothing but a hint is drawn on the first page: the logo of the FPGA shows through.
    pub fn transparent(&self) -> bool {
        self.page == LOGO_PAGE
    }

    /// What the pages have of the screen: all of it on the first one, with space around after.
    fn area(&self) -> Rect {
        if self.transparent() {
            self.screen
        } else {
            self.screen.inset(PAD)
        }
    }

    // ---- the pages of the controls ----

    fn device(&self) -> (&'static Picture, &'static Marks) {
        if self.rev2 {
            (&data::DEVICE_REV2, &MARKS_REV2)
        } else {
            (&data::DEVICE, &MARKS)
        }
    }

    /// The console's drawing: under the text on rev2 (it is taller than wide), in the middle otherwise.
    fn device_rect(&self) -> Rect {
        let area = self.area();
        let (picture, _) = self.device();
        let x = (2 * area.x + area.w - picture.w + 1).div_euclid(2);
        let y = if self.rev2 { area.y + 38 } else { (2 * area.y + area.h - picture.h + 1).div_euclid(2) };
        Rect::new(x, y, picture.w, picture.h)
    }

    fn control_text(&self) -> &'static str {
        match self.page - FIRST_CONTROL {
            0 => "Press to Confirm",
            1 => "Press to go Back",
            2 => "Press to open Power menu",
            3 => "Press to go Home",
            4 => "Press to adjust volume",
            // The long text does not fit on the 240 px wide rev2 screen.
            _ if self.rev2 => "Press Home + Volume for brightness",
            _ => "Press Home + Volume to adjust brightness",
        }
    }

    fn draw_controls<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        let (picture, _) = self.device();
        let device = self.device_rect();
        draw_picture(span, device.x, device.y, picture, c.text);

        for (m, shown) in self.marks_shown() {
            if shown {
                draw_mark(span, device.x + m.x, device.y + m.y, &m);
            }
        }

        if !self.rev2 {
            // The logo on the drawing's screen (it does not fit in the rev2 drawing's).
            let x = (2 * area.x + area.w - LOGO_W + 1).div_euclid(2);
            let y = (2 * area.y + area.h - LOGO_H + 1).div_euclid(2);
            let row = span.y - y;
            if (0..LOGO_H).contains(&row) {
                let (face, shadow) = (LOGO_FACE[row as usize], LOGO_SHADOW[row as usize]);
                for i in 0..LOGO_W {
                    let bit = 1u128 << (79 - i);
                    let rgb = if face & bit != 0 {
                        LOGO_FACE_RGB
                    } else if shadow & bit != 0 {
                        LOGO_SHADOW_RGB
                    } else {
                        continue;
                    };
                    span.fill(Rect::new(x + i, span.y, 1, 1), P::from_rgb(rgb[0], rgb[1], rgb[2]));
                }
            }
        }

        // The text lies over the top of the rev2 drawing: mixed into what is under it.
        let text = self.control_text();
        let x = area.x + (area.w - FONT12.text_width(text) + 1).div_euclid(2);
        let [r, g, b, alpha] = c.fg_rgba;
        span.text_with(&FONT12, x, area.y + 24, text, self.screen, |p| *p = p.blend([r, g, b], alpha));

        let label = "Continue";
        widgets::hint(span, c, area.right() - widgets::hint_width(label) - 8, area.bottom() - HINT - 8, &BTN_A, label, self.screen);
    }

    // ---- the legal page ----

    fn legal_box(&self) -> Rect {
        let area = self.area();
        Rect::new(area.x, area.y + LINE + 2, area.w, area.h - LINE - 2 - 2 - HINT)
    }

    /// The page's window inside the box; the scrollbar is to its right.
    fn legal_view(&self) -> Rect {
        let b = self.legal_box();
        Rect::new(b.x + 2, b.y + 2, b.w - 8, b.h - 4)
    }

    fn wrap_legal(&mut self) {
        let width = self.legal_view().w - 4;
        let mut rest = LEGAL;
        self.line_count = 0;
        while !rest.is_empty() && self.line_count < MAX_LINES {
            let (line, next) = FONT12.wrap(rest, width);
            let start = LEGAL.len() - rest.len();
            self.lines[self.line_count] = (start as u16, (start + line.len()) as u16);
            self.line_count += 1;
            rest = next;
        }
    }

    /// The height of the whole page: 2 px around, the text, 16 px, the marks.
    fn legal_height(&self) -> i32 {
        2 + self.line_count as i32 * LINE + ICON_GAP + ICON_H + 2
    }

    fn scroll_max(&self) -> i32 {
        (self.legal_height() - self.legal_view().h).max(0)
    }

    fn at_end(&self) -> bool {
        self.scroll >= self.scroll_max()
    }

    fn draw_legal<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        span.text(&FONT12B, area.x, area.y, LEGAL_TITLE, c.fg, self.screen);
        let frame = self.legal_box();
        let view = self.legal_view();
        span.frame(frame, c.border);
        let total = self.legal_height();
        if total > view.h {
            let (top, bottom) = thumb(self.scroll as f32 / total as f32, view.h as f32 / total as f32, view.h);
            span.fill(Rect::new(frame.right() - 4, view.y + top, 2, bottom - top), c.border);
        }
        let hints = area.bottom() - HINT;
        widgets::hint(span, c, area.x, hints, &BTN_DPAD_DOWN, "Scroll", self.screen);
        let label = "Continue";
        let (picture, text) = if self.at_end() { (c.icon, c.text) } else { (c.text_dim, c.text_dim) };
        widgets::hint_in(span, area.right() - widgets::hint_width(label), hints, &BTN_A, label, picture, text, self.screen);
        if !view.has_line(span.y) {
            return;
        }
        let text_top = view.y - self.scroll + 2;
        let line = (span.y - text_top).div_euclid(LINE);
        if let Some(&(start, end)) = usize::try_from(line).ok().and_then(|i| self.lines[..self.line_count].get(i)) {
            let text = &LEGAL[start as usize..end as usize];
            span.text(&FONT12, view.x + 2, text_top + line * LINE, text, c.fg, view);
        }
        // The four marks, in the middle under the text.
        let top = text_top + self.line_count as i32 * LINE + ICON_GAP;
        let row = span.y - top;
        if !(0..ICON_H).contains(&row) {
            return;
        }
        let total: i32 = LEGAL_ICONS.iter().map(|i| i.w).sum::<i32>() + 3 * ICON_GAP;
        if total > view.w {
            // They do not fit at their size: the narrower row Slint drew of them.
            draw_shade(span, view.x, top, &data::LEGAL_ROW_NARROW, view);
            return;
        }
        let mut x = view.x + (view.w - total + 1).div_euclid(2);
        for icon in LEGAL_ICONS {
            draw_shade(span, x, top, icon, view);
            x += icon.w + ICON_GAP;
        }
    }

    // ---- the last page ----

    fn draw_docs<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        for (top, font, text) in [
            (50, &FONT12, "Read the full user guide at"),
            (66, &FONT12B, "docs.gamebub.net"),
            (120, &FONT12, "Check for software updates at"),
            (136, &FONT12B, "update.gamebub.net"),
        ] {
            span.text_middle(font, area.x, area.w, area.y + top, text, c.fg, self.screen);
        }
        self.draw_hint(span, c, &BTN_HOME, "Exit Setup");
    }

    /// A hint in the middle, 8 px above the bottom.
    fn draw_hint<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, icon: &[u16; 12], label: &str) {
        let area = self.area();
        let x = area.x + (area.w - widgets::hint_width(label) + 1).div_euclid(2);
        widgets::hint(span, c, x, area.bottom() - HINT - 8, icon, label, self.screen);
    }

    /// Columns `x ..` of screen line `y`, as the screen has them. `transparent`: the pixel that
    /// shows what the FPGA draws.
    pub fn paint<P: Pixel>(&self, y: i32, x: i32, px: &mut [P], c: &Colors<P>, transparent: P) {
        px.fill(if self.transparent() { transparent } else { c.bg });
        if !self.active {
            return;
        }
        let span = &mut Span { y, x, px };
        match self.page {
            LOGO_PAGE => self.draw_hint(span, c, &BTN_A, "Begin Tutorial"),
            FIRST_CONTROL..=LAST_CONTROL => self.draw_controls(span, c),
            LEGAL_PAGE => self.draw_legal(span, c),
            _ => self.draw_docs(span, c),
        }
    }
}

fn draw_picture<P: Pixel>(span: &mut Span<P>, x: i32, top: i32, picture: &Picture, color: P) {
    let row = span.y - top;
    if !(0..picture.h).contains(&row) {
        return;
    }
    let stride = (picture.w as usize + 7) / 8;
    let bits = &picture.bits[row as usize * stride..][..stride];
    for i in 0..picture.w {
        if bits[i as usize >> 3] & (0x80 >> (i & 7)) != 0 {
            span.fill(Rect::new(x + i, span.y, 1, 1), color);
        }
    }
}

/// A black picture with soft edges, mixed into what is there.
fn draw_shade<P: Pixel>(span: &mut Span<P>, x: i32, top: i32, shade: &Shade, clip: Rect) {
    let row = span.y - top;
    if !(0..shade.h).contains(&row) || !clip.has_line(span.y) {
        return;
    }
    let alpha = &shade.alpha[(row * shade.w) as usize..][..shade.w as usize];
    let start = x.max(clip.x).max(span.x);
    let end = (x + shade.w).min(clip.right()).min(span.x + span.px.len() as i32);
    for at in start..end {
        let a = alpha[(at - x) as usize];
        if a != 0 {
            let p = &mut span.px[(at - span.x) as usize];
            *p = p.blend([0, 0, 0], a);
        }
    }
}

/// How opaque the corners of the round marks are, as Slint drew a rectangle with a radius of 3:
/// the top left quarter, line by line; the rest of a mark is solid.
const ROUND: [[u8; 3]; 3] = [[16, 95, 176], [128, 255, 255], [214, 255, 255]];
/// The same for the mark of 5 pixels, too small for that radius.
const ROUND5: [[u8; 3]; 3] = [[64, 160, 255], [192, 255, 255], [255, 255, 255]];

fn draw_mark<P: Pixel>(span: &mut Span<P>, x: i32, top: i32, m: &Mark) {
    let row = span.y - top;
    if !(0..m.h).contains(&row) {
        return;
    }
    let solid = P::from_rgb(MARK[0], MARK[1], MARK[2]);
    if !m.round {
        span.fill(Rect::new(x, span.y, m.w, 1), solid);
        return;
    }
    let corner = if m.w == 5 { &ROUND5 } else { &ROUND };
    // A corner's line for this line of the mark, if it is one of the first or last three.
    let from_edge = row.min(m.h - 1 - row);
    for i in 0..m.w {
        let at = x + i;
        if at < span.x || at >= span.x + span.px.len() as i32 {
            continue;
        }
        let side = i.min(m.w - 1 - i);
        let alpha = if from_edge < 3 && side < 3 { corner[from_edge as usize][side as usize] } else { 255 };
        let p = &mut span.px[(at - span.x) as usize];
        *p = if alpha == 255 { solid } else { p.blend(MARK, alpha) };
    }
}

thread_local! {
    static SETUP: RefCell<SetupScreen> = const { RefCell::new(SetupScreen::new()) };
}

/// The Setup screen of the UI thread.
pub fn with<R>(f: impl FnOnce(&mut SetupScreen) -> R) -> R {
    SETUP.with(|s| f(&mut s.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 240, 160);
    const COLORS: Colors<u8> = Colors {
        bg: 1, surface: 2, surface_alt: 3, highlight: 4, border: 5, border_dim: 6, text: 7,
        text_dim: 8, text_secondary: 9, icon: 10, fg: 11, fg_highlight: 12, fg_surface: 13, fg_accent: 27,
        logo_face: 14, logo_shadow: 15, fg_rgba: [16, 0, 0, 255], status_bg: 20, status_fg: 21, icon_dim: 22,
        border_rgb: [23, 0, 0], surface_rgb: [24, 0, 0], track_rgb: [25, 0, 0], level_rgb: [26, 0, 0],
    };
    /// The red of the marks' color, which is what the tests' pixel keeps of a color.
    const MARKED: u8 = MARK[0];

    fn shown(rev2: bool) -> SetupScreen {
        let mut s = SetupScreen::new();
        s.set_active(true, if rev2 { SCREEN } else { Rect::new(0, 0, 360, 240) }, rev2);
        s.take_dirty();
        s
    }

    fn press(s: &mut SetupScreen, keys: &[Key]) {
        for &k in keys {
            assert_eq!(s.button(k, true, false), None);
            assert_eq!(s.button(k, false, false), None);
        }
    }

    fn to_legal(s: &mut SetupScreen) {
        press(s, &[Key::A; 7]);
        assert_eq!(s.page(), LEGAL_PAGE);
    }

    fn to_end(s: &mut SetupScreen) {
        while !s.at_end() {
            press(s, &[Key::Down]);
        }
    }

    fn line(s: &SetupScreen, y: i32) -> Vec<u8> {
        let mut px = vec![99u8; s.screen.w as usize];
        s.paint(y, 0, &mut px, &COLORS, 0);
        px
    }

    #[test]
    fn a_goes_on_and_b_goes_back() {
        let mut s = shown(true);
        assert!(s.transparent());
        press(&mut s, &[Key::B]);
        assert_eq!(s.page(), 0);
        press(&mut s, &[Key::A]);
        assert_eq!((s.page(), s.transparent()), (1, false));
        assert_eq!(s.take_dirty(), Some((0, 160)));
        press(&mut s, &[Key::A, Key::A, Key::B]);
        assert_eq!(s.page(), 2);
        // A held button does not turn pages.
        assert_eq!(s.button(Key::A, true, true), None);
        assert_eq!(s.page(), 2);
        press(&mut s, &[Key::B, Key::B]);
        assert!(s.transparent());
    }

    #[test]
    fn the_legal_page_is_read_to_its_end_first() {
        let mut s = shown(true);
        to_legal(&mut s);
        press(&mut s, &[Key::A]);
        assert_eq!(s.page(), LEGAL_PAGE);
        press(&mut s, &[Key::Up]);
        assert_eq!(s.scroll, 0);
        press(&mut s, &[Key::Down]);
        assert_eq!(s.scroll, 16);
        // The page scrolls on while the button is held.
        assert_eq!(s.button(Key::Down, true, true), None);
        assert_eq!(s.scroll, 32);
        to_end(&mut s);
        assert_eq!(s.scroll, s.scroll_max());
        press(&mut s, &[Key::Down]);
        assert_eq!(s.scroll, s.scroll_max());
        press(&mut s, &[Key::A]);
        assert_eq!(s.page(), LAST_PAGE);
        // Back on it, it is at its top again.
        press(&mut s, &[Key::B]);
        assert_eq!((s.page(), s.scroll), (LEGAL_PAGE, 0));
    }

    #[test]
    fn home_leaves_from_the_last_page_only() {
        let mut s = shown(true);
        for _ in 0..LAST_PAGE {
            assert_eq!(s.button(Key::Home, false, false), None);
            if s.page() == LEGAL_PAGE {
                to_end(&mut s);
            }
            press(&mut s, &[Key::A]);
        }
        assert_eq!(s.page(), LAST_PAGE);
        press(&mut s, &[Key::A]);
        assert_eq!(s.page(), LAST_PAGE);
        assert_eq!(s.button(Key::Home, true, false), None);
        assert_eq!(s.button(Key::Home, false, false), Some(Action::Complete));
    }

    #[test]
    fn shown_again_it_starts_at_its_first_page() {
        let mut s = shown(true);
        press(&mut s, &[Key::A, Key::A]);
        s.set_active(false, SCREEN, true);
        assert_eq!(s.button(Key::A, true, false), None);
        assert_eq!(s.take_dirty(), None);
        s.set_active(true, SCREEN, true);
        assert_eq!((s.page(), s.take_dirty()), (0, Some((0, 160))));
    }

    #[test]
    fn what_is_pointed_at_blinks() {
        let mut s = shown(true);
        press(&mut s, &[Key::A]);
        s.take_dirty();
        // A on the rev2 drawing: 7 x 7 from (80 + 65, 42 + 72); its middle line is solid.
        let a = |s: &SetupScreen| line(s, 42 + 72 + 3)[80 + 65];
        assert_eq!(a(&s), MARKED);
        s.tick(TICK_MS - 1);
        assert_eq!(s.take_dirty(), None);
        s.tick(1);
        // Nothing has changed yet; when the mark goes, only its lines are drawn again.
        assert_eq!(s.take_dirty(), None);
        s.tick(2 * TICK_MS);
        assert_eq!(s.take_dirty(), Some((42 + 72, 42 + 79)));
        assert_ne!(a(&s), MARKED);
        s.tick(2 * TICK_MS);
        assert_eq!(a(&s), MARKED);
        // The next page goes on with the same step; coming back from the legal page starts anew.
        s.tick(3 * TICK_MS);
        press(&mut s, &[Key::A]);
        assert_eq!(s.tick, 8);
        press(&mut s, &[Key::A, Key::A, Key::A, Key::A, Key::A, Key::B]);
        assert_eq!((s.page(), s.tick), (LAST_CONTROL, 0));
    }

    #[test]
    fn the_volume_buttons_take_turns() {
        let mut s = shown(true);
        press(&mut s, &[Key::A; 5]);
        let both = |s: &SetupScreen| (line(s, 42 + 24)[80], line(s, 42 + 32)[80]);
        assert_eq!(both(&s), (MARKED, 7));
        s.tick(4 * TICK_MS);
        assert_eq!(both(&s), (7, 7));
        s.tick(TICK_MS);
        assert_eq!(both(&s), (7, MARKED));
        s.tick(4 * TICK_MS);
        assert_eq!(both(&s), (7, 7));
        // With Home held for the brightness, Home stays marked.
        press(&mut s, &[Key::A]);
        assert_eq!(line(&s, 42 + 84 + 2)[80 + 38 + 2], MARKED);
    }

    #[test]
    fn the_first_page_shows_the_logo_through() {
        let s = shown(true);
        assert!(line(&s, 60).iter().all(|&p| p == 0));
        // Its hint: 12 lines, 8 above the bottom.
        assert!(line(&s, 139).iter().all(|&p| p == 0));
        assert!(line(&s, 146).iter().any(|&p| p == 10));
        assert!(line(&s, 154).iter().all(|&p| p == 0));
    }

    #[test]
    fn the_large_screen_has_the_other_drawing_and_the_logo_on_it() {
        let mut s = shown(false);
        press(&mut s, &[Key::A]);
        // 198 x 99 from (81, 71); the logo of 73 x 12 from (144, 114).
        assert!(line(&s, 70).iter().all(|&p| p == 1));
        assert!(line(&s, 71).iter().any(|&p| p == 7));
        let logo = line(&s, 114);
        assert_eq!((logo[143], logo[144]), (1, LOGO_FACE_RGB[0]));
        // A: 8 x 8 from (81 + 181, 71 + 30).
        assert_eq!(line(&s, 71 + 30 + 4)[81 + 181], MARKED);
    }

    #[test]
    fn continue_waits_for_the_end_of_the_legal_page() {
        let mut s = shown(true);
        to_legal(&mut s);
        // The hints: the last 12 lines of the page, "Continue" at the right.
        let hint = |s: &SetupScreen| line(s, 150).iter().rev().copied().find(|&p| p != 1);
        assert_eq!(hint(&s), Some(8));
        s.take_dirty();
        press(&mut s, &[Key::Down]);
        // The box and the hints are drawn again, not the title.
        assert_eq!(s.take_dirty(), Some((22, 158)));
        to_end(&mut s);
        assert_eq!(hint(&s), Some(7));
        // The marks end 2 lines above the window's end.
        let view = s.legal_view();
        assert!(line(&s, view.bottom() - 20).iter().any(|&p| p == 0));
        assert!(line(&s, view.bottom() - 2)[view.x as usize..view.right() as usize].iter().all(|&p| p == 1));
    }

    #[test]
    fn all_of_the_legal_text_is_wrapped() {
        for rev2 in [true, false] {
            let mut s = shown(rev2);
            to_legal(&mut s);
            assert!(s.line_count > 10 && s.line_count < MAX_LINES);
            assert_eq!(s.lines[s.line_count - 1].1 as usize, LEGAL.len());
            assert!(s.scroll_max() > 0);
        }
    }

    #[test]
    fn every_line_can_be_drawn() {
        for (w, h, rev2) in [(240, 160, true), (360, 240, false), (40, 30, true), (40, 30, false), (0, 0, true)] {
            let mut s = SetupScreen::new();
            s.set_active(true, Rect::new(0, 0, w, h), rev2);
            let mut px = vec![0u8; w as usize];
            for page in 0..=LAST_PAGE {
                s.open_page(page);
                for step in 0..12 {
                    s.tick(TICK_MS);
                    s.scroll_by(step * 40);
                    for y in 0..h {
                        s.paint(y, 0, &mut px, &COLORS, 0);
                    }
                }
            }
        }
    }
}
