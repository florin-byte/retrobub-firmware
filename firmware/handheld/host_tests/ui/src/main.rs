//! Host harness for the firmware UI (GB-261): draws the firmware's own screens on the PC with the
//! firmware's own code (its screens, its frame renderer, its pixel type and its outline pass,
//! compiled into this crate unchanged), writes one PNG per scene and prints a hash per scene. See
//! README.md.
//!
//! Until GB-345 the UI was drawn by Slint; the hashes in `reference/` were taken then, so every
//! scene is still checked against what Slint drew.
//!
//! Each scene runs in its own child process, so a panic fails that scene and nothing else.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::RefCell;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};


// The firmware's own UI, compiled unchanged: everything of it that does not touch the hardware.
mod ui {
    // GB-434: compile the card parser and fixed-buffer loader unchanged on the host.
    #[path = "../../../../src/ui/card_theme.rs"]
    pub mod card_theme;
    #[path = "../../../../src/ui/look.rs"]
    pub mod look;
    #[path = "../../../../src/ui/desktop.rs"]
    pub mod desktop;
    #[path = "../../../../src/ui/themes.rs"]
    pub mod themes;
    #[path = "../../../../src/ui/pixel.rs"]
    pub mod pixel;
    #[path = "../../../../src/ui/shell.rs"]
    pub mod shell;
    #[path = "../../../../src/ui/timer.rs"]
    pub mod timer;
    #[path = "../../../../src/ui/frame.rs"]
    pub mod frame;
    #[path = "../../../../src/ui/list.rs"]
    pub mod list;
    #[path = "../../../../src/ui/widgets.rs"]
    pub mod widgets;
    #[path = "../../../../src/ui/console_art.rs"]
    pub mod console_art;
    #[path = "../../../../src/ui/cores_screen.rs"]
    pub mod cores_screen;
    #[path = "../../../../src/ui/games_index.rs"]
    pub mod games_index;
    #[path = "../../../../src/ui/games_scan.rs"]
    pub mod games_scan;
    #[path = "../../../../src/ui/games_keys.rs"]
    pub mod games_keys;
    #[path = "../../../../src/ui/games_lists.rs"]
    pub mod games_lists;
    #[path = "../../../../src/ui/games_genres.rs"]
    pub mod games_genres;
    #[path = "../../../../src/ui/games_panels.rs"]
    pub mod games_panels;
    #[path = "../../../../src/ui/games_screen.rs"]
    pub mod games_screen;
    #[path = "../../../../src/ui/games_tags.rs"]
    pub mod games_tags;
    #[path = "../../../../src/ui/tools_screen.rs"]
    pub mod tools_screen;
    #[path = "../../../../src/ui/info_screen.rs"]
    pub mod info_screen;
    #[path = "../../../../src/ui/settings_screen.rs"]
    pub mod settings_screen;
    #[path = "../../../../src/ui/outline.rs"]
    pub mod outline;
    #[path = "../../../../src/ui/draw.rs"]
    pub mod draw;
    #[path = "../../../../src/ui/settings_panel.rs"]
    pub mod settings_panel;
    #[path = "../../../../src/ui/cheats_page.rs"]
    pub mod cheats_page;
    #[path = "../../../../src/ui/game_menu.rs"]
    pub mod game_menu;
    #[path = "../../../../src/ui/game_screen.rs"]
    pub mod game_screen;
    #[path = "../../../../src/ui/game_pages.rs"]
    pub mod game_pages;
    #[path = "../../../../src/ui/logo.rs"]
    pub mod logo;
    #[path = "../../../../src/ui/logo_data.rs"]
    mod logo_data;
    #[path = "../../../../src/ui/main_menu_screen.rs"]
    pub mod main_menu_screen;
    #[path = "../../../../src/ui/setup_screen.rs"]
    pub mod setup_screen;
    #[path = "../../../../src/ui/chrome.rs"]
    pub mod chrome;
    #[path = "../../../../src/ui/route.rs"]
    pub mod route;
    #[path = "../../../../src/ui/power_menu.rs"]
    pub mod power_menu;
    #[path = "../../../../src/ui/wallpaper.rs"]
    pub mod wallpaper;
}

#[path = "../../../src/util/jpeg.rs"]
mod jpeg;
mod util {
    pub(crate) use crate::jpeg;
}
#[cfg(test)]
mod carousel_tests;
#[cfg(test)]
mod wallpaper_tests;

mod fontgen;

#[path = "../../../src/util/png_thumb.rs"]
mod png_thumb;
#[cfg(test)]
mod png_thumb_tests;

use ui::outline::Outline;
use ui::cheats_page;
use ui::chrome;
use ui::power_menu;
use ui::cores_screen;
use ui::games_index;
use ui::games_lists;
use ui::games_tags;
use ui::games_screen;
use ui::game_pages;
use ui::main_menu_screen;
use ui::setup_screen;
use ui::game_screen;
use ui::settings_panel::{self, Item, Kind};
use ui::settings_screen::{self, Choices, DateTime, Row};
use ui::{info_screen, tools_screen};
use ui::draw::Rect;
use ui::frame;
use ui::route::{self, Pad};
use ui::pixel::Argb1555;
use ui::shell::{self, ScreenId};

/// UI size: the rev2 console's (`DISPLAY_WIDTH` / `DISPLAY_HEIGHT` in `src/ui/mod.rs`: 480 / 2 x 320 / 2) unless
/// the allocation report (`--alloc`, GB-309) asks for the rev4 one (720 / 2 x 480 / 2).
static WIDTH: AtomicUsize = AtomicUsize::new(240);
static HEIGHT: AtomicUsize = AtomicUsize::new(160);

#[allow(non_snake_case)]
fn size() -> (usize, usize) {
    (WIDTH.load(Ordering::Relaxed), HEIGHT.load(Ordering::Relaxed))
}

/// GB-309: counts what the UI asks of the heap, so the largest single allocation of a screen is known without a
/// console. Sizes are the PC's (8-byte pointers): an upper bound for the console, not its exact numbers.
struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static LARGEST: AtomicUsize = AtomicUsize::new(0);
static OVER_8K: AtomicUsize = AtomicUsize::new(0);
static BLOCKS: AtomicUsize = AtomicUsize::new(0);
/// GB-311: the distinct sizes of 4 KB or more asked since `start`, with how often (up to 12 sizes).
static BIG_SIZE: [AtomicUsize; 12] = [const { AtomicUsize::new(0) }; 12];
static BIG_COUNT: [AtomicUsize; 12] = [const { AtomicUsize::new(0) }; 12];

