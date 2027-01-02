use std::{cell::RefCell, collections::VecDeque, path::PathBuf, time::Duration};

use static_cell::StaticCell;

use crate::kvs;
use crate::ui::chrome;
use crate::ui::shell::{self, ScreenId, Theme};
use crate::ui::timer::{Timer, TimerMode};
use crate::ui::{game_screen, power_menu};
use crate::{core::CoreManager, device::Device};

mod cores;
mod game;
mod games;
pub(crate) use games::{carry_out as carry_out_games, close as games_close, fill as games_fill, open as games_open};
pub(crate) use games::{loaded as games_loaded, opened as games_opened, run_failed as games_run_failed};
pub(crate) use games::{worker_close as games_worker_close, worker_open as games_worker_open, worker_read as games_worker_read, worker_run as games_worker_run, Answer as GamesOpened};
pub(crate) use cores::carry_out as carry_out_cores;
pub(crate) use cores::picture_fill as cores_picture_fill;
pub(crate) use cores::picture_read as cores_picture_read;
pub(crate) use cores::games_count as cores_games_count;
pub(crate) use game::carry_out as carry_out_game;
pub(crate) use settings::carry_out as carry_out_settings;
pub(crate) use tools::{battery as tools_battery, carry_out as carry_out_tools, carry_out_info};
mod main_menu;
pub(crate) use main_menu::carry_out as carry_out_main_menu;
pub mod notifications;
mod settings;
mod setup;
pub(crate) use setup::carry_out as carry_out_setup;
mod tools;
pub(crate) use tools::{save_folders, scan_games};
pub(crate) mod wallpaper;
pub(crate) use wallpaper::worker_set as set_wallpaper;


const LEVEL_INCREMENT: i32 = 5;

#[derive(Copy, Clone)]
pub(super) enum LevelSetting {
    Volume,
    Brightness,
}

pub struct UiState {
    level_bar_timer: Timer,

    notification_timer: Timer,
    notification_queue: VecDeque<notifications::Notification>,
    notification_active: bool,

    game_cartridge: bool,
    /// GB-348: the game was started from the Games screen, which is shown again after it.
    game_from_games: bool,
    settings: settings::SettingsState,
    core_file_select_directory: PathBuf,
    core_file_select_filename: String,
    /// The game chosen while "Play / Dual Core Link" is asked.
    core_file_select_pending: Option<(PathBuf, String)>,
    clock_timer: Timer,
    link_timer: Timer,
}

static UI_STATE: StaticCell<RefCell<UiState>> = StaticCell::new();

thread_local! {
    /// The state of the UI thread, for what is not handed it (a change of screen, leaving a game).
    static CURRENT: std::cell::Cell<Option<&'static RefCell<UiState>>> = const { std::cell::Cell::new(None) };
}

pub(super) fn current() -> Option<&'static RefCell<UiState>> {
    CURRENT.with(|c| c.get())
}

impl UiState {
    pub fn new(device: &mut Device) -> &'static RefCell<Self> {
        let state = UI_STATE.init_with(|| {
            RefCell::new(UiState {
                level_bar_timer: Timer::default(),
                notification_timer: Timer::default(),
                notification_queue: VecDeque::new(),
                notification_active: false,
                game_cartridge: false,
                game_from_games: false,
                settings: settings::SettingsState::default(),
                core_file_select_directory: PathBuf::new(),
                core_file_select_filename: String::new(),
                core_file_select_pending: None,
                clock_timer: Timer::default(),
                link_timer: Timer::default(),
            })
        });
        CURRENT.with(|c| c.set(Some(state)));
        state.borrow_mut().setup(state, device);
        state
    }

    pub fn update_battery_level(&mut self, level: f32, is_charging: bool) {
        chrome::with(|c| c.set_battery(level.round() as i32, is_charging));
    }

    pub(super) fn adjust_level(&self, setting: LevelSetting, up: bool) {
        let delta = if up {
            LEVEL_INCREMENT
        } else {
            -LEVEL_INCREMENT
        };
        let which = match setting {
            LevelSetting::Volume => chrome::Level::Volume,
            LevelSetting::Brightness => chrome::Level::Brightness,
        };
        let level = (chrome::with(|c| c.level(which)) + delta).clamp(0, 100);
        chrome::with(|c| {
            c.set_level(which, level);
            c.show_level(Some(which));
        });
        match setting {
            LevelSetting::Volume => {
                let volume = ((level * (u8::MAX as i32) + 50) / 100) as u8;
                Device::lock().dac.set_volume(volume).unwrap();
                kvs::keys::VOLUME.set(&volume);
            }
            LevelSetting::Brightness => {
                let brightness = (level as f32) / 100.0;
                Device::lock().set_brightness(brightness);
                kvs::keys::BRIGHTNESS.set(&brightness);
            }
        }

        self.level_bar_timer.start(TimerMode::SingleShot, Duration::from_millis(1000), || {
            chrome::with(|c| c.show_level(None));
        });
    }

    fn setup(&mut self, state: &'static RefCell<UiState>, device: &mut Device) {
        let battery_level = device.fuel_gauge.get_battery_level().unwrap_or(0.0);
        let is_charging = device.get_vbus_pgood() && device.get_battery_is_charging();
        self.update_battery_level(battery_level, is_charging);
        chrome::with(|c| {
            c.set_level(chrome::Level::Volume, ((kvs::keys::VOLUME.get().unwrap() as i32) * 100 + 127) / 255);
            c.set_level(chrome::Level::Brightness, (kvs::keys::BRIGHTNESS.get().unwrap() * 100.0).round() as i32);
        });
        shell::with(|s| {
            s.hardware_version = crate::hwinfo::get_hardware_version().to_string();
            s.hardware_serial = crate::hwinfo::get_serial_number().to_string();
            s.firmware_version = env!("CARGO_PKG_VERSION").into();
            s.mounted = std::fs::exists("/sdcard").unwrap_or(false);
        });

        // Status bar clock, the 12/24-hour preference and the theme, refreshed once per second.
        let applied_theme = std::cell::Cell::new(None::<(i32, bool)>);
        let update_clock = {
            move || {
                let dark = kvs::keys::DARK_MODE.get().unwrap_or(false);
                let theme = kvs::keys::UI_THEME.get().unwrap_or(0);
                if applied_theme.get() != Some((theme, dark)) {
                    shell::with(|s| s.theme = theme_colors(theme, dark));
                    applied_theme.set(Some((theme, dark)));
                }
                let use_24h = kvs::keys::TIME_24H.get().unwrap_or(false);
                let local = crate::util::localtime::to_local(time::OffsetDateTime::now_utc());
                let text = crate::util::localtime::format_clock(local, use_24h);
                let easy = kvs::keys::MENU_STYLE.get().unwrap_or(0) == 1;
                let logo = crate::ui::logo::Place::of(kvs::keys::MENU_LOGO.get().unwrap_or(0));
                shell::with(|s| {
                    s.time_24h = use_24h;
                    s.easy = easy;
                    s.logo = logo;
                });
                chrome::with(|c| c.set_clock(&text));
            }
        };
        update_clock();

        self.clock_timer
            .start(TimerMode::Repeated, Duration::from_secs(1), update_clock);

        self.setup_game(state, device);

        // Check for first boot
        if kvs::keys::SETUP_STAGE.get().unwrap_or_default() == 0 {
            set_screen(ScreenId::Setup);
        }

        // Firmware update notification.
        {
            let last_fw = kvs::keys::LAST_FIRMWARE_VERSION.get();
            if last_fw.as_deref() != Some(env!("CARGO_PKG_VERSION")) {
                kvs::keys::LAST_FIRMWARE_VERSION.set(&env!("CARGO_PKG_VERSION").to_string());

                if last_fw.is_some() {
                    let notification = notifications::Notification::new_long(format!(
                        "Firmware updated to {}",
                        env!("CARGO_PKG_VERSION")
                    ));
                    self.queue_notification(state, notification);
                }
            }
        }
    }
}

