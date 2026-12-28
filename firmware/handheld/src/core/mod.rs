use std::{
    fmt::Write as FmtWrite,
    fs::File,
    io::BufReader,
    path::PathBuf,
    sync::{LazyLock, Mutex, MutexGuard},
    time::Duration,
};

use crate::{
    bitstream,
    device::{drivers::fpga, Device},
    input::InputManager,
    ui,
};

pub use error::*;
pub use files_on_demand::OnDemandFile;
pub use handler::{CoreHandler, FileRequest};
use handler::CoreHandlerImpl;
pub use info::*;
pub use runtime_info::*;
use settings::CoreSettings;

mod chd;
mod chd_codec;
mod chd_work;
mod cheats;
mod command;
mod dc_region;
mod disc;
pub mod diag_log;
mod error;
mod file_selection;
mod files;
mod files_disc;
mod files_on_demand;
mod handler;
pub mod info;
mod on_demand;
mod rtc;
pub mod runtime_info;
pub mod settings;

static CORE_MANAGER: LazyLock<Mutex<CoreManager>> =
    LazyLock::new(|| Mutex::new(CoreManager::new()));

const PROGRESS_UPDATE_INTERVAL: Duration = Duration::from_millis(250);
const NOTIFY_TIMEOUT: Duration = Duration::from_millis(10);
const SETUP_TIMEOUT: Duration = Duration::from_millis(100);

pub const DIR_SDCARD: &str = "/sdcard/";
pub const DIR_SETTINGS: &str = "/sdcard/settings/";

/// Framework-v2 "Swap A/B" list ID (CoreInfo::button_remap). Do not reuse the legacy
/// 0x7FF0 checkbox ID: its stored 0/1 values are not valid button-remap words.
/// A JSON entry at the remap address takes precedence over the generated entry.
pub const SETTING_SWAP_AB: u16 = 0x7FF1;

pub const CORE_POLL_INTERVAL: Duration = Duration::from_millis(5);

pub struct CoreManager {
    stage: Stage,
    core_info: Option<info::CoreInfo>,
    runtime_info: Option<CoreRuntimeInfo>,
    core_handler: CoreHandlerImpl,
    core_settings: Option<CoreSettings>,
    selected_files: Vec<Option<PathBuf>>,
    /// The currently open on-demand file, if any.
    open_on_demand_file: Option<OnDemandFile>,
    open_disc: Option<(u16, disc::DiscImage)>,
    run_cartridge: bool,
    /// GB-348: the game chosen on the Games screen, while its core is being started.
    preset_game: Option<PathBuf>,
    /// The game's cheats (core.json `cheats` and a `.cht` next to the ROM).
    cheats: Option<cheats::GameCheats>,
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum Stage {
    Idle,
    LoadInit,
    LoadSelectFile(usize),
    LoadBitstream,
    Running,
}

/// # CoreManager
///
/// Manages the lifecycle of cores.
impl CoreManager {
    fn new() -> Self {
        CoreManager {
            core_info: None,
            runtime_info: None,
            stage: Stage::Idle,
            core_handler: CoreHandlerImpl::None,
            cheats: None,
            core_settings: None,
            selected_files: Vec::new(),
            open_on_demand_file: None,
            open_disc: None,
            run_cartridge: false,
            preset_game: None,
        }
    }

    pub fn lock() -> MutexGuard<'static, Self> {
        CORE_MANAGER.lock().unwrap()
    }

    /// Find and list all cores (UI)
    pub fn list_cores(&mut self) {
        // The Cores screen requests its list on entry; keep instrumentation out of UI code.
        crate::link::log_memory("cores-enter");
        let list = info::list_cores();
        ui::send(ui::Message::CoreList(list));
    }

    /// GB-348: start a core with its game already chosen: no file is asked for. A file other than
    /// the game that the user would choose is the one used last, if it is still there.
    pub fn run_game(&mut self, id: &str, game: PathBuf) {
        self.preset_game = Some(game);
        self.run_core(id, false);
        self.preset_game = None;
    }

