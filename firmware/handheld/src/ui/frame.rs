//! A frame of the UI, drawn line by line (GB-345; until then Slint's line renderer handed the
//! lines on): which lines are to be drawn again, what a line is made of, and where it goes.
//!
//! A line is the screen that is shown, with what lies over every screen (the status bar, a
//! volume or brightness bar, the notification) and the power menu over it. In a game, the menu
//! and its panels are put over that; with the outline pass (GB-181) the lines are kept and sent
//! with the outline after the frame.

use core::cell::RefCell;
use std::time::Instant;

use super::look::Look;
use super::draw::Rect;
use super::outline::Outline;
use super::pixel::Argb1555;
use super::shell::{self, ScreenId};
use super::widgets::{Areas, Colors};
use super::{
    cheats_page, chrome, cores_screen, game_menu, game_pages, games_screen, info_screen, logo, main_menu_screen, power_menu,
    settings_panel, settings_screen, setup_screen, tools_screen, wallpaper,
};

/// The colors of the Settings panel over a game: white, which the firmware outlines in black.
pub fn panel_colors() -> settings_panel::Colors<Argb1555> {
    settings_panel::Colors { text: Argb1555::from_rgb(0xFF, 0xFF, 0xFF), transparent: Argb1555::TRANSPARENT }
}

/// The colors of the in-game menu (white and light gray once the FPGA has reduced the overlay to
/// its four colors).
pub fn menu_colors() -> game_menu::Colors<Argb1555> {
    game_menu::Colors {
        text: Argb1555::from_rgb(0xFF, 0xFF, 0xFF),
        dim: Argb1555::from_rgb(0xD8, 0xD8, 0xD8),
        transparent: Argb1555::TRANSPARENT,
    }
}

/// The colors of the Cheats page over a game.
pub fn cheats_colors() -> cheats_page::Colors<Argb1555> {
    cheats_page::Colors {
        text: Argb1555::from_rgb(0xFF, 0xFF, 0xFF),
        dim: Argb1555::from_rgb(0x80, 0x80, 0x80),
        line: Argb1555::from_rgb(0x58, 0x58, 0x58),
        inverse: Argb1555::from_rgb(0, 0, 0),
        transparent: Argb1555::TRANSPARENT,
    }
}

/// Columns `x ..` of screen line `y`, as they are shown now.
pub fn paint_line(y: i32, x: i32, px: &mut [Argb1555], colors: &Colors<Argb1555>) {
    // GB-436: the wallpaper, or what a style has in its place; the screens draw over it.
    if colors.look.backdrop() {
        wallpaper::paint(y, x, px, colors, STATE.with(|s| s.borrow().height));
    }
    let desktop = super::desktop::is(colors.look);
    if desktop && !main_menu_screen::with(|m| m.active()) {
        let screen = chrome::with(|c| c.screen_rect());
        super::desktop::window(&mut super::draw::Span { y, x, px }, screen, colors);
    }
    if game_pages::with(|p| p.shown()) {
        // GB-340: in a game, the link's page, the waiting room or "Loading...".
        game_pages::with(|p| p.paint(y, x, px, colors, Argb1555::TRANSPARENT));
    } else if setup_screen::with(|s| s.active()) {
        setup_screen::with(|s| s.paint(y, x, px, colors));
    } else if main_menu_screen::with(|m| m.active()) {
        main_menu_screen::with(|m| m.paint(y, x, px, colors));
    } else if settings_screen::with(|s| s.active()) {
        settings_screen::with(|s| s.paint(y, x, px, colors));
    } else if tools_screen::with(|s| s.active()) {
        tools_screen::with(|s| s.paint(y, x, px, colors));
    } else if info_screen::with(|s| s.active()) {
        info_screen::with(|s| s.paint(y, x, px, colors));
    } else if games_screen::with(|s| s.active()) {
        games_screen::with(|s| s.paint(y, x, px, colors));
    } else if cores_screen::with(|s| s.active()) {
        cores_screen::with(|s| s.paint(y, x, px, colors));
        if desktop {
            let screen = chrome::with(|c| c.screen_rect());
            super::desktop::window_sides(&mut super::draw::Span { y, x, px }, screen, colors, |x, px| {
                wallpaper::paint(y, x, px, colors, STATE.with(|s| s.borrow().height))
            });
        }
    } else {
        // A game with nothing of the UI over it.
        px.fill(Argb1555::TRANSPARENT);
    }
    // GB-317: in a game, the menu and its panels lie over the game's pages.
    game_menu::with(|m| m.compose(y, x, px, &menu_colors()));
    settings_panel::with(|p| p.compose(y, x, px, &panel_colors()));
    cheats_page::with(|p| p.compose(y, x, px, &cheats_colors()));
    // GB-341: the status bar, a volume or brightness bar and the notification lie over every
    // screen. GB-379: over the game's menu and its panels too, as in the Slint UI: under them
    // the volume changed and its bar was not seen.
    chrome::with(|c| c.paint(y, x, px, colors));
    // GB-342: and the power menu over all of it.
    power_menu::with(|m| m.paint(y, x, px, colors));
}