impl Counting {
    fn note(size: usize) {
        let live = LIVE.fetch_add(size, Ordering::Relaxed) + size;
        PEAK.fetch_max(live, Ordering::Relaxed);
        LARGEST.fetch_max(size, Ordering::Relaxed);
        if size >= 8192 {
            OVER_8K.fetch_add(1, Ordering::Relaxed);
        }
        if size >= 4096 {
            for (slot, count) in BIG_SIZE.iter().zip(&BIG_COUNT) {
                let seen = slot.load(Ordering::Relaxed);
                if seen == 0 {
                    slot.store(size, Ordering::Relaxed);
                }
                if seen == 0 || seen == size {
                    count.fetch_add(1, Ordering::Relaxed);
                    break;
                }
            }
        }
    }
    /// Starts a measurement: the peak is from here on counted above what is live now.
    fn start() -> usize {
        let live = LIVE.load(Ordering::Relaxed);
        PEAK.store(live, Ordering::Relaxed);
        LARGEST.store(0, Ordering::Relaxed);
        OVER_8K.store(0, Ordering::Relaxed);
        for (slot, count) in BIG_SIZE.iter().zip(&BIG_COUNT) {
            slot.store(0, Ordering::Relaxed);
            count.store(0, Ordering::Relaxed);
        }
        live
    }
    /// "size x count" of the allocations of 4 KB or more since `start`.
    fn big() -> String {
        let mut all: Vec<(usize, usize)> = BIG_SIZE
            .iter()
            .zip(&BIG_COUNT)
            .map(|(s, c)| (s.load(Ordering::Relaxed), c.load(Ordering::Relaxed)))
            .filter(|(s, _)| *s != 0)
            .collect();
        all.sort();
        all.iter().map(|(s, c)| format!("{s}x{c}")).collect::<Vec<_>>().join(",")
    }
    /// (largest single allocation, peak above the start, allocations of 8 KB or more, still live above the start)
    fn stop(start: usize) -> (usize, usize, usize, isize) {
        (
            LARGEST.load(Ordering::Relaxed),
            PEAK.load(Ordering::Relaxed) - start,
            OVER_8K.load(Ordering::Relaxed),
            LIVE.load(Ordering::Relaxed) as isize - start as isize,
        )
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::note(layout.size());
        BLOCKS.fetch_add(1, Ordering::Relaxed);
        let pointer = System.alloc(layout);
        #[cfg(test)]
        ui::games_scan::tracking::allocation(pointer as usize, layout.size());
        #[cfg(test)]
        ui::games_lists::tracking::allocation(layout.size());
        pointer
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        BLOCKS.fetch_sub(1, Ordering::Relaxed);
        #[cfg(test)]
        ui::games_scan::tracking::deallocation(ptr as usize);
        #[cfg(test)]
        ui::games_lists::tracking::deallocation(layout.size());
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        Self::note(new_size);
        #[cfg(test)]
        ui::games_scan::tracking::deallocation(ptr as usize);
        let pointer = System.realloc(ptr, layout, new_size);
        #[cfg(test)]
        ui::games_scan::tracking::allocation(pointer as usize, new_size);
        // Both are there while the contents are copied.
        #[cfg(test)]
        ui::games_lists::tracking::allocation(new_size);
        #[cfg(test)]
        ui::games_lists::tracking::deallocation(layout.size());
        pointer
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Scene names, in the order they are run.
const DESKTOP_CHANGES: &[(&str, usize)] = &[
    ("easy_menu+hill+Desktop+footerpower", 689760),
    ("easy_menu+hill+Desktop+footerpower@rev4", 1427760),
    ("easy_menu+hill+Desktop-night+footerpower", 689760),
    ("easy_menu+hill+Desktop-night+footerpower@rev4", 1427760),
    ("easy_menu+hill+Desktop+desktop-settings", 995040),
    ("easy_menu+hill+Desktop+desktop-settings@rev4", 2126880),
    ("easy_menu+hill+Desktop-night+desktop-settings", 995040),
    ("easy_menu+hill+Desktop-night+desktop-settings@rev4", 2126880),
    ("main_menu+hill+Desktop+footerpower", 689760),
    ("main_menu+hill+Desktop+footerpower@rev4", 1427760),
    ("main_menu+hill+Desktop-night+footerpower", 689760),
    ("main_menu+hill+Desktop-night+footerpower@rev4", 1427760),
    ("main_menu+hill+Desktop+desktop-settings", 1035120),
    ("main_menu+hill+Desktop+desktop-settings@rev4", 2176200),
    ("main_menu+hill+Desktop-night+desktop-settings", 1035120),
    ("main_menu+hill+Desktop-night+desktop-settings@rev4", 2176200),
    ("easy_menu_nocard+hill+Desktop+footerpower", 662400),
    ("easy_menu_nocard+hill+Desktop+footerpower@rev4", 1377360),
    ("easy_menu_nocard+hill+Desktop-night+footerpower", 662400),
    ("easy_menu_nocard+hill+Desktop-night+footerpower@rev4", 1377360),
    ("easy_menu_nocard+hill+Desktop+desktop-settings", 1008480),
    ("easy_menu_nocard+hill+Desktop+desktop-settings@rev4", 2121840),
    ("easy_menu_nocard+hill+Desktop-night+desktop-settings", 1008480),
    ("easy_menu_nocard+hill+Desktop-night+desktop-settings@rev4", 2121840),
    ("easy_menu+hill+Desktop+desktop-play", 999840),
    ("easy_menu+hill+Desktop+desktop-power", 695520),
    ("easy_menu+hill+Desktop+closed+dpad-right", 979200),
    ("easy_menu_nocard+hill+Desktop+closed", 1000320),
    ("main_menu+hill+Desktop+power@rev4", 1427760),
    ("main_menu+hill+Desktop-night+power", 689760),
    ("main_menu+hill+Desktop-night+power@rev4", 1427760),
    ("easy_menu+hill+Desktop+closed@rev4", 2078640),
    ("easy_menu+hill+Desktop-night+closed", 988800),
    ("easy_menu+hill+Desktop-night+closed@rev4", 2078640),
    ("easy_menu+hill+Desktop", 1027200),
    ("easy_menu+hill+Desktop@rev4", 2165040),
    ("easy_menu+hill+Desktop-night", 1027200),
    ("easy_menu+hill+Desktop-night@rev4", 2165040),
    ("main_menu+hill+Desktop", 1066080),
    ("main_menu+hill+Desktop@rev4", 2213280),
    ("main_menu+hill+Desktop-night", 1066080),
    ("main_menu+hill+Desktop-night@rev4", 2213280),
    ("easy_menu_nocard+hill+Desktop", 1038720),
    ("easy_menu_nocard+hill+Desktop@rev4", 2162880),
    ("easy_menu_nocard+hill+Desktop-night", 1038720),
    ("easy_menu_nocard+hill+Desktop-night@rev4", 2162880),
    ("main_menu_nocard+hill+Desktop", 1038720),
    ("main_menu_nocard+hill+Desktop@rev4", 2162880),
    ("main_menu_nocard+hill+Desktop-night", 1038720),
    ("main_menu_nocard+hill+Desktop-night@rev4", 2162880),
    ("consoles+hill+Desktop", 1113600),
    ("consoles+hill+Desktop@rev4", 2448000),
    ("consoles+hill+Desktop-night", 1113600),
    ("consoles+hill+Desktop-night@rev4", 2448000),
    ("games+hill+Desktop", 788308),
    ("games+hill+Desktop@rev4", 1684948),
    ("games+hill+Desktop-night", 788308),
    ("games+hill+Desktop-night@rev4", 1684948),
    ("games_search+hill+Desktop", 891936),
    ("games_search+hill+Desktop@rev4", 1878816),
    ("games_search+hill+Desktop-night", 891936),
    ("games_search+hill+Desktop-night@rev4", 1878816),
    ("lists+hill+Desktop", 1285448),
    ("lists+hill+Desktop@rev4", 2873288),
    ("lists+hill+Desktop-night", 1285448),
    ("lists+hill+Desktop-night@rev4", 2873288),
    ("settings+hill+Desktop", 1195920),
    ("settings+hill+Desktop@rev4", 2494440),
    ("settings+hill+Desktop-night", 1195920),
    ("settings+hill+Desktop-night@rev4", 2494440),
    ("settings_choice+hill+Desktop", 1135440),
    ("settings_choice+hill+Desktop@rev4", 2403720),
    ("settings_choice+hill+Desktop-night", 1135440),
    ("settings_choice+hill+Desktop-night@rev4", 2403720),
    ("tools+hill+Desktop", 749760),
    ("tools+hill+Desktop@rev4", 1643040),
    ("tools+hill+Desktop-night", 749760),
    ("tools+hill+Desktop-night@rev4", 1643040),
    ("about+hill+Desktop", 896160),
    ("about+hill+Desktop@rev4", 2006640),
    ("about+hill+Desktop-night", 896160),
    ("about+hill+Desktop-night@rev4", 2006640),
    ("cores_40+hill+Desktop", 926880),
    ("cores_40+hill+Desktop@rev4", 2028600),
    ("cores_40+hill+Desktop-night", 926880),
    ("cores_40+hill+Desktop-night@rev4", 2028600),
    ("files_ask+hill+Desktop", 856320),
    ("files_ask+hill+Desktop@rev4", 1860480),
    ("files_ask+hill+Desktop-night", 856320),
    ("files_ask+hill+Desktop-night@rev4", 1860480),
    ("main_menu+hill+Desktop+power", 689760),
    ("easy_menu+hill+Desktop+closed", 988800),
    ("easy_menu+hill+Desktop+closed+low", 984480),
    ("easy_menu+hill+Desktop+dpad-down", 1027200),
    ("easy_menu+hill+Desktop+dpad-up", 1047840),
    ("easy_menu+hill+Desktop+dpad-right", 1017600),
    ("easy_menu+hill+Desktop+dpad-down+dpad-right", 1017600),
    ("easy_menu+hill+Desktop+low+chg", 1018560),
    ("easy_menu+Desktop", 1027200),
    ("easy_menu+Desktop@rev4", 2165040),
    ("easy_menu+Desktop-night", 1027200),
    ("easy_menu+Desktop-night@rev4", 2165040),
    ("easy_menu+busy+Desktop", 1027200),
    ("easy_menu+busy+Desktop@rev4", 2165040),
    ("easy_menu+busy+Desktop-night", 1027200),
    ("easy_menu+busy+Desktop-night@rev4", 2165040),
    ("easy_menu+wall+Desktop", 1027200),
    ("easy_menu+wall+Desktop@rev4", 2165040),
    ("easy_menu+wall+Desktop-night", 1027200),
    ("easy_menu+wall+Desktop-night@rev4", 2165040),
];

const SCENES: &[&str] = &[
    // GB-438: Desktop windows and menu at both sizes.
    "easy_menu+hill+Desktop+footerpower",
    "easy_menu+hill+Desktop+footerpower@rev4",
    "easy_menu+hill+Desktop-night+footerpower",
    "easy_menu+hill+Desktop-night+footerpower@rev4",
    "easy_menu+hill+Desktop+desktop-settings",
    "easy_menu+hill+Desktop+desktop-settings@rev4",
    "easy_menu+hill+Desktop-night+desktop-settings",
    "easy_menu+hill+Desktop-night+desktop-settings@rev4",
    "main_menu+hill+Desktop+footerpower",
    "main_menu+hill+Desktop+footerpower@rev4",
    "main_menu+hill+Desktop-night+footerpower",
    "main_menu+hill+Desktop-night+footerpower@rev4",
    "main_menu+hill+Desktop+desktop-settings",
    "main_menu+hill+Desktop+desktop-settings@rev4",
    "main_menu+hill+Desktop-night+desktop-settings",
    "main_menu+hill+Desktop-night+desktop-settings@rev4",
    "easy_menu_nocard+hill+Desktop+footerpower",
    "easy_menu_nocard+hill+Desktop+footerpower@rev4",
    "easy_menu_nocard+hill+Desktop-night+footerpower",
    "easy_menu_nocard+hill+Desktop-night+footerpower@rev4",
    "easy_menu_nocard+hill+Desktop+desktop-settings",
    "easy_menu_nocard+hill+Desktop+desktop-settings@rev4",
    "easy_menu_nocard+hill+Desktop-night+desktop-settings",
    "easy_menu_nocard+hill+Desktop-night+desktop-settings@rev4",
    "easy_menu+hill+Desktop+desktop-play",
    "easy_menu+hill+Desktop+desktop-power",
    "easy_menu+hill+Desktop+closed+dpad-right",
    "easy_menu_nocard+hill+Desktop+closed",

    "main_menu+hill+Desktop+power@rev4",
    "main_menu+hill+Desktop-night+power",
    "main_menu+hill+Desktop-night+power@rev4",
    "easy_menu+hill+Desktop+closed@rev4",
    "easy_menu+hill+Desktop-night+closed",
    "easy_menu+hill+Desktop-night+closed@rev4",

    "easy_menu+hill+Desktop",
    "easy_menu+hill+Desktop@rev4",
    "easy_menu+hill+Desktop-night",
    "easy_menu+hill+Desktop-night@rev4",
    "main_menu+hill+Desktop",
    "main_menu+hill+Desktop@rev4",
    "main_menu+hill+Desktop-night",
    "main_menu+hill+Desktop-night@rev4",
    "easy_menu_nocard+hill+Desktop",
    "easy_menu_nocard+hill+Desktop@rev4",
    "easy_menu_nocard+hill+Desktop-night",
    "easy_menu_nocard+hill+Desktop-night@rev4",
    "main_menu_nocard+hill+Desktop",
    "main_menu_nocard+hill+Desktop@rev4",
    "main_menu_nocard+hill+Desktop-night",
    "main_menu_nocard+hill+Desktop-night@rev4",
    "consoles+hill+Desktop",
    "consoles+hill+Desktop@rev4",
    "consoles+hill+Desktop-night",
    "consoles+hill+Desktop-night@rev4",
    "games+hill+Desktop",
    "games+hill+Desktop@rev4",
    "games+hill+Desktop-night",
    "games+hill+Desktop-night@rev4",
    "games_search+hill+Desktop",
    "games_search+hill+Desktop@rev4",
    "games_search+hill+Desktop-night",
    "games_search+hill+Desktop-night@rev4",
    "lists+hill+Desktop",
    "lists+hill+Desktop@rev4",
    "lists+hill+Desktop-night",
    "lists+hill+Desktop-night@rev4",
    "settings+hill+Desktop",
    "settings+hill+Desktop@rev4",
    "settings+hill+Desktop-night",
    "settings+hill+Desktop-night@rev4",
    "settings_choice+hill+Desktop",
    "settings_choice+hill+Desktop@rev4",
    "settings_choice+hill+Desktop-night",
    "settings_choice+hill+Desktop-night@rev4",
    "tools+hill+Desktop",
    "tools+hill+Desktop@rev4",
    "tools+hill+Desktop-night",
    "tools+hill+Desktop-night@rev4",
    "about+hill+Desktop",
    "about+hill+Desktop@rev4",
    "about+hill+Desktop-night",
    "about+hill+Desktop-night@rev4",
    "cores_40+hill+Desktop",
    "cores_40+hill+Desktop@rev4",
    "cores_40+hill+Desktop-night",
    "cores_40+hill+Desktop-night@rev4",
    "files_ask+hill+Desktop",
    "files_ask+hill+Desktop@rev4",
    "files_ask+hill+Desktop-night",
    "files_ask+hill+Desktop-night@rev4",
    "main_menu+hill+Desktop+power",
    "easy_menu+hill+Desktop+closed",
    "easy_menu+hill+Desktop+closed+low",
    "easy_menu+hill+Desktop+dpad-down",
    "easy_menu+hill+Desktop+dpad-up",
    "easy_menu+hill+Desktop+dpad-right",
    "easy_menu+hill+Desktop+dpad-down+dpad-right",
    "easy_menu+hill+Desktop+low+chg",
    "easy_menu+Desktop",
    "easy_menu+Desktop@rev4",
    "easy_menu+Desktop-night",
    "easy_menu+Desktop-night@rev4",
    "easy_menu+busy+Desktop",
    "easy_menu+busy+Desktop@rev4",
    "easy_menu+busy+Desktop-night",
    "easy_menu+busy+Desktop-night@rev4",
    "easy_menu+wall+Desktop",
    "easy_menu+wall+Desktop@rev4",
    "easy_menu+wall+Desktop-night",
    "easy_menu+wall+Desktop-night@rev4",

    "main_menu",
    "main_menu_power",
    "main_menu_dark",
    "cores_empty",
    "cores_3",
    "cores_40",
    "cores_40_dark",
    "files_empty",
    "files_40",
    "settings",
    "settings_choice",
    "settings_dark",
    "game_menu",
    "game_settings",
    "game_cheats",
    "game_power",
    "setup",
    "tools",
    "about",
    "error",
    // GB-310: the selected row of each list in its other states
    "cores_40_long",
    "files_40_long",
    "game_settings_list",
    "game_settings_long",
    "game_settings_action",
    // GB-311: scrolled lists, and the lists at the rev4 UI size ("@rev4" = 360x240)
    "cores_40_end",
    "cores_40_page",
    "files_40_end",
    "files_40_page",
    "files_40_up",
    "cores_40@rev4",
    "cores_40_end@rev4",
    "cores_40_page@rev4",
    "files_40@rev4",
    "files_40_long@rev4",
    "files_40_end@rev4",
    "files_40_page@rev4",
    "files_40_up@rev4",
    "game_settings@rev4",
    // GB-311: the file list drawn as one page text: folders, the "no selection" row, a scrolled page
    "files_dirs",
    "files_dirs_page",
    "files_dirs@rev4",
    "files_dirs_page@rev4",
    // GB-319: the Cheats page: its second page, the description of a cheat, an empty list, the rev4 size
    "game_cheats_page2",
    "game_cheats_info",
    "game_cheats_none",
    "game_cheats@rev4",
    "game_cheats_info@rev4",
    // Leaving the Cheats page: B goes back to the menu (as `game_menu_cheats`), B in the description
    // goes back to the grid (as `game_cheats`), Home goes back to the game (as `game_closed`).
    "game_menu_cheats",
    "game_cheats_b",
    "game_cheats_info_b",
    "game_closed",
    "game_cheats_home",
    // After B the menu has the buttons again (as `game_menu_reset`).
    "game_menu_reset",
    "game_cheats_b_down",
    // GB-323: a description longer than the top line, after it has scrolled for a while.
    "game_cheats_scrolled",
    // GB-324: the ways in and out of the in-game menu. B leaves Settings for the menu (as
    // `game_menu_settings`), Return leaves the menu (as `game_closed`), the power menu hides it and
    // gives it back as it was (as `game_menu_settings`).
    "game_menu_settings",
    "game_settings_b",
    "game_return",
    "game_power_menu",
    "game_power_back",
    // A game without cheats (four entries), one with the wireless link too (six), its page over the
    // menu, and back from it (as `game_link_focus`).
    "game_menu_plain",
    "game_link_menu",
    "game_link_focus",
    "game_link_page",
    "game_link_back",
    "game_menu@rev4",
    "game_link_menu@rev4",
    // GB-325: the rest of the Cores screen, before it moves to the firmware: a core's details (Run
    // Core focused, then Back), the core error, and what lies over the file list (an error, the
    // loading box, the link question, the power menu); the dark theme; the ways back.
    "cores_detail",
    "cores_detail_back",
    "cores_detail_dark",
    "cores_detail@rev4",
    "cores_detail_b",
    "cores_error",
    "cores_error@rev4",
    "cores_error_a",
    "cores_40_power",
    "files_40_dark",
    "files_dirs_dark",
    "files_error",
    "files_error@rev4",
    "files_error_a",
    "files_loading",
    "files_ask",
    "files_ask_2",
    "files_ask@rev4",
    "files_ask_b",
    "files_40_power",
    "files_40_power_back",
    "files_40_home",
    // The text of the selected row after it has moved (no Slint picture to compare with: the clock
    // of its scrolling text could not be set).
    "files_40_moved",
    "cores_40_moved",
    "cores_40_moved@rev4",
    // GB-327: the rest of the Settings screen, before it moves to the firmware: each kind of row,
    // the date being changed (24 h and 12 h), the list of choices (long, moved, anchored low, picked),
    // the power menu over them, a scrolled list, the dark theme, the rev4 size; the ways back.
    "settings_top",
    "settings_end",
    "settings_power",
    "settings@rev4",
    "settings_choice@rev4",
    "settings_choice_dark",
    "settings_b",
    "settings_b_dark",
    "settings_b@rev4",
    "settings_b_check",
    "settings_b_date",
    "settings_b_date_hour",
    "settings_b_date_up",
    "settings_b_date_ok",
    "settings_b_date_b",
    "settings_b_date_12h",
    "settings_b_date_12h_edit",
    "settings_b_date_dark",
    "settings_b_date@rev4",
    "settings_b_long",
    "settings_b_long_up",
    "settings_b_long_wrap",
    "settings_b_long_dark",
    "settings_b_long@rev4",
    "settings_b_pick",
    "settings_b_choice_b",
    "settings_b_low",
    "settings_b_low@rev4",
    "settings_b_empty",
    "settings_b_choice_power",
    "settings_b_power_back",
    // Rows 2 and 4 selected and nothing open: where the ways back above must end.
    "settings_b_2",
    "settings_b_4",
    // GB-328: the rest of the Tools, About and Error screens, before they move to the firmware.
    "tools_scan",
    "tools_scan_running",
    "tools_scan_running_power",
    "tools_scan_done",
    "tools_scan_covers",
    "tools_scan_done_new",
    "tools_scan_folders",
    "tools_folders",
    "tools_folders@rev4",
    "tools_folders_dark",
    "tools_scan_error",
    "tools_scan_nocard",
    "tools_scan@rev4",
    "tools_down",
    "tools_wrap",
    "tools_dark",
    "tools_power",
    "tools@rev4",
    "tools_usb",
    "tools_usb_nocard",
    "tools_usb_dark",
    "tools_usb@rev4",
    "tools_cart",
    "tools_cart@rev4",
    "tools_battery",
    "tools_battery_values",
    "tools_battery_dark",
    "tools_battery_values@rev4",
    "tools_battery_b",
    "about_down",
    "about_end",
    "about_up",
    "about_docked",
    "about_docked_end",
    "about_dark",
    "about@rev4",
    "about_docked@rev4",
    "error_short",
    "error_lines",
    "error_dark",
    "error@rev4",
    // GB-340: the rest of the game screen, before it moves to the firmware: the page of the wireless
    // link (its entries, the link switched on, the list of partners, the ways out), the waiting room
    // of a link game and "Loading..." with its bar.
    "game_link_page_1",
    "game_link_page_2",
    "game_link_page_end",
    "game_link_on",
    "game_link_toggle",
    "game_link_fast",
    "game_link_page_dark",
    "game_link_page@rev4",
    "game_link_partners",
    "game_link_partners_down",
    "game_link_partners_end",
    "game_link_partners_pick",
    "game_link_partners_b",
    "game_link_partners_again",
    "game_link_partners_dark",
    "game_link_partners@rev4",
    "game_link_back_a",
    "game_link_reopen",
    "game_link_home",
    "game_link_power",
    "game_link_power_back",
    "game_loading",
    "game_loading_10",
    "game_loading_33",
    "game_loading_50",
    "game_loading_77",
    "game_loading_100",
    "game_loading_home",
    "game_loading_menu",
    "game_loading_power",
    "game_loading_dark",
    "game_loading@rev4",
    "game_loading_50@rev4",
    "game_room_search",
    "game_room_found",
    "game_room_start",
    "game_room_wait",
    "game_room_save",
    "game_room_wide",
    "game_room_menu",
    "game_room_menu_back",
    "game_room_loading",
    "game_room_power",
    "game_room_dark",
    "game_room_search@rev4",
    "game_room_found@rev4",
    // GB-343: the rest of the main menu, before it moves to the firmware.
    "main_menu@rev4",
    "main_menu_cores",
    "main_menu_settings",
    "main_menu_tools",
    "main_menu_tools_up",
    "main_menu_settings_up",
    "main_menu_nocard",
    "main_menu_nocard_right",
    "main_menu_nocard_tools_up",
    "main_menu_nocard_dark",
    "main_menu_back_settings",
    "main_menu_back_tools",
    "main_menu_power_back",
    "main_menu_tools_dark",
    // GB-350: the Easy menu (a setting): Games and Consoles above Cartridge, Settings and Tools;
    // its buttons, without a card, the dark theme, the rev4 size, and back to the Classic one.
    "easy_menu",
    "easy_menu@rev4",
    "easy_menu_dark",
    "easy_menu_consoles",
    "easy_menu_cart",
    "easy_menu_settings",
    "easy_menu_tools",
    "easy_menu_nocard",
    "easy_menu_nocard_up",
    "easy_menu_power",
    "easy_menu_classic",
    // GB-349: the consoles of the Easy menu: the first one, its neighbors at both ends, the dark
    // and the Sky themes, the rev4 size, a picture from the card, a core without a picture of its
    // own, one and two consoles, many, none yet, the power menu, and the way back.
    "consoles",
    "consoles@rev4",
    "consoles_dark",
    "consoles_sky",
    "consoles_sky_dark",
    "consoles_right",
    "consoles_left",
    "consoles_round",
    "consoles_card",
    "consoles_other",
    "consoles_1",
    "consoles_2",
    "consoles_40",
    "consoles_empty",
    "consoles_power",
    "consoles_b",
    "consoles_classic",
    "consoles_games",
    "consoles_games@rev4",
    "consoles_games_dark",
    "consoles_games_down",
    "consoles_games_letter",
    "consoles_games_recent",
    "consoles_games_b",
    "consoles_games_none",
    "consoles_games_old",
    "consoles_games_fav",
    "consoles_games_search",
    "consoles+vol50",
    // GB-348: the Games screen: the list with the picture of the selected game, the games played
    // last above it, a card without pictures and one without an index.
    "games",
    "games@rev4",
    "games_dark",
    "games_sky",
    "games_sky_dark",
    "games_down",
    "games_nopicture",
    "games_page",
    "games_end",
    "games_letter",
    "games_letter_back",
    "games_recent",
    "games_recent_down",
    "games_recent_r",
    "games_3",
    "games_nothumbs",
    "games_none",
    "games_start",
    "games_power",
    "games_b",
    // GB-391: the letter over the list after L/R and while a held button goes fast; GB-392: X
    // marks a favorite, Y lists the favorites.
    "games_letter_wait",
    "games_held",
    "games_held_page",
    "games_fav",
    "games_fav_recent",
    "games_fav_view",
    "games_fav_view@rev4",
    "games_fav_view_dark",
    "games_fav_remove",
    "games_fav_none",
    "games_fav_back",
    // GB-395: Select: the search, with the keys that lead to a game.
    "games_search",
    "games_search@rev4",
    "games_search_dark",
    "games_search_mar",
    "games_search_mar_dark",
    "games_search_results",
    "games_search_fav",
    "games_search_right",
    "games_search_results_close",
    "games_search_last",
    "games_search_left",
    "games_search_results_dark",
    "games_search_results@rev4",
    "games_search_del",
    "games_search_space",
    "games_search_close",
    // GB-435: Y: the lists as covers, tags and tiles; what a list says of itself; one of them open;
    // X: which list; a new one, its name, the changes to one; Select: a list by its name.
    "lists",
    "lists@rev4",
    "lists_dark",
    "lists_sky",
    "lists_own",
    "lists_genre",
    "lists_folder",
    "lists_new",
    "lists_empty",
    "lists_tags",
    "lists_tags@rev4",
    "lists_tiles",
    "lists_tiles@rev4",
    "lists_console",
    "lists_nogenres",
    "lists_loading",
    "lists_open",
    "lists_open@rev4",
    "lists_open_gone",
    "lists_open_none",
    "lists_open_search",
    "lists_find",
    "lists_find_ra",
    "lists_found",
    "lists_add",
    "lists_add@rev4",
    "lists_add_in",
    "lists_add_tiles",
    "lists_ideas",
    "lists_type",
    "lists_type_name",
    "lists_made",
    "lists_change",
    "lists_change_delete",
    "lists_sure",
    "lists_sure_dark",
    "lists_deleted",
    "lists_keep",
    "games+vol50",
    "games+note",
    // GB-436: a wallpaper behind the menus: a calm picture and a busy one. A game is without.
    // GB-437: the themes with a style of their own, and older ones with their panels.
    "easy_menu+hill+GameBub",
    "easy_menu+hill+DMG-night",
    "easy_menu+hill+GBC",
    "easy_menu+hill+GBA-night",
    "easy_menu+hill+NES",
    "consoles+hill+GameBub-night",
    "consoles+hill+GBC-night",
    "consoles+hill+GBA",
    "consoles+hill+NES-night",
    "consoles+hill+Sky",
    "games+hill+GameBub",
    "games+hill+DMG-night",
    "games+hill+GBC",
    "games+hill+GBA-night",
    "games+hill+NES",
    "games+hill+Sky-night",
    "games_held+hill+GameBub-night",
    "games_held+hill+DMG",
    "games_held+hill+GBC-night",
    "games_held+hill+GBA",
    "games_held+hill+NES-night",
    "games_held+hill+Sky",
    "games_search+hill+GameBub",
    "games_search+hill+DMG-night",
    "games_search+hill+GBC",
    "games_search+hill+GBA-night",
    "games_search+hill+NES",
    "lists+hill+GameBub-night",
    "lists+hill+DMG",
    "lists+hill+GBC-night",
    "lists+hill+GBA",
    "lists+hill+NES-night",
    "lists+hill+Sky",
    "lists_tiles+hill+GameBub",
    "lists_tiles+hill+DMG-night",
    "lists_tiles+hill+GBC",
    "lists_tiles+hill+GBA-night",
    "lists_tiles+hill+NES",
    "settings+hill+GameBub-night",
    "settings+hill+DMG",
    "settings+hill+GBC-night",
    "settings+hill+GBA",
    "settings+hill+NES-night",
    "settings+hill+Sky",
    "settings_choice+hill+GameBub",
    "settings_choice+hill+DMG-night",
    "settings_choice+hill+GBC",
    "settings_choice+hill+GBA-night",
    "settings_choice+hill+NES",
    "settings_b_date_hour+hill+GameBub-night",
    "settings_b_date_hour+hill+DMG",
    "settings_b_date_hour+hill+GBC-night",
    "settings_b_date_hour+hill+GBA",
    "settings_b_date_hour+hill+NES-night",
    "settings_b_date_hour+hill+Sky",
    "tools+hill+GameBub",
    "tools+hill+DMG-night",
    "tools+hill+GBC",
    "tools+hill+GBA-night",
    "tools+hill+NES",
    "tools+hill+Sky-night",
    "about+hill+GameBub-night",
    "about+hill+DMG",
    "about+hill+GBC-night",
    "about+hill+GBA",
    "about+hill+NES-night",
    "about+hill+Sky",
    "cores_40+hill+GameBub",
    "cores_40+hill+DMG-night",
    "cores_40+hill+GBC",
    "cores_40+hill+GBA-night",
    "cores_40+hill+NES",
    "cores_40+hill+Sky-night",
    "files_ask+hill+GameBub-night",
    "files_ask+hill+DMG",
    "files_ask+hill+GBC-night",
    "files_ask+hill+GBA",
    "files_ask+hill+NES-night",
    "files_ask+hill+Sky",
    "easy_menu+GameBub",
    "easy_menu+DMG-night",
    "easy_menu+GBC",
    "easy_menu+GBA-night",
    "easy_menu+NES",
    "easy_menu+Sky-night",
    "main_menu+GameBub-night",
    "main_menu+DMG",
    "main_menu+GBC-night",
    "main_menu+GBA",
    "main_menu+NES-night",
    "main_menu+Sky",
    "consoles+GameBub",
    "consoles+DMG-night",
    "consoles+GBC",
    "consoles+GBA-night",
    "consoles+NES",
    "consoles+Sky-night",
    "games+GameBub-night",
    "games+DMG",
    "games+GBC-night",
    "games+GBA",
    "games+NES-night",
    "games+Sky",
    "easy_menu+hill+GameBub-night",
    "easy_menu+GameBub-night",
    "easy_menu+hill+GameBub@rev4",
    "consoles+hill+GameBub-night@rev4",
    "games+hill+GameBub@rev4",
    "settings+hill+GameBub-night@rev4",
    "easy_menu+GameBub@rev4",
    "main_menu+hill+GameBub+power",
    "games+hill+GameBub-night+note",
    "easy_menu+DMG",
    "easy_menu+hill+DMG-night@rev4",
    "consoles+hill+DMG@rev4",
    "games+hill+DMG-night@rev4",
    "settings+hill+DMG@rev4",
    "easy_menu+DMG-night@rev4",
    "main_menu+hill+DMG-night+power",
    "games+hill+DMG+note",
    "easy_menu+hill+GBC-night",
    "easy_menu+GBC-night",
    "easy_menu+hill+GBC@rev4",
    "consoles+hill+GBC-night@rev4",
    "games+hill+GBC@rev4",
    "settings+hill+GBC-night@rev4",
    "easy_menu+GBC@rev4",
    "main_menu+hill+GBC+power",
    "games+hill+GBC-night+note",
    "easy_menu+hill+GBA",
    "easy_menu+GBA",
    "easy_menu+hill+GBA-night@rev4",
    "consoles+hill+GBA@rev4",
    "games+hill+GBA-night@rev4",
    "settings+hill+GBA@rev4",
    "easy_menu+GBA-night@rev4",
    "main_menu+hill+GBA-night+power",
    "games+hill+GBA+note",
    "easy_menu+hill+NES-night",
    "easy_menu+NES-night",
    "easy_menu+hill+NES@rev4",
    "consoles+hill+NES-night@rev4",
    "games+hill+NES@rev4",
    "settings+hill+NES-night@rev4",
    "easy_menu+NES@rev4",
    "main_menu+hill+NES+power",
    "games+hill+NES-night+note",
    "easy_menu+hill+Sky",
    "easy_menu+Sky",
    "easy_menu+hill+Sky-night@rev4",
    "consoles+hill+Sky@rev4",
    "games+hill+Sky-night@rev4",
    "settings+hill+Sky@rev4",
    "easy_menu+Sky-night@rev4",
    "main_menu+hill+Sky-night+power",
    "games+hill+Sky+note",
    "main_menu+logobar",
    "main_menu+logobar+chg",
    "main_menu+logobar+note",
    "easy_menu+hill+Royal+logocenter",
    "easy_menu+Glass+logobar",
    "easy_menu+hill+Picnic-night+logocenter@rev4",
    "main_menu+hill",
    "main_menu_dark+hill",
    "easy_menu+logobar@rev4",
    "easy_menu+hill+Sky+low",
    "easy_menu+hill+Royal",
    "easy_menu+hill+Glass-night",
    "easy_menu+hill+Picnic",
    "consoles+hill+Royal-night",
    "consoles+hill+Glass",
    "consoles+hill+Picnic-night",
    "games+hill+Royal",
    "games+hill+Glass-night",
    "games+hill+Picnic",
    "games_held+hill+Royal-night",
    "games_held+hill+Glass",
    "games_held+hill+Picnic-night",
    "games_search+hill+Royal",
    "games_search+hill+Glass-night",
    "games_search+hill+Picnic",
    "lists+hill+Royal-night",
    "lists+hill+Glass",
    "lists+hill+Picnic-night",
    "lists_tiles+hill+Royal",
    "lists_tiles+hill+Glass-night",
    "lists_tiles+hill+Picnic",
    "settings+hill+Royal-night",
    "settings+hill+Glass",
    "settings+hill+Picnic-night",
    "settings_choice+hill+Royal",
    "settings_choice+hill+Glass-night",
    "settings_choice+hill+Picnic",
    "settings_b_date_hour+hill+Royal-night",
    "settings_b_date_hour+hill+Glass",
    "settings_b_date_hour+hill+Picnic-night",
    "tools+hill+Royal",
    "tools+hill+Glass-night",
    "tools+hill+Picnic",
    "about+hill+Royal-night",
    "about+hill+Glass",
    "about+hill+Picnic-night",
    "cores_40+hill+Royal",
    "cores_40+hill+Glass-night",
    "cores_40+hill+Picnic",
    "files_ask+hill+Royal-night",
    "files_ask+hill+Glass",
    "files_ask+hill+Picnic-night",
    "main_menu+hill+Royal+power",
    "main_menu+hill+Glass-night+power",
    "main_menu+hill+Picnic+power",
    "games+hill+Royal-night+note",
    "games+hill+Glass+note",
    "games+hill+Picnic-night+note",
    "consoles+Royal-night",
    "consoles+Glass",
    "consoles+Picnic",
    "games+Royal-night",
    "games+Glass",
    "games+Picnic",
    "main_menu+Royal-night",
    "main_menu+Glass",
    "main_menu+Picnic",
    "easy_menu+hill+Royal@rev4",
    "easy_menu+hill+Glass-night@rev4",
    "easy_menu+hill+Picnic@rev4",
    "consoles+hill+Royal@rev4",
    "consoles+hill+Glass-night@rev4",
    "consoles+hill+Picnic@rev4",
    "games+hill+Royal@rev4",
    "games+hill+Glass-night@rev4",
    "games+hill+Picnic@rev4",
    "lists+hill+Royal@rev4",
    "lists+hill+Glass-night@rev4",
    "lists+hill+Picnic@rev4",
    "settings+hill+Royal@rev4",
    "settings+hill+Glass-night@rev4",
    "settings+hill+Picnic@rev4",
    "tools+hill+Royal@rev4",
    "tools+hill+Glass-night@rev4",
    "tools+hill+Picnic@rev4",
    "easy_menu+hill+DMG",
    "easy_menu+hill+Sky-night",
    "consoles+hill+DMG",
    "consoles+hill+Sky-night",
    "games_search+hill+DMG",
    "games_search+hill+Sky-night",
    "settings_choice+hill+DMG",
    "settings_choice+hill+Sky-night",
    "lists_tiles+hill+DMG",
    "lists_tiles+hill+Sky-night",
    "easy_menu+wall",
    "easy_menu+wall@rev4",
    "main_menu+wall",
    "main_menu_dark+wall",
    "main_menu+wall+power",
    "games+wall",
    "games+wall@rev4",
    "games+busy",
    "games_dark+busy",
    "games+wall+note",
    "games_held+wall",
    "games_search+wall",
    "lists+wall",
    "lists_dark+busy",
    "lists_deleted+wall",
    "lists_tiles+busy",
    "consoles+wall",
    "consoles+wall@rev4",
    "consoles_dark+busy",
    "cores_40+wall",
    "settings+wall",
    "settings_choice+busy",
    "about+wall",
    "tools+wall",
    "game_menu+wall",
    // GB-344: the Setup screen, before it moves to the firmware. Its first page (transparent, over
    // the logo of the FPGA), the six pages of the controls with what blinks on them shown and
    // hidden, the legal page scrolled, the last page, and the ways back and out.
    "setup@rev4",
    "setup_dark",
    "setup_power",
    "setup_c0",
    "setup_c1",
    "setup_c2",
    "setup_c3",
    "setup_c4",
    "setup_c5",
    "setup_c0_t3",
    "setup_c2_t4",
    "setup_c3_t8",
    "setup_c4_t4",
    "setup_c4_t5",
    "setup_c4_t9",
    "setup_c5_t3",
    "setup_c5_t6",
    "setup_c0_t10",
    "setup_c0_dark",
    "setup_c1_dark",
    "setup_c2_dark",
    "setup_c3_dark",
    "setup_c5_t6_dark",
    "setup_c0@rev4",
    "setup_c1@rev4",
    "setup_c2@rev4",
    "setup_c3@rev4",
    "setup_c4@rev4",
    "setup_c5@rev4",
    "setup_c4_t5@rev4",
    "setup_c0_t3@rev4",
    "setup_c0_power",
    "setup_c1_b",
    "setup_c0_b",
    "setup_c0_home",
    "setup_legal",
    "setup_legal_a",
    "setup_legal_down",
    "setup_legal_down5",
    "setup_legal_end",
    "setup_legal_end_up",
    "setup_legal_past_end",
    "setup_legal_up",
    "setup_legal_dark",
    "setup_legal_end_dark",
    "setup_legal@rev4",
    "setup_legal_end@rev4",
    "setup_legal_b",
    "setup_legal_power",
    "setup_docs",
    "setup_docs_a",
    "setup_docs_b",
    "setup_docs_dark",
    "setup_docs@rev4",
    "setup_done",
    // GB-341: what lies over every screen, before it moves to the firmware: the volume and the
    // brightness bars at every level, the notification, and what the status bar shows
    // ("<a scene>+<what>": `over` puts it on).
    "main_menu+vol0",
    "main_menu+vol5",
    "main_menu+vol10",
    "main_menu+vol15",
    "main_menu+vol20",
    "main_menu+vol25",
    "main_menu+vol30",
    "main_menu+vol35",
    "main_menu+vol40",
    "main_menu+vol45",
    "main_menu+vol50",
    "main_menu+vol55",
    "main_menu+vol60",
    "main_menu+vol65",
    "main_menu+vol70",
    "main_menu+vol75",
    "main_menu+vol80",
    "main_menu+vol85",
    "main_menu+vol90",
    "main_menu+vol95",
    "main_menu+vol100",
    "main_menu+vol0@rev4",
    "main_menu+vol5@rev4",
    "main_menu+vol10@rev4",
    "main_menu+vol15@rev4",
    "main_menu+vol20@rev4",
    "main_menu+vol25@rev4",
    "main_menu+vol30@rev4",
    "main_menu+vol35@rev4",
    "main_menu+vol40@rev4",
    "main_menu+vol45@rev4",
    "main_menu+vol50@rev4",
    "main_menu+vol55@rev4",
    "main_menu+vol60@rev4",
    "main_menu+vol65@rev4",
    "main_menu+vol70@rev4",
    "main_menu+vol75@rev4",
    "main_menu+vol80@rev4",
    "main_menu+vol85@rev4",
    "main_menu+vol90@rev4",
    "main_menu+vol95@rev4",
    "main_menu+vol100@rev4",
    "main_menu+bri0",
    "main_menu+bri30",
    "main_menu+bri65",
    "main_menu+bri100",
    "main_menu+bri0@rev4",
    "main_menu+bri65@rev4",
    "cores_40+vol50",
    "game_menu+vol50",
    "game_closed+vol50",
    "game_closed+bri30",
    "game_link_page+vol50",
    "game_loading_50+vol50",
    "setup+vol50",
    "setup_c0+vol50",
    "main_menu_dark+vol50",
    "main_menu_dark+vol5",
    "main_menu_dark+bri100",
    "main_menu+vol50+power",
    "game_cheats+vol50",
    "game_closed+vol50@rev4",
    "main_menu+note",
    "main_menu+notelong",
    "main_menu_dark+note",
    "cores_40+note",
    "game_menu+note",
    "game_closed+note",
    "game_closed+notelong",
    "game_loading_50+note",
    "game_cheats+note",
    "setup+note",
    "setup_legal+note",
    "main_menu+note+vol50",
    "main_menu+note+power",
    "game_closed+note+power",
    "main_menu+note@rev4",
    "game_menu+note@rev4",
    "game_closed+notelong@rev4",
    "main_menu+chg",
    "main_menu+low",
    "main_menu+full",
    "main_menu_dark+chg",
    "cores_40+chg",
    "game_menu+chg",
    "game_menu+low",
    "main_menu+chg@rev4",
    "main_menu+low@rev4",
    "settings+low",
    "tools+chg",
    "about+chg",
    "main_menu+chg+power",
    // GB-342: the power menu with each of its rows chosen, closed again with A and opened twice,
    // other buttons pressed under it, over every screen, in a game, dark, at the rev4 size.
    "main_menu+pup",
    "main_menu+pup2",
    "main_menu+pud",
    "main_menu+pa",
    "main_menu+pdown",
    "main_menu+ppower",
    "main_menu+pkeys",
    "main_menu_dark+power",
    "main_menu_dark+pup2",
    "main_menu+power@rev4",
    "main_menu+pup@rev4",
    "game_closed+power@rev4",
    "game_menu+pup@rev4",
    "game_closed+pup",
    "game_closed+pup2",
    "game_closed+pa",
    "game_closed+pkeys",
    "game_menu+power",
    "game_menu+pup2",
    "game_menu+pa",
    "game_link_page+pup",
    "cores_40+pup",
    "settings+pup2",
    "tools+pup",
    "about+power",
    "about+pup",
    "error+power",
    "error+pup2",
    "setup+pup",
    "setup_c3+pup2",
    "cores_40_dark+power",
    "settings_dark+pup",
    "tools_dark+power",
    "main_menu+vol50+pup",
    "main_menu+note+pup2",
    "settings+pup@rev4",
    "cores_40+ppower",
    "game_closed+ppower",
];

/// The picture of a frame; with `outline`, lines go through the firmware's outline pass.
struct Frame {
    pixels: Vec<Argb1555>,
    line: Vec<Argb1555>,
    outline: Option<Outline>,
    /// false: the outline pass is not used for this frame, even if a pooled frame carries its buffer
    outlined: bool,
}

/// Where the firmware's renderer sends its lines here: into the picture.
struct Picture<'a> {
    pixels: &'a mut [Argb1555],
    width: usize,
}

impl frame::Sink for Picture<'_> {
    fn write(&mut self, y: usize, x: usize, px: &[Argb1555]) {
        LINES.fetch_add(1, Ordering::Relaxed);
        SENT.fetch_add(px.len(), Ordering::Relaxed);
        self.pixels[y * self.width + x..y * self.width + x + px.len()].copy_from_slice(px);
    }
}