    /// Start the process of running a specific core (by ID).
    pub fn run_core(&mut self, id: &str, run_cartridge: bool) {
        // A link game is asked for anew with every game chosen (GB-162).
        crate::link::request_link_game(false);
        log::info!("Run core={id} cart={run_cartridge}");
        // GB-363: A pressed twice asks twice, and the second arrives while the first is being
        // carried out. It was an assert, and so a restart of the console.
        if self.core_info.is_some() || self.stage != Stage::Idle {
            log::warn!("Run core={id}: a core is starting or running already, not started again");
            return;
        }
        let core = match info::get_core(id) {
            Ok(core) => {
                self.core_info = Some(core);
                self.core_info.as_ref().unwrap()
            }
            Err(e) => {
                log::error!("Error loading core '{id}': {e}");
                ui::send(ui::Message::CoreLoadError(e));
                return;
            }
        };

        self.core_handler = match core.id.as_str() {
            "Game-Bub.GB" => CoreHandlerImpl::Gameboy(crate::bitstream::gameboy::Gameboy::new()),
            "Game-Bub.GBA" => CoreHandlerImpl::Gba(crate::bitstream::gba::Gba::new()),
            _ => CoreHandlerImpl::None,
        };

        self.stage = Stage::LoadInit;
        self.run_cartridge = run_cartridge;
        self.core_settings = Some(Self::load_settings(core));
        if let Some(core_handler) = self.core_handler.get_mut() {
            self.core_settings.as_mut().unwrap().settings = core_handler.load_settings();
        }

        self.selected_files = vec![None; core.files.len()];
        self.next_file_select();
    }

    fn load_settings(core: &CoreInfo) -> CoreSettings {
        fn load(core: &CoreInfo) -> Option<CoreSettings> {
            let file = match File::open(core.get_settings_path()) {
                Ok(file) => file,
                Err(_) => {
                    log::warn!("Failed to open settings file");
                    return None;
                }
            };
            let reader = BufReader::with_capacity(256, file);
            let settings: CoreSettings = match serde_json::from_reader(reader) {
                Ok(x) => x,
                Err(_) => {
                    log::warn!("Failed to parse settings file");
                    return None;
                }
            };
            Some(settings)
        }
        let mut settings = load(core).unwrap_or_default();

        // Only keep file paths that belong to user-selected files.
        settings
            .file_paths
            .retain(|(i, _)| core.files.iter().any(|f| f.id == *i && f.user_selected));

        // Validate and apply defaults. Disc actions have no persisted value.
        settings.settings = core
            .settings
            .iter()
            .filter(|setting| !matches!(setting.inner, CoreSettingType::Action { next_disc: Some(_), .. }))
            .map(|setting| {
                let value = settings
                    .settings
                    .iter()
                    .find(|x| x.0 == setting.id)
                    .map(|x| x.1)
                    .filter(|&val| setting.is_valid_value(val))
                    .unwrap_or(setting.default);
                (setting.id, value)
            })
            .collect();

        settings
    }

    /// Temporary transitional method
    /// TODO: remove
    pub fn current_bitstream(&mut self) -> Option<&mut dyn bitstream::Bitstream> {
        self.core_handler.get_mut().map(|c| c.as_legacy_bitstream())
    }

    pub fn prepare_for_power_off(&mut self) {
        if self.stage == Stage::Running {
            if let Err(e) = self.persist_files() {
                log::error!("Error saving: {}", e);
            }
            self.persist_cheats();
            if let Err(e) = self.persist_settings() {
                log::error!("Error saving settings: {}", e);
            }
        }
        self.reset_state();
    }

    /// `released` is told once the game is saved and the radio is stopped (GB-163: the screen
    /// that follows needs that memory).
    /// The players chose to play a Dual Core Link game without their (different) saves. Only
    /// while the waiting room refuses the partner's save: the cores have not started.
    pub fn sync_blank_save(&mut self) {
        use crate::link::{SessionPhase, SessionWhy};
        let session = crate::link::session();
        if session.phase != SessionPhase::Refused || session.why != SessionWhy::Save {
            return;
        }
        let Some(core_handler) = self.core_handler.get_mut() else { return };
        match core_handler.sync_blank_save() {
            Ok(Some(save_crc)) => crate::link::set_sync_save(save_crc),
            Ok(None) => {}
            Err(e) => log::error!("sync: empty save not set: {}", e),
        }
    }

