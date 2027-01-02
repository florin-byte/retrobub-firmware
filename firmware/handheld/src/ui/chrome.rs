//! GB-341: what lies over every screen, held and drawn by the firmware: the status bar, the volume
//! and brightness bars, and the notification.

use core::cell::RefCell;
use core::fmt::Write;

use super::logo;
use super::look;
use super::draw::{rounded, Pixel, Rect, Span, StackStr, FONT12};
use super::widgets::{Colors, Dirty, LINE, STATUS};

/// The pictures on the bars, by how full the bar is: 12 x 12, leftmost pixel in the top bit.
const VOLUME: [[u16; 12]; 4] = [
    [0x0000, 0x0C00, 0x1C00, 0x3C00, 0x7C00, 0xFC00, 0xFC00, 0x7C00, 0x3C00, 0x1C00, 0x0C00, 0x0000],
    [0x0000, 0x0C00, 0x1C00, 0x3C00, 0x7C00, 0xFD00, 0xFD00, 0x7C00, 0x3C00, 0x1C00, 0x0C00, 0x0000],
    [0x0000, 0x0C00, 0x1C00, 0x3C80, 0x7C40, 0xFD40, 0xFD40, 0x7C40, 0x3C80, 0x1C00, 0x0C00, 0x0000],
    [0x0000, 0x0C40, 0x1C20, 0x3C90, 0x7C50, 0xFD50, 0xFD50, 0x7C50, 0x3C90, 0x1C20, 0x0C40, 0x0000],
];
const BRIGHTNESS: [[u16; 12]; 4] = [
    [0x0000, 0x0000, 0x0000, 0x0F00, 0x1980, 0x1680, 0x1680, 0x1980, 0x0F00, 0x0000, 0x0000, 0x0000],
    [0x0000, 0x0000, 0x0600, 0x1F80, 0x1980, 0x36C0, 0x36C0, 0x1980, 0x1F80, 0x0600, 0x0000, 0x0000],
    [0x0000, 0x0600, 0x36C0, 0x3FC0, 0x1980, 0x76E0, 0x76E0, 0x1980, 0x3FC0, 0x36C0, 0x0600, 0x0000],
    [0x0600, 0x6660, 0x76E0, 0x3FC0, 0x1980, 0xF6F0, 0xF6F0, 0x1980, 0x3FC0, 0x76E0, 0x6660, 0x0600],
];

/// A bar is this wide, with corners of a third of that.
const BAR_W: i32 = 18;
const BAR_R: i32 = BAR_W / 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Setup,
    MainMenu,
    Game,
    Settings,
    Tools,
    Error,
    About,
    Cores,
    Games,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Volume,
    Brightness,
}

pub struct Chrome {
    screen: Rect,
    /// The status bar is shown; its title, the clock, the battery.
    status: bool,
    desktop: bool,
    title: String,
    /// How much of the logo is shown in the place of the title (`logo::FULL`: all of it).
    logo: i32,
    /// GB-349: the Easy menu calls the cores "Consoles".
    easy: bool,
    clock: StackStr<16>,
    battery: i32,
    charging: bool,
    /// A screen was entered: its status bar and its title are set when the next frame is drawn.
    entered: Option<Screen>,
    /// The bar that is shown, and the two levels (0..=100).
    level: Option<Level>,
    volume: i32,
    brightness: i32,
    note: Option<String>,
    dirty: Dirty,
}

impl Chrome {
    pub const fn new() -> Self {
        Chrome {
            screen: Rect::new(0, 0, 0, 0),
            status: true,
            desktop: false,
            title: String::new(),
            logo: 0,
            easy: false,
            clock: StackStr::new(),
            battery: 0,
            charging: false,
            entered: Some(Screen::MainMenu),
            level: None,
            volume: 50,
            brightness: 50,
            note: None,
            dirty: Dirty::new(),
        }
    }

    pub fn screen_rect(&self) -> Rect { self.screen }

    pub fn set_desktop(&mut self, desktop: bool) {
        if self.desktop != desktop {
            self.desktop = desktop;
            self.mark(0, self.screen.h);
        }
    }

