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
                shell::with(|s| {
                    s.time_24h = use_24h;
                    s.easy = easy;
                });
                chrome::with(|c| c.set_clock(&text));
            }
        };
        update_clock();

        // The FPGA boot design draws the logo animation on a fixed light background (starts
        // 500 ms after boot and lasts 0.66 s, see ui/mod.rs). With any theme other than the
        // light default, show the menu in the theme's colors once the animation is done.
        let themed = kvs::keys::DARK_MODE.get().unwrap_or(false)
            || kvs::keys::UI_THEME.get().unwrap_or(0) != 0;
        if themed {
            Timer::single_shot(Duration::from_millis(1300), || shell::with(|s| s.end_boot_transparency()));
        }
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

/// Theme names, as shown in Settings (index = `UI_THEME`).
pub const THEME_NAMES: &[&str] = &["Game Bub", "DMG", "GBC", "GBA", "NES", "Sky"];

// GB-434: the saved Card index stays stable even when its file is unavailable.
const CARD_THEME_NAMES: &[&str] = &["Game Bub", "DMG", "GBC", "GBA", "NES", "Sky", "Card"];

fn theme_names() -> &'static [&'static str] {
    if crate::ui::card_theme::get().is_some() { CARD_THEME_NAMES } else { THEME_NAMES }
}

use crate::ui::card_theme::{ThemeColors, LOGO_FACE, LOGO_SHADOW};

/// A theme colored after a console, from a few base colors.
const fn console_theme(
    bg: u32, surface: u32, surface_alt: u32, text: u32, text_dim: u32, border: u32, border_dim: u32,
    highlight: u32, status_bg: u32, level: u32, icon_dim: u32, track: u32,
) -> ThemeColors {
    ThemeColors {
        bg, surface, surface_alt, fg: text, text, text_dim, text_secondary: text_dim, border,
        border_dim, highlight, status_bg, status_fg: 0, icon: text, logo_face: LOGO_FACE,
        logo_shadow: LOGO_SHADOW, level, icon_dim, track,
    }
}

/// (light, dark) colors of each theme in `THEME_NAMES`.
const THEMES: &[(ThemeColors, ThemeColors)] = &[
    // Game Bub: the original UI colors. `fg` 0 = the original text color (see theme_colors).
    (
        ThemeColors {
            bg: 0xE8E8E8, surface: 0xFFFFFF, surface_alt: 0xEEEEEE, fg: 0, text: 0x000000,
            text_dim: 0x808080, text_secondary: 0x666666, border: 0x000000, border_dim: 0x808080,
            highlight: 0xBBBBBB, status_bg: 0xCCCCCC, status_fg: 0, icon: 0x333333, logo_face: LOGO_FACE,
            logo_shadow: LOGO_SHADOW, level: 0x333333,
            icon_dim: 0xAAAAAA, track: 0xD3D3D3,
        },
        ThemeColors {
            bg: 0x1E1E1E, surface: 0x2D2D2D, surface_alt: 0x262626, fg: 0, text: 0xFFFFFF,
            text_dim: 0x8C8C8C, text_secondary: 0xA6A6A6, border: 0xBFBFBF, border_dim: 0x6E6E6E,
            highlight: 0x4A4A4A, status_bg: 0x333333, status_fg: 0, icon: 0xE0E0E0, logo_face: LOGO_FACE,
            logo_shadow: LOGO_SHADOW, level: 0xE0E0E0,
            icon_dim: 0x777777, track: 0x3A3A3A,
        },
    ),
    // DMG
    (
        console_theme(0x9BBB0E, 0xF0F0D0, 0x8BAB0A, 0x0F380F, 0x306230, 0x0F380F, 0x306230,
            0xCADC6A, 0x8BAB0A, 0x0F380F, 0x306230, 0x9BBB0E),
        console_theme(0x0F380F, 0x306230, 0x1B3C1B, 0x9BBB0E, 0x8BAB0A, 0x9BBB0E, 0x8BAB0A,
            0x306230, 0x1B3C1B, 0x9BBB0E, 0x8BAB0A, 0x1B3C1B),
    ),
    // GBC
    (
        console_theme(0xA8E8F0, 0xFFFFFF, 0x50C8E8, 0x001830, 0x005080, 0x006898, 0x40A0C0,
            0x20C0E0, 0x0090B8, 0xCC0000, 0x005080, 0x50C8E8),
        // The default purple logo is hard to see on this background: cyan, like the theme.
        ThemeColors {
            logo_face: 0x40D8F0,
            logo_shadow: 0x1A7890,
            ..console_theme(0x001C28, 0x003C54, 0x002438, 0x40ECFF, 0x30B0D0, 0x20D8FF, 0x106090,
                0x003C58, 0x002030, 0x20D8FF, 0x106090, 0x002438)
        },
    ),
    // GBA
    (
        console_theme(0xDCC0FF, 0xFFFFFF, 0xB070FF, 0x1A0040, 0x5010A0, 0x5C00AA, 0x8840CC,
            0xA050F0, 0xC8A0FF, 0xE8007A, 0x5010A0, 0xB070FF),
        // The default purple logo is hard to see on this background: lighter colors.
        ThemeColors {
            logo_face: 0xD060F0,
            logo_shadow: 0x8A2AB0,
            ..console_theme(0x0E0020, 0x200058, 0x160038, 0xE060FF, 0xA050E0, 0xCC00FF, 0x7700BB,
                0x360080, 0x180048, 0xCC00FF, 0x7700BB, 0x160038)
        },
    ),
    // NES
    (
        // Light gray body, dark gray stripe for the status bar, red (A/B buttons) selection.
        ThemeColors {
            status_fg: 0xE4E4D4,
            // Red logo with a dark gray shadow, like the NES logo on the console.
            logo_face: 0xD01010,
            logo_shadow: 0x3C3C34,
            ..console_theme(0xC8C8BC, 0xECECE4, 0xB0B0A4, 0x181818, 0x585848, 0x181818, 0x686858,
                0xF0A8A0, 0x3C3C34, 0xE40000, 0x585848, 0xA8A898)
        },
        // Black body, red status bar and dark red selection.
        ThemeColors {
            status_fg: 0xFFFFFF,
            logo_face: 0xE83030,
            logo_shadow: 0x7A1010,
            ..console_theme(0x181818, 0x2C2C24, 0x222218, 0xE4E4D4, 0x888878, 0xE4E4D4, 0x585848,
                0x6A1E1E, 0xB80000, 0xE40000, 0x585848, 0x222218)
        },
    ),
    // Sky, after a blue case with white lettering and clouds, a yellow D-pad and a red A button.
    (
        // Pale sky, white (cloud) boxes, the case blue in the status bar, yellow (D-pad) selection and logo, red
        // level.
        ThemeColors {
            status_fg: 0xFFFFFF,
            logo_face: 0xF2CF2E,
            logo_shadow: 0x0A2A47,
            ..console_theme(0xCFE8F8, 0xFFFFFF, 0xA8D2F0, 0x0A2A47, 0x3C6F99, 0x1F7EC4, 0x7FB2DA,
                0xF2CF2E, 0x1F7EC4, 0xE0352B, 0x7FB2DA, 0xA8D2F0)
        },
        // The case blue as the background, the logo white like the lettering on the case, yellow level.
        ThemeColors {
            status_fg: 0xFFFFFF,
            logo_face: 0xFFFFFF,
            logo_shadow: 0x0F4E80,
            ..console_theme(0x1F7EC4, 0x3A95D6, 0x1A6CA8, 0xFFFFFF, 0xC4E2F8, 0xFFFFFF, 0x8CC4EC,
                0x0F4E80, 0x0F4E80, 0xF2CF2E, 0x8CC4EC, 0x1A6CA8)
        },
    ),
];

