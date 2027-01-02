use crate::core::CoreManager;
use crate::device::{drivers::usb, Device};
use crate::ui::shell::ScreenId;
use crate::ui::{info_screen, tools_screen};

/// GB-328: what the Tools screen (`tools_screen.rs`) asks for after a button.
pub(crate) fn carry_out(action: Option<tools_screen::Action>) {
    use tools_screen::Action;
    match action {
        None => {}
        Some(Action::StartScan) => {
            use std::sync::atomic::Ordering;
            crate::ui::SCAN_CANCEL.store(false, Ordering::Release);
            crate::ui::SCAN_ACTIVE.store(true, Ordering::Release);
            crate::worker::send(crate::worker::Message::ScanGames);
        }
        Some(Action::SaveFolders) => {
            let folders = tools_screen::with(|s| s.take_folders());
            crate::worker::send(crate::worker::Message::SaveFolders(folders));
        }
        Some(Action::CancelScan) => {
            crate::ui::SCAN_CANCEL.store(true, std::sync::atomic::Ordering::Release);
        }
        Some(Action::MainMenu) => super::set_screen(ScreenId::MainMenu),
        Some(Action::StartUsb) => {
            crate::ui::wallpaper::give_card_away();
            crate::util::free_space::stop();
            usb::configure_usb(usb::UsbMode::ConsoleAndMassStorage).expect("USB setup failed");
        }
        Some(Action::EndUsb) => {
            usb::configure_usb(usb::UsbMode::ConsoleOnly).expect("USB teardown failed");
            Device::lock().reboot();
        }
        Some(Action::StartCart) => {
            usb::configure_usb(usb::UsbMode::ConsoleAndSerial).expect("USB setup failed");
            crate::cart_backup::start_task(1);
        }
        Some(Action::EndCart) => {
            usb::configure_usb(usb::UsbMode::ConsoleOnly).expect("USB teardown failed");
            Device::lock().reboot();
        }
    }
}

/// The battery as its page of the Tools screen shows it.
pub(crate) fn battery() -> tools_screen::Battery {
    let mut device = Device::lock();
    tools_screen::Battery {
        charging: device.get_battery_is_charging(),
        level: device.fuel_gauge.get_battery_level().unwrap_or(f32::NAN),
        vbus_good: device.get_vbus_pgood(),
        voltage: device.fuel_gauge.get_battery_voltage().unwrap_or(f32::NAN),
        current: device.fuel_gauge.get_battery_current().unwrap_or(f32::NAN),
    }
}

/// GB-328: what the About and Error screens (`info_screen.rs`) ask for after a button.
pub(crate) fn carry_out_info(action: Option<info_screen::Action>) {
    use info_screen::Action;
    match action {
        None => {}
        Some(Action::Settings) => super::set_screen(ScreenId::Settings),
        Some(Action::MainMenu) => super::set_screen(ScreenId::MainMenu),
        Some(Action::Reboot) => {
            CoreManager::lock().prepare_for_power_off();
            Device::lock().reboot();
        }
    }
}

/// Runs only on the existing worker. Release an old Games reader before staging the index.
pub(crate) fn scan_games() {
    super::games_worker_close();
    #[cfg(feature = "scan-probe")]
    let began = std::time::Instant::now();
    let result = crate::ui::games_scan::scan_with_free(
        std::path::Path::new(super::cores::BASE_DIR),
        &crate::ui::SCAN_CANCEL,
        |progress| crate::ui::send(crate::ui::Message::ScanProgress(progress)),
        || unsafe {
            esp_idf_svc::sys::heap_caps_get_free_size(esp_idf_svc::sys::MALLOC_CAP_INTERNAL)
        },
    );
    #[cfg(feature = "scan-probe")]
    crate::scan_probe::scan_done(began.elapsed().as_millis() as u64, &result);
    // GB-435: folders it has not met before can be lists: the user is asked once.
    let folders = match &result {
        Ok(_) => crate::ui::games_lists::new_folders(std::path::Path::new(super::cores::BASE_DIR))
            .inspect_err(|e| log::warn!("games: the folders were not read: {e}"))
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    crate::ui::send(crate::ui::Message::ScanFinished(result, folders));
}

/// GB-435: the folders that were chosen as lists, and those that were not.
pub(crate) fn save_folders(folders: Vec<(String, bool)>) {
    if let Err(e) = crate::ui::games_lists::save_folders(std::path::Path::new(super::cores::BASE_DIR), &folders) {
        log::warn!("games: folders.txt not written: {e}");
        crate::ui::send(crate::ui::Message::Notification(crate::ui::Notification::new_alert(
            "The folders could not be saved on the card".to_string(),
        )));
    }
}
