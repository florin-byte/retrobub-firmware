use std::borrow::Cow;
use std::cell::RefCell;

use crate::device::Device;
use crate::ui::settings_screen::{self, Action, Choices, DateTime, Kind, Row};
use crate::ui::shell::ScreenId;
use settings::Page;
use time::OffsetDateTime;

use crate::util::localtime;

use super::UiState;

#[allow(clippy::module_inception)]
mod settings {
    use crate::kvs::{keys, KvsKey};
    use crate::ui::state::ScreenId;

    pub struct Page {
        pub name: &'static str,
        pub entries: &'static [Entry],
    }

    pub enum Entry {
        /// A line of information: nothing to enter or change.
        Info {
            text: fn() -> String,
        },
        /// Which console the wireless link pairs with: any, or one of those known.
        Partner,
        /// GB-162: the "Dual Core Link" checkbox of a system. It can only be ticked while the
        /// two-core bitstream is in system/ on the card; without it the row says what is missing.
        DualCoreLink {
            gba: bool,
        },
        Checkbox {
            name: &'static str,
            key: &'static KvsKey<bool>,
        },
        List {
            name: &'static str,
            key: &'static KvsKey<i32>,
            choices: &'static [&'static str],
        },
        SystemDatetime {
            name: &'static str,
        },
        /// GB-436: none, or a picture of the card's `wallpaper` folder.
        Wallpaper,
        Subpage {
            name: &'static str,
            page: &'static Page,
        },
        Screen {
            name: &'static str,
            screen: ScreenId,
        },
    }

    pub static PAGE_ROOT: Page = Page {
        name: "",
        entries: &[
            Entry::Screen {
                name: "About",
                screen: ScreenId::About,
            },
            Entry::Subpage {
                name: "General",
                page: &PAGE_GENERAL,
            },
            Entry::Subpage {
                name: "Wireless link",
                page: &PAGE_WIRELESS,
            },
            Entry::Subpage {
                name: "Dock",
                page: &PAGE_DOCK,
            },
            Entry::Subpage {
                name: "Core: GB / GBC",
                page: &PAGE_CORE_GB,
            },
            Entry::Subpage {
                name: "Core: GBA",
                page: &PAGE_CORE_GBA,
            },
        ],
    };

    pub static PAGE_GENERAL: Page = Page {
        name: "General",
        entries: &[
            Entry::SystemDatetime {
                name: "Date and Time",
            },
            Entry::List {
                name: "Time Zone",
                key: &keys::UTC_OFFSET,
                choices: crate::util::localtime::UTC_OFFSET_CHOICES,
            },
            Entry::List {
                name: "Daylight Saving",
                key: &keys::DST_RULE,
                choices: crate::util::localtime::DST_CHOICES,
            },
            Entry::Checkbox {
                name: "24-Hour Clock",
                key: &keys::TIME_24H,
            },
            Entry::List {
                name: "Theme",
                key: &keys::UI_THEME,
                choices: crate::ui::themes::THEME_NAMES,
            },
            Entry::Checkbox {
                name: "Dark Mode",
                key: &keys::DARK_MODE,
            },
            Entry::Wallpaper,
            Entry::List {
                name: "Menu Logo",
                key: &keys::MENU_LOGO,
                choices: crate::ui::logo::Place::NAMES,
            },
            Entry::List {
                name: "Menu",
                key: &keys::MENU_STYLE,
                choices: &["Classic", "Easy"],
            },
            Entry::List {
                name: "Lists",
                key: &keys::LISTS_STYLE,
                choices: crate::ui::games_tags::Style::NAMES,
            },
            Entry::List {
                name: "Startup Action",
                key: &keys::STARTUP_ACTION,
                choices: &["Main Menu", "Run Cartridge"],
            },
            Entry::Checkbox {
                name: "Require long press to power on (*)",
                key: &keys::DEEP_SLEEP,
            },
            Entry::List {
                name: "Auto-dim screen on inactivity",
                key: &keys::DIM_TIMEOUT,
                choices: &["1 min", "3 min", "5 min", "Never"],
            },
        ],
    };

    pub static PAGE_DOCK: Page = Page {
        name: "Dock",
        entries: &[
            Entry::Checkbox {
                name: "Swap A/B and X/Y",
                key: &keys::DOCK_SWAP_ABXY,
            },
            Entry::Checkbox {
                name: "Use built-in screen when docked",
                key: &keys::DOCK_USE_BUILTIN_SCREEN,
            },
        ],
    };

    fn console_name() -> String {
        format!("This console: {}", crate::link::own_name())
    }

    pub static PAGE_WIRELESS: Page = Page {
        name: "Wireless link",
        entries: &[Entry::Info { text: console_name }, Entry::Partner],
    };

    pub static PAGE_CORE_GB: Page = Page {
        name: "Core: GB / GBC",
        entries: &[
            Entry::Checkbox {
                name: "Enable GB mode",
                key: &keys::GB_IS_DMG,
            },
            // Entry::Checkbox {
            //     name: "Skip Boot Animation",
            //     key: &keys::GB_SKIP_BOOT_ANIM,
            // },
            Entry::List {
                name: "GBC Color Corrections",
                key: &keys::CGB_COLOR_PROFILE,
                choices: &["None", "GBC", "GBA", "GBA SP"],
            },
            Entry::List {
                name: "GB Color Palette",
                key: &keys::DMG_COLOR_PALETTE,
                choices: &["Grayscale", "DMG Green", "GB Pocket"],
            },
            Entry::DualCoreLink { gba: false },
        ],
    };

    pub static PAGE_CORE_GBA: Page = Page {
        name: "Core: GBA",
        entries: &[
            // Entry::Checkbox {
            //     name: "Skip Boot Animation",
            //     key: &keys::GBA_SKIP_BOOT_ANIM,
            // },
            Entry::List {
                name: "Color Corrections",
                key: &keys::GBA_COLOR_PROFILE,
                choices: &["None", "GBA", "GBA SP", "NDS", "NDS Lite", "NSO GBA"],
            },
            Entry::Checkbox {
                name: "Enable Game Boy Player",
                key: &keys::GBA_ENABLE_GBP,
            },
            Entry::Checkbox {
                name: "Warn about missing BIOS",
                key: &keys::GBA_BIOS_WARNING,
            },
            Entry::DualCoreLink { gba: true },
        ],
    };
}

