#![allow(clippy::identity_op)]

use anyhow::Context;

use device::Device;

use crate::{
    device::drivers::{fpga, usb},
    ui::UI,
};

mod bitstream;
mod cart_backup;
mod control;
mod core;
mod crash_handler;
mod device;
mod fwinfo;
mod heap_map;
mod hwinfo;
mod input;
mod kvs;
mod led;
pub mod link;
mod power;
#[cfg(feature = "menu-probe")]
mod menu_probe;
#[cfg(feature = "scan-probe")]
mod scan_probe;
pub mod ui;
mod util;
mod worker;

enum StartupAction {
    MainMenu,
    RunCartridge,
}

fn get_startup_action() -> StartupAction {
    match kvs::keys::STARTUP_ACTION.get() {
        Some(1) => StartupAction::RunCartridge,
        _ => StartupAction::MainMenu,
    }
}

#[inline(never)]
fn init() -> anyhow::Result<&'static mut UI> {
    esp_idf_svc::sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();
    esp_idf_svc::log::set_target_level("gpio", log::LevelFilter::Warn).unwrap();
    heap_map::stage("start");

    let _ = kvs::Kvs::init();
    heap_map::stage("kvs");

    let peripherals = esp_idf_svc::hal::peripherals::Peripherals::take()?;
    let board = device::board::Board::new(peripherals);
    Device::confirm_power_on(&board);
    crash_handler::setup();
    heap_map::stage("board");

    if let Err(e) = usb::configure_usb(usb::UsbMode::ConsoleAndVendor) {
        log::error!("USB setup failed: {:?}", e);
    }
    heap_map::stage("usb");

    log::info!("Hardware version: {}", hwinfo::get_hardware_version());
    log::info!("Serial: {}", hwinfo::get_serial_number());

    // Check that the firmware is compatible with the listed revision.
    cfg_if::cfg_if! {
        if #[cfg(feature = "rev1")] {
            let required_revision = 1;
        } else if #[cfg(feature = "rev2")] {
            let required_revision = 2;
        } else if #[cfg(feature = "rev3")] {
            let required_revision = 3;
        } else if #[cfg(feature = "rev4")] {
            let required_revision = 4;
        } else {
            compile_error!("No board revision selected");
        }
    };
    let actual_revision = hwinfo::get_hardware_version().major;
    if actual_revision != required_revision && actual_revision != 0 && actual_revision != 255 {
        anyhow::bail!(
            "Incompatible firmware revision: device={:?} firmware={}",
            actual_revision,
            required_revision
        );
    }

    // Proceed to initialize device.
    Device::init(board)?;
    heap_map::stage("device");
    #[cfg(feature = "scan-probe")]
    scan_probe::point("after Device::init");
    let mut device = Device::lock();
    if device.sdcard.is_none() {
        log::warn!("Failed to mount SD card");
    }
    device.set_brightness(kvs::keys::BRIGHTNESS.get().unwrap());

    // Setup workers.
    worker::start();
    heap_map::stage("worker");
    #[cfg(feature = "scan-probe")]
    scan_probe::point("after worker::start");
    link::log_memory("boot-before-radio");
    power::PowerManager::start(&mut device);

    // Initial programming FPGA
    fn program_fpga(device: &mut Device) -> anyhow::Result<()> {
        bitstream::initial_program_boot(device)?;
        device.fpga.enable_interrupt(fpga::Irq::Button)?;
        device.lcd.enable_fpga_control()?;
        Ok(())
    }

    match get_startup_action() {
        StartupAction::RunCartridge => worker::send(worker::Message::RunCartridge),
        StartupAction::MainMenu => program_fpga(&mut device).context("Failed to program FPGA")?,
    }

    // Setup UI
    let ui = UI::init(&mut device);
    link::log_memory_now("boot");
    if let Some(sdcard) = device.sdcard.as_ref() {
        // The worker reads the card's table, once it has nothing else to do.
        sdcard.look_for_space();
    }
    std::mem::drop(device);

    if let StartupAction::MainMenu = get_startup_action() {
        led::LedController::set_behavior(led::LedBehavior::OFF);
    }
    Ok(ui)
}

fn main() -> anyhow::Result<()> {
    // Use a different stack frame so the main thread doesn't waste
    // stack on initialization locals while the UI runs.
    let ui = init()?;
    ui.run();
}
