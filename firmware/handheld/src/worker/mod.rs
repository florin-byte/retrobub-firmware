//! Worker threads to do background blocking work.

use std::path::PathBuf;
use crate::util::queue as mpsc;
use std::sync::OnceLock;

use crate::core::CoreManager;

/// GB-354: pauses of the game that were asked for and not yet carried out. The UI waits for them
/// (briefly) before it draws the menu, so the game stops when Home is released and not after the
/// menu's first frame.
static PAUSES_PENDING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Take the focus from the game (pause) or give it back.
pub fn send_focus(focused: bool) {
    if !focused {
        PAUSES_PENDING.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
    send(Message::CoreFocusChanged(focused));
}

/// Let the worker carry out a pending pause, for at most `limit`.
pub fn wait_for_pause(limit: std::time::Duration) {
    let start = std::time::Instant::now();
    if PAUSES_PENDING.load(std::sync::atomic::Ordering::Acquire) == 0 {
        return;
    }
    while PAUSES_PENDING.load(std::sync::atomic::Ordering::Acquire) != 0 && start.elapsed() < limit {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
use crate::device::drivers::fpga;
use crate::device::Device;

use crate::input::{GamepadId, InputManager, InputState};
use crate::{kvs, ui};

#[derive(Debug)]
pub enum Message {
    LinkStart,
    LinkStop,
    LinkMemory(&'static str),
    /// An interrupt request from the FPGA
    FpgaIrq(u32),
    /// The headphone state has changed
    HeadphoneState(bool),
    /// The handheld has docked
    DockBegin {
        serial: u32,
        #[allow(unused)]
        hardware: u32,
        firmware: String,
    },
    /// The handheld has undocked
    DockEnd,
    /// A gamepad connected
    GamepadConnected { id: GamepadId, has_analog: bool },
    /// A gamepad disconnected
    GamepadDisconnected(GamepadId),
    /// Gamepad input event
    GamepadInput(GamepadId, InputState),

    /// Run a cartridge
    RunCartridge,
    /// The idle timer has expired
    IdleTimerExpired,
    /// USB power changed: poll battery and charging state now
    PowerRefresh,
    /// Battery state is critical: shut down device
    BatteryCriticalShutdown,

    /// Fetch the list of cores
    FetchCoreList,
    /// GB-355: read the picture the card has for a console (its place in the list, the core's id)
    ConsolePicture(crate::ui::cores_screen::WantedPicture, arrayvec::ArrayString<32>),
    /// GB-408: how many games the index has for a console (its place in the list, the turn, the id)
    ConsoleGames(usize, u32, arrayvec::ArrayString<32>),
    /// Start running a core (ID)
    RunCore(String),
    /// GB-368: the Games screen's card: open the index, read what the screen misses, close,
    /// start a game of the index
    GamesOpen(u32, Option<String>),
    GamesRead(u32, crate::ui::games_screen::Wanted),
    GamesClose,
    ScanGames,
    /// GB-435: the folders of the card that are to be lists, and those that are not.
    SaveFolders(Vec<(String, bool)>),
    GamesRun(u32),
    /// GB-436: a picture of the card's `wallpaper` folder, or none
    SetWallpaper(Option<String>),
    /// Exit the current core (or cancel loading). The sender is told when the game's memory
    /// (save buffers, radio) is released and the boot bitstream runs.
    ExitCore(Option<crate::util::signal::Signal>),
    /// Dual Core Link waiting room: play without the saves
    SyncBlankSave,
    /// Reset the current core
    ResetCore,
    /// A file was selected for the core (could be a directory).
    CoreFileSelected(PathBuf),
    /// Core file selection was cancelled.
    CoreFileCancelled,
    /// Core focus changed
    CoreFocusChanged(bool),
    /// Load core settings
    CoreSettingsLoad,
    /// Core setting changed
    CoreSettingChanged { id: u16, value: u32 },
    /// Load the Cheats page
    CheatsLoad,
    /// A cell of the Cheats page was pressed
    CheatActivate(u16),
    /// All cheats off
    CheatsAllOff,
    /// The Cheats page opened or closed (the game is darkened under it)
    CheatsPageOpen(bool),
}

/// Send a message to the worker threads.
pub fn send(message: Message) {
    match SENDER.get() {
        Some(sender) => sender.send(message).unwrap(),
        None => log::error!("Dropping worker message {:?}", message),
    }
}

/// Start the worker threadpool. Called once during system init. Panics if called twice.
pub fn start() {
    let (sender, receiver) = mpsc::channel::<Message>();
    SENDER.set(sender).expect("Worker already initialized");

    // GB-434: the worker is tied to the second core, the UI thread ("main") runs on the first.
    // Left free, the worker was tied by the system to whichever core it was on the first time it
    // used floating point (ESP-IDF does this to every task): measured on the console, after a game
    // it sat on the UI's core with the other core idle, and read from the card only between frames.
    use esp_idf_svc::hal::{cpu::Core, task::thread::ThreadSpawnConfiguration};
    // What this thread had set stays for the threads started after the worker.
    let usual = ThreadSpawnConfiguration::get().unwrap_or_default();
    let tied = ThreadSpawnConfiguration { pin_to_core: Some(Core::Core1), ..ThreadSpawnConfiguration::default() };
    if let Err(error) = tied.set() {
        log::warn!("worker: not tied to a core: {error}");
    }
    // TODO: look into reducing stack usage
    std::thread::Builder::new()
        .name("Worker".to_string())
        .stack_size(16 * 1024)
        .spawn(move || {
            let mut last_link_poll = std::time::Instant::now();
            let mut reading_table = false;
            loop {
                // GB-439: while the card's table is being read, only what is already waiting comes first.
                let wait = if reading_table { 1 } else { 500 };
                match receiver.recv_timeout(std::time::Duration::from_millis(wait)) {
                    Ok(message) => {
                        log::debug!("Dispatch {:?}", message);
                        dispatch(message);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let idle = crate::core::CoreManager::lock().is_idle();
                        reading_table = idle && crate::util::free_space::step();
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                #[cfg(feature = "dc-probe")]
                crate::core::dc_probe::poll();
                if last_link_poll.elapsed() >= std::time::Duration::from_millis(500) {
                    last_link_poll = std::time::Instant::now();
                    crate::link::poll();
                }
            }
        })
        .unwrap();
    // The threads started after this one are as before.
    let _ = usual.set();
}

static SENDER: OnceLock<mpsc::Sender<Message>> = OnceLock::new();

fn dispatch(message: Message) {
    match message {
        Message::LinkStart => crate::link::start(),
        Message::LinkStop => crate::link::stop(),
        Message::LinkMemory(point) => {
            crate::link::log_memory_now(point);
            // GB-434: the measurements for the scan, in test images only.
            #[cfg(feature = "scan-probe")]
            if point == "scan-probe" {
                crate::scan_probe::run();
            }
        }
        Message::FpgaIrq(irq_mask) => {
            if (irq_mask & fpga::Irq::ModuleVblank.as_flag()) != 0 {
                // Module vblank
                if let Some(bitstream) = CoreManager::lock().current_bitstream() {
                    bitstream.on_vblank_irq();
                }
            }
            if (irq_mask & fpga::Irq::CoreRequest.as_flag()) != 0 {
                CoreManager::lock().handle_core_request();
            }
        }
        Message::HeadphoneState(has_headphones) => {
            log::info!("Headphone detection: {}", has_headphones);
            let mut device = Device::lock();
            device.dac.set_headphones_enabled(has_headphones).unwrap();
            device.dac.set_speakers_enabled(!has_headphones).unwrap();
        }
        Message::RunCartridge => {
            let cart_type = {
                let mut device = Device::lock();
                device.get_cart_switch()
            };
            log::info!("Cart switch: {}", cart_type);

            let core_id = if cart_type {
                "Game-Bub.GB"
            } else {
                "Game-Bub.GBA"
            };

            CoreManager::lock().run_core(core_id, true);
        }
        Message::DockBegin {
            serial, firmware, ..
        } => {
            ui::send(ui::Message::DockBegin {
                serial: format!("{serial:08X}"),
                firmware,
            });

            InputManager::lock().remove_all_gamepads();
            Device::lock().set_docked(true).unwrap();
        }
        Message::DockEnd => {
            ui::send(ui::Message::DockEnd);
            InputManager::lock().remove_all_gamepads();
            Device::lock().set_docked(false).unwrap();
        }
        Message::GamepadConnected { id, has_analog } => {
            InputManager::lock().add_gamepad(id, has_analog);
        }
        Message::GamepadDisconnected(id) => {
            InputManager::lock().remove_gamepad(id);
        }
        Message::GamepadInput(id, state) => {
            InputManager::lock().update_gamepad(id, state);
        }
        Message::PowerRefresh => {
            crate::power::PowerManager::lock().refresh();
        }
        Message::IdleTimerExpired => {
            if ui::SCAN_ACTIVE.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            // If the idle timer expires during setup, just power off.
            let setup_stage = kvs::keys::SETUP_STAGE.get().unwrap_or_default();
            if setup_stage == 0 {
                log::warn!("Idle during setup, powering off.");
                Device::lock().power_off();
            }
        }
        Message::BatteryCriticalShutdown => {
            std::thread::sleep(std::time::Duration::from_secs(3));
            CoreManager::lock().prepare_for_power_off();
            Device::lock().power_off();
        }
        Message::FetchCoreList => CoreManager::lock().list_cores(),
        Message::ConsolePicture(wanted, id) => ui::cores_picture_read(wanted, &id),
        Message::ConsoleGames(index, turn, id) => ui::cores_games_count(index, turn, &id),
        Message::RunCore(id) => CoreManager::lock().run_core(&id, false),
        Message::GamesOpen(turn, console) => ui::games_worker_open(turn, console),
        Message::GamesRead(turn, wanted) => ui::games_worker_read(turn, wanted),
        Message::ScanGames => {
            crate::util::free_space::finish();
            ui::scan_games()
        }
        Message::SaveFolders(folders) => {
            crate::util::free_space::finish();
            ui::save_folders(folders)
        }
        Message::GamesClose => ui::games_worker_close(),
        Message::SetWallpaper(name) => ui::set_wallpaper(name),
        Message::GamesRun(game) => {
            if let Some((core, path)) = ui::games_worker_run(game) {
                CoreManager::lock().run_game(&core, path);
            }
        }
        Message::ExitCore(released) => CoreManager::lock().exit_core(released),
        Message::SyncBlankSave => CoreManager::lock().sync_blank_save(),
        Message::ResetCore => CoreManager::lock().reset_core(),
        Message::CoreFileSelected(file) => CoreManager::lock().handle_file_selected(file),
        Message::CoreFileCancelled => CoreManager::lock().cancel_file_select(),
        Message::CoreFocusChanged(focused) => {
            CoreManager::lock().focus_changed(focused);
            if !focused {
                PAUSES_PENDING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
            }
        }
        Message::CoreSettingsLoad => CoreManager::lock().ui_load_settings(),
        Message::CoreSettingChanged { id, value } => CoreManager::lock().setting_changed(id, value),
        Message::CheatsLoad => CoreManager::lock().ui_load_cheats(),
        Message::CheatActivate(id) => CoreManager::lock().cheat_activate(id),
        Message::CheatsAllOff => CoreManager::lock().cheats_all_off(),
        Message::CheatsPageOpen(open) => CoreManager::lock().cheats_page_open(open),
        #[allow(unreachable_patterns)]
        _ => {
            log::warn!("Unhandled message: {:?}", message);
        }
    }
}
