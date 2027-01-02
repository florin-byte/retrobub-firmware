//! GB-328: the Tools screen (the list of tools and the page of each), held and drawn by the
//! firmware, as the Cores and Settings screens. What a tool does (the USB drive, the cartridge
//! reader, reading the battery) stays in `state/tools.rs`.

use core::cell::RefCell;
use core::fmt::Write;

use super::draw::{Pixel, Rect, Span, StackStr, FONT12, FONT12B};
use super::game_screen::Key;
use super::list::List;
use super::games_tags::{Icon, Move, Style, Surface, Tag};
use super::games_scan::{Error, Progress, Stage, Summary};
use super::look;
use super::widgets::{self, Colors, Dirty, BTN_A, BTN_B, BTN_HOME, GAP, HINT, LINE, STATUS};

const ROW: i32 = 20;
const TOOLS: [&str; 4] = [
    "Scan card for games",
    "Mount SD Card over USB",
    "FlashGBX Cartridge Backup / Restore",
    "Debug battery info",
];
/// The battery is read this often while its page is shown.
pub const BATTERY_MS: u32 = 500;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    List,
    Usb,
    Cart,
    Battery,
    Scan,
    /// GB-435: after a scan: which of the folders that are new are to be lists.
    Folders,
}

/// What the firmware has to do after a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    MainMenu,
    /// Show the card to the computer as a USB drive.
    StartUsb,
    /// Stop the USB drive and start the console again.
    EndUsb,
    StartCart,
    EndCart,
    StartScan,
    CancelScan,
    /// GB-435: the folders were chosen (`take_folders`).
    SaveFolders,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ScanState {
    Ready,
    Running,
    Done(Summary),
    Failed(Error),
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Battery {
    pub charging: bool,
    pub vbus_good: bool,
    pub voltage: f32,
    pub level: f32,
    pub current: f32,
}

pub struct ToolsScreen {
    active: bool,
    screen: Rect,
    page: Page,
    list: List,
    /// A card is in the console.
    mounted: bool,
    battery: Battery,
    /// Since the battery was last read.
    battery_ms: u32,
    scan: ScanState,
    progress: Progress,
    cancel_requested: bool,
    /// GB-435: the folders the scan has not met before, to choose from.
    folders: Option<Surface>,
    dirty: Dirty,
}

impl ToolsScreen {
    pub const fn new() -> Self {
        ToolsScreen {
            active: false,
            screen: Rect::new(0, 0, 0, 0),
            page: Page::List,
            list: List::new(true),
            mounted: false,
            battery: Battery { charging: false, vbus_good: false, voltage: 0.0, level: 0.0, current: 0.0 },
            battery_ms: 0,
            scan: ScanState::Ready,
            progress: Progress { folders: 0, games: 0, stage: Stage::Cores, made: 0, total: 0 },
            cancel_requested: false,
            folders: None,
            dirty: Dirty::new(),
        }
    }

    /// The Tools screen is the one shown, or not any more. Shown anew, it opens on its list.
    pub fn set_active(&mut self, active: bool, screen: Rect) {
        if active == self.active && (!active || screen == self.screen) {
            return;
        }
        let entered = active && !self.active;
        self.active = active;
        self.screen = screen;
        if !active {
            self.dirty.take();
            return;
        }
        if entered {
            self.open_list();
        } else {
            self.list.resize(ROW, self.view().h);
        }
        self.mark_all();
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn page(&self) -> Page {
        self.page
    }

    pub fn scanning(&self) -> bool {
        self.active && self.page == Page::Scan && self.scan == ScanState::Running
    }

    pub fn scan_progress(&mut self, progress: Progress) {
        if self.scanning() && self.progress != progress {
            let pictures = |stage| matches!(stage, Stage::Icons | Stage::Covers);
            let changed = self.progress.stage != progress.stage
                && (pictures(progress.stage) || pictures(self.progress.stage));
            self.progress = progress;
            if changed {
                // Another number of lines and "Stop" instead of "Cancel".
                self.mark_all();
                return;
            }
            // Only the counter row changes while scanning, including phase changes; while covers
            // are made the row above it counts too.
            let area = widgets::area(self.screen);
            let top = middle(area.y, area.h, 2 * LINE);
            let first = if progress.stage == Stage::Covers { top } else { top + LINE };
            self.mark(first.max(area.y), (top + 2 * LINE).min(area.bottom()));
        }
    }

    pub fn scan_finished(&mut self, result: Result<Summary, Error>) {
        // Not `scanning()`: a scan that ends while Tools is not shown must still end here.
        if self.scan != ScanState::Running {
            return;
        }
        // B while the pictures were made: the list is in place, the result says what was made.
        if self.cancel_requested && result.is_err() {
            self.open_list();
        } else {
            self.scan = match result {
                Ok(summary) => ScanState::Done(summary),
                Err(error) => ScanState::Failed(error),
            };
            self.mark_all();
        }
    }

    /// GB-435: the folders with games that `folders.txt` does not name yet, with their numbers of
    /// games. The user is asked about them once.
    pub fn set_folders(&mut self, folders: Vec<(String, u32)>) {
        if folders.is_empty() || self.page != Page::Scan || !matches!(self.scan, ScanState::Done(_)) {
            return;
        }
        let tags = folders
            .into_iter()
            .map(|(name, count)| Tag { name, icon: Icon::Folder, count: Some(count), section: "New folders on the card", checked: false })
            .collect();
        let view = self.folders_view();
        self.folders = Some(Surface::new(tags, 0, Style::Tags, view.w, view.h));
        self.mark_all();
    }

    /// What was chosen, for `folders.txt`.
    pub fn take_folders(&mut self) -> Vec<(String, bool)> {
        let Some(mut folders) = self.folders.take() else { return Vec::new() };
        folders.tags_mut().iter_mut().map(|tag| (std::mem::take(&mut tag.name), tag.checked)).collect()
    }

    fn folders_view(&self) -> Rect {
        let area = widgets::area(self.screen);
        let top = area.y + LINE + GAP;
        Rect::new(area.x, top, area.w, area.bottom() - HINT - GAP - LINE - GAP - top)
    }

    fn folders_button(&mut self, key: Key, repeat: bool) -> Option<Action> {
        let folders = self.folders.as_mut()?;
        let go = match key {
            Key::Up => Move::Up,
            Key::Down => Move::Down,
            Key::Left => Move::Left,
            Key::Right => Move::Right,
            Key::A if !repeat => {
                let at = folders.selected();
                let tag = &mut folders.tags_mut()[at];
                tag.checked = !tag.checked;
                self.mark_all();
                return None;
            }
            // Those without a mark are known from now on, and not asked about again.
            Key::B if !repeat => {
                self.open_list();
                return Some(Action::SaveFolders);
            }
            _ => return None,
        };
        if folders.go(go) || (!repeat && folders.wrap(go)) {
            self.mark_all();
        }
        None
    }

    pub fn set_mounted(&mut self, mounted: bool) {
        if self.mounted != mounted {
            self.mounted = mounted;
            if matches!(self.page, Page::Usb | Page::Scan) {
                self.mark_all();
            }
        }
    }

    /// The battery's page is shown and `elapsed_ms` have passed: true when it is time to read the
    /// battery again (`set_battery`).
    pub fn battery_due(&mut self, elapsed_ms: u32) -> bool {
        if !self.active || self.page != Page::Battery {
            return false;
        }
        self.battery_ms = self.battery_ms.saturating_add(elapsed_ms);
        if self.battery_ms < BATTERY_MS {
            return false;
        }
        self.battery_ms = 0;
        true
    }

    pub fn set_battery(&mut self, battery: Battery) {
        // NaN (a value that could not be read) is never equal to itself: compare what is shown.
        let same = |a: f32, b: f32| a == b || (a.is_nan() && b.is_nan());
        let unchanged = self.battery.charging == battery.charging
            && self.battery.vbus_good == battery.vbus_good
            && same(self.battery.voltage, battery.voltage)
            && same(self.battery.level, battery.level)
            && same(self.battery.current, battery.current);
        self.battery = battery;
        if !unchanged && self.page == Page::Battery {
            let area = widgets::area(self.screen);
            let top = self.values_top();
            self.mark(top.max(area.y), (top + 5 * LINE).min(area.bottom()));
        }
    }

    /// A button was pressed (`repeat`: it is held) or released.
    pub fn button(&mut self, key: Key, pressed: bool, repeat: bool) -> Option<Action> {
        if !self.active {
            return None;
        }
        match self.page {
            Page::List if pressed => {
                let visible = self.view().h;
                let before = self.list;
                match key {
                    Key::Up => self.list.up(ROW, visible),
                    Key::Down => self.list.down(ROW, visible),
                    Key::A if !repeat => return self.open(self.list.current()?),
                    Key::B => return Some(Action::MainMenu),
                    _ => {}
                }
                if before != self.list {
                    let container = self.container();
                    self.mark(container.y, container.bottom());
                }
                None
            }
            // Leaving these two starts the console again: only Home, on its release.
            Page::Usb if !pressed && key == Key::Home => Some(Action::EndUsb),
            Page::Cart if !pressed && key == Key::Home => Some(Action::EndCart),
            Page::Battery if !pressed && key == Key::B => {
                self.open_list();
                None
            }
            Page::Scan if pressed && !repeat && key == Key::A
                && self.scan == ScanState::Ready && self.mounted =>
            {
                self.scan = ScanState::Running;
                self.progress = Progress { folders: 0, games: 0, stage: Stage::Cores, made: 0, total: 0 };
                self.cancel_requested = false;
                self.mark_all();
                Some(Action::StartScan)
            }
            Page::Scan if pressed && !repeat && key == Key::A && self.folders.is_some() => {
                self.page = Page::Folders;
                self.mark_all();
                None
            }
            Page::Folders if pressed => self.folders_button(key, repeat),
            Page::Scan if !pressed && key == Key::B => {
                if self.scanning() {
                    if self.cancel_requested {
                        return None;
                    }
                    self.cancel_requested = true;
                    Some(Action::CancelScan)
                } else {
                    self.open_list();
                    None
                }
            }
            _ => None,
        }
    }

    fn open(&mut self, tool: usize) -> Option<Action> {
        let (page, action) = match tool {
            // Without a card there is nothing to show to the computer.
            0 => (Page::Scan, None),
            1 => (Page::Usb, self.mounted.then_some(Action::StartUsb)),
            2 => (Page::Cart, Some(Action::StartCart)),
            _ => (Page::Battery, None),
        };
        self.page = page;
        self.scan = ScanState::Ready;
        self.folders = None;
        self.cancel_requested = false;
        // The battery's page starts empty; its values come with the first reading.
        self.battery = Battery::default();
        self.battery_ms = 0;
        self.mark_all();
        action
    }

    /// The folders stay until they are taken: leaving their page is what saves them.
    fn open_list(&mut self) {
        self.page = Page::List;
        self.list.reset(TOOLS.len(), Some(0), ROW, self.view().h);
        self.mark_all();
    }

    fn mark(&mut self, top: i32, bottom: i32) {
        if self.active {
            self.dirty.mark(top, bottom);
        }
    }

    fn mark_all(&mut self) {
        self.mark(0, self.screen.h);
    }

    /// The lines to have drawn again, end exclusive.
    pub fn take_dirty(&mut self) -> Option<(i32, i32)> {
        self.dirty.take().filter(|_| self.active)
    }

    fn container(&self) -> Rect {
        let area = widgets::area(self.screen);
        Rect::new(area.x, area.y, area.w, area.h - GAP - HINT)
    }

    fn view(&self) -> Rect {
        let c = self.container();
        Rect::new(c.x + 2, c.y + 2, c.w - 8, c.h - 4)
    }

    /// The top of the battery's five lines: in the middle of the screen.
    fn values_top(&self) -> i32 {
        let area = widgets::area(self.screen);
        middle(area.y, area.h, 5 * LINE)
    }

    /// Columns `x ..` of screen line `y`, as the screen has them.
    pub fn paint<P: Pixel>(&self, y: i32, x: i32, px: &mut [P], c: &Colors<P>) {
        widgets::clear(px, c);
        if !self.active || y < STATUS {
            return;
        }
        let span = &mut Span { y, x, px };
        let area = widgets::area(self.screen);
        if !matches!(self.page, Page::List | Page::Folders) {
            widgets::panel(span, c, Rect::new(area.x, area.y, area.w, area.h - HINT - 10));
        }
        match self.page {
            Page::List => {
                let view = self.view();
                widgets::list_frame(span, c, self.container(), view, &self.list, ROW);
                if view.has_line(y) {
                    let index = ((y - view.y + self.list.scroll()) / ROW) as usize;
                    if let Some(name) = TOOLS.get(index) {
                        let top = view.y - self.list.scroll() + index as i32 * ROW;
                        let selected = self.list.current() == Some(index);
                        if let Some(style) = c.look.style() {
                            let ink = if selected { &style.row_ink } else { &style.panel_ink };
                            look::write(span, &FONT12, view.x + 6, view.w - 10, top + 2, name, ink, 0, view);
                        } else {
                            span.text_fit(&FONT12, view.x + 2, view.w - 4, top + 2, name, if selected { c.fg_highlight } else { c.fg }, view);
                        }
                    }
                }
                widgets::hints(span, c, self.screen, &[(&BTN_B, "Back"), (&BTN_A, "Select")]);
            }
            Page::Usb => {
                let text = if self.mounted { "Now exposing the SD card as USB drive" } else { "Error: no SD card mounted" };
                self.draw_text(span, c, &[text]);
                self.draw_hint(span, c, &BTN_HOME, "Exit");
            }
            Page::Scan => self.paint_scan(span, c),
            Page::Folders => {
                widgets::panel(span, c, Rect::new(area.x, area.y, area.w, LINE));
                let view = self.folders_view();
                widgets::panel(span, c, Rect::new(area.x, view.bottom() + GAP, area.w, LINE));
                span.text_middle(&FONT12B, area.x, area.w, area.y, "Show these folders as lists?", c.fg, area);
                if let Some(folders) = &self.folders {
                    let view = self.folders_view();
                    folders.paint(span, c, view, None);
                    let mut text = StackStr::<24>::new();
                    if let Some(count) = folders.current().and_then(|t| t.count) {
                        let _ = write!(text, "{count} games");
                    }
                    span.text_middle(&FONT12, area.x, area.w, view.bottom() + GAP, text.as_str(), c.text_secondary, area);
                    let label = if folders.current().is_some_and(|t| t.checked) { "No" } else { "Yes" };
                    widgets::hints(span, c, self.screen, &[(&BTN_B, "Done"), (&BTN_A, label)]);
                }
            }
            Page::Cart => {
                self.draw_text(
                    span,
                    c,
                    &[
                        "Cartridge Backup and Restore Mode",
                        "",
                        "Connect Game Bub to a computer running FlashGBX",
                        "See the User Guide for more information",
                    ],
                );
                self.draw_hint(span, c, &BTN_HOME, "Exit");
            }
            Page::Battery => {
                span.text_middle(&FONT12B, area.x, area.w, area.y + 8, "Battery Info", c.fg, self.screen);
                // Two columns of 45 % of the width, 8 px apart, in the middle: names end where the
                // values begin.
                let column = area.w as f32 * 0.45;
                let left = area.x as f32 + (area.w as f32 - 2.0 * column - 8.0) / 2.0;
                let names_end = (left + column + 0.5).floor() as i32;
                let values = (left + column + 8.0 + 0.5).floor() as i32;
                let top = self.values_top();
                let line = (y - top).div_euclid(LINE);
                let b = &self.battery;
                let mut value = StackStr::<24>::new();
                let name = match line {
                    0 => {
                        let _ = value.write_str(if b.charging { "yes" } else { "no" });
                        "Charging:"
                    }
                    1 => {
                        let _ = value.write_str(if b.vbus_good { "yes" } else { "no" });
                        "VBUS Good:"
                    }
                    2 => {
                        let _ = write!(value, "{:.2} V", b.voltage);
                        "Voltage:"
                    }
                    3 => {
                        let _ = write!(value, "{:.2}%", b.level);
                        "Level:"
                    }
                    4 => {
                        let _ = write!(value, "{:.3} A", b.current);
                        "Current:"
                    }
                    _ => "",
                };
                if !name.is_empty() {
                    let at = top + line * LINE;
                    span.text(&FONT12, names_end - FONT12.text_width(name), at, name, c.fg, self.screen);
                    span.text(&FONT12, values, at, value.as_str(), c.fg, self.screen);
                }
                self.draw_hint(span, c, &BTN_B, "Back");
            }
        }
    }

    fn paint_scan<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let mut first = StackStr::<64>::new();
        let mut second = StackStr::<64>::new();
        if !self.mounted {
            self.draw_text(span, c, &["Error: no SD card mounted"]);
        } else {
            match self.scan {
                ScanState::Ready => self.draw_text(span, c, &[
                    "Build the Games list on this card.",
                    "Covers are kept; new ones come from PNG.",
                    "Up to 3072 games; more: use the card page.",
                ]),
                ScanState::Running if self.progress.stage == Stage::Icons => {
                    self.draw_text(span, c, &["Making console pictures..."]);
                }
                ScanState::Running if self.progress.stage == Stage::Covers => {
                    let _ = write!(first, "Covers from PNG: {} made", self.progress.made);
                    let _ = write!(second, "{} of {} games checked", self.progress.games, self.progress.total);
                    self.draw_text(span, c, &[first.as_str(), second.as_str()]);
                }
                ScanState::Running => {
                    let _ = write!(second, "{} folders, {} games", self.progress.folders, self.progress.games);
                    self.draw_text(span, c, &["Scanning...", second.as_str()]);
                }
                ScanState::Done(summary) => {
                    let _ = write!(first, "Done. {} games.", summary.games);
                    let _ = write!(second, "{} with covers.", summary.covers);
                    let mut third = StackStr::<64>::new();
                    let mut fourth = StackStr::<64>::new();
                    let mut lines = [first.as_str(), second.as_str(), "", ""];
                    let mut n = 2;
                    if summary.made > 0 || summary.icons > 0 {
                        let _ = write!(third, "New: {} covers, {} console pictures.", summary.made, summary.icons);
                        lines[n] = third.as_str();
                        n += 1;
                    }
                    if let Some(folders) = &self.folders {
                        let count = folders.tags().len();
                        let _ = write!(fourth, "{count} new folder{} can be shown as lists.", if count == 1 { "" } else { "s" });
                        lines[n] = fourth.as_str();
                        n += 1;
                    }
                    self.draw_text(span, c, &lines[..n]);
                }
                ScanState::Failed(error) => {
                    let lines: &[&str] = match error {
                        Error::Memory => &["Not enough memory.", "Restart the console and try again."],
                        Error::Cancelled => &["Scan cancelled.", "Previous list kept."],
                        Error::Limit(limit) => {
                            let _ = write!(first, "Too many games for a scan ({}).", limit);
                            &[first.as_str(), "Use the card page on a computer."]
                        }
                        Error::Io => &["Card read or write failed.", "Try scanning again."],
                        Error::Invalid => &["Invalid card data", "or a name exceeds scanner limits."],
                    };
                    self.draw_text(span, c, lines);
                }
            }
        }
        if self.scan == ScanState::Ready && self.mounted {
            widgets::hints(span, c, self.screen, &[(&BTN_B, "Back"), (&BTN_A, "Start")]);
        } else if self.folders.is_some() {
            widgets::hints(span, c, self.screen, &[(&BTN_B, "Later"), (&BTN_A, "Choose")]);
        } else {
            // From the pictures on, the list is in place: B only stops, what is made stays.
            let label = match (self.scanning(), self.progress.stage) {
                (true, Stage::Icons | Stage::Covers) => "Stop",
                (true, _) => "Cancel",
                _ => "Back",
            };
            self.draw_hint(span, c, &BTN_B, label);
        }
    }

    /// Lines of text in the middle of the screen, each in the middle of the widest one. They are
    /// not wrapped: a line wider than the screen is cut at both ends.
    fn draw_text<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, lines: &[&str]) {
        let area = widgets::area(self.screen);
        let width = lines.iter().map(|l| FONT12.text_width(l)).max().unwrap_or(0);
        let width = if c.look.backdrop() { width.min(area.w - 8) } else { width };
        let x = middle(area.x, area.w, width);
        let top = middle(area.y, area.h, lines.len() as i32 * LINE);
        let line = (span.y - top).div_euclid(LINE);
        if let Some(text) = usize::try_from(line).ok().and_then(|i| lines.get(i)) {
            span.text_middle(&FONT12, x, width, top + line * LINE, text, c.fg, self.screen);
        }
    }

    /// One button hint in the middle, a little above the bottom.
    fn draw_hint<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>, icon: &[u16; 12], label: &str) {
        if c.look.backdrop() {
            widgets::hints(span, c, self.screen, &[(icon, label)]);
            return;
        }
        let area = widgets::area(self.screen);
        let x = middle(area.x, area.w, widgets::hint_width(label));
        widgets::hint(span, c, x, area.bottom() - HINT - 8, icon, label, self.screen);
    }
}