/// As the firmware's `carry_out`, with the scene's test data in place of the worker.
fn carry_out(actions: game_screen::Actions) {
    use game_screen::Action;
    for action in actions.iter() {
        match action {
            Action::StatusBar(shown) => chrome::with(|c| c.set_status(shown)),
            Action::SettingsLoad => settings_panel::with(|p| p.set_items(SETTINGS.with(|s| s.take()))),
            Action::CheatsLoad => {
                let (cells, details) = CHEATS.with(|c| c.take());
                cheats_page::with(|p| p.set(cells, details));
            }
            // The link's page: test data in place of the radio.
            Action::LinkToggle => {
                let on = !LINK.with(|l| l.borrow().active);
                LINK.with(|l| {
                    let mut link = l.borrow_mut();
                    link.active = on;
                    link.status = if on { "Searching..." } else { "Off" }.into();
                    link.detail = if on { "Channel: 1" } else { "" }.into();
                });
                game_pages::with(|p| p.set_link(LINK.with(|l| l.borrow().clone())));
            }
            Action::LinkFastGb => {
                LINK.with(|l| {
                    let mut link = l.borrow_mut();
                    link.fast_gb = !link.fast_gb;
                });
                game_pages::with(|p| p.set_link(LINK.with(|l| l.borrow().clone())));
            }
            Action::LinkPartnersLoad => {
                game_pages::with(|p| p.open_partners(PARTNERS.iter().map(|s| s.to_string()).collect()))
            }
            _ => {}
        }
    }
}

thread_local! {
    static POOL: std::cell::RefCell<Option<(Vec<Argb1555>, Vec<Argb1555>, Option<Outline>)>> =
        const { std::cell::RefCell::new(None) };
}
/// Pieces of lines the renderer has sent (to see how much of a frame was drawn).
static LINES: AtomicUsize = AtomicUsize::new(0);
/// Pixels the renderer has sent: what a frame costs on the console.
static SENT: AtomicUsize = AtomicUsize::new(0);
static POOLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Drop for Frame {
    fn drop(&mut self) {
        if POOLED.load(Ordering::Relaxed) {
            let (W, H) = size();
            let outline = self.outline.take().or_else(|| {
                let mut o = Outline::new(W, H);
                assert!(o.ensure());
                Some(o)
            });
            let parts = (std::mem::take(&mut self.pixels), std::mem::take(&mut self.line), outline);
            POOL.with(|p| *p.borrow_mut() = Some(parts));
        }
    }
}

impl Frame {
    fn new(outlined: bool) -> Self {
        let (W, H) = size();
        // The allocation report reuses the harness's own picture buffers (the console has none: it sends each
        // line to the FPGA), so that only what the UI itself allocates is counted.
        if let Some((mut pixels, line, outline)) = POOL.with(|p| p.borrow_mut().take()) {
            pixels.fill(Argb1555::default());
            return Frame { pixels, line, outline, outlined };
        }
        Frame {
            pixels: vec![Argb1555::default(); W * H],
            line: vec![Argb1555::default(); W],
            outlined,
            outline: outlined.then(|| {
                let mut o = Outline::new(W, H);
                assert!(o.ensure());
                o
            }),
        }
    }

    /// Draw a frame with the firmware's renderer: what has changed, or all of it.
    fn draw(&mut self, all: bool) {
        let (w, h) = size();
        frame::Renderer {
            screen: Rect::new(0, 0, w as i32, h as i32),
            line: &mut self.line,
            outline: self.outline.as_mut().filter(|_| self.outlined),
            sink: Picture { pixels: &mut self.pixels, width: w },
        }
        .draw(all);
    }

    fn hash(&self) -> u64 {
        // FNV-1a over the 16-bit pixels
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for p in &self.pixels {
            for b in p.as_u16().to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        h
    }

    /// PNG (RGBA, stored deflate blocks: no compression library needed); alpha 0 where the overlay
    /// is transparent.
    fn write_png(&self, path: &Path) -> std::io::Result<()> {
        let (W, H) = size();
        let mut raw = Vec::with_capacity(H * (1 + W * 4));
        for y in 0..H {
            raw.push(0);
            for p in &self.pixels[y * W..(y + 1) * W] {
                let a = if p.as_u16() & 0x8000 != 0 { 255 } else { 0 };
                raw.extend_from_slice(&[p.red(), p.green(), p.blue(), a]);
            }
        }
        let mut z = vec![0x78, 0x01];
        let mut chunks = raw.chunks(65535).peekable();
        while let Some(c) = chunks.next() {
            z.push(chunks.peek().is_none() as u8);
            z.extend_from_slice(&(c.len() as u16).to_le_bytes());
            z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
            z.extend_from_slice(c);
        }
        let (mut s1, mut s2) = (1u32, 0u32);
        for b in &raw {
            s1 = (s1 + *b as u32) % 65521;
            s2 = (s2 + s1) % 65521;
        }
        z.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());

        fn crc(data: &[u8]) -> u32 {
            let mut c = 0xffff_ffffu32;
            for b in data {
                c ^= *b as u32;
                for _ in 0..8 {
                    c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
                }
            }
            !c
        }
        fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let start = out.len();
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            let c = crc(&out[start..]);
            out.extend_from_slice(&c.to_be_bytes());
        }
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&(W as u32).to_be_bytes());
        ihdr.extend_from_slice(&(H as u32).to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &z);
        chunk(&mut out, b"IEND", &[]);
        fs::File::create(path)?.write_all(&out)
    }
}

/// What `fixture/consoles` has for the core `id`, read into the place that came with the request.
fn card_picture(id: &str, wanted: &mut cores_screen::WantedPicture) -> Option<(usize, usize)> {
    let last = id.rsplit('.').next().unwrap_or("");
    let name = if last == "Dreamcast" { "DC" } else { last };
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixture/consoles/");
    std::fs::File::open(format!("{path}{name}.rbi")).ok()
        .and_then(|file| games_index::read_picture(file, 192, 128).ok())
        // A rev4 card has pictures of twice the size: each pixel of the fixture four times.
        .map(|(w, h, px)| if size().0 == 240 { (w, h, px) } else {
            (w * 2, h * 2, (0..w * h * 4).map(|i| px[i / (w * 2) / 2 * w + i % (w * 2) / 2]).collect())
        })
        // As the firmware reads it: through the file's bytes, into the place it was given.
        .and_then(|(w, h, px)| {
            let mut file = b"RBI1".to_vec();
            file.extend([w as u16, h as u16].iter().chain(&px).flat_map(|v| v.to_le_bytes()));
            games_index::read_picture_into(&file[..], 192, 128, wanted.zoom, &mut wanted.px).ok()
        })
}

struct Harness;

thread_local! {
    static ROUTER: std::cell::RefCell<route::Router> = const { std::cell::RefCell::new(route::Router::new()) };
}

/// GB-359: the console's side of `route.rs` with the scenes' test data in place of the worker,
/// the settings and the card. What a screen asks of those is not carried out here.
struct Stub;

impl route::Host for Stub {
    fn level(&mut self, brightness: bool, up: bool) {
        let which = if brightness { chrome::Level::Brightness } else { chrome::Level::Volume };
        chrome::with(|c| {
            c.set_level(which, if up { 55 } else { 45 });
            c.show_level(Some(which));
        });
    }
    fn power_menu_changed(&mut self, open: bool) {
        power_menu_changed(open);
    }
    fn game(&mut self, actions: game_screen::Actions) {
        carry_out(actions);
    }
    fn power(&mut self, action: Option<power_menu::Action>) {
        // Nothing is switched off or restarted here.
        if action == Some(power_menu::Action::Closed) {
            power_menu_changed(false);
        }
    }
    fn info(&mut self, action: Option<info_screen::Action>) {
        carry_out_info(action);
    }
    fn setup(&mut self, action: Option<setup_screen::Action>) {
        if action.is_some() {
            set_screen(ScreenId::MainMenu);
        }
    }
    fn main_menu(&mut self, action: Option<main_menu_screen::Action>) {
        // No cartridge is run here.
        use main_menu_screen::Action;
        match action {
            Some(Action::Games) => {
                games_screen::with(|s| s.set_console(None));
                set_screen(ScreenId::Games)
            }
            Some(Action::Cores) => set_screen(ScreenId::Cores),
            Some(Action::Settings) => set_screen(ScreenId::Settings),
            Some(Action::Tools) => set_screen(ScreenId::Tools),
            Some(Action::RunCartridge | Action::Power) | None => {}
        }
    }
    fn tools(&mut self, action: Option<tools_screen::Action>) {
        if action == Some(tools_screen::Action::MainMenu) {
            set_screen(ScreenId::MainMenu);
        }
    }
    fn settings(&mut self, action: Option<settings_screen::Action>) {
        carry_out_settings(action);
    }
    fn games(&mut self, action: Option<games_screen::Action>) {
        // No game is started here.
        match action {
            Some(games_screen::Action::MainMenu) => set_screen(ScreenId::MainMenu),
            Some(games_screen::Action::Consoles) => set_screen(ScreenId::Cores),
            Some(games_screen::Action::View) => chrome::with(|c| c.set_title(&games_screen::with(|s| s.title()))),
            _ => {}
        }
    }
    fn games_fill(&mut self) {
        games_fill();
    }
    fn cores(&mut self, action: Option<cores_screen::Action>) {
        carry_out_cores(action);
    }
    fn cores_picture(&mut self) {}
    fn games_open(&mut self) {
        games_open();
    }
    fn games_close(&mut self) {}
    fn entered(&mut self, _what: &'static str) {}
    fn set_screen(&mut self, screen: ScreenId) {
        set_screen(screen);
    }
}

impl Harness {
    fn new() -> Self {
        shell::with(|s| {
            s.firmware_version = "host".into();
            s.hardware_version = "rev2".into();
            s.hardware_serial = "0000".into();
        });
        chrome::with(|c| {
            c.set_clock("12:34");
            c.set_battery(80, false);
            c.set_level(chrome::Level::Volume, 50);
            c.set_level(chrome::Level::Brightness, 50);
        });
        Harness
    }