/// What `sync` found.
pub struct Synced {
    /// A screen other than a game's is shown.
    pub shown: bool,
    /// What the Cores screen asks for as it is shown or hidden.
    pub cores: Option<cores_screen::Action>,
    /// A screen was shown for the first time since another: the firmware notes its memory.
    pub entered_tools: bool,
    pub entered_about: bool,
    /// GB-348: the Games screen was just entered: its index is to be opened.
    pub entered_games: bool,
}

struct State {
    /// The colors the last frame was drawn with.
    colors: Option<Colors<Argb1555>>,
    /// In a game, something of `game_pages` was shown in the last frame.
    pages: bool,
    /// GB-436: the screen of the last frame had the wallpaper behind it.
    wallpaper: bool,
    height: i32,
    /// What to draw in the next frame.
    lines: Areas,
    appear: Appear,
}

/// The logo appears with the first main menu after the start.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Appear {
    Waiting,
    Since(Instant),
    Done,
}

const APPEAR_MS: i32 = 240;

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State { colors: None, pages: false, wallpaper: false, height: 0, lines: Areas::new(), appear: Appear::Done }) };
}

/// Have the logo appear with the next main menu (at the start of the firmware).
pub fn start_logo() {
    STATE.with(|s| s.borrow_mut().appear = Appear::Waiting);
}

/// The logo is there at once: a button was pressed, or another screen is the first.
pub fn end_logo() {
    STATE.with(|s| s.borrow_mut().appear = Appear::Done);
}

/// The logo is still appearing: another frame is needed soon.
pub fn logo_appearing() -> bool {
    STATE.with(|s| matches!(s.borrow().appear, Appear::Since(_)))
}

/// How much of the logo is shown at `now`, while the main menu is.
fn logo_shown(now: Instant) -> i32 {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let since = match s.appear {
            Appear::Done => return logo::FULL,
            Appear::Waiting => now,
            Appear::Since(start) => start,
        };
        let shown = now.saturating_duration_since(since).as_millis() as i32 * logo::FULL / APPEAR_MS;
        s.appear = if shown < logo::FULL { Appear::Since(since) } else { Appear::Done };
        shown.min(logo::FULL)
    })
}

/// Have these screen lines drawn again in the next frame.
pub fn redraw_lines(top: i32, bottom: i32) {
    // As wide as any screen: `draw` keeps what is on the screen.
    redraw_area(Rect::new(0, top, 1 << 16, bottom - top));
}

/// Have this area of the screen drawn again in the next frame.
pub fn redraw_area(area: Rect) {
    STATE.with(|s| s.borrow_mut().lines.add(area));
}

/// The colors the frame is drawn with (those of the last `sync`).
pub fn colors() -> Colors<Argb1555> {
    STATE.with(|s| s.borrow().colors).unwrap_or_else(|| shell::with(|s| s.theme.colors()))
}

