//! The themes of the firmware: their names in the Settings, their colors and their styles
//! (`look.rs`).

use super::card_theme::{ThemeColors, LOGO_FACE, LOGO_SHADOW};
use super::look::{self, Style};
use super::shell::Theme;

/// Theme names, as shown in Settings. GB-434: Card only when its file can be used.
pub const THEME_NAMES: &[&str] = &["Game Bub", "DMG", "GBC", "GBA", "NES", "Sky", "Royal", "Glass", "Picnic", "Desktop"];
pub const CARD_THEME_NAMES: &[&str] = &["Game Bub", "DMG", "GBC", "GBA", "NES", "Sky", "Royal", "Glass", "Picnic", "Desktop", "Card"];

/// GB-437: what `UI_THEME` says for the card's theme. Saved by v0.8.0, before the themes that are
/// in the list after Sky: those are saved as 7 and more.
pub const CARD_THEME: i32 = 6;

/// The value of `UI_THEME` for a place in the list of the Settings.
pub fn theme_at(place: i32) -> i32 {
    match place {
        ..CARD_THEME => place,
        _ if place == THEMES.len() as i32 => CARD_THEME,
        _ => place + 1,
    }
}

/// The place in the list of a value of `UI_THEME`.
pub fn theme_place(theme: i32) -> i32 {
    match theme {
        ..CARD_THEME => theme,
        CARD_THEME => THEMES.len() as i32,
        _ => theme - 1,
    }
}