    pub fn exit_core(&mut self, released: Option<crate::util::signal::Signal>) {
        if self.stage == Stage::Running {
            DC_PROBE_ON.store(false, std::sync::atomic::Ordering::Relaxed);
            if let Ok(mut job) = DC_PROBE_JOB.lock() {
                *job = None;
            }
            let _ = self.run_core_command(&[command::CORE_HALT], &mut [], NOTIFY_TIMEOUT);
            self.log_core_diag("exit");
            if self.core_info.as_ref().is_some_and(|c| c.id.as_str() == DC_PROBE_CORE) {
                if let Some(line) = Self::diag_line(self.core_info.as_ref().unwrap(), "exit") {
                    dc_probe_append(&line);
                }
                dc_probe_append(&dc_probe_bios());
                dc_probe_dump();
            }
            crate::link::log_memory_now("core-exit");

            if let Err(e) = self.persist_files() {
                log::error!("Error saving: {}", e);
            }
            self.persist_cheats();
            if let Err(e) = self.persist_settings() {
                log::error!("Error saving settings: {}", e);
            }
        }

        self.reset_state();
        if let Some(released) = released {
            // The receiver may have given up waiting.
            released.set();
        }

        // Power off the DAC
        Device::lock()
            .dac
            .set_power_down(0, true)
            .expect("DAC power");

        // And go back to the boot bitstream
        bitstream::program_boot();
    }

    fn persist_cheats(&mut self) {
        if let Some(cheats) = self.cheats.as_mut() {
            if let Err(e) = cheats.persist() {
                log::error!("Error saving cheats: {}", e);
            }
        }
    }

    /// Sends the Cheats page to the UI.
    pub fn ui_load_cheats(&mut self) {
        if let Some(cheats) = self.cheats.as_mut() {
            crate::ui::send(crate::ui::Message::CheatsPage(cheats.open_page()));
        }
    }

    /// Where the cheats' codes go: registers of the core.
    fn cheat_write(address: u32, value: u32) {
        let _ = Device::lock().fpga.write_u32(address, value);
    }

    /// A cell of the Cheats page was pressed: the page again, and a notification when it was refused.
    pub fn cheat_activate(&mut self, id: u16) {
        let Some(cheats) = self.cheats.as_mut() else { return };
        let result = cheats.activate(id, &mut Self::cheat_write);
        crate::ui::send(crate::ui::Message::CheatsOn(cheats.on_flags()));
        if let Err(text) = result {
            crate::ui::send(crate::ui::Message::Notification(crate::ui::Notification::new_short(text)));
        }
    }

    pub fn cheats_all_off(&mut self) {
        let Some(cheats) = self.cheats.as_mut() else { return };
        cheats.all_off(&mut Self::cheat_write);
        crate::ui::send(crate::ui::Message::CheatsOn(cheats.on_flags()));
    }

    /// The game is darkened under the Cheats page (framework v2 video filter, bit 0).
    pub fn cheats_page_open(&mut self, open: bool) {
        if self.stage == Stage::Running {
            let _ = Device::lock().fpga.write_u32(fpga::REG_CTRL_VIDEO_FILTER, open as u32);
        }
        if !open {
            // GB-321: the page's cheats are only kept while it is open.
            if let Some(cheats) = self.cheats.as_mut() {
                cheats.release_menu();
            }
        }
    }

    fn reset_state(&mut self) {
        crate::link::stop();
        crate::link::set_link_running(false, false);
        if self.cheats.take().is_some() {
            crate::ui::send(crate::ui::Message::CheatsAvailable(false));
        }
        self.core_info = None;
        self.runtime_info = None;
        self.core_handler = CoreHandlerImpl::None;
        self.core_settings = None;
        self.stage = Stage::Idle;
        self.run_cartridge = false;
        self.selected_files.clear();
        self.open_on_demand_file = None;
        self.open_disc = None;
        chd_work::release();

        InputManager::lock().clear_core_runtime_info();

        let _ = Device::lock()
            .fpga
            .disable_interrupt(fpga::Irq::CoreRequest);
        Device::lock().set_cart_power(false);
    }

    pub fn reset_core(&mut self) {
        if self.stage != Stage::Running {
            return;
        }
        let _ = self.run_core_command(&[command::CORE_HALT], &mut [], NOTIFY_TIMEOUT);
        self.send_rtc();
        let _ = self.run_core_command(&[command::CORE_RUN], &mut [], NOTIFY_TIMEOUT);
    }