/// Tell the screens which of them is shown, before the buttons and before every frame. Where the
/// screen changes hands, or with another theme, all of the frame is drawn again.
pub fn sync(screen: Rect, rev2: bool) -> Synced {
    let (which, theme, mounted, time_24h, easy, place) =
        shell::with(|s| (s.screen(), s.theme, s.mounted, s.time_24h, s.easy, s.logo));
    let shown = which != ScreenId::Game;
    let is = |id: ScreenId| which == id;
    let (cores, settings, tools, menu) =
        (is(ScreenId::Cores), is(ScreenId::Settings), is(ScreenId::Tools), is(ScreenId::MainMenu));
    let power = power_menu::with(|m| m.open());
    let info = if is(ScreenId::About) {
        info_screen::Which::About
    } else if is(ScreenId::Error) {
        info_screen::Which::Error
    } else {
        info_screen::Which::None
    };
    chrome::with(|c| c.set_screen(screen));
    power_menu::with(|m| m.set_screen(screen, which == ScreenId::Game));
    // In a game, the link's page, the waiting room and "Loading..." take all of the screen
    // when they come and give it back when they go.
    let pages = game_pages::with(|p| p.shown());
    // GB-436: behind the menus, not in a game.
    let menus = [ScreenId::MainMenu, ScreenId::Cores, ScreenId::Games, ScreenId::Settings, ScreenId::Tools, ScreenId::About];
    let picture = menus.contains(&which) && wallpaper::on();
    // GB-437: what is over a game, and the tutorial, have nothing behind them.
    let mut colors: Colors<Argb1555> = theme.colors();
    colors.look = match colors.look {
        _ if matches!(which, ScreenId::Game | ScreenId::Setup) => Look::Flat,
        Look::Flat if picture => Look::Panels,
        look => look,
    };
    let colors = Some(colors);
    let changed = STATE.with(|s| {
        let mut state = s.borrow_mut();
        let changed = colors != state.colors
            || pages != state.pages
            || picture != state.wallpaper;
        state.wallpaper = picture;
        state.height = screen.h;
        state.colors = colors;
        state.pages = pages;
        changed
    });
    if changed
        || cores != cores_screen::with(|s| s.active())
        || settings != settings_screen::with(|s| s.active())
        || tools != tools_screen::with(|s| s.active())
        || info != info_screen::with(|s| s.shown())
        || menu != main_menu_screen::with(|m| m.active())
        || is(ScreenId::Setup) != setup_screen::with(|s| s.active())
        || is(ScreenId::Games) != games_screen::with(|s| s.active())
    {
        redraw_lines(0, screen.h);
    }
    cores_screen::with(|s| {
        s.set_easy(easy);
        s.set_boxed(colors.is_some_and(|c| c.look.backdrop()));
    });
    let action = cores_screen::with(|s| s.set_active(cores, screen));
    let entered_games = games_screen::with(|s| s.set_active(is(ScreenId::Games), screen));
    settings_screen::with(|s| {
        s.set_active(settings, screen);
        s.set_time_24h(time_24h);
    });
    let entered_tools = tools && !tools_screen::with(|s| s.active());
    tools_screen::with(|s| {
        s.set_mounted(mounted);
        s.set_active(tools, screen);
    });
    // GB-437: the logo is in the middle of the main menu or in the status bar over it.
    let in_bar = place.in_bar(picture);
    let logo = if menu {
        logo_shown(Instant::now())
    } else {
        // Also when it was left without a button: nothing waits for the rest of it.
        end_logo();
        0
    };
    chrome::with(|c| c.set_logo(if in_bar { logo } else { 0 }));
    // GB-343: the main menu.
    main_menu_screen::with(|m| {
        m.set_desktop(colors.is_some_and(|c| super::desktop::is(c.look)));
        m.set_easy(easy);
        m.set_mounted(mounted);
        m.set_active(menu, screen);
        if menu {
            m.set_logo(if in_bar { 0 } else { logo });
        }
        m.set_covered(power);
    });
    // GB-344: the tutorial of the first start.
    setup_screen::with(|s| s.set_active(is(ScreenId::Setup), screen, rev2));
    let entered = info != info_screen::with(|s| s.shown());
    info_screen::with(|s| s.set_shown(info, screen));
    if info == info_screen::Which::About {
        // What the page says is read when it opens, and again when the dock comes or goes.
        let docked = shell::with(|s| s.dock.is_some());
        if entered || docked != info_screen::with(|s| s.about().dock.is_some()) {
            let about = shell::with(|s| info_screen::About {
                serial: s.hardware_serial.clone(),
                hardware: s.hardware_version.clone(),
                firmware: s.firmware_version.clone(),
                dock: s.dock.clone(),
            });
            info_screen::with(|s| s.set_about(about));
        }
    }
    // GB-341: a screen entered since the last frame sets its status bar and title now.
    chrome::with(|c| {
        c.set_desktop(menu && colors.is_some_and(|c| super::desktop::is(c.look)));
        c.begin_frame();
        if colors.is_some_and(|c| super::desktop::is(c.look)) { c.set_status(true); }
        c.set_easy(easy);
    });
    Synced { shown, cores: action, entered_tools, entered_about: entered && info == info_screen::Which::About, entered_games }
}

