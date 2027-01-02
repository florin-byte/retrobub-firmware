//! The wallpaper of the Settings (GB-436): which picture of the card it is. The picture is made
//! ready on the worker, as a big one takes seconds. Drawing it: `ui/wallpaper.rs`.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::notifications::Notification;
use crate::kvs::keys;
use crate::ui::{wallpaper, Message, DISPLAY_HEIGHT, DISPLAY_WIDTH};

fn dir() -> PathBuf {
    PathBuf::from(super::cores::BASE_DIR).join(wallpaper::FOLDER)
}

/// At start.
pub(crate) fn init() {
    if !current().is_empty() {
        wallpaper::enable(DISPLAY_WIDTH, DISPLAY_HEIGHT);
    }
}

fn current() -> String {
    keys::WALLPAPER.get().unwrap_or_default()
}

/// The names the row was last made with, so that a choice is the name that was shown. The rows are
/// made again at every change of their page: the folder is not read each time.
static SHOWN: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);

/// The choices of the row, and which one it is.
pub(super) fn choices() -> (Vec<String>, i32) {
    let mut shown = SHOWN.lock().unwrap_or_else(|p| p.into_inner());
    if !shown.as_ref().is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(5)) {
        // GB-437: first the one of the firmware, which needs no card.
        let files = std::iter::once(wallpaper::OWN.to_string()).chain(wallpaper::files(&dir())).collect();
        *shown = Some((Instant::now(), files));
    }
    let files = shown.as_ref().map_or(&[][..], |(_, files)| files);
    let current = current();
    let at = files.iter().position(|f| *f == current).map_or(0, |i| i as i32 + 1);
    (std::iter::once("None".to_string()).chain(files.iter().map(|f| wallpaper::label(f))).collect(), at)
}

/// A choice of the row: 0 is None.
pub(super) fn choose(choice: i32) {
    let shown = SHOWN.lock().unwrap_or_else(|p| p.into_inner());
    let name = usize::try_from(choice - 1).ok().and_then(|i| shown.as_ref()?.1.get(i).cloned());
    if name.is_some() {
        crate::ui::send(Message::Notification(Notification::new_long("Preparing the wallpaper...".into())));
    }
    crate::worker::send(crate::worker::Message::SetWallpaper(name));
}

fn bake(name: &str) -> Result<(), String> {
    let bake = || wallpaper::bake(&dir(), name, DISPLAY_WIDTH, DISPLAY_HEIGHT);
    #[cfg(feature = "menu-probe")]
    return crate::menu_probe::least("wallpaper", bake);
    #[cfg(not(feature = "menu-probe"))]
    bake()
}

/// On the worker.
pub(crate) fn worker_set(name: Option<String>) {
    let started = Instant::now();
    let text = match &name {
        None => {
            keys::WALLPAPER.set(&String::new());
            wallpaper::disable();
            "No wallpaper".to_string()
        }
        Some(name) => match bake(name) {
            Ok(()) => {
                keys::WALLPAPER.set(name);
                format!("Wallpaper set ({:.1} s)", started.elapsed().as_secs_f32())
            }
            Err(e) => e,
        },
    };
    log::info!("{text}");
    crate::ui::send(Message::WallpaperChanged(text));
}
