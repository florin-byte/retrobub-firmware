use std::{fs::File, io::Read};

use esp_idf_svc::hal::units::Hertz;

use crate::device::{drivers::fpga, Device};

/// Colors of the boot design, 0xRRGGBB: its background, then the three of the logo it had up to v0.9.0 (now
/// writes to them do nothing).
pub const REG_COLORS: [u32; 4] = [0x8, 0xC, 0x10, 0x14];

pub const REG_BASE: u32 = 0x0400_0000;
pub const MEM_BASE: u32 = 0x0500_0000;
pub const FIFO_BASE: u32 = 0x0600_0000;

/// Load a file to the internal soft CPU memory.
pub fn load_cpu_memory(
    device: &mut Device,
    address: u32,
    mut file: File,
) -> Result<(), std::io::Error> {
    let mut scratch = super::SCRATCH.take().unwrap();

    let mut address = MEM_BASE + address;
    loop {
        scratch.fill(0);
        let n = file.read(&mut scratch)?;
        if n == 0 {
            return Ok(());
        }

        // Round n up to multiple of 4
        let n = (n + 3) & !3;

        let command = fpga::SpiCommand::new(fpga::FpgaSpiWordSize::Bits32);
        // 32 bits per transfer, 2 clocks each.
        let max_clock = Hertz(8 * 1024 * 1024) * 32 / (4 * 2);
        device
            .fpga
            .spi_write(Some(max_clock), command, address, &scratch[..n])
            .unwrap();

        address += n as u32;
    }
}