    /// Give the core the console's date and time. Called while the core is halted, before every start: a core
    /// takes the value when it leaves reset, and only if the third register has changed (GB-269).
    fn send_rtc(&self) {
        let Some(rtc) = self.core_info.as_ref().and_then(|core| core.rtc) else {
            return;
        };
        let mut device = Device::lock();
        // local time, as the menu shows it (GB-421): UTC made the Dreamcast BIOS ask for the date again
        let now = crate::util::localtime::to_local(device.get_datetime());
        let words = rtc::pack(
            now.year() as u32,
            u8::from(now.month()) as u32,
            now.day() as u32,
            now.hour() as u32,
            now.minute() as u32,
            now.second() as u32,
        );
        let toggle = device.fpga.read_u32(rtc.address + 8).unwrap_or(0) & 1;
        let _ = device.fpga.write_u32(rtc.address, words[0]);
        let _ = device.fpga.write_u32(rtc.address + 4, words[1]);
        let _ = device.fpga.write_u32(rtc.address + 8, toggle ^ 1);
    }

    pub fn focus_changed(&mut self, has_focus: bool) {
        {
            let mut device = Device::lock();
            device.dac.set_power_down(0, !has_focus).expect("DAC power");
            let _ = device
                .fpga
                .write_u32(fpga::REG_CTRL_FOCUS, has_focus as u32);

            // Darken video if not focused
            let video_filter = if has_focus { 0 } else { 1 };
            let _ = device
                .fpga
                .write_u32(fpga::REG_CTRL_VIDEO_FILTER, video_filter);
        }

        let _ = self.run_core_command(
            &[command::NOTIFY_FOCUS, has_focus as u32],
            &mut [],
            NOTIFY_TIMEOUT,
        );

        if let Some(core_handler) = self.core_handler.get_mut() {
            core_handler.on_focus_changed(has_focus);
        }
    }

    fn finish_loading(&mut self) {
        if let Err(e) = self.finish_loading_inner() {
            self.exit_core(None);
            ui::send(ui::Message::CoreLoadError(e.to_string()));
        }
    }

