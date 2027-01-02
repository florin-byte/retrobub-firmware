//! GB-419 probe, in test firmware only (the feature `dc-probe`): what the Dreamcast core does on the console. Writes
//! to the card for as long as the core runs, and is slow when a game is left.

use std::fmt::Write as _;

use super::{files_disc, CoreInfo, CoreManager};
use crate::device::Device;

const CORE: &str = "Retro-Bub.Dreamcast";
const FILE: &str = "/sdcard/dc_diag.txt";
static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Microseconds the probe has spent writing its lines to the card (they share the card with the disc).
pub(super) static WRITE_US: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

struct DcProbe {
    id: String,
    entries: Vec<(String, u32)>,
    t0: std::time::Instant,
    /// The second the last line was written for.
    second: u32,
}
static JOB: std::sync::Mutex<Option<DcProbe>> = std::sync::Mutex::new(None);

/// Called by the worker thread about twice a second: writes the probe's line when one is due.
pub fn poll() {
    use std::sync::atomic::Ordering::Relaxed;
    if !ON.load(Relaxed) {
        return;
    }
    let Ok(mut guard) = JOB.lock() else { return };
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
    append(&line);
    WRITE_US.fetch_add(w0.elapsed().as_micros() as u32, Relaxed);
}

fn append(line: &str) {
    use std::io::Write as _;
    let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(FILE) else {
        log::error!("dc probe: {FILE} not opened");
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
fn dump() {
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
        append("ramdump: a hundred files already");
        return;
    }
    let Ok(mut file) = std::fs::File::create(&path) else {
        append("ramdump: file not created");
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
    append(&line);
}

/// The first 1 KiB of the BIOS as the core's SDRAM holds it (host 0x1000_0000): its first words and a checksum.
fn bios() -> String {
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

/// The diag registers appended to the card while the core runs: once a second for 15 s, then every 2 s with the
/// disc figures. Written by the worker thread between its messages (`poll`): a thread of its own took 12 KiB the
/// disc code needs.
pub(super) fn start(core: &CoreInfo) {
    if core.id.as_str() != CORE {
        return;
    }
    append(&bios());
    if core.diag_log.is_empty() {
        return;
    }
    let entries: Vec<(String, u32)> = core.diag_log.iter().map(|e| (e.name.clone(), e.address)).collect();
    if let Ok(mut job) = JOB.lock() {
        *job = Some(DcProbe { id: core.id.to_string(), entries, t0: std::time::Instant::now(), second: 0 });
    }
    ON.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(super) fn stop() {
    ON.store(false, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut job) = JOB.lock() {
        *job = None;
    }
}

pub(super) fn at_exit(core: &CoreInfo) {
    if core.id.as_str() != CORE {
        return;
    }
    if let Some(line) = CoreManager::diag_line(core, "exit") {
        append(&line);
    }
    append(&bios());
    dump();
}
