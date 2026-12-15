use crate::core::CoreManager;
use crate::device::{drivers::usb, Device};
use crate::ui::shell::ScreenId;
use crate::ui::{info_screen, tools_screen};

/// GB-328: what the Tools screen (`tools_screen.rs`) asks for after a button.
pub(crate) fn carry_out(action: Option<tools_screen::Action>) {
    use tools_screen::Action;
    match action {
        None => {}
        Some(Action::MainMenu) => super::set_screen(ScreenId::MainMenu),
        Some(Action::StartUsb) => {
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