/// The colors of a value of `UI_THEME` other than Card, and its style.
pub(crate) fn built_in(theme: i32, dark: bool) -> (&'static ThemeColors, &'static Style) {
    let (light_colors, dark_colors) = usize::try_from(theme_place(theme)).ok().and_then(|i| THEMES.get(i)).unwrap_or(&THEMES[0]);
    let style = match theme {
        1 => (&look::DMG, &look::DMG_NIGHT),
        2 => (&look::GBC, &look::GBC_NIGHT),
        3 => (&look::GBA, &look::GBA_NIGHT),
        4 => (&look::NES, &look::NES_NIGHT),
        5 => (&look::SKY, &look::SKY_NIGHT),
        7 => (&look::ROYAL, &look::ROYAL_NIGHT),
        8 => (&look::GLASS, &look::GLASS_NIGHT),
        9 => (&look::PICNIC, &look::PICNIC_NIGHT),
        10 => (&look::DESKTOP, &look::DESKTOP_NIGHT),
        _ => (&look::GAME_BUB, &look::GAME_BUB_NIGHT),
    };
    if dark { (dark_colors, style.1) } else { (light_colors, style.0) }
}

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
    // GameBub
    (
        ThemeColors {
            status_fg: 0x161616, logo_face: 0x59207E,
            ..console_theme(0xF8F8F8, 0xFFFFFF, 0xE7E7E7, 0x161616, 0x656565, 0xA8A8A8, 0xA0A0A0,
                0xB499C5, 0xDEDEDE, 0x59207E, 0x656565, 0xD2D2D2)
        },
        ThemeColors {
            status_fg: 0xF2F2F2, logo_face: 0xD4B4E5,
            ..console_theme(0x303030, 0x333333, 0x262626, 0xF2F2F2, 0x9B9B9B, 0x606060, 0x707070,
                0x602487, 0x303030, 0xD4B4E5, 0x9B9B9B, 0x484848)
        },
    ),
    // DMG
    (
        ThemeColors {
            status_fg: 0x182818, logo_face: 0x182818,
            ..console_theme(0xE0E8A8, 0xE0E8A8, 0xE0E8A8, 0x182818, 0x546243, 0x182818, 0x8C986B,
                0x869267, 0xA8B85A, 0x182818, 0x546243, 0xA8B85A)
        },
        ThemeColors {
            status_fg: 0xE0E8A8, logo_face: 0xE0E8A8,
            ..console_theme(0x182818, 0x182818, 0x182818, 0xE0E8A8, 0x869267, 0xA8B85A, 0x5A6847,
                0x596936, 0x182818, 0xA8B85A, 0x869267, 0x506838)
        },
    ),
    // GBC
    (
        ThemeColors {
            status_fg: 0xFFFFFF, logo_face: 0x99E4DD,
            ..console_theme(0xC6F5EE, 0xDCFDFC, 0x9CE2DB, 0x073A47, 0x2D5F68, 0x126875, 0x6A9B9E,
                0x73B2B7, 0x0D6073, 0x126875, 0x2D5F68, 0x50B8B8)
        },
        ThemeColors {
            status_fg: 0xC9FCF4, logo_face: 0x87E6DD,
            ..console_theme(0x103844, 0x123E49, 0x0A2B37, 0xC9FCF4, 0x7FAEAE, 0x287582, 0x537F84,
                0x0A5869, 0x0C3441, 0x62EEE0, 0x7FAEAE, 0x245E6B)
        },
    ),
    // GBA
    (
        ThemeColors {
            status_fg: 0xFFFFFF, logo_face: 0xB9AAEC,
            ..console_theme(0xE7DDFC, 0xF2ECFF, 0xCFBFEB, 0x251747, 0x564974, 0x30205D, 0x9084AA,
                0x9B8EBF, 0x3D2D75, 0x493784, 0x564974, 0xAA94D0)
        },
        ThemeColors {
            status_fg: 0xF2ECFF, logo_face: 0xC6ABEF,
            ..console_theme(0x2B1F47, 0x30234F, 0x201638, 0xE9DDFF, 0x9D91B5, 0x6D5595, 0x6F6389,
                0x533D83, 0x231745, 0xC6ABEF, 0x9D91B5, 0x594370)
        },
    ),
    // NES
    (
        ThemeColors {
            status_fg: 0xF7F7EF, logo_face: 0xA51620,
            ..console_theme(0xE4E4DD, 0xF1F1EB, 0xCACBC2, 0x252821, 0x4B4E47, 0x575A51, 0x888A83,
                0xCF8B8C, 0x393B36, 0x94151E, 0x4B4E47, 0xADB0A4)
        },
        ThemeColors {
            status_fg: 0xFFFFFF, logo_face: 0xFF666D,
            ..console_theme(0x31342C, 0x373A32, 0x272A22, 0xF1F1E7, 0xA4A59C, 0x777B6A, 0x76786F,
                0xB51E29, 0xA81A25, 0xF06469, 0xA4A59C, 0x555B4A)
        },
    ),
    // Sky
    (
        ThemeColors {
            status_fg: 0xFFFFFF, logo_face: 0xF7FDFF,
            ..console_theme(0xF7FDFF, 0xFFFFFF, 0xD9EFFA, 0x15354B, 0x4E6778, 0x8FC5E0, 0x92A3AE,
                0xFFDF65, 0x1D638F, 0x15557D, 0x4E6778, 0xB5D9EA)
        },
        ThemeColors {
            status_fg: 0xFFFFFF, logo_face: 0xF7FDFF,
            ..console_theme(0x1C5578, 0x205C80, 0x144565, 0xFFFFFF, 0xC6D5DD, 0x31769C, 0x82A2B5,
                0x82936F, 0x104060, 0xFFE064, 0xC6D5DD, 0x3A7294)
        },
    ),
    // GB-437. Royal: a desktop of 2001: glossy blue bars, cream boxes, a green button, orange marks.
    (
        ThemeColors {
            status_fg: 0xFFFFFF,
            logo_face: 0x2160E8,
            logo_shadow: 0x102A5C,
            ..console_theme(0xF4EEDD, 0xFFFDF2, 0xE8DFC8, 0x17294A, 0x43516A, 0x153B83, 0x8E99AE,
                0xA9C4F5, 0x2160E8, 0x2160E8, 0x43516A, 0xC9BEA3)
        },
        ThemeColors {
            status_fg: 0xF2EBD9,
            logo_face: 0x5B8DF0,
            logo_shadow: 0x101E3B,
            ..console_theme(0x2B3040, 0x34394A, 0x252B3A, 0xF2EBD9, 0xBEC7D8, 0x688CCA, 0x596278,
                0x274C98, 0x23458D, 0xEFA04B, 0x8E98AC, 0x485166)
        },
    ),
    // GB-437. Glass: pale panes the wallpaper is seen through, aqua buttons, green marks.
    (
        ThemeColors {
            status_fg: 0xF4FDFF,
            logo_face: 0x20AABB,
            logo_shadow: 0x103346,
            ..console_theme(0xE4F6FB, 0xF4FDFF, 0xD5EFF7, 0x103346, 0x2B5A70, 0x497E95, 0x8FB4C4,
                0x69DFEA, 0x326D86, 0x20AABB, 0x2B5A70, 0xB9DCE6)
        },
        ThemeColors {
            status_fg: 0xD5EAF4,
            logo_face: 0x69DFEA,
            logo_shadow: 0x071626,
            ..console_theme(0x24465E, 0x40667D, 0x1D3D56, 0xD5EAF4, 0xA9C8D6, 0x668CA0, 0x4B7086,
                0x225C74, 0x1D3D56, 0x9FCF70, 0xA9C8D6, 0x102A40)
        },
    ),
    // GB-437. Picnic: cream cartridges with pine outlines and an apricot selection.
    (
        ThemeColors {
            status_fg: 0x243E34,
            logo_face: 0xF0B855,
            logo_shadow: 0x243E34,
            ..console_theme(0xF4E6BF, 0xFFF3D1, 0xE8D8AC, 0x243E34, 0x526651, 0x243E34, 0xA3AC86,
                0xFFD879, 0xFFF3D1, 0xE08A1E, 0x526651, 0xC6C9A0)
        },
        ThemeColors {
            status_fg: 0xF5E9C9,
            logo_face: 0xD7B466,
            logo_shadow: 0x13271F,
            ..console_theme(0x293F35, 0x304A40, 0x23392F, 0xF5E9C9, 0xBBC6A6, 0x8EA588, 0x587160,
                0xB78B48, 0x304A40, 0xD7B466, 0x8EA588, 0x1B3028)
        },
    ),
    // Desktop keeps its body colors opaque, even over a busy wallpaper.
    (
        ThemeColors {
            status_fg: 0xFFFFFF, logo_face: 0x194B9C,
            ..console_theme(0xE8E8D8, 0xFFFFFF, 0xD6E7FF, 0x172640, 0x43516A, 0x194B9C, 0x71849B,
                0x194B9C, 0x194B9C, 0x194B9C, 0x43516A, 0xDEE7F7)
        },
        ThemeColors {
            status_fg: 0xFFFFFF, logo_face: 0xADC7EE,
            ..console_theme(0x212936, 0x29313E, 0x39495E, 0xF5F4E9, 0xCED7E4, 0x8EA6C6, 0x71849B,
                0x194B9C, 0x153366, 0xADC7EE, 0xCED7E4, 0x43516A)
        },
    ),
];