/// Colors (0xRRGGBB) of the boot logo animation for the theme selected in the settings.
pub struct BootLogoColors {
    pub bg: u32,
    pub face: u32,
    pub shadow: u32,
    /// Brightest color of the glow that sweeps across the face.
    pub glow: u32,
}

pub fn boot_logo_colors() -> BootLogoColors {
    let theme = kvs::keys::UI_THEME.get().unwrap_or(0);
    let dark = kvs::keys::DARK_MODE.get().unwrap_or(false);
    // GB-434: Card colors are already loaded before the boot animation starts.
    if theme == THEMES.len() as i32 {
        if let Some(card) = crate::ui::card_theme::get() {
            let colors = card.colors(dark);
            return BootLogoColors { bg: colors.bg, face: colors.logo_face,
                shadow: colors.logo_shadow, glow: glow_peak(colors.logo_face) };
        }
    }
    let (light_colors, dark_colors) = THEMES.get(theme as usize).unwrap_or(&THEMES[0]);
    let colors = if dark { dark_colors } else { light_colors };
    BootLogoColors {
        bg: colors.bg,
        face: colors.logo_face,
        shadow: colors.logo_shadow,
        glow: glow_peak(colors.logo_face),
    }
}

/// The face color with its HSB brightness raised by 0.5 (at most 1), as in the original glow.
fn glow_peak(face: u32) -> u32 {
    let channels = [(face >> 16) & 0xFF, (face >> 8) & 0xFF, face & 0xFF];
    let max = channels.iter().copied().max().unwrap_or(0);
    if max == 0 {
        return 0x808080;
    }
    let peak = (max + 128).min(255);
    channels.iter().fold(0, |rgb, &c| (rgb << 8) | ((c * peak + max / 2) / max).min(255))
}

/// The UI's colors for a theme of `THEMES`, light or dark.
fn theme_colors(theme: i32, dark: bool) -> Theme {
    // GB-434: Card RGB black is a real color, never the built-in zero sentinel.
    if theme == THEMES.len() as i32 {
        if let Some(card) = crate::ui::card_theme::get() {
            return card.theme(dark);
        }
    }
    let (light_colors, dark_colors) = THEMES.get(theme as usize).unwrap_or(&THEMES[0]);
    let colors = if dark { dark_colors } else { light_colors };
    let c = |rgb: u32| [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8];
    let opaque = |rgb: u32| [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 0xFF];
    // fg 0: the text color of the original UI, almost opaque black or white.
    let (fg, status_fg) = if colors.fg == 0 {
        let fg = if dark { Theme::FG_DARK } else { Theme::FG_LIGHT };
        (fg, fg)
    } else {
        (opaque(colors.fg), opaque(if colors.status_fg != 0 { colors.status_fg } else { colors.fg }))
    };
    Theme {
        bg: c(colors.bg),
        surface: c(colors.surface),
        surface_alt: c(colors.surface_alt),
        fg,
        text: c(colors.text),
        text_dim: c(colors.text_dim),
        text_secondary: c(colors.text_secondary),
        border: c(colors.border),
        border_dim: c(colors.border_dim),
        highlight: c(colors.highlight),
        status_fg,
        status_bg: c(colors.status_bg),
        icon: c(colors.icon),
        logo_face: c(colors.logo_face),
        logo_shadow: c(colors.logo_shadow),
        level: c(colors.level),
        icon_dim: c(colors.icon_dim),
        track: c(colors.track),
    }
}