pub struct SettingsState {
    page: &'static Page,
    stack: Vec<(&'static Page, usize)>,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            page: &settings::PAGE_ROOT,
            stack: Vec::new(),
        }
    }
}

impl UiState {
    fn set_settings_page(&mut self, page: &'static Page, selected_item: usize) {
        self.settings.page = page;
        settings_screen::with(|s| s.set_rows(rows(page), Some(selected_item)));

        let mut title = String::from("Settings");
        if !page.name.is_empty() {
            title.push_str(": ");
            title.push_str(page.name);
        }
        crate::ui::chrome::with(|c| c.set_title(&title));
        // GB-328: what a page of settings keeps, for the memory log.
        crate::link::log_memory("settings");
    }

    /// GB-436: a value of the page has changed by itself.
    pub(crate) fn settings_read_again(&self) {
        if settings_screen::with(|s| s.active()) {
            settings_screen::with(|s| s.set_rows(rows(self.settings.page), None));
        }
    }

    pub(super) fn on_settings_enter(&mut self) {
        self.settings.stack.clear();
        self.set_settings_page(&settings::PAGE_ROOT, 0);
    }
}

/// GB-327: what the Settings screen (`settings_screen.rs`) asks for after a button.
pub(crate) fn carry_out(state: &RefCell<UiState>, action: Option<Action>) {
    let Some(action) = action else { return };
    let (index, value) = match action {
        // Entering a screen calls back into the state: it is not borrowed here.
        Action::MainMenu => {
            super::set_screen(ScreenId::MainMenu);
            return;
        }
        Action::Back => {
            let mut state = state.borrow_mut();
            match state.settings.stack.pop() {
                Some((page, row)) => state.set_settings_page(page, row),
                // No page to go back to: the main menu.
                None => {
                    drop(state);
                    super::set_screen(ScreenId::MainMenu);
                }
            }
            return;
        }
        Action::Open(index) => (index, Value::None),
        Action::Check(index, on) => (index, Value::Bool(on)),
        Action::Choose(index, choice) => (index, Value::Int(choice)),
        Action::SetDate(index, date) => (index, Value::Date(date)),
    };
    let mut state = state.borrow_mut();
    let page = state.settings.page;
    match changed(page, index, value) {
        // The values of the page are read again; the selected row stays where it is.
        SettingsAction::None => settings_screen::with(|s| s.set_rows(rows(page), None)),
        SettingsAction::Subpage(next) => {
            state.settings.stack.push((page, index));
            state.set_settings_page(next, 0);
        }
        SettingsAction::Screen(screen) => {
            drop(state);
            super::set_screen(screen);
        }
    }
}