/// The colors of the UI for a value of `UI_THEME` other than Card.
pub fn theme(theme: i32, dark: bool) -> Theme {
    let (colors, style) = built_in(theme, dark);
    let c = |rgb: u32| [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8];
    let opaque = |rgb: u32| [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 0xFF];
    Theme {
        bg: c(colors.bg),
        surface: c(colors.surface),
        surface_alt: c(colors.surface_alt),
        fg: opaque(colors.fg),
        text: c(colors.text),
        text_dim: c(colors.text_dim),
        text_secondary: c(colors.text_secondary),
        border: c(colors.border),
        border_dim: c(colors.border_dim),
        highlight: c(colors.highlight),
        status_fg: opaque(colors.status_fg),
        status_bg: c(colors.status_bg),
        icon: c(colors.icon),
        logo_face: c(colors.logo_face),
        logo_shadow: c(colors.logo_shadow),
        level: c(colors.level),
        icon_dim: c(colors.icon_dim),
        track: c(colors.track),
        style: Some(style),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_theme_is_the_one_that_was_chosen() {
        assert_eq!(THEME_NAMES.len(), THEMES.len());
        assert_eq!(CARD_THEME_NAMES[..THEMES.len()], *THEME_NAMES);
        for place in 0..CARD_THEME_NAMES.len() as i32 {
            assert_eq!(theme_place(theme_at(place)), place);
        }
        // As v0.8.0 and v0.9.0 saved them.
        assert_eq!(theme_at(5), 5);
        assert_eq!(CARD_THEME_NAMES[theme_place(6) as usize], "Card");
        assert_eq!(built_in(7, false).1, &look::ROYAL);
        // Without the card's file, and what no version has saved.
        for theme in [6, -1, 99] {
            assert_eq!(built_in(theme, false), (&THEMES[0].0, &look::GAME_BUB));
        }
    }
}