    pub fn set_screen(&mut self, screen: Rect) {
        if screen != self.screen {
            self.screen = screen;
            self.dirty.mark(0, screen.h);
        }
    }

    fn mark(&mut self, top: i32, bottom: i32) {
        self.dirty.mark(top.max(0), bottom.min(self.screen.h));
    }

    /// The lines to have drawn again, end exclusive.
    pub fn take_dirty(&mut self) -> Option<(i32, i32)> {
        self.dirty.take().filter(|(top, bottom)| top < bottom)
    }

    // ---- the status bar ----

    /// A screen is shown from now on. What it does to the status bar happens with its first frame
    /// (`begin_frame`): until then a title or a status bar asked for stays.
    pub fn enter(&mut self, screen: Screen) {
        self.entered = Some(screen);
    }

    /// To be called before a frame is drawn.
    pub fn begin_frame(&mut self) {
        let Some(screen) = self.entered.take() else { return };
        // The tutorial and a game have no status bar, the main menu and Cores have it; the other
        // screens keep it as the screen before them had it.
        match screen {
            Screen::Setup | Screen::Game => self.set_status(false),
            Screen::MainMenu | Screen::Cores | Screen::Games => self.set_status(true),
            _ => {}
        }
        self.set_title(match screen {
            Screen::Setup | Screen::MainMenu | Screen::Game => "",
            Screen::Settings => "Settings",
            Screen::Tools => "Tools",
            Screen::Error => "Error",
            Screen::About => "About",
            Screen::Cores => self.cores_name(),
            Screen::Games => "Games",
        });
    }

    pub fn status(&self) -> bool {
        self.status
    }

    pub fn set_status(&mut self, shown: bool) {
        if self.status != shown {
            self.status = shown;
            self.mark(0, STATUS);
        }
    }

    /// The logo of the main menu is in the status bar (0: it is not).
    pub fn set_logo(&mut self, shown: i32) {
        if self.logo != shown {
            self.logo = shown;
            self.mark_status();
        }
    }