/// Show a screen. Before its first frame is drawn, it sets its status bar and title.
pub(crate) fn set_screen(screen: ScreenId) {
    log::info!("Screen enter: {:?}", screen);
    shell::with(|s| s.set_screen(screen));
    chrome::with(|c| c.enter(chrome_screen(screen)));
    // GB-342: another screen closes the power menu.
    if power_menu::with(|m| m.open()) {
        power_menu::with(|m| m.set_open(false));
        power_menu_changed(false);
    }
    if screen == ScreenId::Settings {
        if let Some(state) = current() {
            state.borrow_mut().on_settings_enter()
        }
    }
}

/// GB-342: the power menu was opened or closed. Over a game, the game's screen is told: it opens
/// its menu under the power menu and leaves it the buttons.
pub fn power_menu_changed(open: bool) {
    if !open || shell::with(|s| s.screen()) == ScreenId::Game {
        let actions = game_screen::with(|g| g.set_power_menu(open));
        carry_out_game(actions);
    }
}

/// GB-342: what a button did in the power menu.
pub fn carry_out_power(action: Option<power_menu::Action>) {
    match action {
        Some(power_menu::Action::PowerOff) => {
            CoreManager::lock().prepare_for_power_off();
            Device::lock().power_off();
        }
        Some(power_menu::Action::Reboot) => {
            CoreManager::lock().prepare_for_power_off();
            Device::lock().reboot();
        }
        Some(power_menu::Action::Closed) => power_menu_changed(false),
        None => {}
    }
}

/// GB-341: a screen as the status bar knows it.
fn chrome_screen(screen: ScreenId) -> chrome::Screen {
    match screen {
        ScreenId::Setup => chrome::Screen::Setup,
        ScreenId::MainMenu => chrome::Screen::MainMenu,
        ScreenId::Game => chrome::Screen::Game,
        ScreenId::Settings => chrome::Screen::Settings,
        ScreenId::Tools => chrome::Screen::Tools,
        ScreenId::Error => chrome::Screen::Error,
        ScreenId::About => chrome::Screen::About,
        ScreenId::Cores => chrome::Screen::Cores,
        ScreenId::Games => chrome::Screen::Games,
    }
}

fn theme_names() -> &'static [&'static str] {
    if crate::ui::card_theme::get().is_some() { themes::CARD_THEME_NAMES } else { themes::THEME_NAMES }
}

use crate::ui::themes::{self, CARD_THEME};

/// What is behind the first frame after the start (0xRRGGBB): the top of the theme's background.
pub fn boot_background() -> u32 {
    let theme = kvs::keys::UI_THEME.get().unwrap_or(0);
    let colors = theme_colors(theme, kvs::keys::DARK_MODE.get().unwrap_or(false));
    let [r, g, b] = colors.style.map_or(colors.bg, |style| style.land[0]);
    u32::from_be_bytes([0, r, g, b])
}

/// The UI's colors for a theme of `THEMES`, light or dark.
fn theme_colors(theme: i32, dark: bool) -> Theme {
    // GB-434: Card RGB black is a real color, never the built-in zero sentinel.
    if theme == CARD_THEME {
        if let Some(card) = crate::ui::card_theme::get() {
            return card.theme(dark);
        }
    }
    themes::theme(theme, dark)
}