    fn finish_loading_inner(&mut self) -> Result<(), CoreError> {
        self.open_chd_disc_early();
        self.load_bitstream();
        // The core's overlay has 2 bits per pixel: the in-game menu gets its outline from the firmware
        // (GB-181); the Redraw below repaints the whole screen with it.
        ui::outline::set_enabled(true);
        crate::link::log_memory_now("core-start");

        // Wait for the core to be ready for setup.
        self.poll_core_status(command::STATUS_SETUP, SETUP_TIMEOUT)?;
        ui::send(ui::Message::CoreLoading { wireless_link: matches!(&self.core_handler, CoreHandlerImpl::Gameboy(_) | CoreHandlerImpl::Gba(_)) });
        ui::send(ui::Message::Redraw);

        // Read core runtime metadata and capabilities.
        let runtime_info = CoreRuntimeInfo::read();
        log::info!(
            "Core runtime info: fw={:08X}, clk={}Hz, video={}x{}",
            runtime_info.framework_version,
            runtime_info.sysclk_hz,
            runtime_info.video_width,
            runtime_info.video_height,
        );
        self.runtime_info = Some(runtime_info);
        InputManager::lock().set_core_runtime_info(&runtime_info);

        let cart_power = match self.core_info.as_ref().unwrap().uses_cartridge {
            CoreCartridgeMode::No => false,
            CoreCartridgeMode::Yes => true,
            CoreCartridgeMode::IfSelected => self.run_cartridge,
        };
        if cart_power {
            let mut device = Device::lock();
            // Power turned off in reset_state.
            device.set_cart_power(true);
        }

        self.load_files()?;
        self.apply_disc_region();
        self.update_setting_labels();

        // Transmit initial settings values
        {
            let info = self.core_info.as_ref().unwrap();
            let settings = &self.core_settings.as_ref().unwrap().settings;
            for &(id, value) in settings {
                let setting = match info.settings.iter().find(|x| x.id == id) {
                    Some(x) => x,
                    None => continue,
                };
                if matches!(setting.inner, CoreSettingType::Action { .. }) || setting.is_file_slots() {
                    // Actions do not get an initial value; a file slot list has nothing to send.
                    continue;
                }

                if let Some(core_handler) = self.core_handler.get_mut() {
                    core_handler.on_setting_changed(id, value);
                }
                self.setting_send(setting, value);
            }
        }

        // Cheats from the game's .cht (they replace the Cheats file's codes, if any).
        self.cheats = match (self.core_info.as_ref().unwrap().cheats.as_ref(), self.file_0_path()) {
            (Some(config), Some(rom)) if !rom.as_os_str().is_empty() => cheats::GameCheats::load(&rom, config),
            _ => None,
        };
        if let Some(cheats) = self.cheats.as_mut() {
            cheats.send(&mut Self::cheat_write);
            cheats.release_menu();
        }
        // GB-320: what a game with cheats keeps of them while it runs.
        crate::link::log_memory_now("cheats-loaded");
        crate::ui::send(crate::ui::Message::CheatsAvailable(self.cheats.is_some()));

        if let Some(core_handler) = self.core_handler.get_mut() {
            core_handler.on_before_run().map_err(CoreError::Other)?;
        }

        // Start listening for core requests
        let _ = Device::lock().fpga.enable_interrupt(fpga::Irq::CoreRequest);

        // Tell the core we're finished setting up.
        self.run_core_command(&[command::SETUP_COMPLETE], &mut [], NOTIFY_TIMEOUT)?;

        // Wait for the core to be ready for run.
        self.poll_core_status(command::STATUS_CORE_HALT, SETUP_TIMEOUT)?;
        log::info!("Core ready to run");

        // Clear loading bar
        ui::send(ui::Message::EnterGame { wireless_link: matches!(&self.core_handler, CoreHandlerImpl::Gameboy(_) | CoreHandlerImpl::Gba(_)) });
        self.stage = Stage::Running;

        // Start core.
        let _ = Device::lock().fpga.write_u32(fpga::REG_CTRL_VIBRATE, 1);

        self.send_rtc();
        // GB-419 probe: the BIOS image in SDRAM, read back before the core runs.
        if self.core_info.as_ref().is_some_and(|c| c.id.as_str() == DC_PROBE_CORE) {
            dc_probe_append(&dc_probe_bios());
        }
        let _ = self.run_core_command(&[command::CORE_RUN], &mut [], NOTIFY_TIMEOUT);
        self.log_core_diag("start");
        self.start_dc_probe();
        crate::link::set_link_running(
            matches!(&self.core_handler, CoreHandlerImpl::Gameboy(_) | CoreHandlerImpl::Gba(_)),
            matches!(&self.core_handler, CoreHandlerImpl::Gba(_)));
        self.focus_changed(true);
        if matches!(&self.core_handler, CoreHandlerImpl::Gameboy(_)) {
            crate::link::log_memory("game-before-radio");
        }
        Ok(())
    }

    fn log_core_diag(&self, phase: &str) {
        let Some(core) = self.core_info.as_ref() else { return };
        if let Some(line) = Self::diag_line(core, phase) {
            log::info!("{line}");
        }
    }

