pub mod buttons;
mod card_theme;
mod cheats_data;
pub mod cheats_page;
pub mod chrome;
pub mod frame;
pub mod pixel;
pub mod power_menu;
pub mod route;
pub mod shell;
pub mod timer;
pub mod draw;
pub mod game_menu;
pub mod game_pages;
pub mod game_screen;
pub mod console_art;
pub mod cores_screen;
pub mod games_index;
pub mod games_scan;
pub(crate) use state::{save_folders, scan_games};

pub static SCAN_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static SCAN_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub mod games_keys;
pub mod games_lists;
pub mod games_genres;
pub mod games_panels;
pub mod games_screen;
pub mod games_tags;
pub mod info_screen;
pub mod main_menu_screen;
pub mod settings_screen;
pub mod setup_screen;
pub mod tools_screen;
pub mod widgets;
pub mod list;
pub mod look;
pub mod desktop;
pub mod logo;
mod logo_data;
pub mod themes;
pub mod outline;
pub mod settings_panel;
pub mod wallpaper;
mod screenshot;
mod state;
pub(crate) use state::{cores_games_count, cores_picture_read, set_wallpaper};
pub(crate) use state::{games_worker_close, games_worker_open, games_worker_read, games_worker_run};

use buttons::ButtonEvent;
use route::Pad;
pub use buttons::{Button, ButtonMap};
use static_cell::{ConstStaticCell, StaticCell};
use std::path::PathBuf;
use crate::util::queue as mpsc;
use std::sync::OnceLock;
use std::time::Duration;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

use crate::device::{Device, DisplayMode};
use crate::input::{self, InputManager};
use crate::kvs;
pub use crate::ui::settings_panel::{Item as CoreSettingUiItem, Kind as CoreSettingUiKind};
pub use crate::ui::cheats_data::{CheatsPage, CheatsPageCell};
use crate::worker;
pub use state::notifications::Notification;

use self::{
    pixel::Argb1555,
    shell::ScreenId,
    state::UiState,
    timer::{Timer, TimerMode},
};

const SETUP_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const DIM_BRIGHTNESS: f32 = 0.10;

fn active_idle_timeout() -> Option<Duration> {
    if kvs::keys::SETUP_STAGE.get().unwrap_or_default() == 0 {
        return Some(SETUP_IDLE_TIMEOUT);
    }
    match kvs::keys::DIM_TIMEOUT.get().unwrap_or(0) {
        0 => Some(Duration::from_secs(60)),
        1 => Some(Duration::from_secs(180)),
        2 => Some(Duration::from_secs(300)),
        _ => None,
    }
}

cfg_if::cfg_if! {
    if #[cfg(any(feature = "rev1", feature = "rev2"))] {
        const DISPLAY_WIDTH: usize = 480 / 2;
        const DISPLAY_HEIGHT: usize = 320 / 2;
    } else {
        const DISPLAY_WIDTH: usize = 720 / 2;
        const DISPLAY_HEIGHT: usize = 480 / 2;
    }
}

