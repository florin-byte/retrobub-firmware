//! GB-438: a little home desktop. Geometry and art are calculated for the current line.
use super::draw::{Pixel, Rect, Span, FONT10, FONT12, FONT12B};
use super::game_screen::Key;
use super::look::{self, Look, Paint, Style};
use super::main_menu_screen::Button;
use super::{logo, widgets::Colors};

#[path = "desktop_icons.rs"]
mod art;
pub const TASKBAR: i32 = 18;
const ITEMS: [(Button, &str, usize); 6] = [
    (Button::Games, "Games", 0), (Button::Cores, "Consoles", 1),
    (Button::Cart, "Cartridge", 2), (Button::Settings, "Settings", 3),
    (Button::Tools, "Tools", 4), (Button::Power, "Power", 5),
];

pub fn is(look: Look) -> bool {
    look.style().is_some_and(|s| core::ptr::eq(s, &look::DESKTOP) || core::ptr::eq(s, &look::DESKTOP_NIGHT))
}

pub fn night(style: &Style) -> bool { core::ptr::eq(style, &look::DESKTOP_NIGHT) }

/// One row of an original four-bit object. Tables are in flash; no decoded picture is kept.
#[inline(never)]
pub fn icon<P: Pixel>(span: &mut Span<P>, x: i32, y: i32, which: usize) {
    if !(y..y + 16).contains(&span.y) { return; }
    let bits = art::OBJECTS[which][(span.y - y) as usize];
    let from = span.x.max(x);
    let to = (span.x + span.px.len() as i32).min(x + 16);
    for at in from..to {
        let n = ((bits >> ((15 - (at - x)) * 4)) & 15) as usize;
        if n != 0 { span.px[(at - span.x) as usize] = look::rgb(art::PALETTE[n]); }
    }
}

/// Existing launch paths stay short; Down from either lower item reaches Power.
pub fn next(focus: Button, key: Key, easy: bool, mounted: bool) -> Button {
    use Button::*;
    match (key, focus) {
        (Key::Down, Cart | Tools) => return Power,
        (Key::Up | Key::Left, Power) => return Cart,
        (Key::Right, Power) => return Tools,
        (Key::Down, Power) => return if easy && mounted { Games } else { Cart },
        _ => {}
    }
    if !mounted {
        return match (key, focus) {
            (Key::Right, Cart) => Settings,
            (Key::Left, Settings | Tools) => Cart,
            (Key::Up | Key::Down, Settings) => Tools,
            (Key::Up, Tools) => Settings,
            _ => focus,
        };
    }
    match (key, focus) {
        (Key::Right, Games | Cart) => Settings,
        (Key::Right, Cores) => Tools,
        (Key::Left, Settings) => if easy { Games } else { Cart },
        (Key::Left, Tools) => Cores,
        (Key::Up | Key::Down, Settings) => Tools,
        (Key::Up, Tools) => Settings,
        (Key::Down, Games) => Cores,
        (Key::Down, Cores) => Cart,
        (Key::Up, Games) => Cart,
        (Key::Up, Cart) => Cores,
        (Key::Up, Cores) => if easy { Games } else { Cart },
        _ => focus,
    }
}

pub fn menu(screen: Rect) -> Rect {
    let h = if screen.h >= 240 { 140 } else { 114 };
    Rect::new(4, screen.h - TASKBAR - h, (screen.w - 8).min(286), h)
}

pub fn row(screen: Rect, easy: bool, which: Button) -> Rect {
    let m = menu(screen);
    if which == Button::Power { return Rect::new(m.right() - 83, m.bottom() - 21, 79, 19); }
    let header = if screen.h >= 240 { 34 } else { 28 };
    let height = (m.h - header - 24) / 3;
    let split = m.w * 56 / 100;
    let (right, index) = match which {
        Button::Games => (false, 0),
        Button::Cores => (false, if easy { 1 } else { 0 }),
        Button::Cart => (false, if easy { 2 } else { 1 }),
        Button::Settings => (true, 0),
        Button::Tools => (true, 1),
        Button::Power => unreachable!(),
    };
    Rect::new(m.x + if right { split + 3 } else { 3 }, m.y + header + index * height,
        if right { m.w - split - 6 } else { split - 6 }, height)
}