    /// GB-419 probe: for the Dreamcast core, the diag registers appended to the card while the core runs: once a
    /// second for 15 s, then every 2 s with the disc figures. Written by the worker thread between its messages
    /// (`dc_probe_poll`): a thread of its own took 12 KiB the disc code needs.
    fn start_dc_probe(&self) {
        let Some(core) = self.core_info.as_ref() else { return };
        if core.id.as_str() != DC_PROBE_CORE || core.diag_log.is_empty() {
            return;
        }
        let entries: Vec<(String, u32)> = core.diag_log.iter().map(|e| (e.name.clone(), e.address)).collect();
        if let Ok(mut job) = DC_PROBE_JOB.lock() {
            *job = Some(DcProbe { id: core.id.to_string(), entries, t0: std::time::Instant::now(), second: 0 });
        }
        DC_PROBE_ON.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    fn diag_line(core: &CoreInfo, phase: &str) -> Option<String> {
        if core.diag_log.is_empty() {
            return None;
        }

        let mut line = String::with_capacity(32 + core.id.len() + core.diag_log.len() * 24);
        let _ = write!(line, "core diag {phase} {}:", core.id);
        for entry in &core.diag_log {
            let value = {
                let mut device = Device::lock();
                device.fpga.read_u32(entry.address)
            };
            match value {
                Ok(value) => {
                    let _ = write!(line, " {}={value:08x}", entry.name);
                }
                Err(_) => {
                    let _ = write!(line, " {}=????????", entry.name);
                }
            }
        }
        Some(line)
    }

    fn load_bitstream(&mut self) {
        assert!(self.stage == Stage::LoadBitstream);

        // GB-162: a game chosen with "Dual Core Link" runs on the two-core bitstream from the card.
        let dual = match &self.core_handler {
            CoreHandlerImpl::Gameboy(_) => Some(false),
            CoreHandlerImpl::Gba(_) => Some(true),
            _ => None,
        }
        .filter(|_| crate::link::link_requested())
        .and_then(crate::link::dual_core_bitstream);
        match &dual {
            Some(path) => {
                log::info!("sync: two-core bitstream {}", path.display());
                bitstream::program_fpga(path);
            }
            None => bitstream::program_fpga(&self.core_info.as_ref().unwrap().bitstream),
        }


        if let Some(core_handler) = self.core_handler.get_mut() {
            core_handler.on_after_program();
        }
    }
}

// GB-419 probe (test firmware only): where the Dreamcast core stops on the console.
const DC_PROBE_CORE: &str = "Retro-Bub.Dreamcast";
const DC_PROBE_FILE: &str = "/sdcard/dc_diag.txt";
static DC_PROBE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Microseconds the probe has spent writing its lines to the card (they share the card with the disc).
pub(super) static DC_PROBE_WRITE_US: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

struct DcProbe {
    id: String,
    entries: Vec<(String, u32)>,
    t0: std::time::Instant,
    /// The second the last line was written for.
    second: u32,
}
static DC_PROBE_JOB: std::sync::Mutex<Option<DcProbe>> = std::sync::Mutex::new(None);

/// Called by the worker thread about twice a second: writes the probe's line when one is due.
pub fn dc_probe_poll() {
    use std::sync::atomic::Ordering::Relaxed;
    if !DC_PROBE_ON.load(Relaxed) {
        return;
    }
    let Ok(mut guard) = DC_PROBE_JOB.lock() else { return };
    let Some(job) = guard.as_mut() else { return };
    let ms = job.t0.elapsed().as_millis();
    let second = (ms / 1000) as u32;
    let early = second <= 15;
    if second < job.second + if early { 1 } else { 2 } {
        return;
    }
    job.second = second;
    let mut line = String::with_capacity(1024);
    let _ = write!(line, "{}={second} ms={ms} {}:", if early { "t" } else { "d" }, job.id);
    for (name, address) in &job.entries {
        let value = Device::lock().fpga.read_u32(*address);
        match value {
            Ok(v) => { let _ = write!(line, " {name}={v:08x}"); }
            Err(_) => { let _ = write!(line, " {name}=????????"); }
        }
    }
    drop(guard);
    if !early {
        let _ = write!(line, " {}", files_disc::disc_stats());
    }
    let w0 = std::time::Instant::now();
    dc_probe_append(&line);
    DC_PROBE_WRITE_US.fetch_add(w0.elapsed().as_micros() as u32, Relaxed);
}

fn dc_probe_append(line: &str) {
    use std::io::Write as _;
    let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(DC_PROBE_FILE) else {
        log::error!("dc probe: {DC_PROBE_FILE} not opened");
        return;
    };
    let _ = writeln!(file, "{line}");
    let _ = file.flush();
    let _ = file.sync_all();
}

/// GB-430 probe: with `/sdcard/dc_dump.txt` on the card (lines of `<address> <length>`, hexadecimal, addresses in the
/// console's main RAM, e.g. `8c128c00 400`), the halted console's memory is copied to `/sdcard/dc_ram_NN.bin`:
/// for each piece the address and the length (two little-endian words), then its bytes. At most 512 KiB a time.
/// A line `chain <first pointer's address> <next pointer's offset> <node bytes> <most nodes>` follows a linked list.
fn dc_probe_dump() {
    use std::io::Write as _;
    const LIST: &str = "/sdcard/dc_dump.txt";
    const MOST: u32 = 512 * 1024;
    let Ok(list) = std::fs::read_to_string(LIST) else { return };
    let mut path = String::with_capacity(32);
    let mut found = false;
    for n in 0..100u32 {
        path.clear();
        let _ = write!(path, "/sdcard/dc_ram_{n:02}.bin");
        if std::fs::metadata(&path).is_err() {
            found = true;
            break;
        }
    }
    if !found {
        dc_probe_append("ramdump: a hundred files already");
        return;
    }
    let Ok(mut file) = std::fs::File::create(&path) else {
        dc_probe_append("ramdump: file not created");
        return;
    };
    let t0 = std::time::Instant::now();
    let mut block: Vec<u8> = Vec::with_capacity(1024);
    let (mut total, mut errors, mut pieces) = (0u32, 0u32, 0u32);
    // One piece: its address and length, then its bytes.
    let mut piece = |file: &mut std::fs::File, address: u32, length: u32, errors: &mut u32| {
        let _ = file.write_all(&(0x8C00_0000 | address).to_le_bytes());
        let _ = file.write_all(&length.to_le_bytes());
        let mut at = address;
        while at < address + length {
            let value = Device::lock().fpga.read_u32(0x1100_0000 + at);
            match value {
                Ok(v) => block.extend_from_slice(&v.to_le_bytes()),
                Err(_) => { *errors += 1; block.extend_from_slice(&[0xEE; 4]); }
            }
            at += 4;
            if block.len() >= 1024 || at >= address + length {
                let _ = file.write_all(&block);
                block.clear();
            }
        }
    };
    for row in list.lines() {
        let mut words = row.split_whitespace();
        let Some(first) = words.next() else { continue };
        if first == "chain" {
            // chain <address of the first pointer> <offset of the next pointer in a node> <bytes of a node> <most nodes>
            let mut n = [0u32; 4];
            for v in n.iter_mut() {
                *v = words.next().and_then(|w| u32::from_str_radix(w, 16).ok()).unwrap_or(0);
            }
            let size = ((n[2] + 3) & !3).min(256);
            let mut at = Device::lock().fpga.read_u32(0x1100_0000 + (n[0] & 0x00FF_FFFC)).unwrap_or(0);
            let mut nodes = 0;
            while (at >> 24) == 0x8C && nodes < n[3] && total + size <= MOST && size != 0 {
                let address = at & 0x00FF_FFFC;
                if address + size > 0x0100_0000 {
                    break;
                }
                piece(&mut file, address, size, &mut errors);
                total += size;
                pieces += 1;
                nodes += 1;
                at = Device::lock().fpga.read_u32(0x1100_0000 + ((address + n[1]) & 0x00FF_FFFC)).unwrap_or(0);
            }
            continue;
        }
        let Some(l) = words.next() else { continue };
        let (Ok(address), Ok(length)) = (u32::from_str_radix(first, 16), u32::from_str_radix(l, 16)) else { continue };
        let address = address & 0x00FF_FFFC;
        let length = ((length + 3) & !3).min(MOST - total).min(0x0100_0000 - address);
        if length == 0 {
            continue;
        }
        piece(&mut file, address, length, &mut errors);
        total += length;
        pieces += 1;
    }
    let _ = file.flush();
    let _ = file.sync_all();
    let mut line = String::with_capacity(96);
    let _ = write!(line, "ramdump {path}: pieces={pieces} bytes={total} spi_errors={errors} ms={}", t0.elapsed().as_millis());
    dc_probe_append(&line);
}

/// The first 1 KiB of the BIOS as the core's SDRAM holds it (host 0x1000_0000): its first words and a checksum.
fn dc_probe_bios() -> String {
    let mut line = String::with_capacity(160);
    let mut sum: u32 = 0;
    let mut fnv: u32 = 0x811c_9dc5;
    let mut errors = 0u32;
    let mut first = [0u32; 4];
    for k in 0..256u32 {
        let value = Device::lock().fpga.read_u32(0x1000_0000 + 4 * k);
        match value {
            Ok(v) => {
                if k < 4 {
                    first[k as usize] = v;
                }
                sum = sum.wrapping_add(v);
                fnv = (fnv ^ v).wrapping_mul(0x0100_0193);
            }
            Err(_) => errors += 1,
        }
    }
    let _ = write!(
        line,
        "bios1k sum={sum:08x} fnv={fnv:08x} first={:08x} {:08x} {:08x} {:08x} spi_errors={errors}",
        first[0], first[1], first[2], first[3]
    );
    line
}