    fn cores_name(&self) -> &'static str {
        if self.easy { "Consoles" } else { "Cores" }
    }

    /// The Classic menus or the Easy ones: the title of the Cores screen follows.
    pub fn set_easy(&mut self, easy: bool) {
        if self.easy != easy {
            let old = self.cores_name();
            self.easy = easy;
            if self.title == old {
                self.set_title(self.cores_name());
            }
        }
    }

    /// The title of the Cores screen, as the menus call it.
    pub fn title_cores(&mut self) {
        self.set_title(self.cores_name());
    }

    pub fn set_title(&mut self, title: &str) {
        if self.title != title {
            self.title.clear();
            self.title.push_str(title);
            self.mark_status();
        }
    }

    pub fn clock(&self) -> &str {
        self.clock.as_str()
    }

    pub fn set_clock(&mut self, clock: &str) {
        if self.clock.as_str() != clock {
            self.clock = StackStr::new();
            let _ = self.clock.write_str(clock);
            self.mark_status();
        }
    }

    pub fn set_battery(&mut self, level: i32, charging: bool) {
        if (self.battery, self.charging) != (level, charging) {
            self.battery = level;
            self.charging = charging;
            self.mark_status();
        }
    }

    fn mark_status(&mut self) {
        if self.status {
            let top = if self.desktop { self.screen.h - super::desktop::TASKBAR } else { 0 };
            self.mark(top, top + if self.desktop { super::desktop::TASKBAR } else { STATUS });
        }
    }

    // ---- the volume and brightness bars ----

    pub fn level(&self, which: Level) -> i32 {
        match which {
            Level::Volume => self.volume,
            Level::Brightness => self.brightness,
        }
    }

    /// A level as it is kept, without showing its bar.
    pub fn set_level(&mut self, which: Level, level: i32) {
        let level = level.clamp(0, 100);
        match which {
            Level::Volume => self.volume = level,
            Level::Brightness => self.brightness = level,
        }
        if self.level == Some(which) {
            self.mark_bar();
        }
    }

    /// Show the bar of a level (in place of the other one), or none.
    pub fn show_level(&mut self, which: Option<Level>) {
        if self.level != which {
            self.level = which;
            self.mark_bar();
        }
    }

    pub fn level_shown(&self) -> Option<Level> {
        self.level
    }

    fn bar(&self) -> Rect {
        Rect::new(8, self.screen.h / 4, BAR_W, self.screen.h / 2)
    }

    fn mark_bar(&mut self) {
        let bar = self.bar();
        self.mark(bar.y, bar.bottom());
    }

    // ---- the notification ----

    pub fn set_note(&mut self, text: Option<String>) {
        if self.note != text {
            let before = self.note_rect();
            self.note = text;
            for rect in [before, self.note_rect()].into_iter().flatten() {
                self.mark(rect.y, rect.bottom());
            }
        }
    }

    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// The notification's box: in the top right corner, 8 px from the edges.
    fn note_rect(&self) -> Option<Rect> {
        let text = self.note.as_deref()?;
        let w = 4 + 4 + FONT12.text_width(text) + 4;
        Some(Rect::new(self.screen.w - w - 8, 8, w, 4 + LINE + 4))
    }

    /// A bar or the notification is shown: what the firmware draws by itself in a game (the menu,
    /// its panels) must not be drawn over them.
    pub fn over(&self) -> bool {
        self.level.is_some() || self.note.is_some()
    }

    // ---- drawing ----

    /// Columns `x ..` of screen line `y`: what lies over the screen is put over what `px` has.
    pub fn paint<P: Pixel>(&self, y: i32, x: i32, px: &mut [P], c: &Colors<P>) {
        let span = &mut Span { y, x, px };
        if self.desktop && super::desktop::is(c.look) {
            self.draw_desktop_tray(span, c);
        } else if self.status && y < STATUS {
            self.draw_status(span, c);
        }
        if let Some(which) = self.level {
            self.draw_bar(span, c, which);
        }
        if let (Some(rect), Some(text)) = (self.note_rect(), self.note.as_deref()) {
            let opaque = |rgb: [u8; 3]| [rgb[0], rgb[1], rgb[2], 255];
            if c.look.backdrop() {
                super::widgets::overlay(span, c, rect);
            } else {
                rounded(span, rect, [4; 4], 1, opaque(c.border_rgb), opaque(c.surface_rgb));
            }
            span.text(&FONT12, rect.x + 8, rect.y + 4, text, c.text, self.screen);
        }
    }

    /// Not inlined: `paint` runs for every line of every theme.
    #[inline(never)]
    fn draw_desktop_tray<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let style = c.look.style().unwrap();
        super::desktop::taskbar(span, self.screen, style);
        let top = self.screen.h - super::desktop::TASKBAR;
        if !(top..self.screen.h).contains(&span.y) { return; }
        let mut battery = StackStr::<16>::new();
        let _ = write!(battery, "{}{}%", if self.charging { "CHG " } else { "" }, self.battery);
        let cw = FONT12.text_width(self.clock.as_str());
        let bw = FONT12.text_width(battery.as_str());
        let tray = Rect::new(self.screen.w - cw - bw - 19, top, cw + bw + 19, super::desktop::TASKBAR);
        super::desktop::tray(span, tray, style);
        look::write(span, &FONT12, tray.x + 6, cw + 1, tray.y + 1, self.clock.as_str(), &style.bar_ink, 0, tray);
        look::write(span, &FONT12, tray.x + cw + 13, bw + 1, tray.y + 1, battery.as_str(), &style.bar_ink, 0, tray);
    }

    /// Not inlined: `paint` runs for every line of every theme.
    #[inline(never)]
    fn draw_window_status<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let style = c.look.style().unwrap();
        let bar = Rect::new(2, 0, self.screen.w - 4, STATUS);
        look::draw(span, bar, &look::Paint { radius: 4, ..style.bar });
        span.fill(Rect::new(2, STATUS - 1, bar.w, 1), look::rgb(style.bar_line));
        let art = match self.title.as_str() {
            "Settings" => 3, "Tools" => 4, "Cores" | "Consoles" => 1, _ => 0,
        };
        super::desktop::icon(span, 4, 0, art);
        super::desktop::close_button(span, self.screen);
        let mut battery = StackStr::<16>::new();
        let _ = write!(battery, "{}{}%", if self.charging { "CHG " } else { "" }, self.battery);
        let cw = FONT12.text_width(self.clock.as_str());
        let bw = FONT12.text_width(battery.as_str());
        let bx = self.screen.w - 22 - bw;
        let cx = bx - 7 - cw;
        let title = if self.title == "Cores" { "Consoles" } else { &self.title };
        look::write(span, &FONT12, 23, (cx - 28).max(0), 0, title, &style.bar_ink, 0, bar);
        look::write(span, &FONT12, cx, cw + 1, 0, self.clock.as_str(), &style.bar_ink, 0, bar);
        look::write(span, &FONT12, bx, bw + 1, 0, battery.as_str(), &style.bar_ink, 0, bar);
    }

    fn draw_status<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        if super::desktop::is(c.look) {
            self.draw_window_status(span, c);
            return;
        }
        let bar = Rect::new(0, 0, self.screen.w, STATUS);
        // GB-437: the text first as its shadow, where the style has one.
        let mut ink = c.status_fg;
        if let Some(style) = c.look.style() {
            look::draw(span, Rect::new(0, 0, bar.w, STATUS - 1), &style.bar);
            span.fill(Rect::new(0, STATUS - 1, bar.w, 1), look::rgb(style.bar_line));
            if let Some(shadow) = style.bar_ink.shadow {
                self.status_text(span, bar, 1, look::rgb(shadow));
            }
            ink = look::rgb(style.bar_ink.text);
        } else {
            span.fill(bar, c.status_bg);
        }
        self.status_text(span, bar, 0, ink);
        logo::draw_bar(span, bar.w, STATUS, &c.logo, c.status_rgb, self.logo);
    }

    fn status_text<P: Pixel>(&self, span: &mut Span<P>, bar: Rect, by: i32, color: P) {
        span.text_middle(&FONT12, by, bar.w, by, &self.title, color, bar);
        span.text(&FONT12, 4 + by, by, self.clock.as_str(), color, bar);
        let mut battery = StackStr::<8>::new();
        let _ = write!(battery, "{}%", self.battery);
        let at = bar.w - 4 - FONT12.text_width(battery.as_str()) + by;
        span.text(&FONT12, at, by, battery.as_str(), color, bar);
        if self.charging {
            let label = "CHG";
            span.text(&FONT12, at - 4 - FONT12.text_width(label), by, label, color, bar);
        }
    }

    fn draw_bar<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, which: Level) {
        let bar = self.bar();
        if !bar.has_line(span.y) {
            return;
        }
        let opaque = |rgb: [u8; 3]| [rgb[0], rgb[1], rgb[2], 255];
        let level = self.level(which);
        rounded(span, bar, [BAR_R; 4], 0, [0; 4], opaque(c.track_rgb));
        // The level fills the track from the bottom. Its top corners are round only where it
        // reaches into the track's own, and no corner is rounder than half its height.
        let h = bar.h * level / 100;
        if h > 0 {
            let fill = Rect::new(bar.x, bar.bottom() - h, bar.w, h);
            let most = (h / 2).min(BAR_W / 2);
            let top = (BAR_R - (bar.h - h)).max(0).min(most);
            let bottom = BAR_R.min(most);
            let radius = [top, top, bottom, bottom];
            if radius == [0; 4] {
                span.fill(fill, P::from_rgb(c.level_rgb[0], c.level_rgb[1], c.level_rgb[2]));
            } else {
                rounded(span, fill, radius, 0, [0; 4], opaque(c.level_rgb));
            }
        }
        rounded(span, bar, [BAR_R; 4], 1, opaque(c.border_rgb), [0; 4]);
        let pictures = match which {
            Level::Volume => &VOLUME,
            Level::Brightness => &BRIGHTNESS,
        };
        let picture = &pictures[match level {
            0 => 0,
            1..=32 => 1,
            33..=65 => 2,
            _ => 3,
        }];
        span.bitmap16(bar.x + (BAR_W - 12) / 2, bar.bottom() - 12 - BAR_R, 12, picture, c.icon_dim, self.screen);
    }
}