pub fn desktop_item(easy: bool, which: Button) -> Rect {
    let (column, index) = match which {
        Button::Games => (0, 0),
        Button::Cores => (0, if easy { 1 } else { 0 }),
        Button::Cart => (0, if easy { 2 } else { 1 }),
        Button::Settings => (1, 0), Button::Tools => (1, 1), Button::Power => (1, 2),
    };
    Rect::new(4 + column * 68, 4 + index * 43, 64, 40)
}

pub fn focus_rect(screen: Rect, easy: bool, which: Button, open: bool) -> Rect {
    if open { row(screen, easy, which) } else { desktop_item(easy, which) }
}

fn color<P: Pixel>(rgb: u32) -> P { look::rgb([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8]) }

#[inline(never)]
pub fn paint<P: Pixel>(span: &mut Span<P>, c: &Colors<P>, screen: Rect, easy: bool, mounted: bool, focus: Button, open: bool, covered: bool) {
    let Some(style) = c.look.style() else { return };
    if !open {
        for (which, label, art) in ITEMS {
            if which == Button::Games && !easy { continue; }
            let r = desktop_item(easy, which);
            if !r.has_line(span.y) { continue; }
            let selected = focus == which && !covered;
            if selected {
                span.fill(Rect::new(r.x, r.y + 21, r.w, 16), color(0x316AC5));
                span.frame(Rect::new(r.x + 21, r.y, 22, 21), color(0xFFFFFF));
            }
            icon(span, r.x + 24, r.y + 2, art);
            look::write(span, &FONT10, r.x, r.w, r.y + 23, label,
                &look::Ink { text: [255; 3], shadow: Some([8, 24, 49]) }, 1, r);
            if !mounted && matches!(which, Button::Games | Button::Cores) {
                span.fill(Rect::new(r.x + 24, r.y + 10, 16, 1), color(0xFFFFFF));
            }
        }
        return;
    }
    let m = menu(screen);
    if !m.has_line(span.y) { return; }
    let header_h = row(screen, easy, Button::Settings).y - m.y;
    let header = Rect::new(m.x, m.y, m.w, header_h);
    if header.has_line(span.y) {
        look::draw(span, header, &Paint { radius: 5, ..style.bar });
        logo::draw(span, logo::center(160), m.x + 8, m.y + (header.h - 20) / 2, &style.logo, logo::FULL);
        icon(span, m.right() - 25, m.y + (header.h - 16) / 2, 1);
        span.fill(Rect::new(m.x, header.bottom() - 2, m.w, 2), color(0xFFAD39));
        return;
    }
    let split = m.x + m.w * 56 / 100;
    let content = Rect::new(m.x, header.bottom(), m.w, m.h - header.h - 24);
    if content.has_line(span.y) {
        span.fill(Rect::new(m.x, content.y, split - m.x, content.h), c.surface);
        span.fill(Rect::new(split, content.y, m.right() - split, content.h), c.surface_alt);
        span.fill(Rect::new(split, content.y, 1, content.h), c.border);
        span.frame(Rect::new(m.x, content.y - 1, m.w, content.h + 2), c.border);
        for (which, label, art) in ITEMS {
            if which == Button::Power || (which == Button::Games && !easy) { continue; }
            let rect = row(screen, easy, which);
            if !rect.has_line(span.y) { continue; }
            let selected = focus == which && !covered;
            let ink = if selected { &style.row_ink } else { &style.panel_ink };
            if selected { look::draw(span, rect, &style.row); }
            let top = rect.y + (rect.h - 16) / 2;
            icon(span, rect.x + 3, top, art);
            look::write(span, &FONT12, rect.x + 22, rect.w - 24, top, label, ink, 0, rect);
            if !mounted && matches!(which, Button::Games | Button::Cores) {
                span.fill(Rect::new(rect.x + 3, top + 8, 16, 1), look::rgb(ink.text));
            }
        }
        return;
    }
    let footer = Rect::new(m.x, m.bottom() - 24, m.w, 24);
    look::draw(span, footer, &style.bar);
    let power = row(screen, easy, Button::Power);
    if focus == Button::Power && !covered {
        span.frame(power, color(0xFFFFFF));
    }
    icon(span, power.x + 3, power.y + 2, 5);
    look::write(span, &FONT12, power.x + 23, power.w - 25, power.y + 2, "Power", &style.bar_ink, 0, power);
    if !mounted {
        look::write(span, &FONT10, footer.x + 5, footer.w - 91, footer.y + 6, "No microSD card", &style.bar_ink, 0, footer);
    }
}

