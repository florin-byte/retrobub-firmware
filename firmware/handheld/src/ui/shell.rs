//! What the UI knows as a whole (GB-345; until then Slint's globals held it): which screen is
//! shown, whether the main menu still shows the boot animation through itself, the theme's
//! colors, and the few facts about the console that screens show.

use core::cell::RefCell;

use super::draw::Pixel;
use super::widgets::Colors;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScreenId {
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

/// The UI's colors: red, green, blue. The two text colors that are mixed over what is under them
/// have an opacity too.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Theme {
    /// The background of a screen
    pub bg: [u8; 3],
    /// Menus, checkboxes, focused buttons
    pub surface: [u8; 3],
    /// Buttons without the focus
    pub surface_alt: [u8; 3],
    /// Text without a color of its own
    pub fg: [u8; 4],
    /// Text with a color of its own
    pub text: [u8; 3],
    /// Unselected / inactive text, checkbox marks
    pub text_dim: [u8; 3],
    /// Secondary text (a core's author) and the arrows of subpages
    pub text_secondary: [u8; 3],
    /// Borders, scrollbars, progress bars
    pub border: [u8; 3],
    /// Borders of buttons without the focus
    pub border_dim: [u8; 3],
    /// The selected row of a list
    pub highlight: [u8; 3],
    /// The status bar: its text and its background
    pub status_fg: [u8; 4],
    pub status_bg: [u8; 3],
    /// The pictures of the button hints
    pub icon: [u8; 3],
    /// The logo of the main menu: its face and its shadow
    pub logo_face: [u8; 3],
    pub logo_shadow: [u8; 3],
    /// The volume / brightness bars: the level, the picture and the track
    pub level: [u8; 3],
    pub icon_dim: [u8; 3],
    pub track: [u8; 3],
}

/// How bright a color is, 0 to 255.
fn luma([r, g, b]: [u8; 3]) -> u32 {
    (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000
}

impl Theme {
    /// The text color of the two original themes: almost opaque black, or white.
    pub const FG_LIGHT: [u8; 4] = [0x00, 0x00, 0x00, 0xE6];
    pub const FG_DARK: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];

    /// The light Game Bub theme.
    pub const LIGHT: Theme = Theme {
        bg: [0xE8, 0xE8, 0xE8],
        surface: [0xFF, 0xFF, 0xFF],
        surface_alt: [0xEE, 0xEE, 0xEE],
        fg: Self::FG_LIGHT,
        text: [0x00, 0x00, 0x00],
        text_dim: [0x80, 0x80, 0x80],
        text_secondary: [0x66, 0x66, 0x66],
        border: [0x00, 0x00, 0x00],
        border_dim: [0x80, 0x80, 0x80],
        highlight: [0xBB, 0xBB, 0xBB],
        status_fg: Self::FG_LIGHT,
        status_bg: [0xCC, 0xCC, 0xCC],
        icon: [0x33, 0x33, 0x33],
        logo_face: [0x81, 0x0F, 0x97],
        logo_shadow: [0x5B, 0x0B, 0x6A],
        level: [0x33, 0x33, 0x33],
        icon_dim: [0xAA, 0xAA, 0xAA],
        track: [0xD3, 0xD3, 0xD3],
    };

    /// The colors as the screens draw with them. A text color that is not opaque is mixed over
    /// each background it is used on.
    pub fn colors<P: Pixel>(&self) -> Colors<P> {
        let solid = |c: [u8; 3]| P::from_rgb(c[0], c[1], c[2]);
        let over = |base: P, c: [u8; 4]| base.blend([c[0], c[1], c[2]], c[3]);
        let (bg, surface, highlight) = (solid(self.bg), solid(self.surface), solid(self.highlight));
        Colors {
            bg,
            surface,
            surface_alt: solid(self.surface_alt),
            highlight,
            border: solid(self.border),
            border_dim: solid(self.border_dim),
            text: solid(self.text),
            text_dim: solid(self.text_dim),
            text_secondary: solid(self.text_secondary),
            icon: solid(self.icon),
            fg: over(bg, self.fg),
            fg_highlight: over(highlight, self.fg),
            fg_surface: over(surface, self.fg),
            logo_face: solid(self.logo_face),
            logo_shadow: solid(self.logo_shadow),
            fg_accent: solid(if luma(self.logo_face) > 140 { [0; 3] } else { [0xFF; 3] }),
            fg_rgba: self.fg,
            status_bg: solid(self.status_bg),
            status_fg: over(solid(self.status_bg), self.status_fg),
            icon_dim: solid(self.icon_dim),
            border_rgb: self.border,
            surface_rgb: self.surface,
            track_rgb: self.track,
            level_rgb: self.level,
        }
    }
}