pub enum Message {
    /// The state of the buttons have changed.
    /// GB-387: with the time they were read at.
    Button(ButtonMap, Instant),
    /// Battery status has changed.
    BatteryStatus { level: f32, is_charging: bool },
    /// Redraw the entire screen (e.g. after a display change)
    Redraw,
    /// Go to the "Game" screen
    EnterGame { wireless_link: bool },
    /// The Game screen with its loading message, while a core sets itself up
    CoreLoading { wireless_link: bool },
    /// Enter the error screen, and show the given error
    FatalError(String),
    /// Internal input state changed
    InputState(input::InputState),
    /// Show a notification
    Notification(Notification),
    /// Docked
    DockBegin { serial: String, firmware: String },
    /// Dock ended
    DockEnd,
    /// GB-436: the wallpaper was chosen or removed, or could not be: what to tell
    WallpaperChanged(String),
    /// Take a UI screenshot
    Screenshot,
    /// GB-355: the worker has looked for the picture of a console (see `state::cores_picture_fill`);
    /// what it found waits in the screen's `Reply`, or a frame has taken it already
    ConsolePicture,
    /// How many games the index has for a console, or none
    ConsoleGames(usize, u32, Option<u32>),
    /// GB-368: the worker's answers to the Games screen (see `state/games.rs`)
    GamesOpened(u32, state::GamesOpened),
    GamesLoaded(u32, games_screen::Loaded),
    GamesRunFailed,
    ScanProgress(games_scan::Progress),
    ScanFinished(Result<games_scan::Summary, games_scan::Error>, Vec<(String, u32)>),
    /// Core info listing
    CoreList(Vec<crate::core::CoreListEntry>),
    /// Open core file selection screen
    CoreFileSelectBegin { label: String, path: PathBuf },
    /// Update core file selection list
    CoreFileSelectList(Vec<(String, bool)>),
    /// Core file select error
    CoreFileSelectError(String),
    /// Core load error
    CoreLoadError(String),
    /// Core loading progress
    CoreLoadProgress(f32),
    /// Core settings
    CoreSettingsList(Vec<CoreSettingUiItem>),
    /// Whether the game has cheats (the in-game menu then has Cheats)
    CheatsAvailable(bool),
    /// The Cheats page
    CheatsPage(CheatsPage),
    /// Which cells of the Cheats page are on, after a change
    CheatsOn(Vec<bool>),
}

/// Send a message to the UI thread.
pub fn send(message: Message) {
    match SENDER.get() {
        Some(sender) => sender.send(message).unwrap(),
        None => log::error!("Dropping UI message"),
    }
}

static SENDER: OnceLock<mpsc::Sender<Message>> = OnceLock::new();

/// A frame's pixels go to the overlay of the FPGA.
///
/// GB-357: the device is taken for each piece of a line and given back after it. A frame over a
/// game takes more than 100 ms, and while one thread held the device for all of it the buttons
/// could not be read: a short press was over before its turn came. Each piece is one whole SPI
/// write with its own address, so what other threads send in between does not disturb it.
struct FpgaSink;

impl frame::Sink for FpgaSink {
    fn write(&mut self, y: usize, x: usize, px: &[Argb1555]) {
        let bytes = unsafe { std::slice::from_raw_parts(px.as_ptr() as *const u8, px.len() * 2) };
        let mut device = Device::lock();
        let _ = device.fpga.write_overlay(((DISPLAY_WIDTH * y + x) * 2) as u32, bytes);
    }
}

/// GB-387: whole lines, one under the other, go out together, up to 4 in a write: a write costs
/// about 55 us before its first pixel, a third of what a whole line took. The device is still
/// given back every few lines.
type JoinedSink = frame::Joined<FpgaSink, { DISPLAY_WIDTH * 4 }>;

/// A press older than this when the UI comes to it is dropped (a frame takes up to 0.15 s).
const LATE_PRESS: Duration = Duration::from_millis(400);

const SCREEN: draw::Rect = draw::Rect::new(0, 0, DISPLAY_WIDTH as i32, DISPLAY_HEIGHT as i32);