    /// The firmware's `sync_screens`: its screens learn which of them is shown, if any.
    /// GB-434: the pictures of the consoles are on the card. Here the card is `fixture/consoles`,
    /// one picture per console by the last part of the core's id; another core has none.
    fn card_pictures(&self) {
        while let Some((mut wanted, id)) = cores_screen::with(|c| {
            let wanted = c.wanted_picture()?;
            let id = c.core(wanted.index).map(|core| core.id.clone()).unwrap_or_default();
            Some((wanted, id))
        }) {
            let size = card_picture(&id, &mut wanted);
            wanted.answer(size);
            cores_screen::with(|c| c.take_answer(false));
        }
    }

    fn sync(&self) -> bool {
        let (w, h) = size();
        // The console's drawing is the rev2 one at the rev2 size.
        let changed = route::sync(&mut Stub, Rect::new(0, 0, w as i32, h as i32), w == 240);
        // The firmware looks for the pictures in its main loop, after a screen became active.
        self.card_pictures();
        changed
    }

    /// One button by its name, pressed and released, through the firmware's own `route.rs`
    /// (GB-359): Home acts on its release, Power toggles the power menu.
    fn key(&self, text: &str) {
        use game_screen::Key as K;
        // GB-391: "wait": the clock of the Games screen, past the time its letter is shown.
        if text == "wait" {
            games_screen::with(|s| s.tick(1000));
            return;
        }
        // GB-395: "type MAR": the keys of the search, as a hand would go to each and press A.
        if let Some(word) = text.strip_prefix("type ") {
            for c in word.bytes() {
                let target = games_index::SEARCH_KEYS.iter().position(|&k| k == c).unwrap();
                let place = |key: usize| if key == 36 { (6, 1) } else { (key / 6, key % 6) };
                for _ in 0..40 {
                    let _ = self.render(false);
                    let at = games_screen::with(|s| s.search_at()).expect("the search has the buttons");
                    if at == target {
                        break;
                    }
                    let ((row, column), (to_row, to_column)) = (place(at), place(target));
                    self.key(if to_row < row { "up" } else if to_row > row { "down" } else if to_column < column { "left" } else { "right" });
                }
                assert_eq!(games_screen::with(|s| s.search_at()), Some(target), "key {} of {word}", c as char);
                self.key("a");
            }
            return;
        }
        // "down~": the button is held: one repeat of its press, no release.
        let (text, held) = match text.strip_suffix('~') {
            Some(text) => (text, true),
            None => (text, false),
        };
        let pad = match text {
            "a" => Pad::Key(K::A),
            "b" => Pad::Key(K::B),
            "x" => Pad::Key(K::X),
            "y" => Pad::Key(K::Y),
            "l" => Pad::Key(K::L),
            "r" => Pad::Key(K::R),
            "Home" => Pad::Key(K::Home),
            "up" => Pad::Key(K::Up),
            "down" => Pad::Key(K::Down),
            "left" => Pad::Key(K::Left),
            "right" => Pad::Key(K::Right),
            "Start" => Pad::Start,
            "Select" => Pad::Select,
            "Power" => Pad::Power,
            "vol+" => Pad::VolUp,
            "vol-" => Pad::VolDown,
            _ => Pad::Other,
        };
        let (w, h) = size();
        if held {
            ROUTER.with(|r| r.borrow_mut().button(&mut Stub, pad, true, true, Rect::new(0, 0, w as i32, h as i32), w == 240));
            return;
        }
        for pressed in [true, false] {
            ROUTER.with(|r| r.borrow_mut().button(&mut Stub, pad, pressed, false, Rect::new(0, 0, w as i32, h as i32), w == 240));
        }
    }

    /// As the firmware's `EnterGame` message.
    fn enter_game(&self, cheats: bool, wireless: bool) {
        let (w, h) = size();
        // As on the console, a game is entered from the list of cores, after the main menu (GB-357:
        // the hidden menu then differs from the game in transparency, which must draw nothing).
        set_screen(ScreenId::MainMenu);
        self.sync();
        set_screen(ScreenId::Cores);
        self.sync();
        game_screen::with(|g| g.leave());
        let _ = game_screen::with(|g| g.set_cheats(cheats));
        route::enter_game(&mut Stub, wireless, false, Rect::new(0, 0, w as i32, h as i32));
        // As the firmware when the link's page opens: what it says is read from the radio.
        game_pages::with(|p| p.set_link(LINK.with(|l| l.borrow().clone())));
        game_pages::with(|p| p.set_room(None));
    }

    fn keys(&self, list: &[&str]) {
        for k in list {
            // Conditional elements are created when the screen is laid out, and take the focus in
            // their `init`: render first (as the console's loop does between events), or the key is lost.
            let _ = self.render(false);
            self.press(k);
        }
    }

    /// One button by its name, without a frame before it.
    fn press(&self, k: &str) {
        self.key(k);
    }

    /// Full redraw into a new frame. `outlined` = the in-game overlay path of the firmware.
    fn render(&self, outlined: bool) -> Frame {
        let (w, h) = size();
        let mut frame = Frame::new(outlined);
        self.sync();
        frame::collect(Rect::new(0, 0, w as i32, h as i32));
        frame.draw(true);
        frame
    }

    /// As a frame of the console after the first: only what changed is drawn, over the picture of
    /// `frame`.
    fn render_changes(&self, frame: &mut Frame) {
        let (w, h) = size();
        self.sync();
        if frame::collect(Rect::new(0, 0, w as i32, h as i32)) {
            frame.draw(false);
        }
    }

    /// The whole picture as it is shown now, drawn line by line without the renderer: nothing
    /// the next frame has to draw is taken away.
    fn render_whole(&self) -> Frame {
        let (w, h) = size();
        let mut frame = Frame::new(false);
        let colors = frame::colors();
        for y in 0..h {
            frame::paint_line(y as i32, 0, &mut frame.pixels[y * w..(y + 1) * w], &colors);
        }
        frame
    }

    /// Walk over both ends of whatever list is on screen, page, and leave again: whatever panics
    /// on a selection or on scrolling does so here.
    fn stress(&self, outlined: bool) {
        let mut seq: Vec<&str> = vec!["up", "up"];
        seq.extend(std::iter::repeat("down").take(45));
        seq.extend(["l", "r", "r", "left", "right"]);
        seq.extend(std::iter::repeat("up").take(45));
        for (i, k) in seq.iter().enumerate() {
            self.keys(&[k]);
            if i % 8 == 0 {
                let _ = self.render(outlined);
            }
        }
        let _ = self.render(outlined);
    }

    /// The firmware's Sky theme (`THEMES` in `ui/state/mod.rs`), light or dark.
    fn sky(&self, dark: bool) {
        let c = |v: u32| [(v >> 16) as u8, (v >> 8) as u8, v as u8];
        let v: [u32; 8] = if dark {
            [0x1F7EC4, 0x3A95D6, 0x1A6CA8, 0xFFFFFF, 0xC4E2F8, 0xFFFFFF, 0x8CC4EC, 0x0F4E80]
        } else {
            [0xCFE8F8, 0xFFFFFF, 0xA8D2F0, 0x0A2A47, 0x3C6F99, 0x1F7EC4, 0x7FB2DA, 0xF2CF2E]
        };
        shell::with(|s| {
            let t = &mut s.theme;
            t.bg = c(v[0]);
            t.surface = c(v[1]);
            t.surface_alt = c(v[2]);
            t.text = c(v[3]);
            t.text_dim = c(v[4]);
            t.text_secondary = c(v[4]);
            t.border = c(v[5]);
            t.border_dim = c(v[6]);
            t.highlight = c(v[7]);
            t.status_bg = c(if dark { 0x0F4E80 } else { 0x1F7EC4 });
            t.icon = c(v[3]);
            let [r, g, b] = c(v[3]);
            t.fg = [r, g, b, 0xFF];
            t.status_fg = ui::shell::Theme::FG_DARK;
        });
    }