/// The menu of a game or one of its panels has something to draw by itself.
pub fn panels_pending() -> bool {
    game_menu::with(|m| m.pending()) || settings_panel::with(|p| p.pending()) || cheats_page::with(|p| p.pending())
}

/// Collect what the screens have changed since the last frame. True: there is a frame to draw.
pub fn collect(screen: Rect) -> bool {
    for dirty in [
        cores_screen::with(|s| s.take_dirty()),
        settings_screen::with(|s| s.take_dirty()),
        tools_screen::with(|s| s.take_dirty()),
        info_screen::with(|s| s.take_dirty()),
        main_menu_screen::with(|m| m.take_dirty()),
        setup_screen::with(|s| s.take_dirty()),
        chrome::with(|c| c.take_dirty()),
        power_menu::with(|m| m.take_dirty()),
        game_pages::with(|p| p.take_dirty()),
    ] {
        if let Some((top, bottom)) = dirty {
            redraw_lines(top, bottom);
        }
    }
    // GB-387: the Games screen says which columns too.
    for area in games_screen::with(|s| s.take_dirty()).as_slice() {
        redraw_area(*area);
    }
    let panels = panels_pending();
    // GB-340: what the menu or a panel leaves or draws again by itself may lie over the waiting
    // room or "Loading...", GB-341: or under a bar or the notification: then the lines are
    // drawn whole, with the menu and the panels put over the rest.
    // GB-370: only the lines they leave or draw, not the whole screen (it was all of it, on
    // every step of a scrolling label while a bar or the notification was shown).
    if panels && (game_pages::with(|p| p.shown()) || chrome::with(|c| c.over())) {
        for (clear, dirty) in [
            game_menu::with(|m| (m.take_clear(), m.take_dirty())),
            settings_panel::with(|p| (p.take_clear(), p.take_dirty())),
        ] {
            if let Some(area) = clear.map(|r| r.intersect(&screen)) {
                redraw_lines(area.y, area.bottom());
            }
            if let Some((top, bottom)) = dirty {
                redraw_lines(top.max(0), bottom.min(screen.h));
            }
        }
        let (clear, dirty) = cheats_page::with(|p| (p.take_clear(), p.take_dirty()));
        if let Some(area) = clear.map(|r| r.intersect(&screen)) {
            redraw_lines(area.y, area.bottom());
        }
        for (top, bottom) in dirty.as_slice() {
            redraw_lines((*top).max(0), (*bottom).min(screen.h));
        }
    }
    panels || STATE.with(|s| !s.borrow().lines.is_empty())
}

/// Where the pixels of a frame go: columns `x ..` of screen line `y`.
pub trait Sink {
    fn write(&mut self, y: usize, x: usize, px: &[Argb1555]);
    /// The frame is over: send what was kept back.
    fn flush(&mut self) {}
}

/// A sink that keeps back the pieces that follow one another in a screen `width` wide (a whole
/// line and the one under it) and sends them to `sink` as one piece of up to `N` pixels: its `x`
/// and `y` are those of the first pixel, the rest run on over the ends of the lines.
pub struct Joined<S: Sink, const N: usize> {
    sink: S,
    width: usize,
    kept: [Argb1555; N],
    count: usize,
    /// Where the first pixel kept goes, in pixels from the top left.
    start: usize,
}

impl<S: Sink, const N: usize> Joined<S, N> {
    pub fn new(sink: S, width: usize) -> Self {
        Joined { sink, width, kept: [Argb1555::TRANSPARENT; N], count: 0, start: 0 }
    }
}

impl<S: Sink, const N: usize> Sink for Joined<S, N> {
    fn write(&mut self, y: usize, x: usize, px: &[Argb1555]) {
        let start = self.width * y + x;
        if self.count > 0 && (start != self.start + self.count || self.count + px.len() > N) {
            self.flush();
        }
        if px.len() > N {
            self.sink.write(y, x, px);
            return;
        }
        if self.count == 0 {
            self.start = start;
        }
        self.kept[self.count..self.count + px.len()].copy_from_slice(px);
        self.count += px.len();
    }