/// The rows of a page, with the values the settings have now.
fn rows(page: &'static Page) -> Vec<Row> {
    let row = |name: &'static str, kind: Kind| Row { name: Cow::Borrowed(name), kind };
    page.entries
        .iter()
        .map(|entry| match entry {
            settings::Entry::Info { text } => Row { name: Cow::Owned(text()), kind: Kind::Info },
            settings::Entry::Partner => {
                let (list, index) = partner_choices();
                let mut choices = vec![String::from("Any console")];
                choices.extend(list.into_iter().map(|p| p.name));
                row("Play with", Kind::List(Choices::Read(choices), index))
            }
            // As long as the console name row above (a longer text may not fit the 160 px page).
            settings::Entry::DualCoreLink { gba } if crate::link::dual_core_bitstream(*gba).is_none() => {
                row("Dual Core Link: not on card", Kind::Info)
            }
            settings::Entry::DualCoreLink { gba } => {
                row("Dual Core Link", Kind::Checkbox(crate::link::link_play_enabled(*gba)))
            }
            settings::Entry::Checkbox { name, key } => row(name, Kind::Checkbox(key.get().unwrap())),
            settings::Entry::List { name, key, choices } => {
                // GB-434: expose Card only when its boot-time file was valid.
                let mut selected = key.get().unwrap();
                let choices = if std::ptr::eq(*key, &crate::kvs::keys::UI_THEME) {
                    let choices = super::theme_names();
                    selected = crate::ui::themes::theme_place(selected);
                    if !(0..choices.len() as i32).contains(&selected) { selected = 0; }
                    choices
                } else { *choices };
                row(name, Kind::List(Choices::Fixed(choices), selected))
            }
            settings::Entry::Wallpaper => {
                let (choices, index) = super::wallpaper::choices();
                row("Wallpaper", Kind::List(Choices::Read(choices), index))
            }
            settings::Entry::SystemDatetime { name } => {
                let dt = localtime::to_local(OffsetDateTime::now_utc());
                row(
                    name,
                    Kind::Date(DateTime {
                        year: dt.year(),
                        month: dt.month() as i32,
                        day: dt.day() as i32,
                        hour: dt.hour() as i32,
                        min: dt.minute() as i32,
                    }),
                )
            }
            settings::Entry::Subpage { name, .. } | settings::Entry::Screen { name, .. } => row(name, Kind::Subpage),
        })
        .collect()
}

/// The new value of a row, as its kind has it.
#[derive(Debug)]
enum Value {
    None,
    Bool(bool),
    Int(i32),
    Date(DateTime),
}

/// A row of `page` was changed or opened. Returns where to go, if anywhere.
fn changed(page: &'static Page, index: usize, value: Value) -> SettingsAction {
    let Some(entry) = page.entries.get(index) else {
        log::info!("Unknown setting changed: {} -> {:?}", index, value);
        return SettingsAction::None;
    };

    match (entry, value) {
        (settings::Entry::Partner, Value::Int(choice)) => {
            let (list, _) = partner_choices();
            let chosen = usize::try_from(choice - 1).ok().and_then(|i| list.get(i));
            crate::link::set_partner(chosen.map(|p| p.mac));
        }
        (settings::Entry::DualCoreLink { gba }, Value::Bool(on)) => {
            if crate::link::dual_core_bitstream(*gba).is_some() {
                let key = if *gba { &crate::kvs::keys::WL_LINK_GBA } else { &crate::kvs::keys::WL_LINK_GB };
                key.set(&on);
            }
        }
        (settings::Entry::Wallpaper, Value::Int(choice)) => super::wallpaper::choose(choice),
        (settings::Entry::Checkbox { key, .. }, Value::Bool(on)) => key.set(&on),
        (settings::Entry::List { key, .. }, Value::Int(choice)) => {
            let theme = std::ptr::eq(*key, &crate::kvs::keys::UI_THEME);
            key.set(&if theme { crate::ui::themes::theme_at(choice) } else { choice })
        }
        (settings::Entry::SystemDatetime { .. }, Value::Date(date)) => match primitive_datetime(&date) {
            Ok(dt) => Device::lock().set_datetime(localtime::local_to_utc(dt)),
            Err(_) => log::warn!("Invalid date"),
        },
        (settings::Entry::Subpage { page, .. }, _) => return SettingsAction::Subpage(page),
        (settings::Entry::Screen { screen, .. }, _) => return SettingsAction::Screen(*screen),
        (_, value) => log::info!("Setting {} does not take {:?}", index, value),
    }
    SettingsAction::None
}

/// The consoles the wireless link knows (the remembered one first) and the row of the list
/// that is chosen now: 0 is "Any console".
fn partner_choices() -> (Vec<crate::link::Partner>, i32) {
    let list = crate::link::partners();
    let saved = crate::kvs::keys::WL_PEER.get().flatten();
    let index = saved
        .and_then(|(mac, _)| list.iter().position(|p| p.mac == mac))
        .map_or(0, |i| i as i32 + 1);
    (list, index)
}

enum SettingsAction {
    None,
    Subpage(&'static Page),
    Screen(ScreenId),
}

/// The date and time of the row, at second 0.
fn primitive_datetime(source: &DateTime) -> time::Result<time::PrimitiveDateTime> {
    let date = time::Date::from_calendar_date(source.year, (source.month as u8).try_into()?, source.day as u8)?;
    let time = time::Time::from_hms(source.hour as u8, source.min as u8, 0)?;
    Ok(time::PrimitiveDateTime::new(date, time))
}