/// Where something `size` long starts to lie in the middle of `room` from `start`.
fn middle(start: i32, room: i32, size: i32) -> i32 {
    (start as f32 + (room - size) as f32 / 2.0 + 0.5).floor() as i32
}

thread_local! {
    static SCREEN: RefCell<ToolsScreen> = const { RefCell::new(ToolsScreen::new()) };
}

pub fn with<R>(f: impl FnOnce(&mut ToolsScreen) -> R) -> R {
    SCREEN.with(|screen| f(&mut screen.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(mounted: bool) -> ToolsScreen {
        let mut s = ToolsScreen::new();
        s.set_mounted(mounted);
        s.set_active(true, Rect::new(0, 0, 240, 160));
        s.take_dirty();
        s
    }

    fn press(s: &mut ToolsScreen, keys: &[Key]) -> Option<Action> {
        let mut last = None;
        for key in keys {
            last = s.button(*key, true, false);
            assert_eq!(s.button(*key, false, false), None);
        }
        last
    }

    #[test]
    fn the_list_goes_round_and_b_leaves() {
        let mut s = shown(true);
        press(&mut s, &[Key::Up]);
        assert_eq!(s.list.current(), Some(3));
        press(&mut s, &[Key::Down]);
        assert_eq!(s.list.current(), Some(0));
        assert_eq!(s.button(Key::B, true, false), Some(Action::MainMenu));
        // Home does nothing in the list, and a held A opens nothing.
        assert_eq!(s.button(Key::Home, false, false), None);
        assert_eq!(s.button(Key::A, true, true), None);
        assert_eq!(s.page(), Page::List);
    }

    #[test]
    fn the_usb_drive_starts_with_a_card_and_ends_on_home() {
        let mut s = shown(true);
        press(&mut s, &[Key::Down]);
        assert_eq!(s.button(Key::A, true, false), Some(Action::StartUsb));
        assert_eq!(s.page(), Page::Usb);
        // Nothing but the release of Home leaves the page.
        assert_eq!(press(&mut s, &[Key::B, Key::A, Key::Up]), None);
        assert_eq!(s.button(Key::Home, true, false), None);
        assert_eq!(s.button(Key::Home, false, false), Some(Action::EndUsb));

        let mut s = shown(false);
        press(&mut s, &[Key::Down]);
        assert_eq!(s.button(Key::A, true, false), None);
        assert_eq!(s.page(), Page::Usb);
        assert_eq!(s.button(Key::Home, false, false), Some(Action::EndUsb));
    }

    #[test]
    fn the_cartridge_reader_starts_and_ends_on_home() {
        let mut s = shown(true);
        press(&mut s, &[Key::Down, Key::Down]);
        assert_eq!(s.button(Key::A, true, false), Some(Action::StartCart));
        assert_eq!(press(&mut s, &[Key::B]), None);
        assert_eq!(s.button(Key::Home, false, false), Some(Action::EndCart));
    }

    #[test]
    fn the_battery_is_read_by_the_clock_and_b_goes_back() {
        let mut s = shown(true);
        assert!(!s.battery_due(1000));
        press(&mut s, &[Key::Down, Key::Down, Key::Down]);
        assert_eq!(s.button(Key::A, true, false), None);
        assert_eq!(s.page(), Page::Battery);
        s.take_dirty();
        assert!(!s.battery_due(499));
        assert!(s.battery_due(1));
        assert!(!s.battery_due(100));
        // The same values again: nothing to draw. Other values: their lines.
        s.set_battery(Battery::default());
        assert_eq!(s.take_dirty(), None);
        s.set_battery(Battery { level: f32::NAN, ..Battery::default() });
        assert!(s.take_dirty().is_some());
        s.set_battery(Battery { level: f32::NAN, ..Battery::default() });
        assert_eq!(s.take_dirty(), None);
        // B leaves on its release, to the first row of the list.
        assert_eq!(s.button(Key::B, true, false), None);
        assert_eq!(s.page(), Page::Battery);
        assert_eq!(s.button(Key::B, false, false), None);
        assert_eq!((s.page(), s.list.current()), (Page::List, Some(0)));
    }

    #[test]
    fn shown_again_it_opens_on_the_list() {
        let mut s = shown(true);
        press(&mut s, &[Key::Down, Key::Down, Key::A]);
        s.set_active(false, Rect::new(0, 0, 240, 160));
        assert_eq!(s.button(Key::B, true, false), None);
        s.set_active(true, Rect::new(0, 0, 240, 160));
        assert_eq!((s.page(), s.list.current()), (Page::List, Some(0)));
    }

    #[test]
    fn every_line_can_be_drawn() {
        let colors = Colors {
            look: crate::ui::look::Look::Flat,
            bg_rgb: [0; 3],
            bg: 0u8, surface: 1, surface_alt: 2, highlight: 3, border: 4, border_dim: 5, text: 6,
            text_dim: 7, text_secondary: 8, icon: 9, fg: 10, fg_highlight: 11, fg_surface: 12, fg_accent: 27,
            logo_face: 13, logo: crate::ui::logo::PLAIN, status_rgb: [0; 3], fg_rgba: [15, 0, 0, 255], status_bg: 20, status_fg: 21, icon_dim: 22,
            border_rgb: [23, 0, 0], surface_rgb: [24, 0, 0], track_rgb: [25, 0, 0], level_rgb: [26, 0, 0],
        };
        for (w, h) in [(240, 160), (360, 240), (40, 30), (0, 0)] {
            for tool in 0..4 {
                let mut s = shown(true);
                s.set_active(true, Rect::new(0, 0, w, h));
                for _ in 0..tool {
                    press(&mut s, &[Key::Down]);
                }
                let mut line = vec![0u8; w as usize];
                for open in [false, true] {
                    if open {
                        s.button(Key::A, true, false);
                        s.set_battery(Battery { voltage: f32::NAN, level: -1.0e30, current: 1.0e30, ..Battery::default() });
                    }
                    for y in 0..h {
                        s.paint(y, 0, &mut line, &colors);
                    }
                }
            }
        }
    }

    #[test]
    fn scan_starts_once_and_b_waits_for_worker_cleanup() {
        let mut s = shown(true);
        assert_eq!(s.button(Key::A, true, false), None);
        assert_eq!(s.page(), Page::Scan);
        assert_eq!(s.button(Key::A, true, false), Some(Action::StartScan));
        assert!(s.scanning());
        assert_eq!(s.button(Key::A, true, false), None);
        assert_eq!(s.button(Key::Home, false, false), None);
        s.take_dirty();
        let progress = Progress { folders: 138, games: 1294, stage: Stage::Scanning, made: 0, total: 0 };
        s.scan_progress(progress);
        let dirty = s.take_dirty().unwrap();
        assert_eq!(dirty.1 - dirty.0, LINE);
        s.scan_progress(progress);
        assert_eq!(s.take_dirty(), None);
        assert_eq!(s.button(Key::B, false, false), Some(Action::CancelScan));
        assert!(s.scanning());
        assert_eq!(s.button(Key::B, false, false), None);
        s.scan_finished(Err(Error::Cancelled));
        assert_eq!(s.page(), Page::List);
    }

    #[test]
    fn scan_without_card_and_worker_results() {
        let mut s = shown(false);
        s.button(Key::A, true, false);
        assert_eq!(s.button(Key::A, true, false), None);
        assert!(!s.scanning());
        s.button(Key::B, false, false);
        assert_eq!(s.page(), Page::List);
        s.set_mounted(true);
        for result in [Ok(Summary { games: 100, covers: 42, made: 0, icons: 0 }), Err(Error::Memory)] {
            s.button(Key::A, true, false);
            s.button(Key::A, true, false);
            s.scan_finished(result);
            assert!(!s.scanning());
            assert_eq!(s.page(), Page::Scan);
            s.button(Key::B, false, false);
            assert_eq!(s.page(), Page::List);
        }
    }
}