    fn dark(&self) {
        let c = |v: u32| [(v >> 16) as u8, (v >> 8) as u8, v as u8];
        shell::with(|s| {
            let t = &mut s.theme;
            t.bg = c(0x101014);
            t.surface = c(0x202028);
            t.surface_alt = c(0x181820);
            t.text = c(0xf0f0f0);
            t.text_dim = c(0x909090);
            t.text_secondary = c(0xb0b0b0);
            t.border = c(0xf0f0f0);
            t.border_dim = c(0x808080);
            t.highlight = c(0x404858);
            t.status_bg = c(0x202028);
            t.icon = c(0xe0e0e0);
            t.fg = ui::shell::Theme::FG_DARK;
            t.status_fg = ui::shell::Theme::FG_DARK;
        });
    }
}

/// As the firmware's `set_screen`.
fn set_screen(screen: ScreenId) {
    shell::with(|s| s.set_screen(screen));
    chrome::with(|c| {
        c.enter(match screen {
            ScreenId::Setup => chrome::Screen::Setup,
            ScreenId::MainMenu => chrome::Screen::MainMenu,
            ScreenId::Game => chrome::Screen::Game,
            ScreenId::Settings => chrome::Screen::Settings,
            ScreenId::Tools => chrome::Screen::Tools,
            ScreenId::Error => chrome::Screen::Error,
            ScreenId::About => chrome::Screen::About,
            ScreenId::Cores => chrome::Screen::Cores,
            ScreenId::Games => chrome::Screen::Games,
        })
    });
    // Another screen closes the power menu (GB-342).
    if power_menu::with(|m| m.open()) {
        power_menu::with(|m| m.set_open(false));
        power_menu_changed(false);
    }
}

/// GB-348: the games index of the card: made here, or read from the folder `UI_GAMES_DIR` (to look
/// at what `scripts/rev2/make_games_index.py` wrote).
struct GamesCard {
    /// GB-435: the root of the card, a folder of the PC: the lists are read and written there.
    root: Option<PathBuf>,
    recent: Vec<u32>,
}

type GamesFiles = (games_index::Index<fs::File>, Option<games_index::ConsoleList>, Option<games_index::Thumbs<fs::File>>, PathBuf);

thread_local! {
    static GAMES_CARD: RefCell<GamesCard> = const { RefCell::new(GamesCard { root: None, recent: Vec::new() }) };
    static GAMES_OPEN: RefCell<Option<GamesFiles>> = const { RefCell::new(None) };
}

/// A new card with this index, these pictures and no lists.
fn games_card_put(index: &[u8], thumbs: Option<&[u8]>, recent: &[u32]) -> PathBuf {
    static CARDS: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!("ui_card_{}_{}", std::process::id(), CARDS.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&root);
    let games = root.join(games_index::DIR);
    fs::create_dir_all(games.join("lists")).unwrap();
    fs::write(games.join(games_index::INDEX), index).unwrap();
    if let Some(thumbs) = thumbs {
        fs::write(games.join(games_index::THUMBS), thumbs).unwrap();
    }
    GAMES_CARD.with(|c| {
        let old = c.replace(GamesCard { root: Some(root.clone()), recent: recent.to_vec() });
        if let Some(old) = old.root {
            let _ = fs::remove_dir_all(old);
        }
    });
    root
}

const GAME_NAMES: [&str; 24] = [
    "Advance Wars", "Castlevania - Aria of Sorrow", "Columns", "Donkey Kong Country", "Ecco the Dolphin",
    "F-Zero - Maximum Velocity", "Golden Sun", "Gunstar Heroes", "Kirby - Nightmare in Dream Land",
    "Dr. Mario", "Mario Kart - Super Circuit", "Super Mario Advance 4 - Super Mario Bros. 3", "Metroid Fusion",
    "NiGHTS into Dreams...", "Panzer Dragoon Saga", "Pokemon - Emerald Version", "Pokemon - FireRed Version",
    "Pokemon Pinball - Ruby & Sapphire", "Sonic the Hedgehog 2", "Streets of Rage 2", "Tetris",
    "Wario Land 4", "The Legend of Zelda - The Minish Cap", "Zool",
];

/// A card with `n` games of three consoles; with `thumbs`, every game but each fifth has a picture.
fn games_card(n: usize, thumbs: bool, recent: &[u32]) {
    let cores = [("Game-Bub.GBA", "GBA"), ("Retro-Bub.MD", "MD"), ("Retro-Bub.Saturn", "SAT")];
    let titles: Vec<String> = (0..n)
        .map(|i| if i < GAME_NAMES.len() { GAME_NAMES[i * GAME_NAMES.len() / n.min(GAME_NAMES.len())].to_string() } else { format!("Zz game {i}") })
        .collect();
    let paths: Vec<String> = (0..n).map(|i| format!("roms/game {i}.bin")).collect();
    let mut pictures = 0;
    let games: Vec<(&str, u8, &str, u32)> = (0..n)
        .map(|i| {
            let thumb = if thumbs && i % 5 != 4 {
                pictures += 1;
                pictures - 1
            } else {
                games_index::NO_THUMB
            };
            (titles[i].as_str(), (i % 3) as u8, paths[i].as_str(), thumb)
        })
        .collect();
    let index = games_index::build(&cores, &games);
    let pictures = thumbs.then(|| self::pictures(pictures as usize));
    games_card_put(&index, pictures.as_deref(), recent);
}

/// The pictures of `pictures` games.
fn pictures(pictures: usize) -> Vec<u8> {
    // The pictures: a box with a frame and two bands, in a color of its own, not as wide as its
    // place (the rest is transparent, as around a picture that is taller than wide).
    const SIZE: usize = 80;
    let mut out = games_index::build_thumbs(SIZE as u16, SIZE as u16, &vec![0; pictures]);
    for p in 0..pictures {
        let color = |r: u16, g: u16, b: u16| 0x8000 | r << 10 | g << 5 | b;
        let (r, g, b) = ((p * 7 % 24 + 6) as u16, (p * 13 % 24 + 6) as u16, (p * 5 % 24 + 6) as u16);
        for y in 0..SIZE {
            for x in 10..SIZE - 10 {
                let pixel = if x == 10 || x == SIZE - 11 || y == 0 || y == SIZE - 1 {
                    color(31, 31, 31)
                } else if (24..34).contains(&y) {
                    color(31 - r, 31 - g, 31 - b)
                } else {
                    color(r, g, b)
                };
                let at = 16 + (p * SIZE * SIZE + y * SIZE + x) * 2;
                out[at..at + 2].copy_from_slice(&pixel.to_le_bytes());
            }
        }
    }
    out
}

/// GB-435: a card with lists, genres and folders, as one is after some use.
fn games_card_lists(genres: bool) {
    let folders = ["", "", "00 Top 20/", "Hidden Gems/", "", "Racing/"];
    let names = [
        "Advance Wars", "Banjo-Kazooie", "Castlevania - Aria of Sorrow", "Columns", "Donkey Kong", "Dr. Mario",
        "Ecco the Dolphin", "F-Zero - Maximum Velocity", "Golden Sun", "Gunstar Heroes", "Kirby - Nightmare in Dream Land",
        "Mario Kart - Super Circuit", "Metroid Fusion", "NiGHTS into Dreams...", "Panzer Dragoon Saga", "Pokemon - Emerald Version",
        "Pokemon Pinball - Ruby & Sapphire", "Sonic the Hedgehog 2", "Streets of Rage 2", "Super Mario Advance 4", "Tetris",
        "The Legend of Zelda - The Minish Cap", "Wario Land 4", "Zool",
    ];
    let of = [5, 1, 0x32, 6, 1, 6, 3, 7, 4, 0x2b, 1, 7, 3, 2, 0x4b, 4, 13, 1, 10, 1, 6, 0x34, 1, 0];
    let cores = [("Game-Bub.GBA", "GBA"), ("Retro-Bub.MD", "MD"), ("Retro-Bub.Saturn", "SAT")];
    let dirs = ["gba", "md", "saturn"];
    // Each game four times, as a genre or a folder has a tag only with a few games.
    let copies = 4;
    let titles: Vec<String> = (0..names.len() * copies).map(|n| match n % copies {
        0 => names[n / copies].to_string(),
        copy => format!("{} [{}]", names[n / copies], copy + 1),
    }).collect();
    let paths: Vec<String> = titles.iter().enumerate()
        .map(|(n, title)| format!("roms/{}/{}{title}.bin", dirs[n / copies % 3], folders[n / copies / 2 % 6])).collect();
    let games: Vec<(&str, u8, &str, u32)> = titles.iter().enumerate().map(|(n, title)| {
        let i = n / copies;
        (title.as_str(), (i % 3) as u8, paths[n].as_str(), if i % 5 == 4 { games_index::NO_THUMB } else { (i - i / 5) as u32 })
    }).collect();
    let mut index = games_index::build(&cores, &games);
    if genres {
        for n in 0..titles.len() {
            let at = 136 + cores.len() * 40 + n * 80;
            index[at + 71] = of[n / copies];
            // Arcade Classics.
            index[at + 76] = matches!(names[n / copies], "Columns" | "Donkey Kong" | "Tetris") as u8;
        }
    }
    let root = games_card_put(&index, Some(&pictures(20)), &[]);
    let list = |games: &[usize]| games.iter().map(|&i| paths[i * copies].clone() + "\n").collect::<String>();
    let write = |name: &str, text: String| fs::write(root.join("games").join(name), text).unwrap();
    write("lists/Favorites.txt", list(&[2, 8, 11, 12, 17, 21]));
    write("lists/Kids.txt", list(&[3, 4, 10, 16, 19, 20]));
    write("lists/To finish.txt", list(&[8, 14]));
    write("lists/Racing with friends.txt", list(&[7, 11]));
    write("lists/Later.txt", String::new());
    write("lists/Mario.txt", "search: mario\n".to_string());
    write("folders.txt", "+ Top 20\n+ Hidden Gems\n".to_string());
}

/// GB-390: a card whose index was made before the lists of the consoles' games.
fn games_card_old(n: usize) {
    let titles: Vec<String> = (0..n).map(|i| format!("Game {i}")).collect();
    let games: Vec<(&str, u8, &str, u32)> = titles.iter().map(|t| (t.as_str(), 0, "roms/game.gba", games_index::NO_THUMB)).collect();
    let index = games_index::build_with(&[("Game-Bub.GBA", "GBA")], &games, false);
    games_card_put(&index, None, &[]);
}

/// As the firmware's `games::open`: the index and the pictures are opened and the screen is told.
fn games_open() {
    let (root, recent) = match std::env::var_os("UI_GAMES_DIR") {
        Some(dir) => (Path::new(&dir).parent().map(Path::to_path_buf), Vec::new()),
        None => GAMES_CARD.with(|c| (c.borrow().root.clone(), c.borrow().recent.clone())),
    };
    let file = |name: &str| root.as_ref().and_then(|root| fs::File::open(root.join(games_index::DIR).join(name)).ok());
    let console = games_screen::with(|s| s.console().map(|c| c.id.clone()));
    let thumbs = file(games_index::THUMBS).and_then(|file| games_index::Thumbs::open(file).ok());
    let size = thumbs.as_ref().map(|t| (t.w, t.h)).unwrap_or((0, 0));
    let opened = file(games_index::INDEX).and_then(|file| games_index::Index::open(file).ok()).and_then(|mut index| {
        let root = root.as_ref()?;
        games_lists::migrate_favorites(root).unwrap();
        let favorites = games_screen::favorites(root, &mut index).unwrap();
        let (opened, list) = games_screen::open(&mut index, &recent, favorites, console.as_deref(), size).ok()??;
        Some((opened, list, index))
    });
    let Some((opened, list, index)) = opened else {
        GAMES_OPEN.with(|o| *o.borrow_mut() = None);
        if console.is_some() {
            // GB-390: as the firmware: a console without games in the index goes to its files
            // (here: back to the consoles; no core is run).
            games_screen::with(|s| s.set_console(None));
            set_screen(ScreenId::Cores);
        } else {
            games_screen::with(|s| s.set_missing());
        }
        return;
    };
    games_screen::with(|s| s.set_index(opened));
    chrome::with(|c| c.set_title(&games_screen::with(|s| s.title())));
    GAMES_OPEN.with(|o| *o.borrow_mut() = Some((index, list, thumbs, root.unwrap())));
    games_fill();
}

fn games_fill() {
    GAMES_OPEN.with(|o| {
        if let Some((index, list, thumbs, root)) = o.borrow_mut().as_mut() {
            games_screen::with(|s| games_screen::fill(s, root, index, list.as_ref(), thumbs.as_mut()));
            // As the firmware when the worker has answered.
            chrome::with(|c| c.set_title(&games_screen::with(|s| s.title())));
        }
    });
}

fn cores(n: usize) -> Vec<cores_screen::Core> {
    (0..n)
        .map(|i| cores_screen::Core {
            id: format!("Test.Core{i}"),
            name: if i % 3 == 1 {
                format!("Core {i} with a very long name that does not fit the row")
            } else {
                format!("Core {i}")
            },
            author: format!("Author {i}"),
        })
        .collect()
}

fn files(n: usize) -> Vec<(String, bool)> {
    (0..n)
        .map(|i| {
            let name = if i % 4 == 2 {
                format!("A very long file name number {i} (Europe) (En,Fr,De,Es,It) (Rev 1).bin")
            } else {
                format!("Game {i:02}.bin")
            };
            (name, false)
        })
        .collect()
}

/// As the firmware's `power_menu_changed`.
fn power_menu_changed(open: bool) {
    if !open || shell::with(|s| s.screen()) == ScreenId::Game {
        let actions = game_screen::with(|g| g.set_power_menu(open));
        carry_out(actions);
    }
}

/// As the firmware's `carry_out` of the Cores screen, without the worker: the scenes give the data.
fn carry_out_cores(action: Option<cores_screen::Action>) {
    use cores_screen::Action;
    match action {
        Some(Action::FileAnswer(_)) => cores_screen::with(|s| s.set_ask(false)),
        Some(Action::FileCancel) => {
            cores_screen::with(|s| s.set_ask(false));
            chrome::with(|c| c.title_cores());
        }
        Some(Action::MainMenu) => set_screen(ScreenId::MainMenu),
        Some(Action::Games(index)) => {
            // As the firmware: the games of this console, in the Games screen.
            let console = cores_screen::with(|s| s.core(index).map(|c| games_screen::Console { id: c.id.clone(), name: c.name.clone() }));
            if let Some(console) = console {
                let name = console.name.clone();
                games_screen::with(|s| s.set_console(Some(console)));
                set_screen(ScreenId::Games);
                chrome::with(|c| c.set_title(&name));
            }
        }
        _ => {}
    }
}

const PARTNERS: [&str; 3] = ["Any — pair automatically", "GAMEBUB 1A2B (1A2B)", "CHROMATIC 0077 (0077) — not seen"];



thread_local! {
    /// The page of the Settings screen, as the "firmware" of the scenes has it.
    static PAGE: std::cell::RefCell<Vec<Row>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A new page of the Settings screen.
fn settings_page(rows: Vec<Row>) {
    PAGE.with(|p| p.replace(rows.clone()));
    settings_screen::with(|s| s.set_rows(rows, Some(0)));
}

/// As the firmware's `carry_out` of the Settings screen: the row takes the value it was given and
/// the page is read again.
fn carry_out_settings(action: Option<settings_screen::Action>) {
    use settings_screen::{Action, Kind};
    let Some(action) = action else { return };
    let rows = PAGE.with(|p| {
        let mut rows = p.borrow_mut();
        match action {
            Action::Check(i, on) => rows[i].kind = Kind::Checkbox(on),
            Action::Choose(i, choice) => {
                if let Kind::List(_, value) = &mut rows[i].kind {
                    *value = choice;
                }
            }
            Action::SetDate(i, date) => rows[i].kind = Kind::Date(date),
            Action::Open(_) => {}
            Action::Back | Action::MainMenu => return None,
        }
        Some(rows.clone())
    });
    match rows {
        Some(rows) => settings_screen::with(|s| s.set_rows(rows, None)),
        None => set_screen(ScreenId::MainMenu),
    }
}

/// As the firmware's `carry_out_info`, without the reboot.
fn carry_out_info(action: Option<info_screen::Action>) {
    match action {
        Some(info_screen::Action::Settings) => set_screen(ScreenId::Settings),
        Some(info_screen::Action::MainMenu) => set_screen(ScreenId::MainMenu),
        _ => {}
    }
}

/// What the battery page of the Tools screen reads in the scenes.
fn battery() -> tools_screen::Battery {
    tools_screen::Battery { charging: true, vbus_good: false, voltage: 3.8765, level: 67.891, current: -0.1234 }
}

fn row(name: &str, kind: settings_screen::Kind) -> Row {
    Row { name: name.to_string().into(), kind }
}

/// GB-327: a page with every kind of row: a line of information, lists (one choice, twelve, none,
/// a value outside its choices), a checkbox, the date, a subpage, and a list as the last row.
fn settings_b() -> Vec<Row> {
    use settings_screen::Kind;
    let list = |name: &str, choices: &[&str], value: i32| {
        row(name, Kind::List(Choices::Read(choices.iter().map(|c| c.to_string()).collect()), value))
    };
    let levels: Vec<String> = (1..=12).map(|i| format!("Level {i}")).collect();
    let levels: Vec<&str> = levels.iter().map(String::as_str).collect();
    vec![
        row("Console: Retro Bub 1234", Kind::Info),
        list("Play with", &["Any console"], 0),
        list("Brightness", &levels, 7),
        row("Rumble", Kind::Checkbox(false)),
        row("Date and time", Kind::Date(DateTime { year: 2026, month: 12, day: 9, hour: 17, min: 5 })),
        row("Wireless link", Kind::Subpage),
        list("Nothing to choose", &[], 0),
        list("Lost value", &["One", "Two"], 5),
        row("Dual Core Link: not on card", Kind::Info),
        list("Language", &["English", "Deutsch", "A language with a long name"], 1),
    ]
}

fn look_settings() -> Vec<Row> {
    use settings_screen::Kind;
    let list = |name: &str, names: &'static [&'static str], at: i32| row(name, Kind::List(Choices::Fixed(names), at));
    vec![
        row("Date and Time", Kind::Date(DateTime { year: 2027, month: 1, day: 2, hour: 12, min: 34 })),
        list("Time Zone", &["UTC+2"], 0),
        list("Daylight Saving", &["Europe"], 0),
        row("24-Hour Clock", Kind::Checkbox(true)),
        list("Theme", crate::ui::themes::THEME_NAMES, 6),
        row("Dark Mode", Kind::Checkbox(false)),
        list("Wallpaper", &["None", "Green hill"], 1),
        list("Menu Logo", crate::ui::logo::Place::NAMES, 0),
        list("Menu", &["Classic", "Easy"], 1),
        list("Lists", &["Covers", "Tags", "Tiles"], 0),
    ]
}

fn system_settings() -> Vec<Row> {
    use settings_screen::Kind;
    let mut v = vec![
        row("Theme", Kind::List(Choices::Fixed(&["Game Bub", "Retro Bub", "Dark", "A theme with a long name"]), 1)),
        row("24-hour clock", Kind::Checkbox(true)),
        row("Date and time", Kind::Date(DateTime::default())),
        row("About", Kind::Subpage),
    ];
    for i in 0..12 {
        v.push(row(&format!("Option {i} with a label long enough to need scrolling"), Kind::Checkbox(i % 2 == 0)));
    }
    v
}

thread_local! {
    /// What the "core" answers when the Settings panel asks for its settings.
    static SETTINGS: std::cell::RefCell<Vec<Item>> = const { std::cell::RefCell::new(Vec::new()) };
    /// What the game answers when the Cheats page asks for its cells.
    static CHEATS: std::cell::RefCell<(Vec<cheats_page::Cell>, Vec<String>)> =
        const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
}

fn core_settings() -> Vec<Item> {
    let mut v = vec![
        Item { id: 10, label: "Next disc".into(), kind: Kind::Action, value: 0 },
        Item {
            id: 0,
            label: "Region".into(),
            kind: Kind::List(["Japan", "Asia NTSC", "North America", "Europe", "Auto"].map(String::from).to_vec()),
            value: 2,
        },
        Item { id: 2, label: "Fast".into(), kind: Kind::Checkbox, value: 1 },
    ];
    for i in 0..9 {
        v.push(Item {
            id: 20 + i,
            label: format!("Setting {i} with a long label over the game"),
            kind: Kind::Checkbox,
            value: (i % 2) as u32,
        });
    }
    v
}

/// GB-309: twelve in-game settings of one kind, to tell what a row of each kind keeps allocated.
fn core_settings_of(kind: &str) -> Vec<Item> {
    (0..12)
        .map(|i| Item {
            id: i,
            label: if kind.ends_with("_long") {
                format!("Setting {i} with a long label over the game")
            } else {
                format!("Setting {i}")
            },
            kind: match kind.trim_end_matches("_long") {
                "action" => Kind::Action,
                "list" => Kind::List(["Japan", "North America", "Europe"].map(String::from).to_vec()),
                _ => Kind::Checkbox,
            },
            value: (i % 2) as u32,
        })
        .collect()
}

fn cheats() -> Vec<cheats_page::Cell> {
    // Names as in a real cheat file: some start alike, some are too long even for two lines.
    const NAMES: [&str; 8] = [
        "Lives",
        "Nunchuks For Billy",
        "Nunchuks (Jimmy Lee)",
        "Start with 9 lives and all the weapons",
        "Moon Jump",
        "Energy (2P)",
        "Invincibility",
        "Unlock Chin & Ranzou",
    ];
    (0..24).map(|i| cheats_page::Cell { id: i, text: NAMES[i as usize % 8].to_string(), on: i % 5 == 0 }).collect()
}

/// Sets the scene up. Returns true when the firmware would render it through the outline pass
/// (in-game overlay of a core bitstream).
/// GB-340: the scenes of the link's page, the waiting room and "Loading...".
fn is_gb340(scene: &str) -> bool {
    let old = ["game_link_menu", "game_link_focus", "game_link_page", "game_link_back"];
    !old.contains(&scene) && ["game_link_", "game_loading", "game_room_"].iter().any(|p| scene.starts_with(p))
}

thread_local! {
    /// What the page of the wireless link says: the "radio" of the scenes.
    static LINK: std::cell::RefCell<game_pages::Link> = std::cell::RefCell::new(game_pages::Link {
        status: "Off".into(),
        ..Default::default()
    });
}

/// What the page of the wireless link says (the firmware reads it from the radio twice a second).
fn link_view(status: &str, detail: &str, active: bool, fast_gb: bool) {
    let link = game_pages::Link { status: status.into(), detail: detail.into(), active, fast_gb };
    LINK.with(|l| l.replace(link.clone()));
    game_pages::with(|p| p.set_link(link));
}

/// As the firmware's `CoreLoadProgress` message.
fn loading(progress: f32) {
    let actions = game_screen::with(|g| g.set_loading(true));
    carry_out(actions);
    game_pages::with(|p| p.set_progress(progress));
}

/// The waiting room of a link game, as the firmware's link timer sets it.
fn room(status: &str, lines: &[&str], hint: &'static str, can_exit: bool, can_accept: bool) {
    let room = game_pages::Room {
        status: status.into(),
        lines: lines.iter().map(|l| l.to_string()).collect(),
        hint,
        can_exit,
        can_accept,
    };
    game_pages::with(|p| p.set_room(Some(room)));
}

/// What blinks on the Setup screen's pages of the controls steps every 200 ms.
fn setup_ticks(h: &Harness, ticks: usize) {
    let _ = h.render(false);
    for _ in 0..ticks {
        setup_screen::with(|s| s.tick(setup_screen::TICK_MS));
    }
}

/// GB-341: something over the screen of a scene: "vol<level>", "bri<level>", "note", "notelong",
/// the status bar's "chg" (charging, full), "low" (5 %, a 12-hour clock) and "full", or "power"
/// (the power menu).
fn over(h: &Harness, part: &str) {
    let _ = h.render(false);
    if let Some(level) = part.strip_prefix("vol") {
        chrome::with(|c| {
            c.set_level(chrome::Level::Volume, level.parse().unwrap());
            c.show_level(Some(chrome::Level::Volume));
        });
    } else if let Some(level) = part.strip_prefix("bri") {
        chrome::with(|c| {
            c.set_level(chrome::Level::Brightness, level.parse().unwrap());
            c.show_level(Some(chrome::Level::Brightness));
        });
    } else {
        match part {
            // GB-436: as the Settings do it, from a folder of its own.
            "wall" | "busy" => {
                let (w, height) = size();
                let dir = std::env::temp_dir().join(format!("ui_wall_{}", std::process::id()));
                fs::create_dir_all(&dir).unwrap();
                let name = if part == "wall" { "landscape.jpg" } else { "busy.jpg" };
                // UI_THEME: the colors of a file like the card's /settings/theme.txt, to look at.
                if let Ok(file) = std::env::var("UI_THEME") {
                    let card = ui::card_theme::parse(&fs::read(&file).unwrap()).unwrap_or_else(|_| panic!("{file}"));
                    shell::with(|s| s.theme = card.theme(false));
                }
                // UI_WALL: another picture, to look at.
                let from = std::env::var("UI_WALL").unwrap_or(format!("{}/fixture/wallpaper/{name}", env!("CARGO_MANIFEST_DIR")));
                fs::copy(from, dir.join(name)).unwrap();
                ui::wallpaper::bake(&dir, name, w, height).unwrap();
                let _ = fs::remove_dir_all(&dir);
            }
            "hill" => {
                let (w, h) = size();
                ui::wallpaper::bake(std::path::Path::new(""), ui::wallpaper::OWN, w, h).unwrap();
            }
            // GB-437: a theme of the firmware by its name, and its night.
            part if part.starts_with(char::is_uppercase) => {
                let (name, dark) = part.strip_suffix("-night").map_or((part, false), |name| (name, true));
                let place = ui::themes::THEME_NAMES.iter().position(|n| n.replace(' ', "") == name).unwrap_or_else(|| panic!("{name}"));
                let theme = ui::themes::theme(ui::themes::theme_at(place as i32), dark);
                shell::with(|s| s.theme = theme);
            }
            "closed" => h.keys(&["b"]),
            "footerpower" => {
                if shell::with(|s| s.easy && s.mounted) { h.keys(&["up"]); }
                h.keys(&["down", "a"]);
            }
            "desktop-settings" => {
                settings_page(system_settings());
                h.keys(&["b", "right", "a"]);
            },
            "desktop-play" => {
                games_card(40, true, &[]);
                h.keys(&["b", "a"]);
            },
            "desktop-power" => h.keys(&["b", "up", "down", "a"]),
            "dpad-down" => h.keys(&["down"]),
            "dpad-up" => h.keys(&["up"]),
            "dpad-right" => h.keys(&["right"]),
            "note" => chrome::with(|c| c.set_note(Some("Saved state 1".into()))),
            "notelong" => chrome::with(|c| c.set_note(Some("Firmware updated to 1.2.3-retrobub.4".into()))),
            "chg" => chrome::with(|c| c.set_battery(100, true)),
            "low" => chrome::with(|c| {
                c.set_battery(5, false);
                c.set_clock("9:05 PM");
            }),
            "full" => chrome::with(|c| c.set_battery(100, false)),
            // GB-437: the setting of the logo.
            "logobar" => shell::with(|s| s.logo = ui::logo::Place::Bar),
            "logocenter" => shell::with(|s| s.logo = ui::logo::Place::Center),
            "power" => h.keys(&["Power"]),
            "pup" => h.keys(&["Power", "up"]),
            "pup2" => h.keys(&["Power", "up", "up", "up"]),
            "pud" => h.keys(&["Power", "up", "up", "down"]),
            "pa" => h.keys(&["Power", "a"]),
            "pdown" => h.keys(&["Power", "down"]),
            "ppower" => h.keys(&["Power", "up", "Power", "Power"]),
            "pkeys" => h.keys(&["Power", "b", "Home", "left", "right", "up"]),
            other => panic!("unknown part {other}"),
        }
    }
}

fn setup(h: &Harness, scene: &str) -> bool {
    if let Some((base, parts)) = scene.split_once('+') {
        let overlay = setup(h, base);
        for part in parts.split('+') {
            over(h, part);
        }
        return overlay;
    }
    let mut overlay = false;
    match scene {
        s if s.starts_with("consoles") => {
            let dark = s.ends_with("_dark");
            if s.contains("_sky") {
                h.sky(dark);
            } else if dark {
                h.dark();
            }
            shell::with(|sh| sh.easy = true);
            set_screen(ScreenId::MainMenu);
            h.keys(&["right", "a"]);
            let named = |ids: &[(&str, &str, &str)]| {
                ids.iter()
                    .map(|(id, name, author)| cores_screen::Core { id: id.to_string(), name: name.to_string(), author: author.to_string() })
                    .collect::<Vec<_>>()
            };
            const ALL: [(&str, &str, &str); 11] = [
                ("Game-Bub.GB", "Game Boy", "Eli Lipsitz"),
                ("Game-Bub.GBA", "Game Boy Advance", "Eli Lipsitz"),
                ("Retro-Bub.NES", "NES", "minuitfranck"),
                ("Retro-Bub.SNES", "Super Nintendo", "Jeremy"),
                ("Retro-Bub.SMS", "Master System", "Florin"),
                ("Retro-Bub.GG", "Game Gear", "Florin"),
                ("Retro-Bub.MD", "Mega Drive", "minuitfranck"),
                ("Retro-Bub.Lynx", "Atari Lynx", "Florin"),
                ("Retro-Bub.Saturn", "Sega Saturn", "Florin"),
                ("Retro-Bub.Jaguar", "Atari Jaguar", "Florin"),
                ("Someone.Else", "Another console", "Someone else"),
            ];
            match s {
                "consoles_empty" => {}
                "consoles_1" => cores_screen::with(|c| c.set_cores(named(&ALL[..1]), 0)),
                "consoles_2" => cores_screen::with(|c| c.set_cores(named(&ALL[..2]), 0)),
                "consoles_40" => cores_screen::with(|c| c.set_cores(cores(40), 0)),
                _ => cores_screen::with(|c| c.set_cores(named(&ALL), 1)),
            }
            // GB-408: the games the index has: many, one, none known (the Jaguar), and a console
            // without a year (the last).
            for (index, games) in [312, 1045, 1, 728, 96, 54, 0, 12, 23].into_iter().enumerate() {
                cores_screen::with(|c| c.set_games(index, Some(games)));
            }
            cores_screen::with(|c| c.set_games(10, Some(7)));
            let _ = h.render(false);
            match s {
                "consoles_right" => h.keys(&["right"]),
                // Left of the first console is the last one.
                "consoles_left" => h.keys(&["left", "left"]),
                // All the way around (as `consoles`).
                "consoles_round" => h.keys(&["right"; 11]),
                // The last console has no picture of its own.
                "consoles_other" => h.keys(&["left", "left", "left"]),
                "consoles_card" => {
                    // GB-434: the selected console is the known Game Boy Advance (index 1).
                    // A picture from the card: 96 x 64, a frame and a band.
                    let px: Vec<u16> = (0..96 * 64usize)
                        .map(|i| {
                            let (x, y) = (i % 96, i / 96);
                            if x < 2 || x >= 94 || y < 2 || y >= 62 {
                                0xFFFF
                            } else if (24..40).contains(&y) {
                                0x8000 | 28 << 10 | 20 << 5 | 4
                            } else {
                                0x8000 | 4 << 10 | 12 << 5 | 24
                            }
                        })
                        .collect();
                    let index = 1;
                    // `UI_CONSOLE_RBI`: a picture made by the script, to look at it here.
                    let (w, h, px) = match std::env::var_os("UI_CONSOLE_RBI") {
                        Some(path) => games_index::read_picture(std::fs::File::open(path).unwrap(), 192, 128).unwrap(),
                        None => (96, 64, px),
                    };
                    cores_screen::with(|c| c.put_picture(index, w, h, &px));
                }
                "consoles_power" => h.keys(&["Power"]),
                // B: the main menu, on Consoles (as `easy_menu_consoles`).
                "consoles_b" => h.keys(&["right", "b"]),
                // The setting changed back: the list of cores.
                "consoles_classic" => shell::with(|sh| sh.easy = false),
                // GB-390: A on a console: the Games screen with its games only (Game Boy Advance:
                // every third game of the card).
                "consoles_games" | "consoles_games_dark" => {
                    games_card(40, true, &[]);
                    h.keys(&["a"]);
                }
                "consoles_games_down" => {
                    games_card(40, true, &[]);
                    h.keys(&["a", "down", "down", "down", "down", "down", "down", "down", "down"]);
                }
                "consoles_games_letter" => {
                    games_card(40, true, &[]);
                    h.keys(&["a", "r", "r"]);
                }
                // Of the games played last, the console's own come first (15 is one, 4 is not).
                "consoles_games_recent" => {
                    games_card(40, true, &[4, 15]);
                    h.keys(&["a"]);
                }
                // B: back to the consoles, on the same one.
                "consoles_games_b" => {
                    games_card(40, true, &[]);
                    h.keys(&["a", "down", "b"]);
                }
                // A console the card has no games of (Game Boy), and a card whose index was made
                // before the lists: the consoles stay (the firmware goes on to the core's files).
                "consoles_games_none" => {
                    games_card(40, true, &[]);
                    h.keys(&["left", "a"]);
                }
                "consoles_games_old" => {
                    games_card_old(40);
                    h.keys(&["a"]);
                }
                // GB-392: the favorites of one console.
                "consoles_games_fav" => {
                    games_card(40, true, &[]);
                    h.keys(&["a", "down", "x", "y"]);
                }
                // GB-395: the search of one console.
                "consoles_games_search" => {
                    games_card(40, true, &[]);
                    h.keys(&["a", "Select", "type MA"]);
                }
                _ => {}
            }
        }
        s if s.starts_with("easy_menu") => {
            shell::with(|sh| {
                sh.mounted = !s.contains("nocard");
                sh.easy = true;
            });
            set_screen(ScreenId::MainMenu);
            if s.ends_with("_dark") {
                h.dark();
            }
            let _ = h.render(false);
            match s {
                "easy_menu_consoles" => h.keys(&["right"]),
                "easy_menu_cart" => h.keys(&["down"]),
                "easy_menu_settings" => h.keys(&["down", "right"]),
                "easy_menu_tools" => h.keys(&["right", "down"]),
                // Without a card the upper row cannot be reached (as `easy_menu_nocard`).
                "easy_menu_nocard_up" => h.keys(&["up"]),
                "easy_menu_power" => h.keys(&["Power"]),
                // The setting changed back while the menu is shown (as `main_menu`).
                "easy_menu_classic" => {
                    h.keys(&["right", "down"]);
                    shell::with(|sh| sh.easy = false);
                }
                _ => {}
            }
        }
        s if s.starts_with("main_menu") => {
            shell::with(|sh| sh.mounted = !s.contains("nocard"));
            set_screen(ScreenId::MainMenu);
            if s.ends_with("_dark") {
                h.dark();
            }
            match s {
                "main_menu_power" => h.keys(&["Power"]),
                "main_menu_cores" => h.keys(&["right"]),
                "main_menu_settings" => h.keys(&["down"]),
                "main_menu_tools" | "main_menu_tools_dark" => h.keys(&["right", "down"]),
                // Up from Tools is Cores, up from Settings is Run Cartridge (as `main_menu_cores`, `main_menu`).
                "main_menu_tools_up" => h.keys(&["down", "right", "up"]),
                "main_menu_settings_up" => h.keys(&["right", "down", "left", "up"]),
                // Without a card Cores cannot be reached (as `main_menu_nocard`; up from Tools stays there).
                "main_menu_nocard_right" => h.keys(&["right"]),
                "main_menu_nocard_tools_up" => h.keys(&["down", "right", "up"]),
                // Back from a screen: on the button that opened it (as `main_menu_settings`, `main_menu_tools`).
                "main_menu_back_settings" => {
                    settings_page(system_settings());
                    h.keys(&["down", "a", "down", "b"]);
                }
                "main_menu_back_tools" => h.keys(&["down", "right", "a", "down", "b"]),
                // The power menu gives the menu back as it was (as `main_menu_tools`).
                "main_menu_power_back" => h.keys(&["right", "down", "Power", "Power"]),
                _ => {}
            }
        }
        s if s.starts_with("lists") => {
            let dark = s.contains("dark");
            if s.contains("_sky") {
                h.sky(dark);
            } else if dark {
                h.dark();
            }
            shell::with(|sh| sh.easy = true);
            let style = if s.contains("tags") { 1 } else if s.contains("tiles") { 2 } else { 0 };
            games_screen::with(|g| g.set_style(games_tags::Style::from_setting(style)));
            games_card_lists(!s.contains("nogenres"));
            if s == "lists_console" {
                games_screen::with(|g| g.set_console(Some(games_screen::Console { id: "Game-Bub.GBA".into(), name: "GBA".into() })));
            }
            set_screen(ScreenId::Games);
            let _ = h.render(false);
            match s.trim_end_matches("_dark") {
                // The worker has not answered yet.
                "lists_loading" => {
                    GAMES_OPEN.with(|o| *o.borrow_mut() = None);
                    h.keys(&["y"]);
                }
                "lists_own" => h.keys(&["y", "right"]),
                "lists_genre" => h.keys(&["y", "r", "right"]),
                "lists_folder" => h.keys(&["y", "r", "r"]),
                "lists_new" => h.keys(&["y", "r", "up"]),
                "lists_empty" => h.keys(&["y", "right", "right"]),
                "lists_open" => h.keys(&["y", "right", "a", "down"]),
                "lists_open_gone" => h.keys(&["y", "right", "a", "down", "x"]),
                "lists_open_none" => h.keys(&["y", "right", "right", "a"]),
                "lists_open_search" => h.keys(&["y", "right", "a", "Select", "type MA"]),
                "lists_find" => h.keys(&["y", "Select"]),
                "lists_find_ra" => h.keys(&["y", "Select", "type RA"]),
                "lists_found" => h.keys(&["y", "Select", "type RA", "y"]),
                "lists_add" | "lists_add_tiles" => h.keys(&["down", "down", "x"]),
                "lists_add_in" => h.keys(&["down", "down", "down", "x", "right", "a", "right", "a"]),
                "lists_ideas" => h.keys(&["x", "up", "a"]),
                "lists_type" => h.keys(&["x", "up", "a", "up", "a"]),
                "lists_type_name" => h.keys(&["x", "up", "a", "up", "a", "type PLAY"]),
                "lists_made" => h.keys(&["x", "up", "a", "a"]),
                "lists_change" => h.keys(&["y", "right", "x"]),
                "lists_change_delete" => h.keys(&["y", "right", "x", "down"]),
                "lists_sure" => h.keys(&["y", "right", "x", "down", "a"]),
                "lists_deleted" => h.keys(&["y", "right", "x", "down", "a", "a"]),
                "lists_keep" => h.keys(&["Select", "type MAR", "y", "y"]),
                _ => h.keys(&["y"]),
            }
        }
        s if s.starts_with("games") => {
            let dark = s.contains("dark");
            if s.contains("_sky") {
                h.sky(dark);
            } else if dark {
                h.dark();
            }
            // The Games screen is a part of the Easy menu.
            shell::with(|sh| sh.easy = true);
            let s = if s.contains("_sky") { "games" } else { s };
            match s.trim_end_matches("_dark") {
                "games_none" => {}
                "games_nothumbs" => games_card(40, false, &[]),
                "games_recent" | "games_recent_down" | "games_recent_r" | "games_fav_recent" => games_card(40, true, &[15, 3]),
                "games_3" => games_card(3, true, &[]),
                _ => games_card(40, true, &[]),
            }
            set_screen(ScreenId::Games);
            let _ = h.render(false);
            match s.trim_end_matches("_dark") {
                "games_down" => h.keys(&["down"]),
                // The fifth game has no picture: the console's tag in its place.
                "games_nopicture" => h.keys(&["down", "down", "down", "down"]),
                "games_page" => h.keys(&["right"]),
                "games_end" => h.keys(&["up"]),
                "games_letter" => h.keys(&["r", "r", "r"]),
                // L from inside a letter goes to its first game (as `games_letter`).
                "games_letter_back" => h.keys(&["r", "r", "r", "down", "l"]),
                "games_recent_down" => h.keys(&["down", "down"]),
                "games_recent_r" => h.keys(&["r"]),
                "games_start" => h.keys(&["down", "a"]),
                "games_power" => h.keys(&["Power"]),
                // B goes back to the main menu, on the button that opened the screen.
                "games_b" => h.keys(&["b"]),
                // The letter goes after a moment (as `games_letter` was before GB-391).
                "games_letter_wait" => h.keys(&["r", "r", "r", "wait"]),
                // Down held: after a while it goes two rows at a time, then four, with the letter.
                "games_held" => {
                    h.keys(&["down"]);
                    h.keys(&["down~"; 20]);
                }
                "games_held_page" => h.keys(&["right", "right~", "right~"]),
                // X: a star before the title.
                "games_fav" => h.keys(&["down", "x", "down"]),
                // A favorite among the games played last has its star on both of its rows.
                "games_fav_recent" => h.keys(&["x"]),
                // Y: the favorites only, counted in the title.
                "games_fav_view" => h.keys(&["down", "x", "down", "down", "x", "right", "x", "y"]),
                // X in the favorites: the game leaves the list.
                "games_fav_remove" => h.keys(&["down", "x", "down", "down", "x", "right", "x", "y", "down", "x"]),
                "games_fav_none" => h.keys(&["y"]),
                // Y again: all the games, where the list was left.
                "games_fav_back" => h.keys(&["down", "x", "right", "y", "y"]),
                "games_search" => h.keys(&["Select"]),
                "games_search_mar" => h.keys(&["Select", "type MAR"]),
                // Right of the keys: the results; X marks one.
                // Y: the games found as a list with its pictures; X marks one; B: the keys again.
                "games_search_results" => h.keys(&["Select", "type MAR", "y", "down"]),
                "games_search_right" => h.keys(&["Select", "type MAR", "right", "right", "right", "down"]),
                "games_search_fav" => h.keys(&["Select", "type MAR", "y", "down", "x", "b"]),
                // Select from the list of the games found: all the games, where they were left.
                "games_search_results_close" => h.keys(&["down", "down", "Select", "type MAR", "y", "down", "Select"]),
                // GB-399: the last character there is to type: the games found are listed at once;
                // Left: the keys again.
                "games_search_last" => h.keys(&["Select", "type ZOOL"]),
                "games_search_left" => h.keys(&["Select", "type MAR", "y", "down", "left"]),
                "games_search_del" => h.keys(&["Select", "type MAR", "b"]),
                "games_search_space" => h.keys(&["Select", "type SUPER M"]),
                // Closed, the list is where it was left.
                "games_search_close" => h.keys(&["down", "down", "Select", "type MA", "Select"]),
                _ => {}
            }
        }
        "cores_empty" | "cores_3" | "cores_40" | "cores_40_dark" | "cores_40_long" | "cores_40_end" | "cores_40_page"
        | "cores_detail" | "cores_detail_back" | "cores_detail_dark" | "cores_detail_b" | "cores_error"
        | "cores_error_a" | "cores_40_power" | "cores_40_moved" => {
            set_screen(ScreenId::Cores);
            h.sync();
            match scene {
                // still reading the cores
                "cores_empty" => {}
                "cores_3" => cores_screen::with(|s| s.set_cores(cores(3), 0)),
                _ => cores_screen::with(|s| s.set_cores(cores(40), 0)),
            }
            if scene.ends_with("_dark") {
                h.dark();
            }
            if scene.starts_with("cores_error") {
                h.keys(&["down", "down", "a"]);
                cores_screen::with(|s| {
                    s.set_error("The core could not be started: its bitstream file is missing from the card".into())
                });
                if scene == "cores_error_a" {
                    // Confirm goes back to the core's details.
                    h.keys(&["a"]);
                }
            } else if scene == "cores_detail" || scene == "cores_detail_dark" {
                // Core 1 has a long name.
                h.keys(&["down", "a"]);
            } else if scene == "cores_detail_back" {
                h.keys(&["down", "a", "down"]);
            } else if scene == "cores_detail_b" {
                // Back from the details: the list as `cores_40`.
                h.keys(&["down", "down", "a", "b"]);
            } else if scene == "cores_40_power" {
                h.keys(&["down", "down", "Power"]);
            } else if scene == "cores_40_end" {
                // wraps to the last core: the list is scrolled to its end
                h.keys(&["up"]);
            } else if scene == "cores_40_page" {
                h.keys(&["r", "r", "down"]);
            } else if scene == "cores_40_moved" {
                h.keys(&["down"]);
                cores_screen::with(|s| s.tick(1000 + 40 * 30));
            } else if scene == "cores_40_long" {
                h.keys(&["down"]);
            } else if scene != "cores_empty" {
                h.keys(&["down", "down"]);
            }
        }
        "files_empty" | "files_40" | "files_40_long" | "files_40_end" | "files_40_page" | "files_40_up" | "files_300"
        | "files_300_long" | "files_dirs" | "files_dirs_page" | "files_40_dark" | "files_dirs_dark" | "files_error"
        | "files_error_a" | "files_loading" | "files_ask" | "files_ask_2" | "files_ask_b" | "files_40_power"
        | "files_40_power_back" | "files_40_home" | "files_40_moved" => {
            set_screen(ScreenId::Cores);
            h.sync();
            cores_screen::with(|s| s.set_cores(cores(3), 0));
            // The first core's details, "Run Core": the core asks for a file.
            h.keys(&["a", "a"]);
            let list = match scene {
                "files_empty" => files(0),
                "files_300" => files(300),
                // as the firmware lists an optional file: "no selection", then folders, then files
                "files_dirs" | "files_dirs_page" | "files_dirs_dark" => (0..40)
                    .map(|i| match i {
                        0 => (String::new(), false),
                        1..=4 => (format!("Folder {i} with a long name (Europe) (En,Fr,De,Es,It)"), true),
                        17 | 21 => (format!("Folder {i}"), true),
                        _ => (format!("Game {i:02}.bin"), false),
                    })
                    .collect(),
                // every name long: the most text a file list can have on screen
                "files_300_long" => (0..300)
                    .map(|i| (format!("A very long file name number {i} (Europe) (En,Fr,De,Es,It) (Rev 1).bin"), false))
                    .collect(),
                _ => files(40),
            };
            cores_screen::with(|s| {
                s.files_begin();
                s.set_path("/sdcard/roms/saturn/");
                s.set_files(list, 0);
            });
            if scene.ends_with("_dark") {
                h.dark();
            }
            // The list opens on its first row.
            if matches!(scene, "files_error" | "files_error_a" | "files_loading" | "files_ask" | "files_ask_2" | "files_ask_b"
                | "files_40_power" | "files_40_power_back" | "files_40_home")
            {
                h.keys(&["down", "down"]);
                match scene {
                    "files_error" | "files_error_a" => {
                        cores_screen::with(|s| {
                            s.set_file_error("This file could not be opened: the card reported an error while reading it".into())
                        });
                        if scene == "files_error_a" {
                            // A closes the error: the list as `files_40`.
                            h.keys(&["a"]);
                        }
                    }
                    "files_loading" => cores_screen::with(|s| s.set_loading(true)),
                    "files_ask" | "files_ask_2" | "files_ask_b" => {
                        cores_screen::with(|s| s.set_ask(true));
                        if scene == "files_ask_2" {
                            h.keys(&["down"]);
                        } else if scene == "files_ask_b" {
                            // B closes the question: the list as `files_40`.
                            h.keys(&["down", "b"]);
                        }
                    }
                    "files_40_power" => h.keys(&["Power"]),
                    "files_40_power_back" => h.keys(&["Power", "Power", "down", "up"]),
                    // Home leaves the file list for the core's details.
                    _ => h.keys(&["Home"]),
                }
            } else if scene == "files_dirs_page" {
                h.keys(&["r", "up", "up"]);
            } else if scene == "files_40_end" {
                h.keys(&["up", "up"]);
            } else if scene == "files_40_page" {
                h.keys(&["r", "down"]);
            } else if scene == "files_40_up" {
                // down two pages, then up again: the list scrolls back by rows
                h.keys(&["r", "r", "up", "up", "up", "up", "up", "up", "up", "up", "up", "up", "up", "up", "up", "up"]);
            } else if scene == "files_40_long" {
                h.keys(&["down"]);
            } else if scene != "files_empty" {
                h.keys(&["down", "down"]);
                if scene == "files_40_moved" {
                    cores_screen::with(|s| s.tick(1000 + 40 * 30));
                }
            }
        }
        "settings" | "settings_choice" | "settings_dark" | "settings_top" | "settings_end" | "settings_power"
        | "settings_choice_dark" => {
            settings_page(system_settings());
            set_screen(ScreenId::Settings);
            h.sync();
            if scene.ends_with("_dark") {
                h.dark();
            }
            match scene {
                "settings_top" => {}
                "settings_choice" | "settings_choice_dark" => h.keys(&["a"]),
                "settings_end" => h.keys(&["down"; 15]),
                "settings_power" => h.keys(&["down", "down", "Power"]),
                _ => h.keys(&["down", "down"]),
            }
        }
        // For the pictures of the README: what the menus look like, in the rows of the Settings' General page.
        "settings_look" | "settings_look_theme" => {
            settings_page(look_settings());
            set_screen(ScreenId::Settings);
            h.sync();
            h.keys(&["down"; 7]);
            h.keys(&["up"]);
            if scene == "settings_look_theme" {
                h.keys(&["up", "up", "a"]);
            }
        }
        s if s.starts_with("settings_b") => {
            settings_page(settings_b());
            shell::with(|sh| sh.time_24h = !s.contains("_12h"));
            set_screen(ScreenId::Settings);
            h.sync();
            if s.ends_with("_dark") {
                h.dark();
            }
            let date = ["down", "down", "down", "down", "a"];
            let long = ["down", "down", "a"];
            let low = ["down", "down", "down", "down", "down", "down", "down", "down", "down", "a"];
            let keys = |more: &[&str], then: &[&str]| {
                h.keys(more);
                h.keys(then);
            };
            match s {
                "settings_b_check" => h.keys(&["down", "down", "down", "a"]),
                "settings_b_date" | "settings_b_date_dark" | "settings_b_date_12h_edit" => h.keys(&date),
                "settings_b_date_12h" => h.keys(&["down", "down", "down", "down"]),
                "settings_b_date_hour" => keys(&date, &["right", "right", "right", "right", "right", "left"]),
                "settings_b_date_up" => keys(&date, &["right", "up", "right", "down", "down"]),
                "settings_b_date_ok" => keys(&date, &["right", "up", "a"]),
                "settings_b_date_b" => keys(&date, &["right", "up", "b"]),
                "settings_b_long" | "settings_b_long_dark" => h.keys(&long),
                "settings_b_long_up" => keys(&long, &["up", "up", "up", "up", "up"]),
                "settings_b_long_wrap" => keys(&long, &["down", "down", "down", "down", "down"]),
                "settings_b_pick" => keys(&long, &["down", "a"]),
                "settings_b_choice_b" => keys(&long, &["down", "b"]),
                "settings_b_low" => h.keys(&low),
                "settings_b_empty" => h.keys(&["down", "down", "down", "down", "down", "down", "a"]),
                "settings_b_2" => h.keys(&["down", "down"]),
                "settings_b_4" => h.keys(&["down", "down", "down", "down"]),
                "settings_b_choice_power" => keys(&long, &["Power"]),
                "settings_b_power_back" => keys(&long, &["Power", "Power"]),
                _ => {}
            }
        }
        s if s.starts_with("gs_") => {
            overlay = true;
            SETTINGS.with(|v| v.replace(core_settings_of(&s[3..])));
            h.enter_game(false, false);
            h.keys(&["Home", "down", "a", "down", "down"]);
        }
        s if is_gb340(s) => {
            overlay = true;
            SETTINGS.with(|v| v.replace(core_settings()));
            CHEATS.with(|c| c.replace((cheats(), Vec::new())));
            h.enter_game(true, true);
            if s.ends_with("_dark") {
                h.dark();
            }
            let page = ["Home", "down", "down", "down", "a"];
            let partners = ["Home", "down", "down", "down", "a", "down", "a"];
            let keys = |more: &[&str], then: &[&str]| {
                h.keys(more);
                h.keys(then);
            };
            match s {
                "game_link_page_dark" => h.keys(&page),
                "game_link_page_1" => keys(&page, &["down"]),
                "game_link_page_2" => keys(&page, &["down", "down"]),
                "game_link_page_end" => keys(&page, &["up", "down", "down", "down", "down", "down"]),
                "game_link_on" => {
                    h.keys(&page);
                    link_view("Connected to \"GAMEBUB 1A2B\"", "Channel: 6", true, true);
                }
                "game_link_toggle" => keys(&page, &["a"]),
                "game_link_fast" => keys(&page, &["down", "down", "a"]),
                "game_link_partners" | "game_link_partners_dark" => h.keys(&partners),
                "game_link_partners_down" => keys(&partners, &["down"]),
                "game_link_partners_end" => keys(&partners, &["up", "down", "down", "down", "down"]),
                // Choosing one, or B, goes back to the page (as `game_link_page_1`).
                "game_link_partners_pick" => keys(&partners, &["down", "a"]),
                "game_link_partners_b" => keys(&partners, &["down", "b"]),
                // The list opens on its first entry every time (as `game_link_partners`).
                "game_link_partners_again" => keys(&partners, &["down", "down", "b", "a"]),
                // "Back" closes the page (as `game_link_focus`); opened again, it is where it was.
                "game_link_back_a" => keys(&page, &["down", "down", "down", "a"]),
                "game_link_reopen" => keys(&page, &["down", "down", "down", "a", "a"]),
                // Home closes everything (as `game_closed`).
                "game_link_home" => keys(&partners, &["Home"]),
                "game_link_power" => keys(&page, &["down", "Power"]),
                "game_link_power_back" => keys(&page, &["down", "Power", "Power"]),
                "game_loading" | "game_loading_dark" => loading(0.0),
                "game_loading_10" => loading(0.1),
                "game_loading_33" => loading(0.33),
                "game_loading_50" => loading(0.5),
                "game_loading_77" => loading(0.77),
                "game_loading_100" => loading(1.0),
                // Home does nothing while the core loads (as `game_loading_33`).
                "game_loading_home" => {
                    loading(0.33);
                    h.keys(&["Home"]);
                }
                // A loading inside a running game, with the menu open.
                "game_loading_menu" => {
                    h.keys(&["Home", "down"]);
                    loading(0.5);
                }
                "game_loading_power" => {
                    loading(0.5);
                    h.keys(&["Power"]);
                }
                "game_room_search" | "game_room_dark" | "game_room_menu" | "game_room_menu_back" | "game_room_loading"
                | "game_room_power" => {
                    room("Looking for another console", &["On the other console start:", "Pocket Monsters Crystal"], "B: Exit", true, false);
                    match s {
                        // The menu hides the room; closed, the room is back (as `game_room_search`).
                        "game_room_menu" => h.keys(&["Home"]),
                        "game_room_menu_back" => h.keys(&["Home", "Home"]),
                        "game_room_loading" => loading(0.5),
                        "game_room_power" => h.keys(&["Power"]),
                        _ => {}
                    }
                }
                "game_room_found" => room("Found GAMEBUB 1A2B", &["It wants to play:", "Tetris", "Play together?"], "A: Play together · B: Exit", true, true),
                "game_room_start" => room("Starting the game...", &[], "", false, false),
                "game_room_wait" => room("Waiting for GAMEBUB 1A2B...", &[], "Home: Menu", false, false),
                "game_room_save" => room("Connected to GAMEBUB 1A2B", &["Your save files are different.", "Play without saves?", "The saves on the card stay."], "A: Play · B: Exit", true, true),
                "game_room_wide" => room("Connection to GAMEBUB 1A2B with a long name lost", &["Trying to reconnect..."], "B: Exit", true, false),
                other => panic!("unknown scene {other}"),
            }
        }
        "game_menu" | "game_settings" | "game_settings_list" | "game_settings_long" | "game_settings_action"
        | "game_cheats" | "game_cheats_page2" | "game_cheats_info" | "game_cheats_none" | "game_power"
        | "game_menu_cheats" | "game_cheats_b" | "game_cheats_info_b" | "game_closed" | "game_cheats_home"
        | "game_menu_reset" | "game_cheats_b_down" | "game_cheats_scrolled" | "game_menu_settings"
        | "game_settings_b" | "game_return" | "game_power_menu" | "game_power_back" | "game_menu_plain"
        | "game_link_menu" | "game_link_focus" | "game_link_page" | "game_link_back" => {
            overlay = true;
            SETTINGS.with(|v| v.replace(core_settings()));
            let (has_cheats, wireless) = (scene != "game_menu_plain", scene.starts_with("game_link"));
            let details: Vec<String> = (0..24)
                .map(|i| format!("Cheat {i}: infinite lives and energy for player one…"))
                .enumerate()
                .map(|(i, long)| if i % 8 == 1 { "Infinite Nunchuks For Billy".to_string() } else { long })
                .collect();
            let cells = if scene == "game_cheats_none" { Vec::new() } else { cheats() };
            CHEATS.with(|c| c.replace((cells, details)));
            h.enter_game(has_cheats, wireless);
            match scene {
                "game_power" => h.keys(&["Power"]),
                "game_menu" | "game_link_menu" => h.keys(&["Home"]),
                "game_menu_settings" => h.keys(&["Home", "down"]),
                "game_settings_b" => h.keys(&["Home", "down", "a", "down", "b"]),
                "game_return" => h.keys(&["Home", "a"]),
                "game_power_menu" => h.keys(&["Home", "down", "Power"]),
                "game_power_back" => h.keys(&["Home", "down", "Power", "Power"]),
                // Return, Settings, Reset, Exit Core
                "game_menu_plain" => h.keys(&["Home", "down", "down"]),
                // Return, Settings, Cheats, Wireless link, Reset, Exit Core
                "game_link_focus" => h.keys(&["Home", "down", "down", "down"]),
                "game_link_page" => h.keys(&["Home", "down", "down", "down", "a"]),
                "game_link_back" => h.keys(&["Home", "down", "down", "down", "a", "b"]),
                // menu rows: Return, Settings, Cheats, Reset, Exit Core
                "game_settings" => h.keys(&["Home", "down", "a", "down", "down"]),
                "game_settings_action" => h.keys(&["Home", "down", "a"]),
                "game_settings_list" => h.keys(&["Home", "down", "a", "down", "right"]),
                "game_settings_long" => h.keys(&["Home", "down", "a", "down", "down", "down", "down"]),
                "game_menu_cheats" => h.keys(&["Home", "down", "down"]),
                "game_cheats_b" => h.keys(&["Home", "down", "down", "a", "down", "b"]),
                "game_cheats_info_b" => h.keys(&["Home", "down", "down", "a", "down", "y", "b"]),
                "game_menu_reset" => h.keys(&["Home", "down", "down", "down"]),
                "game_cheats_b_down" => h.keys(&["Home", "down", "down", "a", "down", "b", "down"]),
                "game_closed" => h.keys(&["Home", "Home"]),
                "game_cheats_home" => h.keys(&["Home", "down", "down", "a", "down", "Home"]),
                "game_cheats_scrolled" => {
                    h.keys(&["Home", "down", "down", "a", "down"]);
                    cheats_page::with(|p| p.tick(1000 + 40 * 40));
                }
                "game_cheats_page2" => h.keys(&["Home", "down", "down", "a", "r", "right", "a"]),
                "game_cheats_info" => h.keys(&["Home", "down", "down", "a", "down", "right", "y"]),
                _ => h.keys(&["Home", "down", "down", "a", "down"]),
            }
        }
        s if s.starts_with("setup") => {
            set_screen(ScreenId::Setup);
            if s.ends_with("_dark") {
                h.dark();
            }
            let name = s.trim_end_matches("_dark");
            let (to_legal, to_end): (&[&str], usize) = (&["a", "a", "a", "a", "a", "a", "a"], 60);
            let downs = |n: usize| {
                h.keys(to_legal);
                for _ in 0..n {
                    h.keys(&["down"]);
                }
            };
            if let Some(rest) = name.strip_prefix("setup_c") {
                // "setup_c<step>[_t<ticks>][_<key>]"
                let mut parts = rest.split('_');
                let step: usize = parts.next().unwrap().parse().unwrap();
                for _ in 0..=step {
                    h.keys(&["a"]);
                }
                for part in parts {
                    match part {
                        "power" => h.keys(&["Power"]),
                        "b" => h.keys(&["b"]),
                        // Home leaves the setup on its last page only.
                        "home" => h.keys(&["Home"]),
                        t => setup_ticks(h, t.strip_prefix('t').unwrap().parse().unwrap()),
                    }
                }
            } else {
                match name {
                    "setup_power" => h.keys(&["Power"]),
                    "setup_legal" => downs(0),
                    // Not before all of it was read.
                    "setup_legal_a" => {
                        downs(0);
                        h.keys(&["a"]);
                    }
                    "setup_legal_down" => downs(1),
                    "setup_legal_down5" => downs(5),
                    "setup_legal_end" => downs(to_end),
                    "setup_legal_past_end" => downs(to_end + 3),
                    "setup_legal_end_up" => {
                        downs(to_end);
                        h.keys(&["up"]);
                    }
                    "setup_legal_up" => {
                        downs(0);
                        h.keys(&["up"]);
                    }
                    "setup_legal_b" => {
                        downs(3);
                        h.keys(&["b"]);
                    }
                    "setup_legal_power" => {
                        downs(2);
                        h.keys(&["Power"]);
                    }
                    "setup_docs" | "setup_docs_a" | "setup_docs_b" | "setup_done" => {
                        downs(to_end);
                        h.keys(&["a"]);
                        match name {
                            "setup_docs_a" => h.keys(&["a"]),
                            // Back on the legal page, from its top.
                            "setup_docs_b" => h.keys(&["b"]),
                            "setup_done" => h.keys(&["Home"]),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        s if s.starts_with("tools") => {
            shell::with(|sh| sh.mounted = s != "tools_usb_nocard" && s != "tools_scan_nocard");
            set_screen(ScreenId::Tools);
            h.sync();
            if s.ends_with("_dark") {
                h.dark();
            }
            match s {
                "tools_scan" | "tools_scan_nocard" => h.keys(&["a"]),
                "tools_scan_running" | "tools_scan_running_power" | "tools_scan_done" | "tools_scan_error"
                | "tools_scan_covers" | "tools_scan_done_new" | "tools_scan_folders" | "tools_folders" | "tools_folders_dark" => {
                    h.keys(&["a", "a"]);
                    tools_screen::with(|screen| {
                        screen.scan_progress(ui::games_scan::Progress {
                            folders: 138,
                            games: 1294,
                            stage: ui::games_scan::Stage::Scanning,
                            made: 0,
                            total: 0,
                        });
                        if s == "tools_scan_done" {
                            screen.scan_finished(Ok(ui::games_scan::Summary { games: 1294, covers: 742, made: 0, icons: 0 }));
                        } else if s == "tools_scan_covers" {
                            screen.scan_progress(ui::games_scan::Progress {
                                folders: 0,
                                games: 340,
                                stage: ui::games_scan::Stage::Covers,
                                made: 12,
                                total: 1294,
                            });
                        } else if s == "tools_scan_done_new" {
                            screen.scan_finished(Ok(ui::games_scan::Summary { games: 1294, covers: 842, made: 100, icons: 2 }));
                        } else if s.contains("folders") {
                            screen.scan_finished(Ok(ui::games_scan::Summary { games: 1294, covers: 842, made: 100, icons: 2 }));
                            let names = [("Top 20", 214), ("Hidden Gems", 31), ("Translations", 18), ("mbc1", 9), ("Homebrew", 7), ("Prototypes", 4)];
                            screen.set_folders(names.iter().map(|&(name, count)| (name.to_string(), count)).collect());
                        } else if s == "tools_scan_error" {
                            screen.scan_finished(Err(ui::games_scan::Error::Memory));
                        }
                    });
                }
                "tools_down" => h.keys(&["down"]),
                "tools_wrap" => h.keys(&["up"]),
                "tools_power" => h.keys(&["down", "Power"]),
                "tools_usb" | "tools_usb_nocard" | "tools_usb_dark" => h.keys(&["down", "a"]),
                "tools_cart" => h.keys(&["down", "down", "a"]),
                "tools_battery" | "tools_battery_dark" => h.keys(&["down", "down", "down", "a"]),
                "tools_battery_values" => {
                    h.keys(&["down", "down", "down", "a"]);
                    // The values are read every 500 ms.
                    assert!(tools_screen::with(|s| s.battery_due(500)));
                    tools_screen::with(|s| s.set_battery(battery()));
                }
                "tools_battery_b" => h.keys(&["down", "down", "down", "a", "b"]),
                _ => {}
            }
            if s.starts_with("tools_folders") {
                h.keys(&["a", "a", "right", "a", "right"]);
                if s.ends_with("_dark") {
                    h.dark();
                }
            }
            if s == "tools_scan_running_power" {
                h.keys(&["Power", "Home", "Select", "a"]);
            }
        }
        s if s.starts_with("about") => {
            if s.contains("docked") {
                shell::with(|sh| sh.dock = Some(("D-0042".into(), "1.2.3".into())));
            }
            set_screen(ScreenId::About);
            h.sync();
            if s.ends_with("_dark") {
                h.dark();
            }
            match s {
                "about_down" => h.keys(&["down"; 5]),
                "about_end" | "about_docked_end" => h.keys(&["down"; 60]),
                "about_up" => {
                    h.keys(&["down"; 60]);
                    h.keys(&["up"; 3]);
                }
                _ => {}
            }
        }
        s if s.starts_with("error") => {
            info_screen::with(|i| i.set_error(match s {
                "error_short" => "No card".into(),
                "error_lines" => "The first line\nand a second one\n\nand a last".into(),
                _ => "Something failed with a message long enough to wrap over more than one line".into(),
            }));
            set_screen(ScreenId::Error);
            h.sync();
            if s.ends_with("_dark") {
                h.dark();
            }
        }
        other => panic!("unknown scene {other}"),
    }
    overlay
}

/// Scenes that must give the same frame: leaving the Cheats page ends where the keys alone would.
const SAME: [(&str, &str); 54] = [
    // The footer opens the existing physical-button power menu.
    ("main_menu+hill+Desktop+footerpower", "main_menu+hill+Desktop+power"),
    ("main_menu+hill+Desktop+footerpower@rev4", "main_menu+hill+Desktop+power@rev4"),
    ("main_menu+hill+Desktop-night+footerpower", "main_menu+hill+Desktop-night+power"),
    ("main_menu+hill+Desktop-night+footerpower@rev4", "main_menu+hill+Desktop-night+power@rev4"),

    ("setup_c0_t10", "setup_c0"),
    ("setup_c1_b", "setup_c0"),
    ("setup_c0_b", "setup"),
    ("setup_c0_home", "setup_c0"),
    ("setup_legal_a", "setup_legal"),
    ("setup_legal_up", "setup_legal"),
    ("setup_legal_past_end", "setup_legal_end"),
    ("setup_legal_b", "setup_c5"),
    ("setup_docs_a", "setup_docs"),
    ("setup_docs_b", "setup_legal"),
    ("setup_done", "main_menu"),
    ("main_menu_tools_up", "main_menu_cores"),
    ("games_letter_back", "games_letter"),
    ("games_b", "easy_menu"),
    ("consoles_b", "easy_menu_consoles"),
    ("consoles_round", "consoles"),
    ("easy_menu_classic", "main_menu"),
    ("easy_menu_nocard_up", "easy_menu_nocard"),
    ("main_menu_settings_up", "main_menu"),
    ("main_menu_nocard_right", "main_menu_nocard"),
    ("main_menu_back_settings", "main_menu_settings"),
    ("main_menu_back_tools", "main_menu_tools"),
    ("main_menu_power_back", "main_menu_tools"),
    ("game_link_partners_pick", "game_link_page_1"),
    ("game_link_partners_b", "game_link_page_1"),
    ("game_link_partners_again", "game_link_partners"),
    ("game_link_back_a", "game_link_focus"),
    ("game_link_home", "game_closed"),
    ("game_link_power_back", "game_link_page_1"),
    ("game_loading_home", "game_loading_33"),
    ("game_room_menu", "game_link_menu"),
    ("game_room_menu_back", "game_room_search"),
    ("game_room_loading", "game_loading_50"),
    ("tools_battery_b", "tools"),
    ("tools_scan_running_power", "tools_scan_running"),
    ("settings_b_choice_b", "settings_b_2"),
    ("settings_b_power_back", "settings_b_2"),
    ("settings_b_date_b", "settings_b_4"),
    ("cores_detail_b", "cores_40"),
    ("files_error_a", "files_40"),
    ("files_ask_b", "files_40"),
    ("files_40_power_back", "files_40"),
    ("game_settings_b", "game_menu_settings"),
    ("game_return", "game_closed"),
    ("game_power_back", "game_menu_settings"),
    ("game_link_back", "game_link_focus"),
    ("game_cheats_b", "game_menu_cheats"),
    ("game_cheats_info_b", "game_cheats"),
    ("game_cheats_home", "game_closed"),
    ("game_cheats_b_down", "game_menu_reset"),
];

/// GB-316: the glyph tables of `draw.rs` must be the ones the generator writes now from the fonts.
/// Exit code 1 otherwise. (Until GB-345 every glyph was also measured against Slint's renderer, which
/// drew the same fonts; the tables have not changed since.)
fn font_check() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut bad = 0;
    for (table, font) in fontgen::TABLES.iter().zip([&ui::draw::FONT12, &ui::draw::FONT10, &ui::draw::FONT12B]) {
        let on_disk = fs::read_to_string(manifest.join("../../src/ui").join(table.file)).unwrap().replace("\r\n", "\n");
        if on_disk != fontgen::generate(table) {
            println!("FONT-CHECK src/ui/{} is not what --gen-font writes", table.file);
            bad += 1;
        }
        println!("FONT-CHECK {}: {} glyphs", table.file, font.chars().count());
    }
    println!("FONT-CHECK {bad} problems");
    if bad != 0 {
        std::process::exit(1);
    }
}

fn run_scene(full: &str, out: &Path) {
    let scene = full.strip_suffix("@rev4").unwrap_or(full);
    if scene != full {
        WIDTH.store(360, Ordering::Relaxed);
        HEIGHT.store(240, Ordering::Relaxed);
    }
    let h = Harness::new();
    let overlay = setup(&h, scene);
    let frame = h.render(overlay);
    frame.write_png(&out.join(format!("{}.png", full.replace('@', "_")))).unwrap();
    let hash = frame.hash();
    let (W, H) = size();
    // After the picture: key stress on the same screen. A panic here fails the scene.
    h.stress(overlay);
    println!("SCENE {full} OK {W}x{H} hash={hash:016x}");
}

/// GB-309: what one screen asks of the heap, at the given UI size. Three phases: building the screen (models,
/// items, first layout and draw), one more full redraw, and walking the list (the key stress).
fn run_alloc(scene: &str, w: usize, h: usize) {
    WIDTH.store(w, Ordering::Relaxed);
    HEIGHT.store(h, Ordering::Relaxed);
    let harness = Harness::new();
    POOLED.store(true, Ordering::Relaxed);
    let _ = harness.render(false);
    let _ = harness.render(false);
    let blocks_before = BLOCKS.load(Ordering::Relaxed) as isize;
    let start = Counting::start();
    let overlay = setup(&harness, scene);
    let _ = harness.render(overlay);
    let build = Counting::stop(start);
    let blocks_built = BLOCKS.load(Ordering::Relaxed) as isize - blocks_before;
    let start = Counting::start();
    let _ = harness.render(overlay);
    let redraw = Counting::stop(start);
    let redraw_big = Counting::big();
    let start = Counting::start();
    harness.stress(overlay);
    let walk = Counting::stop(start);
    let show = |(largest, peak, big, kept): (usize, usize, usize, isize)| {
        format!("largest={largest} peak={peak} over8k={big} kept={kept}")
    };
    println!("ALLOC {scene} {w}x{h} build[{} blocks={blocks_built}] redraw[{} big={redraw_big}] walk[{}]", show(build), show(redraw), show(walk));
}

#[allow(non_snake_case)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = manifest.join("out");
    fs::create_dir_all(&out).unwrap();

    // GB-316: rewrite the glyph table of the firmware's drawing code.
    if args.iter().any(|a| a == "--gen-font") {
        for table in &fontgen::TABLES {
            let path = manifest.join("../../src/ui").join(table.file);
            fs::write(&path, fontgen::generate(table)).unwrap();
            println!("FONT written to {}", path.display());
        }
        return;
    }
    // GB-316: the glyph tables against what the generator writes from the fonts.
    if args.iter().any(|a| a == "--font-check") {
        font_check();
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--alloc-scene") {
        run_alloc(&args[i + 1], args[i + 2].parse().unwrap(), args[i + 3].parse().unwrap());
        return;
    }
    if args.iter().any(|a| a == "--alloc") {
        let exe = std::env::current_exe().unwrap();
        for (w, h) in [(240usize, 160usize), (360, 240)] {
            for scene in ["main_menu", "cores_40", "files_40", "files_300", "files_300_long", "settings", "settings_choice", "settings_b", "tools", "tools_battery", "about", "error",
                          "game_menu", "game_settings", "game_cheats",
                          "gs_action", "gs_checkbox", "gs_list", "gs_action_long", "gs_checkbox_long"] {
                let o = Command::new(&exe).args(["--alloc-scene", scene, &w.to_string(), &h.to_string()]).output().unwrap();
                let text = String::from_utf8_lossy(&o.stdout);
                match text.lines().find(|l| l.starts_with("ALLOC ")) {
                    Some(l) => println!("{l}"),
                    None => println!("ALLOC {scene} {w}x{h} FAIL {}", String::from_utf8_lossy(&o.stderr).lines().find(|l| l.contains("panicked")).unwrap_or("no output")),
                }
            }
        }
        return;
    }
    // GB-323: the cheats grid as it moves in time, one picture per 40 ms, to be looked at before a
    // console test: a long description, then a cell of the last row, then a short one.
    // GB-325: the Cores screen drawn as the console draws it after the first frame (only the lines
    // that changed, through the firmware's renderer) must end as the same picture drawn whole.
    if let Some(i) = args.iter().position(|a| a == "--changes-one") {
        let full = args[i + 1].as_str();
        let scene = full.strip_suffix("@rev4").unwrap_or(full);
        if scene != full {
            WIDTH.store(360, Ordering::Relaxed);
            HEIGHT.store(240, Ordering::Relaxed);
        }
        let h = Harness::new();
        // GB-359: a journey starts where its screen's scene does.
        setup(&h, match scene {
            "journey_easy" => "consoles",
            "journey_classic" => "cores_40",
            other => other,
        });
        let _ = h.render(false);
        let mut frame = h.render_whole();
        let mut bad = 0;
        SENT.store(0, Ordering::Relaxed);
        let steps: &[&str] = if scene.contains("Desktop") && (scene.starts_with("easy") || scene.starts_with("main_menu")) {
            &["b", "right", "left", "down", "up", "Start", "Start", "Start", "right", "a", "b", "b", "Start", "down", "down", "down", "a", "Power", "up", "a", "b",
                "Home", "nocard", "up", "right", "down", "a", "b", "card", "Start", "Start", "right", "a", "b"]
        } else if scene.starts_with("journey") {
            // GB-359: as someone with the console in hand: back to the main menu and in again, a
            // game chosen, loading, started; its menu, the Settings and back, the menu closed and
            // opened, a note over it; out of the game, and the same game once more. GB-357 was
            // found on such a way and on none of the scenes, which start inside a game.
            &[
                "b", "a", "down", "up", "a", "start", "progress", "started", "clock", "Home", "down", "down", "up",
                "clock2", "a", "down", "hold", "right", "left", "a", "up", "vol60", "down", "up", "nolevel", "b", "down", "a",
                "down", "up", "b", "up", "Home", "clock", "Home", "note", "down", "nonote", "down",
                "Power", "Power", "exit", "down", "hold", "up", "b", "right", "left", "a", "hold", "a", "start", "started", "Home", "hold",
                "clock2", "up", "exit", "a", "start", "fail", "a", "b", "b", "a", "Home",
            ]
        } else if scene.starts_with("consoles") || scene.starts_with("games") || scene.starts_with("lists") || scene.starts_with("easy") {
            // GB-358: the Easy menu's screens move sideways too: the carousel of consoles, the
            // letters of Games, the menu's own buttons.
            &[
                "tick", "right", "tick", "right", "left", "left", "left", "tick", "down", "down", "up", "r", "l", "a",
                "tick", "down", "right", "up", "left", "b", "b", "Power", "tick", "Power", "a", "right", "down", "tick",
                "Home", "left", "a",
            ]
        } else if scene.starts_with("game_") {
            // GB-340: the link's page and its list of partners, what the page says changing under
            // them, the power menu over the page, the waiting room coming, changing and hiding
            // under the menu, "Loading..." over it with its bar growing, and the game starting.
            &[
                "down", "a", "down", "b", "down", "a", "link", "dark", "Power", "Power", "up", "up", "a", "b", "Home",
                "room", "room2", "Home", "Home", "loading", "progress", "progress2", "room", "loaded", "noroom", "Home",
                "down", "down", "down", "a", "down", "down", "down", "a", "a", "loading", "progress", "Home", "loaded",
                // GB-341: a bar and the notification while the menu and its Settings change under them.
                "Home", "vol60", "down", "note", "down", "up", "a", "down", "b", "nolevel", "up", "nonote", "Home",
            ]
        } else if scene.starts_with("setup") {
            // GB-344: through the pages and back, what blinks stepping, the power menu over a
            // page, the theme changed, the legal page scrolled to its end, and out.
            &[
                "a", "blink", "blink", "blink", "a", "blink", "b", "b", "a", "a", "a", "blink", "Power", "blink", "Power",
                "a", "a", "blink", "blink", "blink", "blink", "blink", "a", "blink", "dark", "a", "down", "down", "up",
                "a", "Power", "Power", "end", "down", "up", "down", "a", "b", "end", "a", "a", "Home",
            ]
        } else if scene.starts_with("main_menu") {
            // GB-343: around the buttons, the power menu over them, the theme changed, the card
            // taken out and put back, the logo into the status bar and back, to a screen and back.
            &[
                "down", "right", "up", "left", "left", "Power", "down", "Power", "dark", "right", "nocard", "left", "right",
                "down", "right", "up", "card", "up", "logo_bar", "logo_center", "logo_bar", "a", "b", "down", "a", "b", "left", "a", "Home",
            ]
        } else if scene.starts_with("tools_scan") {
            &["scan_progress", "scan_progress", "Power", "Home", "scan_done", "b"]
        } else if scene.starts_with("tools") {
            // The list, the battery read by the clock, back, the card taken out under the USB page.
            &[
                "down", "down", "a", "battery", "battery", "dark", "Power", "Power", "b", "up", "up", "a", "nocard",
                "Power", "Power", "b", "Home",
            ]
        } else if scene.starts_with("about") {
            &["down", "down", "down", "up", "dock", "down", "down", "dark", "Power", "down", "Power", "undock", "up", "b"]
        } else if scene.starts_with("error") {
            &["a", "dark", "Power", "Power", "b"]
        } else if scene.starts_with("settings") {
            // Every kind of row, the date, the choices, the theme changed under the screen, the
            // 12-hour clock, the power menu over the choices.
            &[
                "down", "down", "a", "up", "up", "up", "up", "up", "a", "down", "a", "down", "a", "right", "up", "right",
                "down", "dark", "left", "a", "12h", "a", "b", "down", "a", "up", "up", "a", "Power", "Power", "down",
                "down", "down", "down", "down", "down", "a", "down", "b", "up", "Power", "down", "Power",
            ]
        } else if scene.ends_with("_power") {
            // The power menu has the buttons; the selected row's text still moves under it.
            &["tick", "down", "tick", "up", "tick", "Power", "tick", "down"]
        } else {
            &[
                "tick", "tick", "down", "up", "tick", "down", "tick", "r", "r", "tick", "l", "up", "up", "tick", "a", "tick",
                "down", "b", "b", "Power", "tick", "Power", "Home", "a", "down", "tick",
            ]
        };
        // GB-341: what lies over every screen, coming, changing and going over the scene as it
        // starts and again where its own steps end, and the power menu over all of it.
        const OVER: [&str; 17] = [
            "vol60", "note", "bri20", "chg", "clock", "vol0", "vol100", "Power", "bri100", "nonote", "Power", "notelong",
            "nolevel", "dark", "nobattery", "nonote", "clock2",
        ];
        let steps: Vec<&str> = OVER.iter().chain(steps).chain(&OVER).copied().collect();
        let mut drawn_least = usize::MAX;
        for (n, step) in steps.iter().enumerate() {
            match *step {
                "vol60" | "vol0" | "vol100" | "bri20" | "bri100" => {
                    let which = if step.starts_with("vol") { chrome::Level::Volume } else { chrome::Level::Brightness };
                    chrome::with(|c| {
                        c.set_level(which, step[3..].parse().unwrap());
                        c.show_level(Some(which));
                    });
                }
                "nolevel" => chrome::with(|c| c.show_level(None)),
                "note" => chrome::with(|c| c.set_note(Some("Saved state 1".into()))),
                "notelong" => chrome::with(|c| c.set_note(Some("Firmware updated to 1.2.3".into()))),
                "nonote" => chrome::with(|c| c.set_note(None)),
                "chg" => chrome::with(|c| c.set_battery(100, true)),
                "nobattery" => chrome::with(|c| c.set_battery(7, false)),
                "clock" => chrome::with(|c| c.set_clock("9:05 PM")),
                "clock2" => chrome::with(|c| c.set_clock("12:35")),
                "tick" => cores_screen::with(|s| s.tick(1000 + 40 * 17)),
                "dark" => h.dark(),
                "scan_progress" => tools_screen::with(|s| s.scan_progress(ui::games_scan::Progress {
                    folders: n as u32,
                    games: n as u32 * 100,
                    stage: ui::games_scan::Stage::Scanning,
                    made: 0,
                    total: 0,
                })),
                "scan_done" => tools_screen::with(|s| s.scan_finished(Ok(ui::games_scan::Summary {
                    games: 1294, covers: 742, made: 0, icons: 0 }))),
                "battery" => {
                    let due = tools_screen::with(|s| s.battery_due(500));
                    if due {
                        tools_screen::with(|s| s.set_battery(tools_screen::Battery { level: n as f32, ..battery() }));
                    }
                }
                "nocard" => shell::with(|s| s.mounted = false),
                "card" => shell::with(|s| s.mounted = true),
                "blink" => setup_screen::with(|s| s.tick(setup_screen::TICK_MS)),
                "end" => {
                    for _ in 0..80 {
                        h.press("down");
                    }
                }
                "logo_bar" => shell::with(|s| s.logo = ui::logo::Place::Bar),
                "logo_center" => shell::with(|s| s.logo = ui::logo::Place::Center),
                // As the firmware's `CoreLoading` and `EnterGame` messages, and its `exit`.
                "start" | "started" => {
                    let (w, hh) = size();
                    route::enter_game(&mut Stub, true, *step == "start", Rect::new(0, 0, w as i32, hh as i32));
                    if *step == "start" {
                        loading(0.0);
                    } else {
                        // What the worker answers when the menu's Settings open.
                        SETTINGS.with(|v| v.replace(core_settings()));
                        let actions = game_screen::with(|g| g.set_loading(false));
                        carry_out(actions);
                    }
                }
                "exit" => {
                    game_screen::with(|g| g.leave());
                    set_screen(ScreenId::Cores);
                }
                // A button held: the events the console repeats (`buttons.rs`), without a release.
                "hold" => {
                    let (w, hh) = size();
                    let down = Pad::Key(game_screen::Key::Down);
                    for _ in 0..3 {
                        ROUTER.with(|r| r.borrow_mut().button(&mut Stub, down, true, true, Rect::new(0, 0, w as i32, hh as i32), w == 240));
                    }
                }
                // As the firmware's `CoreLoadError` after "Loading..." was shown (GB-364).
                "fail" => route::load_error(&mut Stub, "The game could not be read".into()),
                "dock" => {
                    shell::with(|s| s.dock = Some(("D-0042".into(), "1.2.3".into())));
                }
                "undock" => shell::with(|s| s.dock = None),
                "12h" => shell::with(|s| s.time_24h = false),
                "link" => link_view("Connected to \"GAMEBUB 1A2B\"", "Channel: 6", true, true),
                "room" => room("Looking for another console", &["On the other console start:", "Tetris"], "B: Exit", true, false),
                "room2" => room("Found GAMEBUB 1A2B", &["Tetris", "Play together?"], "A: Play together · B: Exit", true, true),
                "noroom" => game_pages::with(|p| p.set_room(None)),
                "loading" => loading(0.0),
                "progress" => loading(0.4),
                "progress2" => loading(0.9),
                "loaded" => {
                    // As the firmware's `EnterGame` at the end of a loading.
                    let (w, hh) = size();
                    let actions = game_screen::with(|g| g.enter(true, ui::draw::Rect::new(0, 0, w as i32, hh as i32)));
                    carry_out(actions);
                }
                key => h.press(key),
            }
            let before = LINES.load(Ordering::Relaxed);
            h.render_changes(&mut frame);
            let drawn = LINES.load(Ordering::Relaxed) - before;
            if drawn > 0 {
                drawn_least = drawn_least.min(drawn);
            }
            if std::env::var_os("UI_SHOW_LINES").is_some() {
                let shown = shell::with(|s| s.screen());
                println!("CHANGES {scene} step {n} ({step}): {drawn} pieces of lines drawn, {shown:?}");
            }
            // GB-358: with nothing changed since, the next frame draws nothing. A screen that
            // asks for its lines on every pass shows the right picture and is slow on the console.
            let before = LINES.load(Ordering::Relaxed);
            h.render_changes(&mut frame);
            let idle = LINES.load(Ordering::Relaxed) - before;
            if idle > 0 {
                bad += 1;
                println!("CHANGES {scene} step {n} ({step}): {idle} pieces of lines drawn again with nothing changed");
            }
            let whole = h.render_whole();
            if frame.pixels != whole.pixels {
                bad += 1;
                let (w, _) = size();
                let at = frame.pixels.iter().zip(&whole.pixels).position(|(a, b)| a != b).unwrap();
                let last = frame.pixels.iter().zip(&whole.pixels).rposition(|(a, b)| a != b).unwrap();
                println!("CHANGES {scene} step {n} ({step}): differs from line {} column {} to line {} column {}", at / w, at % w, last / w, last % w);
                if let Some(dir) = std::env::var_os("UI_CHANGES_OUT") {
                    let dir = Path::new(&dir);
                    frame.write_png(&dir.join(format!("{scene}_{n}_changes.png"))).unwrap();
                    whole.write_png(&dir.join(format!("{scene}_{n}_whole.png"))).unwrap();
                }
                frame.pixels.copy_from_slice(&whole.pixels);
            }
        }
        // "least": the fewest pieces of lines a frame drew; a number near the screen's height would
        // mean every frame was a whole one and the check proved nothing.
        println!("CHANGES {full} steps={} least={drawn_least} sent={} bad={bad}", steps.len(), SENT.load(Ordering::Relaxed));
        std::process::exit(if bad == 0 { 0 } else { 1 });
    }
    // GB-358: every scene, and what its steps cost. The pixels each scene sent are kept in
    // `changes.txt`: a screen that starts to draw more than it did (a whole frame where a row
    // changed) shows the same pictures and fails here. `--changes-update` writes the file.
    let update = args.iter().any(|a| a == "--changes-update");
    if update || args.iter().any(|a| a == "--changes") {
        let exe = std::env::current_exe().unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("changes.txt");
        let known: std::collections::HashMap<String, usize> = fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once(' ').and_then(|(scene, sent)| Some((scene.to_string(), sent.parse().ok()?))))
            .collect();
        let mut bad = 0;
        let mut table = String::new();
        for scene in SCENES.iter().chain(&["journey_classic", "journey_easy"]) {
            let o = Command::new(&exe).args(["--changes-one", scene]).output().unwrap();
            let text = String::from_utf8_lossy(&o.stdout);
            for line in text.lines().filter(|l| l.starts_with("CHANGES ")) {
                println!("{line}");
            }
            if !o.status.success() {
                bad += 1;
                if !text.contains("bad=") {
                    println!("CHANGES {scene} FAIL {}", String::from_utf8_lossy(&o.stderr).lines().find(|l| l.contains("panicked")).unwrap_or("no output"));
                }
                continue;
            }
            let sent: usize = text.split("sent=").nth(1).and_then(|t| t.split(' ').next()).and_then(|t| t.parse().ok()).unwrap_or(0);
            table.push_str(&format!("{scene} {sent}\n"));
            if !update {
                match known.get(*scene).or_else(|| DESKTOP_CHANGES.iter().find(|(name, _)| name == scene).map(|(_, sent)| sent)) {
                    Some(&before) if sent > before + before / 20 => {
                        bad += 1;
                        println!("CHANGES {scene} sends {sent} pixels, {before} before");
                    }
                    Some(_) => {}
                    None => {
                        bad += 1;
                        println!("CHANGES {scene} is not in changes.txt (--changes-update)");
                    }
                }
            }
        }
        if update {
            fs::write(&path, table).unwrap();
        }
        println!("CHANGES-RESULT scenes={} bad={bad}", SCENES.len() + 2);
        std::process::exit(if bad == 0 { 0 } else { 1 });
    }
    // GB-325: the file list and the list of cores as they move in time, one picture per 40 ms: a long
    // file name on the selected row, a short one, then a core with a long name.
    if let Some(i) = args.iter().position(|a| a == "--animate-lists") {
        let out = PathBuf::from(&args[i + 1]);
        std::fs::create_dir_all(&out).unwrap();
        let h = Harness::new();
        let mut n = 0;
        for (scene, steps) in [("files_40", &[(&[][..], 260), (&["down"][..], 40)][..]), ("cores_40_long", &[(&[][..], 220)][..])] {
            setup(&h, scene);
            for (keys, frames) in steps {
                h.keys(keys);
                for _ in 0..*frames {
                    h.render(false).write_png(&out.join(format!("f{n:03}.png"))).unwrap();
                    cores_screen::with(|s| s.tick(40));
                    n += 1;
                }
            }
        }
        println!("ANIMATE frames={n}");
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--animate") {
        let out = PathBuf::from(&args[i + 1]);
        std::fs::create_dir_all(&out).unwrap();
        let h = Harness::new();
        let overlay = setup(&h, "game_cheats");
        let mut n = 0;
        for (keys, frames) in [(&[][..], 200), (&["down", "right"][..], 150), (&["right"][..], 50)] {
            h.keys(keys);
            for _ in 0..frames {
                h.render(overlay).write_png(&out.join(format!("f{n:03}.png"))).unwrap();
                cheats_page::with(|p| p.tick(40));
                n += 1;
            }
        }
        println!("ANIMATE frames={n}");
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--paint-time") {
        let full = &args[i + 1];
        let scene = full.strip_suffix("@rev4").unwrap_or(full);
        if scene != full {
            WIDTH.store(360, Ordering::Relaxed);
            HEIGHT.store(240, Ordering::Relaxed);
        }
        let harness = Harness::new();
        setup(&harness, scene);
        let _ = harness.render(false);
        let (w, h) = size();
        let colors = frame::colors();
        let mut line = vec![Argb1555::default(); w];
        for _ in 0..10 {
            for y in 0..h { frame::paint_line(y as i32, 0, &mut line, &colors); }
        }
        let count = Counting::start();
        let start = std::time::Instant::now();
        for _ in 0..500 {
            for y in 0..h {
                frame::paint_line(y as i32, 0, std::hint::black_box(&mut line), &colors);
                std::hint::black_box(&line);
            }
        }
        let ns = start.elapsed().as_nanos() / (500 * h) as u128;
        let (largest, peak, _, kept) = Counting::stop(count);
        println!("PAINT {full} {w}x{h} ns_per_line={ns} largest_alloc={largest} peak_alloc={peak} kept={kept}");
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--scene") {
        run_scene(&args[i + 1], &out);
        return;
    }

    let compare = args.iter().position(|a| a == "--compare").map(|i| PathBuf::from(&args[i + 1]));
    let write_ref = args.iter().any(|a| a == "--write-reference");
    let exe = std::env::current_exe().unwrap();
    let mut lines = Vec::new();
    let mut failed = Vec::new();
    // Several at a time, each in its own process; the results in the order of the list.
    let at_once = std::thread::available_parallelism().map_or(1, |n| n.get().min(10));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done: Vec<std::sync::OnceLock<std::process::Output>> = SCENES.iter().map(|_| Default::default()).collect();
    std::thread::scope(|threads| {
        for _ in 0..at_once {
            threads.spawn(|| loop {
                let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(scene) = SCENES.get(n) else { break };
                let _ = done[n].set(Command::new(&exe).args(["--scene", scene]).output().unwrap());
            });
        }
    });
    for (scene, o) in SCENES.iter().zip(&done) {
        let o = o.get().unwrap();
        let text = String::from_utf8_lossy(&o.stdout);
        match text.lines().find(|l| l.starts_with("SCENE ")) {
            Some(l) if o.status.success() => {
                println!("{l}");
                lines.push(l.to_string());
            }
            _ => {
                let err = String::from_utf8_lossy(&o.stderr);
                let why = err.lines().find(|l| l.contains("panicked") || l.contains("Recursion")).unwrap_or("no output");
                let detail = err.lines().skip_while(|l| !l.contains("panicked")).nth(1).unwrap_or("");
                println!("SCENE {scene} FAIL {why} {detail}");
                failed.push(scene.to_string());
            }
        }
    }

    let mut differ = Vec::new();
    let hash = |name: &str| {
        lines.iter().find(|l| l.split_whitespace().nth(1) == Some(name)).and_then(|l| l.split_whitespace().last().map(str::to_string))
    };
    for (a, b) in SAME {
        if hash(a).is_none() || hash(a) != hash(b) {
            println!("DIFF {a} is not the frame of {b}");
            differ.push(format!("{a} (not as {b})"));
        }
    }
    if let Some(dir) = compare {
        let dir = if dir.is_absolute() { dir } else { std::env::current_dir().unwrap().join(dir) };
        let reference = fs::read_to_string(dir.join("reference.txt")).expect("reference.txt");
        for l in &lines {
            let name = l.split_whitespace().nth(1).unwrap();
            match reference.lines().find(|r| r.split_whitespace().nth(1) == Some(name)) {
                Some(r) if r.trim() == l.trim() => {}
                Some(_) => differ.push(format!("{name} (changed)")),
                None => differ.push(format!("{name} (not in the reference)")),
            }
        }
        for d in &differ {
            println!("DIFF {d}");
        }
    }
    if write_ref {
        let dir = manifest.join("reference");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("reference.txt"), lines.join("\n") + "\n").unwrap();
        println!("reference written: {} scenes", lines.len());
    }
    println!("RESULT scenes={} failed={} differ={}", lines.len(), failed.len(), differ.len());
    if !failed.is_empty() || !differ.is_empty() {
        std::process::exit(1);
    }
}