    fn flush(&mut self) {
        if self.count > 0 {
            self.sink.write(self.start / self.width, self.start % self.width, &self.kept[..self.count]);
            self.count = 0;
        }
        self.sink.flush();
    }
}

/// One frame on its way out.
pub struct Renderer<'a, S: Sink> {
    pub screen: Rect,
    /// Room for one line of the screen.
    pub line: &'a mut [Argb1555],
    /// In-game overlay (GB-181): lines are kept and sent with the outline after the frame.
    pub outline: Option<&'a mut Outline>,
    pub sink: S,
}

impl<S: Sink> Renderer<'_, S> {
    /// Columns `x0 .. x1` of the line buffer are those of screen line `y`: keep them for the
    /// outline pass, or send them.
    fn emit(&mut self, y: usize, x0: usize, x1: usize) {
        let buffer = &self.line[x0..x1];
        match self.outline.as_deref_mut() {
            Some(outline) => outline.store(y, x0, buffer),
            None => self.sink.write(y, x0, buffer),
        }
    }

    /// Draw the frame: what `collect` gathered, or all of it.
    pub fn draw(&mut self, all: bool) {
        let screen = self.screen;
        let mut areas = STATE.with(|s| s.borrow_mut().lines.take());
        if all {
            areas = Areas::new();
            areas.add(screen);
        }
        self.panel_lines();
        let colors = colors();
        // GB-436: the pictures of the consoles, when one is being read and this frame draws them.
        let late = cores_screen::with(|s| s.late_lines()).map(|(top, bottom)| Rect::new(0, top, screen.w, bottom - top));
        let late = late.filter(|late| areas.as_slice().iter().any(|a| a.intersect(late) == *late));
        for area in areas.as_slice().iter().map(|a| a.intersect(&screen)).filter(|a| !a.is_empty()) {
            match late {
                Some(late) => {
                    self.lines(area, late.bottom().max(area.y)..area.bottom(), &colors);
                    self.lines(area, area.y..late.y.min(area.bottom()), &colors);
                }
                None => self.lines(area, area.y..area.bottom(), &colors),
            }
        }
        if let Some(late) = late {
            cores_screen::with(|s| s.take_answer(true));
            self.lines(late, late.y..late.bottom(), &colors);
        }
        self.finish();
        self.sink.flush();
    }

    /// The lines `ys` of `area`.
    fn lines(&mut self, area: Rect, ys: core::ops::Range<i32>, colors: &Colors<Argb1555>) {
        let (x0, x1) = (area.x as usize, area.right() as usize);
        for y in ys {
            paint_line(y, area.x, &mut self.line[x0..x1], colors);
            self.emit(y as usize, x0, x1);
        }
    }

    /// GB-317: what the menu of a game and its panels draw by themselves, before the lines of the
    /// frame: the area one has left, and its lines that changed.
    fn panel_lines(&mut self) {
        let screen = self.screen;
        // What they leave first, all of them: the area one leaves may lie under what another
        // draws in the same frame (the menu coming back where its Settings were).
        for clear in [
            game_menu::with(|m| m.take_clear()),
            settings_panel::with(|p| p.take_clear()),
            cheats_page::with(|p| p.take_clear()),
        ] {
            let Some(area) = clear.map(|r| r.intersect(&screen)).filter(|r| !r.is_empty()) else { continue };
            let (x0, x1) = (area.x as usize, area.right() as usize);
            for y in area.y..area.bottom() {
                self.line[x0..x1].fill(Argb1555::TRANSPARENT);
                self.emit(y as usize, x0, x1);
            }
        }

        let colors = menu_colors();
        let (dirty, rect, shown) = game_menu::with(|m| (m.take_dirty(), m.rect().intersect(&screen), m.shown()));
        if let Some((top, bottom)) = dirty.filter(|_| shown && !rect.is_empty()) {
            let (x0, x1) = (rect.x as usize, rect.right() as usize);
            for y in top.max(rect.y)..bottom.min(rect.bottom()) {
                game_menu::with(|m| m.paint(y, &mut self.line[x0..x1], &colors));
                self.emit(y as usize, x0, x1);
            }
        }

        let colors = panel_colors();
        let (dirty, rect, shown) = settings_panel::with(|p| (p.take_dirty(), p.rect().intersect(&screen), p.shown()));
        if let Some((top, bottom)) = dirty.filter(|_| shown && !rect.is_empty()) {
            let (x0, x1) = (rect.x as usize, rect.right() as usize);
            for y in top.max(rect.y)..bottom.min(rect.bottom()) {
                settings_panel::with(|p| p.paint(y, &mut self.line[x0..x1], &colors));
                self.emit(y as usize, x0, x1);
            }
        }

        let colors = cheats_colors();
        let (dirty, rect, shown) = cheats_page::with(|p| (p.take_dirty(), p.rect().intersect(&screen), p.shown()));
        for (top, bottom) in dirty.as_slice().iter().copied().filter(|_| shown && !rect.is_empty()) {
            let (x0, x1) = (rect.x as usize, rect.right() as usize);
            for y in top.max(rect.y)..bottom.min(rect.bottom()) {
                cheats_page::with(|p| p.paint(y, &mut self.line[x0..x1], &colors));
                self.emit(y as usize, x0, x1);
            }
        }
    }

    /// Send the area of the frame with the outline (nothing to do without it).
    fn finish(&mut self) {
        let Some(outline) = self.outline.as_deref_mut() else { return };
        let Some((x0, x1, y0, y1)) = outline.take_area() else { return };
        for y in y0..y1 {
            let buffer = &mut self.line[..x1 - x0];
            for (i, p) in buffer.iter_mut().enumerate() {
                *p = outline.outlined(x0 + i, y);
            }
            self.sink.write(y, x0, buffer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen 8 wide, and the pieces it was sent.
    struct Screen {
        px: Vec<u16>,
        pieces: Vec<(usize, usize, usize)>,
    }

    impl Sink for &mut Screen {
        fn write(&mut self, y: usize, x: usize, px: &[Argb1555]) {
            self.pieces.push((y, x, px.len()));
            for (i, p) in px.iter().enumerate() {
                self.px[8 * y + x + i] = p.as_u16();
            }
        }
    }

    #[test]
    fn whole_lines_one_under_the_other_go_out_together() {
        let mut screen = Screen { px: vec![0; 8 * 10], pieces: vec![] };
        let mut want = vec![0u16; 8 * 10];
        let mut n = 0u16;
        let mut put = |sink: &mut Joined<&mut Screen, 24>, want: &mut Vec<u16>, y: usize, x: usize, len: usize| {
            let px: Vec<Argb1555> = (0..len).map(|_| { n += 1; Argb1555::from_rgb(n as u8, (n * 8) as u8, 0xFF) }).collect();
            px.iter().enumerate().for_each(|(i, p)| want[8 * y + x + i] = p.as_u16());
            sink.write(y, x, &px);
        };
        {
            let mut sink = Joined::<_, 24>::new(&mut screen, 8);
            // Five whole lines: three, then two.
            (0..5).for_each(|y| put(&mut sink, &mut want, y, 0, 8));
            // Pieces of lines do not follow one another: each by itself.
            put(&mut sink, &mut want, 6, 2, 4);
            put(&mut sink, &mut want, 7, 2, 4);
            // A line drawn again after what was kept: in the order given.
            put(&mut sink, &mut want, 7, 0, 8);
            put(&mut sink, &mut want, 8, 0, 8);
            sink.flush();
        }
        assert_eq!(screen.pieces, [(0, 0, 24), (3, 0, 16), (6, 2, 4), (7, 2, 4), (7, 0, 16)]);
        assert_eq!(screen.px, want);
    }
}

#[cfg(test)]
mod logo_tests {
    use super::*;
    use core::time::Duration;

    #[test]
    fn the_logo_appears_once() {
        let start = Instant::now();
        let at = |ms| logo_shown(start + Duration::from_millis(ms));
        assert_eq!(at(0), logo::FULL);
        start_logo();
        // From the first frame with the menu, however late that is.
        assert_eq!((at(900), at(1020), logo_appearing()), (0, 128, true));
        assert_eq!((at(1200), logo_appearing()), (logo::FULL, false));
        start_logo();
        assert_eq!(at(2000), 0);
        end_logo();
        assert_eq!(at(2001), logo::FULL);
    }
}
