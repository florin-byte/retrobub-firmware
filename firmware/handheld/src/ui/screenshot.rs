use std::{
    fs::File,
    io::{BufWriter, Write},
    time::SystemTime,
};

use crate::ui::draw::Rect;
use crate::ui::frame;
use crate::ui::pixel::Argb1555;

/// Draw the UI as it is shown now and save it to a TGA file on the SD card.
pub fn save_ui_screenshot(screen: Rect, line: &mut [Argb1555]) -> std::io::Result<String> {
    let timestamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let filename = format!("/sdcard/screenshot-{}.tga", timestamp);
    let file = File::create(&filename)?;
    let mut writer = BufWriter::new(file);

    // Write TGA header
    let mut header = [0u8; 18];
    header[2] = 2; // Image type
    header[12..14].copy_from_slice(&(screen.w as u16).to_le_bytes());
    header[14..16].copy_from_slice(&(screen.h as u16).to_le_bytes());
    header[16] = 16; // Pixel depth: 16 bits per pixel
    header[17] = 0x20; // Image descriptor (top-left origin)
    writer.write_all(&header)?;

    let colors = frame::colors();
    let line = &mut line[..screen.w as usize];
    for y in 0..screen.h {
        frame::paint_line(y, 0, line, &colors);
        for pixel in line.iter() {
            writer.write_all(&pixel.as_u16().to_le_bytes())?;
        }
    }

    writer.flush()?;
    Ok(filename)
}