/// GB-359: what the screens ask of the console, carried out by `state`.
struct Console(&'static RefCell<UiState>);

impl route::Host for Console {
    fn level(&mut self, brightness: bool, up: bool) {
        let setting = if brightness { state::LevelSetting::Brightness } else { state::LevelSetting::Volume };
        self.0.borrow().adjust_level(setting, up);
    }
    fn power_menu_changed(&mut self, open: bool) {
        state::power_menu_changed(open);
    }
    fn game(&mut self, actions: game_screen::Actions) {
        state::carry_out_game(actions);
    }
    fn power(&mut self, action: Option<power_menu::Action>) {
        state::carry_out_power(action);
    }
    fn info(&mut self, action: Option<info_screen::Action>) {
        state::carry_out_info(action);
    }
    fn setup(&mut self, action: Option<setup_screen::Action>) {
        state::carry_out_setup(action);
    }
    fn main_menu(&mut self, action: Option<main_menu_screen::Action>) {
        state::carry_out_main_menu(self.0, action);
    }
    fn tools(&mut self, action: Option<tools_screen::Action>) {
        state::carry_out_tools(action);
    }
    fn settings(&mut self, action: Option<settings_screen::Action>) {
        state::carry_out_settings(self.0, action);
    }
    fn games(&mut self, action: Option<games_screen::Action>) {
        state::carry_out_games(self.0, action);
    }
    fn games_fill(&mut self) {
        state::games_fill();
    }
    fn cores(&mut self, action: Option<cores_screen::Action>) {
        state::carry_out_cores(self.0, action);
    }
    fn cores_picture(&mut self) {
        state::cores_picture_fill();
    }
    fn games_open(&mut self) {
        state::games_open();
    }
    fn games_close(&mut self) {
        state::games_close();
    }
    fn entered(&mut self, what: &'static str) {
        crate::link::log_memory(what);
    }
    fn set_screen(&mut self, screen: ScreenId) {
        state::set_screen(screen);
    }
}

static UI_CELL: StaticCell<UI> = StaticCell::new();
static FRAMEBUFFER: ConstStaticCell<[Argb1555; DISPLAY_WIDTH]> =
    ConstStaticCell::new([Argb1555::TRANSPARENT; DISPLAY_WIDTH]);
static LCD_LINE_BUFFER: ConstStaticCell<[u8; DISPLAY_WIDTH * 3 * 2]> =
    ConstStaticCell::new([0; DISPLAY_WIDTH * 3 * 2]);

#[allow(unused)]
pub struct UI {
    framebuffer: &'static mut [Argb1555],
    lcd_line_buffer: &'static mut [u8],
    /// Classes of the in-game overlay, for its outline (GB-181). Allocated only in a game (GB-309).
    outline: outline::Outline,
    /// The last in-game frame was drawn without the outline, for lack of memory (logged once).
    outline_missing: bool,
    /// Last step of the Settings panel's scrolling label (GB-317).
    panel_tick: Instant,
    /// Last step of the Cores screen's scrolling text (GB-325).
    cores_tick: Instant,
    games_tick: Instant,
    /// Last look at the clock for the battery page of the Tools screen (GB-328).
    tools_tick: Instant,
    /// All of the next frame is drawn, whatever has changed (the display was switched).
    redraw_all: bool,
    /// GB-318: the Cheats page got its cells; note the memory after the frame that shows them.
    cheats_point: bool,
    message_queue: mpsc::Receiver<Message>,
    state: &'static RefCell<UiState>,
    button_event_detector: buttons::ButtonEventDetector,
    late_presses: route::LatePresses,
    idle_timer: Timer,
    idle_timeout: Option<Duration>,
    is_dimmed: Rc<Cell<bool>>,
    router: route::Router,
    #[cfg(feature = "link-diag")]
    cheats_render_probe: bool,
}

impl UI {
    pub fn init(device: &mut Device) -> &'static mut Self {
        // GB-434: Device::init has mounted the card; load once before the theme is used.
        card_theme::init(device.sdcard.is_some());
        if device.sdcard.is_some() {
            if let Err(error) = games_scan::recover(std::path::Path::new("/sdcard")) {
                log::warn!("Games index recovery failed: {error}");
            }
        }
        // Behind the first frame: the color of the theme. The boot design of v0.9.0 and before (the card may
        // have one) draws a logo too: in the same color, so that it is not seen.
        let bg = state::boot_background();
        for reg in crate::bitstream::boot::REG_COLORS {
            device.fpga.write_u32(reg, bg).unwrap();
        }
        device.refresh_display_mode().unwrap();
        frame::start_logo();

        let idle_timer = Timer::default();

        let (sender, receiver) = mpsc::channel::<Message>();
        SENDER.set(sender).expect("UI already initialized");

        let framebuffer = FRAMEBUFFER.take();
        framebuffer.fill(Argb1555::from_rgb(0, 0, 0));
        let lcd_line_buffer = LCD_LINE_BUFFER.take();

        let state = UiState::new(device);
        state::wallpaper::init();

        let ui = UI_CELL.init_with(|| UI {
            framebuffer,
            lcd_line_buffer,
            outline: outline::Outline::new(DISPLAY_WIDTH, DISPLAY_HEIGHT),
            outline_missing: false,
            panel_tick: Instant::now(),
            cores_tick: Instant::now(),
            games_tick: Instant::now(),
            tools_tick: Instant::now(),
            redraw_all: false,
            cheats_point: false,
            message_queue: receiver,
            state,
            button_event_detector: buttons::ButtonEventDetector::new(),
            late_presses: route::LatePresses::new(),
            idle_timer,
            idle_timeout: None,
            is_dimmed: Rc::new(Cell::new(false)),
            router: route::Router::new(),
            #[cfg(feature = "link-diag")]
            cheats_render_probe: false,
        });
        ui.reset_idle_timer();
        ui
    }

    fn restore_brightness(&mut self) {
        if self.is_dimmed.replace(false) {
            Device::lock().set_brightness(kvs::keys::BRIGHTNESS.get().unwrap());
        }

    }

    fn reset_idle_timer(&mut self) {
        let desired = active_idle_timeout();
        if desired == self.idle_timeout {
            if self.idle_timeout.is_some() {
                self.idle_timer.restart();
            }
            return;
        }

        self.idle_timeout = desired;
        match desired {
            Some(timeout) => {
                let is_dimmed = self.is_dimmed.clone();
                self.idle_timer
                    .start(TimerMode::SingleShot, timeout, move || {
                        if SCAN_ACTIVE.load(std::sync::atomic::Ordering::Acquire) {
                            return;
                        }
                        if kvs::keys::SETUP_STAGE.get().unwrap_or_default() == 0 {
                            worker::send(worker::Message::IdleTimerExpired);
                            return;
                        }
                        let mut device = Device::lock();
                        if device.get_display_mode() == DisplayMode::Internal {
                            let brightness = kvs::keys::BRIGHTNESS.get().unwrap();
                            let dimmed = brightness.min(DIM_BRIGHTNESS);
                            if dimmed < brightness {
                                device.set_brightness(dimmed);
                                is_dimmed.set(true);
                            }
                        }
                    });
            }
            None => {
                self.idle_timer.stop();
            }
        }
    }

    /// GB-387: carry out a button event, unless it belongs to a press that came too late.
    fn timely_button_event(&mut self, event: ButtonEvent, late: bool) {
        let (button, pressed, repeat) = match event {
            ButtonEvent::Pressed(button, repeat) => (button, true, repeat),
            ButtonEvent::Released(button) => (button, false, false),
        };
        let keep = button == Button::Power || self.late_presses.keep(button as usize, pressed, repeat, late);
        #[cfg(feature = "scan-probe")]
        crate::scan_probe::event(if keep { b'B' } else { b'D' }, button as u32, pressed as u32 | (repeat as u32) << 1);
        if keep {
            frame::end_logo();
            self.handle_button_event(event);
        }
    }

    fn handle_button_event(&mut self, event: ButtonEvent) {
        let (button, pressed, repeat) = match event {
            ButtonEvent::Pressed(button, repeat) => (button, true, repeat),
            ButtonEvent::Released(button) => (button, false, false),
        };
        use game_screen::Key;
        let pad = match button {
            Button::Up => Pad::Key(Key::Up),
            Button::Down => Pad::Key(Key::Down),
            Button::Left => Pad::Key(Key::Left),
            Button::Right => Pad::Key(Key::Right),
            Button::A => Pad::Key(Key::A),
            Button::B => Pad::Key(Key::B),
            Button::X => Pad::Key(Key::X),
            Button::Y => Pad::Key(Key::Y),
            Button::L => Pad::Key(Key::L),
            Button::R => Pad::Key(Key::R),
            Button::Home => Pad::Key(Key::Home),
            Button::Start => Pad::Start,
            Button::Select => Pad::Select,
            Button::Power => Pad::Power,
            Button::VolUp => Pad::VolUp,
            Button::VolDown => Pad::VolDown,
        };
        // GB-359: which screen gets it is decided in `route.rs`, which the host tests run too.
        self.router.button(&mut Console(self.state), pad, pressed, repeat, SCREEN, cfg!(feature = "rev2"));
    }

    /// Tell the screens which of them is shown (see `route::sync`). True unless a game is shown.
    fn sync_screens(&mut self) -> bool {
        route::sync(&mut Console(self.state), SCREEN, cfg!(feature = "rev2"))
    }

    pub fn run(&mut self) -> ! {
        // Set this thread (UI) to higher priority than background threads.
        unsafe { esp_idf_svc::sys::vTaskPrioritySet(std::ptr::null_mut(), 10) };

        let screen = draw::Rect::new(0, 0, DISPLAY_WIDTH as i32, DISPLAY_HEIGHT as i32);
        let mut pending_message = None;
        loop {
            // Process messages.
            while let Some(message) = pending_message {
                self.dispatch_message(message);
                pending_message = self.message_queue.try_recv().ok();
            }
            for button_event in self.button_event_detector.update(None) {
                self.restore_brightness();
                // The repeats of a press that was dropped are dropped too.
                self.timely_button_event(button_event, false);
                self.reset_idle_timer();
            }

            timer::update(Instant::now());

            // GB-317, GB-323: step the scrolling texts of the panels over a game.
            if settings_panel::with(|p| p.animating()) || cheats_page::with(|p| p.animating()) {
                let step = Duration::from_millis(settings_panel::TICK_MS);
                let since = self.panel_tick.elapsed();
                if since >= step {
                    self.panel_tick = Instant::now();
                    settings_panel::with(|p| p.tick());
                    cheats_page::with(|p| p.tick(since.as_millis() as u32));
                }
                Timer::single_shot(step.saturating_sub(self.panel_tick.elapsed()), || ());
            }
            // The screens learn which of them is shown; the scrolling text of the Cores screen
            // moves by the clock.
            self.sync_screens();
            if cores_screen::with(|s| s.animating()) {
                let step = Duration::from_millis(cores_screen::CoresScreen::TICK_MS);
                let since = self.cores_tick.elapsed();
                if since >= step {
                    self.cores_tick = Instant::now();
                    cores_screen::with(|s| s.tick(since.as_millis() as u32));
                }
                Timer::single_shot(step.saturating_sub(self.cores_tick.elapsed()), || ());
            } else {
                self.cores_tick = Instant::now();
            }
            // GB-348: and that of the Games screen.
            if games_screen::with(|s| s.animating()) {
                let step = Duration::from_millis(games_screen::GamesScreen::TICK_MS);
                let since = self.games_tick.elapsed();
                if since >= step {
                    self.games_tick = Instant::now();
                    games_screen::with(|s| s.tick(since.as_millis() as u32));
                }
                Timer::single_shot(step.saturating_sub(self.games_tick.elapsed()), || ());
            } else {
                self.games_tick = Instant::now();
            }
            // GB-328: the battery page of the Tools screen reads the battery by the clock.
            let since = self.tools_tick.elapsed();
            self.tools_tick = Instant::now();
            // GB-344: what blinks on the tutorial's pages of the controls steps by the same clock.
            setup_screen::with(|s| s.tick(since.as_millis() as u32));
            if setup_screen::with(|s| s.animating()) {
                Timer::single_shot(Duration::from_millis(50), || ());
            }
            if tools_screen::with(|s| s.battery_due(since.as_millis() as u32)) {
                let battery = state::tools_battery();
                tools_screen::with(|s| s.set_battery(battery));
            }
            if tools_screen::with(|s| s.active() && s.page() == tools_screen::Page::Battery) {
                Timer::single_shot(Duration::from_millis(100), || ());
            }

            if frame::logo_appearing() {
                Timer::single_shot(Duration::from_millis(16), || ());
            }

            // Draw a frame if anything has changed.
            let redraw_all = std::mem::take(&mut self.redraw_all);
            if frame::collect(screen) || redraw_all {
                #[cfg(feature = "link-diag")]
                let probe_cheats = std::mem::take(&mut self.cheats_render_probe);
                #[cfg(feature = "link-diag")]
                if probe_cheats {
                    crate::link::log_memory_now("cheats-before-render");
                }

                // GB-354: a game that is being paused stops before its menu is drawn.
                crate::worker::wait_for_pause(Duration::from_millis(100));

                // GB-309: the outline's buffer lives only while a core's overlay is shown. In the main
                // UI its memory goes back before this frame is drawn.
                let mut all = redraw_all;
                let use_outline = if !outline::enabled() {
                    self.outline.release();
                    self.outline_missing = false;
                    false
                } else if self.outline.is_allocated() {
                    true
                } else if self.outline.ensure() {
                    // New buffer: it does not know the screen yet, so draw all of it now.
                    all = true;
                    self.outline_missing = false;
                    true
                } else {
                    if !self.outline_missing {
                        self.outline_missing = true;
                        log::warn!("outline: no memory for the buffer, the in-game menu is drawn without it");
                        crate::link::log_memory_now("outline-no-memory");
                    }
                    false
                };

                let render_start = Instant::now();
                let mut renderer = frame::Renderer {
                    screen,
                    line: self.framebuffer,
                    outline: if use_outline { Some(&mut self.outline) } else { None },
                    sink: JoinedSink::new(FpgaSink, DISPLAY_WIDTH),
                };
                renderer.draw(all);
                #[cfg(feature = "menu-probe")]
                crate::menu_probe::drawn(shell::with(|s| s.screen()), render_start.elapsed().as_millis() as u32);
                #[cfg(feature = "link-diag")]
                if probe_cheats {
                    crate::link::log_memory_now("cheats-after-render");
                }
                // GB-354: noted by the worker. Written here, the file on the card held the display
                // (and so the pause of the game and the next frame) for as long as the card took.
                if game_menu::with(|m| m.take_appeared()) {
                    crate::link::log_memory("game-menu");
                }
                if std::mem::take(&mut self.cheats_point) {
                    crate::link::log_memory("game-cheats");
                }
                let render_duration = render_start.elapsed();
                #[cfg(feature = "scan-probe")]
                {
                    let (selected, ready) = cores_screen::with(|s| s.pictures_ready());
                    crate::scan_probe::event(b'R', render_duration.as_millis() as u32, ready | (selected as u32) << 3);
                }
                log::info!("Render + display {}ms", render_duration.as_millis() as u32,);
            }

            // Trigger a timer to wake us up for button repeat events.
            if let Some(wakeup) = self.button_event_detector.next_wakeup_time() {
                Timer::single_shot(wakeup.saturating_duration_since(Instant::now()), || ());
            }

            // Sleep until the next timer or event.
            match timer::until_next(Instant::now()) {
                Some(duration) => {
                    pending_message = self.message_queue.recv_timeout(duration).ok();
                }
                None => {
                    pending_message = self.message_queue.recv().ok();
                }
            }
        }
    }

    fn dispatch_message(&mut self, message: Message) {
        match message {
            Message::Button(state, read) => {
                self.restore_brightness();
                // GB-387: a press the UI comes to long after it was made (it was waiting for a
                // core to stop, or for the FPGA while a core was written to it) is not carried
                // out on the screen that came in the meantime. Power is: it is held on purpose.
                let late = read.elapsed() > LATE_PRESS;
                for button_event in self.button_event_detector.update(Some(state)) {
                    self.timely_button_event(button_event, late);
                }
                self.reset_idle_timer();
            }
            Message::BatteryStatus { level, is_charging } => {
                self.state.borrow_mut().update_battery_level(level, is_charging);
            }
            Message::Redraw => {
                log::info!("Refreshing screen");
                self.redraw_all = true;
            }
            Message::EnterGame { wireless_link } => {
                route::enter_game(&mut Console(self.state), wireless_link, false, SCREEN);
            }
            Message::CoreLoading { wireless_link } => {
                route::enter_game(&mut Console(self.state), wireless_link, true, SCREEN);
            }
            Message::CoreLoadProgress(progress) => {
                let actions = game_screen::with(|g| g.set_loading(true));
                state::carry_out_game(actions);
                game_pages::with(|p| p.set_progress(progress));
            }
            Message::GamesOpened(turn, answer) => {
                // GB-390: a console without games in the index: its files, from the folders.
                if let Some(core) = state::games_opened(turn, answer) {
                    state::set_screen(ScreenId::Cores);
                    self.state.borrow_mut().cores_handle_run(core);
                }
            }
            Message::GamesLoaded(turn, loaded) => state::games_loaded(turn, loaded),
            Message::GamesRunFailed => state::games_run_failed(),
            Message::ScanProgress(progress) => {
                tools_screen::with(|s| s.scan_progress(progress));
                self.reset_idle_timer();
            }
            Message::ScanFinished(result, folders) => {
                self.reset_idle_timer();
                SCAN_ACTIVE.store(false, std::sync::atomic::Ordering::Release);
                cores_screen::with(|s| s.invalidate_index());
                tools_screen::with(|s| {
                    s.scan_finished(result);
                    s.set_folders(folders);
                });
            }
            Message::ConsolePicture => cores_screen::with(|s| s.take_answer(false)),
            Message::ConsoleGames(index, turn, games) => {
                // The row of consoles was left meanwhile: the cores may be others now.
                if turn == cores_screen::PICTURE_TURN.load(std::sync::atomic::Ordering::Acquire) {
                    cores_screen::with(|s| s.set_games(index, games));
                }
            }
            Message::FatalError(error) => {
                // The game screen is left without being closed.
                game_screen::with(|g| g.leave());
                info_screen::with(|s| s.set_error(error));
                state::set_screen(ScreenId::Error);
            }
            Message::InputState(state) => InputManager::lock().update_state(state),
            Message::Notification(notification) => {
                self.state
                    .borrow_mut()
                    .queue_notification(self.state, notification);
            }
            Message::WallpaperChanged(text) => {
                self.state.borrow().settings_read_again();
                self.state.borrow_mut().queue_notification(self.state, Notification::new_long(text));
                self.redraw_all = true;
            }
            Message::DockBegin { serial, firmware } => {
                self.restore_brightness();
                self.reset_idle_timer();
                shell::with(|s| s.dock = Some((serial, firmware)));
            }
            Message::DockEnd => {
                self.restore_brightness();
                self.reset_idle_timer();
                shell::with(|s| s.dock = None);
            }
            Message::Screenshot => {
                let screen = draw::Rect::new(0, 0, DISPLAY_WIDTH as i32, DISPLAY_HEIGHT as i32);
                match screenshot::save_ui_screenshot(screen, self.framebuffer) {
                    Ok(f) => log::info!("Saved UI screenshot to {f}"),
                    Err(e) => log::error!("Screenshot error: {e}"),
                }
            }
            Message::CoreList(list) => {
                self.state.borrow_mut().cores_list(list);
            }
            Message::CoreFileSelectBegin { label, path } => {
                self.state.borrow_mut().cores_file_select_begin(label, path);
            }
            Message::CoreFileSelectList(files) => {
                self.state.borrow_mut().cores_file_select_list(files);
            }
            Message::CoreFileSelectError(error) => {
                self.state.borrow_mut().cores_file_select_set_error(error);
            }
            Message::CoreLoadError(error) => {
                route::load_error(&mut Console(self.state), error);
            }
            Message::CoreSettingsList(items) => {
                self.state.borrow_mut().game_settings_list(items);
            }
            Message::CheatsAvailable(available) => {
                self.state.borrow_mut().game_cheats_available(available);
            }
            Message::CheatsPage(page) => {
                #[cfg(feature = "link-diag")]
                {
                    crate::link::log_memory_now("cheats-before-model");
                    self.cheats_render_probe = true;
                }
                self.cheats_point = true;
                self.state.borrow_mut().game_cheats_page(page);
            }
            Message::CheatsOn(on) => {
                self.cheats_point = true;
                self.state.borrow_mut().game_cheats_on(on);
            }
        }
    }
}