/// Where the contents of the other screens lie: two pixels of desktop at the sides, one below.
fn body(screen: Rect) -> Rect { Rect::new(2, 14, screen.w - 4, screen.h - 15) }

#[inline(never)]
pub fn window<P: Pixel>(span: &mut Span<P>, screen: Rect, c: &Colors<P>) {
    span.fill(body(screen), c.bg);
    span.frame(body(screen), c.border);
}

/// The sides of the window again, over cards that go on past them: `desktop` draws the two columns from the one given.
#[inline(never)]
pub fn window_sides<P: Pixel>(span: &mut Span<P>, screen: Rect, c: &Colors<P>, mut desktop: impl FnMut(i32, &mut [P])) {
    let body = body(screen);
    if !body.has_line(span.y) { return; }
    for left in [0, body.right()] {
        let from = left.max(span.x);
        let to = (left + 2).min(span.x + span.px.len() as i32);
        if from < to { desktop(from, &mut span.px[(from - span.x) as usize..(to - span.x) as usize]); }
    }
    for x in [body.x, body.right() - 1] { span.fill(Rect::new(x, body.y, 1, body.h), c.border); }
}

fn start_fill(style: &Style) -> look::Fill {
    if night(style) { [[68, 135, 72], [56, 117, 61], [56, 117, 61], [40, 96, 48]] }
    else { [[72, 164, 72], [60, 153, 60], [60, 153, 60], [47, 138, 48]] }
}

/// Rounded at the right end, joined to the edge of the screen at the left.
#[inline(never)]
pub fn taskbar<P: Pixel>(span: &mut Span<P>, screen: Rect, style: &Style) {
    let bar = Rect::new(0, screen.h - TASKBAR, screen.w, TASKBAR);
    if !bar.has_line(span.y) { return; }
    look::draw(span, bar, &style.bar);
    span.fill(Rect::new(0, bar.bottom() - 1, screen.w, 1), look::rgb(style.bar_line));
    let start = Rect::new(-5, bar.y, 77, TASKBAR);
    look::draw(span, start, &Paint { fill: start_fill(style), ..style.go });
    icon(span, 3, bar.y + 1, 0);
    look::write(span, &FONT12B, 23, 45, bar.y + 1, "Start", &style.go_ink, 0, start);
}

/// A sky-blue tray for the actual clock and battery strings.
#[inline(never)]
pub fn tray<P: Pixel>(span: &mut Span<P>, rect: Rect, style: &Style) {
    let fill = if night(style) { [[82, 107, 140]; 4] } else { [[57, 146, 239]; 4] };
    look::draw(span, rect, &Paint { fill, light: Some([189, 222, 255]), ..style.bar });
    span.fill(Rect::new(rect.x, rect.y, 1, rect.h), color(0x1941A5));
}