pub struct Shell {
    screen: ScreenId,
    transparent: bool,
    pub theme: Theme,
    /// A card is in the console.
    pub mounted: bool,
    /// The clock is shown with 24 hours.
    pub time_24h: bool,
    /// GB-350: the Easy menus (a setting), not the Classic ones.
    pub easy: bool,
    /// The dock the console sits in: its serial number and its firmware.
    pub dock: Option<(String, String)>,
    pub hardware_serial: String,
    pub hardware_version: String,
    pub firmware_version: String,
}

impl Shell {
    pub const fn new() -> Self {
        Shell {
            screen: ScreenId::MainMenu,
            // The UI starts over the boot animation of the FPGA.
            transparent: true,
            theme: Theme::LIGHT,
            mounted: true,
            time_24h: false,
            easy: false,
            dock: None,
            hardware_serial: String::new(),
            hardware_version: String::new(),
            firmware_version: String::new(),
        }
    }

    pub fn screen(&self) -> ScreenId {
        self.screen
    }

    /// Nothing of the UI's own background is drawn: at boot the main menu shows the logo
    /// animation of the FPGA through itself; a game and the first page of the tutorial are seen
    /// through the UI too.
    pub fn transparent(&self) -> bool {
        self.transparent
    }

    /// Show a screen. Coming back to the main menu, it has its own background from then on.
    pub fn set_screen(&mut self, screen: ScreenId) {
        self.screen = screen;
        self.transparent = matches!(screen, ScreenId::Game | ScreenId::Setup);
    }

    /// The boot animation is over: the main menu draws its own background and logo (as it does
    /// after any other screen was shown).
    pub fn end_boot_transparency(&mut self) {
        if self.screen == ScreenId::MainMenu {
            self.transparent = false;
        }
    }
}

thread_local! {
    static SHELL: RefCell<Shell> = const { RefCell::new(Shell::new()) };
}

/// The shell of the UI thread.
pub fn with<R>(f: impl FnOnce(&mut Shell) -> R) -> R {
    SHELL.with(|s| f(&mut s.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_is_transparent_until_the_boot_ends_or_it_is_left() {
        let mut s = Shell::new();
        assert_eq!((s.screen(), s.transparent()), (ScreenId::MainMenu, true));
        s.end_boot_transparency();
        assert!(!s.transparent());

        let mut s = Shell::new();
        s.set_screen(ScreenId::Cores);
        assert!(!s.transparent());
        s.set_screen(ScreenId::MainMenu);
        assert!(!s.transparent());
    }

    #[test]
    fn a_game_and_the_tutorial_are_seen_through() {
        let mut s = Shell::new();
        for screen in [ScreenId::Game, ScreenId::Setup] {
            s.set_screen(screen);
            assert!(s.transparent());
            // Only the main menu's transparency ends with the boot animation.
            s.end_boot_transparency();
            assert!(s.transparent());
        }
    }

    #[test]
    fn a_text_color_that_is_not_opaque_is_mixed_over_its_background() {
        let mut theme = Theme::LIGHT;
        let colors: Colors<u8> = theme.colors();
        // The test pixel keeps the red of a color more opaque than not.
        assert_eq!((colors.bg, colors.fg, colors.status_bg, colors.status_fg), (0xE8, 0x00, 0xCC, 0x00));
        theme.fg = [0x40, 0, 0, 0x20];
        let colors: Colors<u8> = theme.colors();
        assert_eq!((colors.fg, colors.fg_surface, colors.fg_highlight), (0xE8, 0xFF, 0xBB));
        assert_eq!(colors.fg_rgba, [0x40, 0, 0, 0x20]);
    }
}