thread_local! {
    static CHROME: RefCell<Chrome> = const { RefCell::new(Chrome::new()) };
}

/// What lies over the screens of the UI thread.
pub fn with<R>(f: impl FnOnce(&mut Chrome) -> R) -> R {
    CHROME.with(|c| f(&mut c.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 240, 160);
    const COLORS: Colors<u8> = Colors {
        look: crate::ui::look::Look::Flat,
        bg_rgb: [0; 3],
        bg: 1, surface: 2, surface_alt: 3, highlight: 4, border: 5, border_dim: 6, text: 7,
        text_dim: 8, text_secondary: 9, icon: 10, fg: 11, fg_highlight: 12, fg_surface: 13, fg_accent: 27,
        logo_face: 14, logo: crate::ui::logo::PLAIN, status_rgb: [0; 3], fg_rgba: [16, 0, 0, 255], status_bg: 20, status_fg: 21, icon_dim: 22,
        border_rgb: [23, 0, 0], surface_rgb: [24, 0, 0], track_rgb: [25, 0, 0], level_rgb: [26, 0, 0],
    };

    fn shown() -> Chrome {
        let mut c = Chrome::new();
        c.set_screen(SCREEN);
        c.begin_frame();
        c.take_dirty();
        c
    }

    fn line(c: &Chrome, y: i32) -> [u8; 240] {
        let mut px = [99u8; 240];
        c.paint(y, 0, &mut px, &COLORS);
        px
    }

    #[test]
    fn a_screen_sets_its_status_bar_with_its_first_frame() {
        let mut c = shown();
        assert!(c.status());
        c.enter(Screen::Game);
        assert!(c.status());
        c.begin_frame();
        assert!(!c.status());
        assert_eq!(c.take_dirty(), Some((0, STATUS)));
        // Settings keeps what the screen before it had; Cores shows the bar.
        c.enter(Screen::Settings);
        c.begin_frame();
        assert!(!c.status());
        assert_eq!(c.title, "Settings");
        c.enter(Screen::Cores);
        c.begin_frame();
        assert!(c.status());
        assert_eq!(c.title, "Cores");
        // Nothing entered: a title set since stays.
        c.set_title("Select ROM");
        c.begin_frame();
        assert_eq!(c.title, "Select ROM");
    }

    #[test]
    fn the_status_bar_covers_its_lines_only_while_shown() {
        let mut c = shown();
        c.set_clock("12:34");
        c.set_battery(80, false);
        let top = line(&c, 0);
        assert!(top.iter().all(|&p| p == 20 || p == 21));
        assert!(line(&c, 6).contains(&21));
        assert_eq!(line(&c, STATUS), [99; 240]);
        c.set_status(false);
        assert_eq!(line(&c, 6), [99; 240]);
    }

    #[test]
    fn what_the_status_bar_says_marks_it_only_while_shown() {
        let mut c = shown();
        c.set_clock("12:34");
        assert_eq!(c.take_dirty(), Some((0, STATUS)));
        c.set_clock("12:34");
        assert_eq!(c.take_dirty(), None);
        c.set_battery(79, true);
        assert_eq!(c.take_dirty(), Some((0, STATUS)));
        c.set_title("Tools");
        assert_eq!(c.take_dirty(), Some((0, STATUS)));
        c.set_status(false);
        c.take_dirty();
        c.set_clock("12:35");
        c.set_battery(78, false);
        c.set_title("About");
        assert_eq!(c.take_dirty(), None);
    }

    #[test]
    fn charging_is_said_left_of_the_battery() {
        let mut c = shown();
        c.set_battery(100, false);
        let plain = line(&c, 6);
        c.set_battery(100, true);
        let charging = line(&c, 6);
        let first = |l: &[u8; 240]| l.iter().skip(120).position(|&p| p == 21).unwrap();
        assert!(first(&charging) < first(&plain));
        assert_eq!(charging[236..], [20; 4]);
    }

    #[test]
    fn a_bar_lies_at_the_left_in_the_middle_half() {
        let mut c = shown();
        c.set_level(Level::Volume, 50);
        assert_eq!(c.take_dirty(), None);
        c.show_level(Some(Level::Volume));
        assert_eq!(c.take_dirty(), Some((40, 120)));
        assert_eq!(line(&c, 39), line(&c, 121));
        let track = line(&c, 60);
        assert_eq!(track[7], 99);
        assert_eq!(track[8], 23);
        assert_eq!(track[9..25], [25; 16]);
        assert_eq!(track[25], 23);
        assert_eq!(track[26], 99);
        // Half of it is filled, from the bottom.
        assert_eq!(line(&c, 79)[9..25], [25; 16]);
        assert_eq!(line(&c, 80)[9..25], [26; 16]);
        // Its corners are round.
        assert_eq!(line(&c, 40)[8], 99);
        assert_eq!(line(&c, 119)[25], 99);
        c.set_level(Level::Volume, 55);
        assert_eq!(c.take_dirty(), Some((40, 120)));
        c.show_level(None);
        assert_eq!(c.take_dirty(), Some((40, 120)));
        assert_eq!(line(&c, 60), [99; 240]);
    }

    #[test]
    fn one_bar_at_a_time_each_with_its_level() {
        let mut c = shown();
        c.set_level(Level::Volume, 0);
        c.set_level(Level::Brightness, 100);
        c.show_level(Some(Level::Volume));
        assert!(!line(&c, 100).contains(&26));
        c.show_level(Some(Level::Brightness));
        assert_eq!(c.level_shown(), Some(Level::Brightness));
        assert_eq!(line(&c, 45)[10..24], [26; 14]);
        c.set_level(Level::Volume, 250);
        assert_eq!(c.level(Level::Volume), 100);
        c.set_level(Level::Brightness, -3);
        assert_eq!(c.level(Level::Brightness), 0);
    }

    #[test]
    fn the_notification_is_as_wide_as_its_text_in_the_top_right_corner() {
        let mut c = shown();
        c.set_status(false);
        c.take_dirty();
        c.set_note(Some("Saved".into()));
        assert_eq!(c.take_dirty(), Some((8, 32)));
        let w = (12 + FONT12.text_width("Saved")) as usize;
        let row = line(&c, 20);
        assert_eq!(row[232..], [99; 8]);
        assert_eq!(row[231], 23);
        assert_eq!(row[232 - w], 23);
        assert_eq!(row[231 - w], 99);
        assert!(row[232 - w..232].contains(&7));
        assert_eq!(line(&c, 7), [99; 240]);
        assert_eq!(line(&c, 32), [99; 240]);
        c.set_note(Some("Saved".into()));
        assert_eq!(c.take_dirty(), None);
        c.set_note(None);
        assert_eq!(c.take_dirty(), Some((8, 32)));
        assert_eq!(line(&c, 20), [99; 240]);
    }

    #[test]
    fn the_logo_marks_the_status_bar_only() {
        let mut c = Chrome::new();
        c.set_screen(Rect::new(0, 0, 240, 160));
        c.take_dirty();
        c.set_logo(super::logo::FULL);
        assert_eq!(c.take_dirty(), Some((0, STATUS)));
        c.set_logo(super::logo::FULL);
        assert_eq!(c.take_dirty(), None);
    }

    #[test]
    fn the_notification_lies_over_the_status_bar() {
        let mut c = shown();
        c.set_note(Some("Saved".into()));
        let row = line(&c, 14);
        assert_eq!(row[0], 20);
        assert_eq!(row[231], 23);
        assert_eq!(row[230], 24);
    }
}