#[inline(never)]
pub fn close_button<P: Pixel>(span: &mut Span<P>, screen: Rect) {
    let r = Rect::new(screen.w - 17, 1, 14, 14);
    span.fill(r, color(0xCE3929));
    span.frame(r, color(0xFFBDAD));
    let at = span.y - r.y - 4;
    if (0..6).contains(&at) {
        for x in [r.x + 4 + at, r.x + 9 - at] {
            span.fill(Rect::new(x, span.y, 1, 1), color(0xFFFFFF));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::main_menu_screen::{Action, MainMenu};

    fn shown(easy: bool, mounted: bool, width: i32, height: i32) -> MainMenu {
        let mut m = MainMenu::new();
        m.set_desktop(true);
        m.set_easy(easy);
        m.set_mounted(mounted);
        m.set_active(true, Rect::new(0, 0, width, height));
        m.take_dirty();
        m
    }

    #[test]
    fn launch_costs_from_the_first_item_do_not_increase() {
        for (easy, paths) in [
            (true, vec![(vec![], Action::Games), (vec![Key::Down], Action::Cores),
                (vec![Key::Up], Action::RunCartridge), (vec![Key::Right], Action::Settings),
                (vec![Key::Right, Key::Down], Action::Tools)]),
            (false, vec![(vec![], Action::RunCartridge), (vec![Key::Up], Action::Cores),
                (vec![Key::Right], Action::Settings), (vec![Key::Right, Key::Down], Action::Tools)]),
        ] {
            for (path, action) in paths {
                let mut m = shown(easy, true, 240, 160);
                for key in path { assert_eq!(m.button(key, true, false), None); }
                assert_eq!(m.button(Key::A, true, false), Some(action));
            }
        }
    }

    #[test]
    fn a_move_dirties_only_the_rows_it_changes() {
        for (w, h) in [(240, 160), (360, 240)] {
            let mut m = shown(true, true, w, h);
            let screen = Rect::new(0, 0, w, h);
            for key in [Key::Down, Key::Down, Key::Right, Key::Down, Key::Left, Key::Up] {
                let before = row(screen, true, m.focus());
                m.button(key, true, false);
                let after = row(screen, true, m.focus());
                assert_eq!(m.take_dirty(), Some((before.y.min(after.y), before.bottom().max(after.bottom()))));
            }
        }
    }

    #[test]
    fn closed_menu_start_repeat_and_card_removal() {
        for easy in [false, true] {
            let mut m = shown(easy, true, 240, 160);
            let focus = m.focus();
            m.button(Key::B, true, false);
            let action = if easy { Action::Games } else { Action::RunCartridge };
            assert_eq!(m.button(Key::A, true, false), Some(action)); // Launch from the desktop.
            assert_eq!(m.focus(), focus);
            m.start(true, false); // Open the menu.
            m.start(true, true); // Held Start is ignored.
            m.start(false, false);
            assert_eq!(m.button(Key::A, true, false), Some(action));
            m.set_mounted(false);
            assert_eq!(m.focus(), Button::Cart);
            for key in [Key::Up, Key::Down, Key::Right, Key::Down, Key::Left, Key::Up] {
                m.button(key, true, false);
                assert!(!matches!(m.focus(), Button::Games | Button::Cores));
            }
            m.set_covered(true);
            m.start(true, false);
            assert_eq!(m.button(Key::A, true, false), None);
            m.set_covered(false);
            m.set_active(false, Rect::new(0, 0, 240, 160));
            m.set_active(true, Rect::new(0, 0, 240, 160));
            assert_eq!(m.button(Key::A, true, false), Some(Action::RunCartridge));
        }
    }

    #[test]
    fn partial_lines_are_the_same_pixels_as_whole_lines() {
        use super::super::{pixel::Argb1555, themes};
        for (w, h) in [(240, 160), (360, 240)] {
            for night in [false, true] {
                let c = themes::theme(10, night).colors::<Argb1555>();
                for easy in [false, true] {
                    for open in [false, true] {
                        let screen = Rect::new(0, 0, w, h);
                        for y in 0..h {
                            let bg = Argb1555::from_rgb(91, 77, 123);
                            let mut whole = vec![bg; w as usize];
                            paint(&mut Span { y, x: 0, px: &mut whole }, &c, screen, easy, false, Button::Cart, open, false);
                            for x in (0..w).step_by(17) {
                                let end = (x + 17).min(w);
                                let mut part = vec![bg; (end - x) as usize];
                                paint(&mut Span { y, x, px: &mut part }, &c, screen, easy, false, Button::Cart, open, false);
                                assert_eq!(part, whole[x as usize..end as usize]);
                            }
                        }
                    }
                }
            }
        }
    }

    // WCAG sRGB contrast, including the console's five-bit channel quantization.
    fn luminance(rgb: look::Rgb) -> f64 {
        let linear = |v: u8| {
            let v = (v & 0xF8) as f64 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2])
    }

    #[test]
    fn large_start_label_has_three_to_one_contrast_even_before_its_shadow() {
        for style in [&look::DESKTOP, &look::DESKTOP_NIGHT] {
            for y in 0..18 {
                let a = luminance([255; 3]);
                let b = luminance(look::shade(&start_fill(style), y, 17));
                assert!((a + 0.05) / (b + 0.05) >= 3.0);
            }
        }
    }

    #[test]
    fn text_has_four_and_a_half_to_one_contrast() {
        for style in [&look::DESKTOP, &look::DESKTOP_NIGHT] {
            for (paint, ink) in [(&style.bar, &style.bar_ink), (&style.panel, &style.panel_ink),
                (&style.row, &style.row_ink), (&style.go, &style.go_ink), (&style.hint, &style.hint_ink)] {
                for y in 2..30 {
                    let a = luminance(ink.text);
                    let b = luminance(look::shade(&paint.fill, y, 32));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    // Bright bars carry a dark one-pixel text shadow, as specified.
                    let shadow_ratio = ink.shadow.map(|s| {
                        let b = luminance(s);
                        (a.max(b) + 0.05) / (a.min(b) + 0.05)
                    }).unwrap_or(0.0);
                    assert!(ratio.max(shadow_ratio) >= 4.5, "{ratio}: {:?} over {:?}", ink.text, paint.fill);
                }
                assert_eq!(paint.alpha, 255);
            }
        }
    }
}


#[cfg(test)]
mod interaction_tests {
    use super::*;
    use super::super::{main_menu_screen::{MainMenu, Action}, pixel::Argb1555, themes};

    #[test]
    fn power_is_reached_from_both_lower_items_and_card_paths_stay_blocked() {
        for easy in [false, true] {
            for mounted in [false, true] {
                for from in [Button::Cart, Button::Tools] {
                    assert_eq!(next(from, Key::Down, easy, mounted), Button::Power);
                    assert_eq!(next(Button::Power, Key::Up, easy, mounted), Button::Cart);
                }
                let mut m = MainMenu::new();
                m.set_desktop(true);
                m.set_easy(easy);
                m.set_mounted(mounted);
                m.set_active(true, Rect::new(0, 0, 240, 160));
                if easy && mounted { m.button(Key::Up, true, false); }
                m.button(Key::Down, true, false);
                assert_eq!(m.button(Key::A, true, false), Some(Action::Power));
            }
        }
    }

    #[test]
    fn start_toggles_once_and_desktop_moves_dirty_only_the_old_and_new_icons() {
        let c = themes::theme(10, false).colors::<Argb1555>();
        let mut m = MainMenu::new();
        m.set_desktop(true);
        m.set_easy(true);
        m.set_active(true, Rect::new(0, 0, 240, 160));
        let line = |m: &MainMenu| {
            let mut px = [Argb1555::default(); 240];
            m.paint(50, 0, &mut px, &c);
            px
        };
        let menu = line(&m);
        m.start(true, false);
        let desktop = line(&m);
        assert_ne!(menu, desktop);
        m.start(true, true);
        m.start(false, false);
        assert_eq!(desktop, line(&m));
        m.take_dirty();
        m.button(Key::Right, true, false);
        assert_eq!(m.focus(), Button::Settings);
        assert_eq!(m.take_dirty(), Some((4, 44)));
        assert_eq!(m.button(Key::A, true, false), Some(Action::Settings));
        m.start(true, false);
        assert_ne!(desktop, line(&m));
    }

    #[test]
    fn every_icon_index_is_in_the_flash_palette() {
        for object in art::OBJECTS {
            for row in object {
                for pixel in 0..16 { assert!(((row >> (pixel * 4)) & 15) < art::PALETTE.len() as u64); }
            }
        }
        assert_eq!(core::mem::size_of_val(&art::OBJECTS), 768);
    }
}


#[cfg(test)]
mod chrome_tests {
    use super::*;
    use super::super::{chrome::Chrome, pixel::Argb1555, themes};

    #[test]
    fn title_and_tray_are_identical_when_drawn_in_pieces() {
        for (w, h) in [(240, 160), (360, 240)] {
            for night in [false, true] {
                for desktop in [false, true] {
                    let c = themes::theme(10, night).colors::<Argb1555>();
                    let mut chrome = Chrome::new();
                    let screen = Rect::new(0, 0, w, h);
                    chrome.set_screen(screen);
                    chrome.set_desktop(desktop);
                    chrome.set_title("Settings");
                    chrome.set_clock("9:05 PM");
                    chrome.set_battery(100, true);
                    chrome.take_dirty();
                    chrome.set_clock("12:34");
                    assert_eq!(chrome.take_dirty(), Some(if desktop { (h - TASKBAR, h) } else { (0, 16) }));
                    for y in 0..h {
                        let bg = Argb1555::from_rgb(91, 77, 123);
                        let mut whole = vec![bg; w as usize];
                        chrome.paint(y, 0, &mut whole, &c);
                        for x in (0..w).step_by(13) {
                            let end = (x + 13).min(w);
                            let mut part = vec![bg; (end - x) as usize];
                            chrome.paint(y, x, &mut part, &c);
                            assert_eq!(part, whole[x as usize..end as usize]);
                        }
                    }
                }
            }
        }
    }
}
