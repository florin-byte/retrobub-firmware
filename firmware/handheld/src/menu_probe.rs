//! GB-436: what the menus cost with a wallpaper and without (feature `menu-probe`). Written where
//! `link::log_memory_now` writes: `/retrobub-memory.txt`, if that file is on the card. Nothing here
//! is part of a release.

use crate::ui::shell::{ScreenId, Theme};
use std::cell::RefCell;

/// The screen, whether it has a wallpaper, and the theme with its dark version.
type Shown = (ScreenId, bool, &'static str, bool);

struct Seen {
    shown: Option<Shown>,
    /// The theme of the colors that were last drawn, and its name.
    theme: Option<(Theme, &'static str, bool)>,
    /// The least free memory after a frame.
    low: usize,
    frames: u32,
    sum: u32,
    worst: u32,
    /// In the row of consoles: the one selected, which pictures were there when it was last drawn,
    /// the steps along the row, and after how many of them all three pictures had been drawn.
    console: usize,
    ready: u32,
    steps: u32,
    full: u32,
}

thread_local! {
    static SEEN: RefCell<Seen> = const { RefCell::new(Seen { shown: None, theme: None, low: usize::MAX, frames: 0, sum: 0, worst: 0, console: 0, ready: 0, steps: 0, full: 0 }) };
}

/// The UI has drawn a frame in `ms`: at every other screen, how the one before it was drawn and
/// the memory now.
pub fn drawn(screen: ScreenId, ms: u32) {
    let free = unsafe { esp_idf_svc::sys::heap_caps_get_free_size(esp_idf_svc::sys::MALLOC_CAP_INTERNAL | esp_idf_svc::sys::MALLOC_CAP_8BIT) };
    let colors = crate::ui::shell::with(|s| s.theme);
    let text = SEEN.with(|s| {
        let mut s = s.borrow_mut();
        // The settings are read only when the colors are others.
        let (_, theme, dark) = match s.theme {
            Some(theme) if theme.0 == colors => theme,
            _ => *s.theme.insert((colors, theme_name(), crate::kvs::keys::DARK_MODE.get().unwrap_or(false))),
        };
        let now = Some((screen, crate::ui::wallpaper::on(), theme, dark));
        let text = (s.shown != now).then(|| {
            let before = s.shown.map(|shown| format!("before:{} frames:{} avg:{} worst:{} consoles:{} full:{} last:{:03b} low:{}", name(shown), s.frames, s.sum / s.frames.max(1), s.worst, s.steps, s.full, s.ready, s.low));
            s.low = usize::MAX;
            (s.shown, s.frames, s.sum, s.worst) = (now, 0, 0, 0);
            (s.steps, s.full, s.ready) = (0, 0, 0);
            format!("screen {} first-draw:{ms}ms {}", name(now.unwrap()), before.unwrap_or_default())
        });
        if screen == ScreenId::Cores {
            let (console, ready) = crate::ui::cores_screen::with(|c| c.pictures_ready());
            if console != s.console || s.steps == 0 {
                s.full += (s.ready == 7) as u32;
                (s.console, s.steps) = (console, s.steps + 1);
            }
            s.ready = ready;
        }
        s.frames += 1;
        s.low = s.low.min(free);
        s.sum += ms;
        s.worst = s.worst.max(ms);
        text
    });
    if let Some(text) = text {
        crate::link::log_memory_now(&text);
    }
}

fn theme_name() -> &'static str {
    let place = crate::ui::themes::theme_place(crate::kvs::keys::UI_THEME.get().unwrap_or(0));
    crate::ui::themes::CARD_THEME_NAMES.get(place as usize).copied().unwrap_or("?")
}

fn name((screen, wallpaper, theme, dark): Shown) -> String {
    format!("{screen:?}/{}/{}{}", if wallpaper { "wallpaper" } else { "plain" }, theme.replace(' ', ""), if dark { "-dark" } else { "" })
}

/// Run `f` and write the least free memory there was meanwhile, and the worker's least free stack.
pub fn least<T>(what: &str, f: impl FnOnce() -> T) -> T {
    use esp_idf_svc::sys;
    crate::link::log_memory_now(&format!("{what} start"));
    unsafe { sys::heap_caps_monitor_local_minimum_free_size_start() };
    let result = f();
    let stack = unsafe { sys::uxTaskGetStackHighWaterMark(std::ptr::null_mut()) };
    // `min` of this line is the least since the start of `f`.
    crate::link::log_memory_now(&format!("{what} end worker-stack:{stack}"));
    unsafe { sys::heap_caps_monitor_local_minimum_free_size_stop() };
    result
}

/// GB-439: where the time of leaving a game goes: the steps of `CoreManager::exit_core`, in one line.
static EXIT: std::sync::Mutex<Option<(String, std::time::Instant, std::time::Instant)>> = std::sync::Mutex::new(None);

pub fn exit_begin(core: &str) {
    let now = std::time::Instant::now();
    if let Ok(mut exit) = EXIT.lock() {
        *exit = Some((format!("exit {core}"), now, now));
    }
}

pub fn exit_step(name: std::fmt::Arguments) {
    use std::fmt::Write;
    if let Ok(mut exit) = EXIT.lock() {
        if let Some((text, _, last)) = exit.as_mut() {
            let _ = write!(text, " {name}:{}", last.elapsed().as_millis() as u32);
            *last = std::time::Instant::now();
        }
    }
}

pub fn exit_end() {
    exit_step(format_args!("boot"));
    let Some((text, begun, _)) = EXIT.lock().ok().and_then(|mut exit| exit.take()) else { return };
    crate::link::log_memory_now(&format!("{text} all:{}", begun.elapsed().as_millis() as u32));
}
