//! PC-only Pillow comparisons and the CRC companion for the console's PNG probe.
use super::png_thumb::{self as png, Info};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const PYTHON: &str = "/srv/storage/gamebub/tools/venv-games/bin/python";
const COVERS: &str = "/srv/storage/gamebub/fpga/gb419/thumbs";

fn oracle(mode: &str, path: Option<&Path>) -> Vec<u8> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/png_thumb_reference.py");
    let mut command = Command::new(PYTHON);
    command.arg(script).arg(mode);
    if let Some(path) = path {
        command.arg(path);
    }
    let output = command.output().expect("run existing Pillow environment");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    output.stdout
}

fn number(data: &mut &[u8]) -> usize {
    let value = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
    *data = &data[4..];
    value
}

fn take<'a>(data: &mut &'a [u8], len: usize) -> &'a [u8] {
    let result = &data[..len];
    *data = &data[len..];
    result
}

struct Fragmented<'a> {
    data: &'a [u8],
    step: usize,
}

impl Read for Fragmented<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let len = out.len().min(self.data.len()).min(self.step);
        out[..len].copy_from_slice(&self.data[..len]);
        self.data = &self.data[len..];
        self.step = self.step % 17 + 1;
        Ok(len)
    }
}

fn decode(data: &[u8]) -> Result<(Info, Vec<u8>, Vec<u8>), &'static str> {
    let mut window = vec![0x5a; png::WINDOW_BYTES];
    // Deliberately offset the slices: no alignment promise is required of callers.
    let mut small = vec![0xa5; png::SMALL_BYTES + 1];
    let mut thumb = Vec::new();
    let mut rgba = Vec::new();
    let mut rows = 0;
    let mut row_error = None;
    let info = png::decode(
        &mut Fragmented { data, step: 1 },
        &mut window,
        &mut small[1..],
        &mut |line| thumb.extend_from_slice(line),
        &mut |row| {
            assert_eq!(row.y, rows);
            rows += 1;
            for x in 0..row.info.width as usize {
                match row.rgba(x) {
                    Ok(pixel) => rgba.extend_from_slice(&pixel),
                    Err(error) => row_error = Some(error),
                }
            }
        },
    )?;
    assert!(row_error.is_none());
    assert_eq!(thumb.len(), 12800);
    assert_eq!(rows, info.height);
    Ok((info, rgba, thumb))
}

fn difference(actual: &[u8], expected: &[u8]) -> [f64; 3] {
    let mut errors = [0u64; 3];
    for (a, b) in actual.chunks_exact(2).zip(expected.chunks_exact(2)) {
        let a = u16::from_le_bytes(a.try_into().unwrap());
        let b = u16::from_le_bytes(b.try_into().unwrap());
        for c in 0..3 {
            let shift = 10 - 5 * c;
            errors[c] += ((a >> shift & 31) as i32 - (b >> shift & 31) as i32).unsigned_abs() as u64;
        }
    }
    errors.map(|sum| sum as f64 / 6400.0)
}

#[test]
fn generated_png_rows_match_pillow_all_colors_depths_filters_and_deflate_blocks() {
    let data = oracle("generated", None);
    let mut remaining = data.as_slice();
    let mut blocks = [0; 3];
    let mut count = 0;
    while !remaining.is_empty() {
        let png_len = number(&mut remaining);
        let rgba_len = number(&mut remaining);
        let kind = number(&mut remaining);
        blocks[kind] += 1;
        let image = take(&mut remaining, png_len);
        let rgba = take(&mut remaining, rgba_len);
        let expected = take(&mut remaining, 12800);
        let (info, actual_rgba, actual_thumb) = decode(image).expect("synthetic PNG decode");
        // Pillow does not apply a 16-bit tRNS colour key the way the PNG specification asks (it reports
        // the keyed pixel opaque), so for 16-bit gray and RGB only the colour samples are compared.
        if info.depth == 16 && (info.color == 0 || info.color == 2) {
            let colours = |px: &[u8]| px.chunks_exact(4).flat_map(|p| p[..3].to_vec()).collect::<Vec<u8>>();
            assert_eq!(colours(&actual_rgba), colours(rgba), "{info:?}, fixture {count}");
        } else {
            assert_eq!(actual_rgba, rgba, "{info:?}, fixture {count}");
        }
        // Pillow clips 16-bit gray when converting to RGBA for the script's thumbnail. Row decoding
        // above still compares every normalized 16-bit sample to Pillow's raw decoded samples.
        if !(info.color == 0 && info.depth == 16) {
            let errors = difference(&actual_thumb, expected);
            assert!(errors.iter().all(|&e| e < 2.0), "{info:?}: {errors:?}");
        }
        count += 1;
    }
    assert!(blocks.iter().all(|&count| count > 0), "block coverage: {blocks:?}");
    println!("PNG synthetic: {count} fixtures; stored/fixed/dynamic={blocks:?}");
}

fn chunk(kind: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
    let mut out = (bytes.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(bytes);
    let crc = !png::crc32_update(png::crc32_update(!0, kind), bytes);
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

fn simple(width: u32, height: u32, interlace: u8, raw: &[u8]) -> Vec<u8> {
    let mut image = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = width.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, interlace]);
    image.extend(chunk(b"IHDR", &ihdr));
    let mut zlib = vec![0x78, 0x01, 1];
    let len = raw.len() as u16;
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(raw);
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in raw {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    image.extend(chunk(b"IDAT", &zlib));
    image.extend(chunk(b"IEND", &[]));
    image
}

#[test]
fn malformed_png_is_rejected_without_panics() {
    let valid = simple(1, 1, 0, &[0, 12, 34, 56, 255]);
    assert!(decode(&valid).is_ok());
    for end in 0..valid.len() {
        assert!(decode(&valid[..end]).is_err(), "accepted truncation {end}");
    }
    for at in 0..valid.len() {
        let mut bad = valid.clone();
        bad[at] ^= 0x80;
        assert!(decode(&bad).is_err(), "accepted corruption {at}");
    }
    assert_eq!(decode(&simple(1, 1, 1, &[])).unwrap_err(), "interlaced PNG not supported");
    for (w, h) in [(0, 1), (1, 0), (u32::MAX, 1), (1, u32::MAX), (16385, 1)] {
        assert!(decode(&simple(w, h, 0, &[])).is_err());
    }
    for raw in [&[5, 0, 0, 0, 255][..], &[0, 0, 0, 0][..], &[0, 0, 0, 0, 255, 0][..]] {
        assert!(decode(&simple(1, 1, 0, raw)).is_err());
    }
    // Correct IDAT CRC, wrong zlib checksum: prove Adler is checked independently of CRC.
    let idat_start = 33;
    let length = u32::from_be_bytes(valid[idat_start..idat_start + 4].try_into().unwrap()) as usize;
    let mut payload = valid[idat_start + 8..idat_start + 8 + length].to_vec();
    *payload.last_mut().unwrap() ^= 1;
    let mut bad = valid[..idat_start].to_vec();
    bad.extend(chunk(b"IDAT", &payload));
    bad.extend(chunk(b"IEND", &[]));
    assert_eq!(decode(&bad).unwrap_err(), "zlib Adler32 mismatch");
}

#[test]
fn work_space_limits_and_rgba1024_are_real() {
    println!("PNG state={} alignment={} RGBA8={} RGBA16={} RGB8={} palette8={}",
        png::STATE_BYTES, png::STATE_ALIGNMENT, png::max_width(6, 8), png::max_width(6, 16),
        png::max_width(2, 8), png::max_width(3, 8));
    assert!(png::max_width(6, 8) >= 1024);
    let width = png::max_width(6, 8);
    let mut raw = vec![87; width * 4 + 1];
    raw[0] = 4;
    let valid = simple(width as u32, 1, 0, &raw);
    assert!(decode(&valid).is_ok());
    assert!(decode(&simple(width as u32 + 1, 1, 0, &[])).is_err());
    let mut output = |_: &[u8; 160]| {};
    let mut source = |_: &png::Row<'_>| {};
    assert!(png::decode(&mut Cursor::new(&valid), &mut [0; 7], &mut [0; 7],
        &mut output, &mut source).is_err());
    assert_eq!(!png::crc32_update(!0, b"123456789"), 0xcbf43926);
}

fn real_covers() -> Vec<PathBuf> {
    let root = Path::new(COVERS);
    if !root.is_dir() {
        return Vec::new();
    }
    // Choose across systems and color/depth combinations, then fill to thirty deterministically.
    let mut groups = std::collections::BTreeMap::<(String, u8, u8), Vec<PathBuf>>::new();
    let mut systems: Vec<_> = root.read_dir().unwrap().map(|e| e.unwrap().path()).collect();
    systems.sort();
    for system in systems {
        if !system.is_dir() {
            continue;
        }
        let boxarts = system.join("Named_Boxarts");
        let folder = if boxarts.is_dir() { boxarts } else { system.clone() };
        let mut paths: Vec<_> = folder.read_dir().unwrap().map(|e| e.unwrap().path()).collect();
        paths.sort();
        for path in paths {
            if path.extension().and_then(|e| e.to_str()) != Some("png") {
                continue;
            }
            let mut header = [0; 29];
            // A small file with the name of another cover is a libretro link, not a picture.
            if std::fs::File::open(&path).unwrap().read_exact(&mut header).is_err() || &header[1..4] != b"PNG" {
                continue;
            }
            groups.entry((system.file_name().unwrap().to_string_lossy().into(), header[24], header[25]))
                .or_default().push(path);
        }
    }
    let mut result = Vec::new();
    for index in 0..30 {
        for paths in groups.values() {
            if let Some(path) = paths.get(index) {
                result.push(path.clone());
                if result.len() == 30 {
                    return result;
                }
            }
        }
    }
    result
}

/// Run with --ignored --nocapture. PNG_PROBE_DIR selects the console's twelve files for CRC parity.
#[test]
#[ignore = "requires local real covers and Pillow; also prints console comparison CRCs"]
fn real_png_covers_match_pillow_and_print_probe_crcs() {
    let paths = if let Some(dir) = std::env::var_os("PNG_PROBE_DIR") {
        let mut paths: Vec<_> = Path::new(&dir).read_dir().unwrap().map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"))).collect();
        paths.sort();
        paths.truncate(12);
        paths
    } else {
        real_covers()
    };
    if paths.is_empty() {
        println!("PNG real covers: skipped, corpus unavailable or empty");
        return;
    }
    let (mut total, mut maximum) = (0.0f64, 0.0f64);
    let mut worst = [0.0f64; 3];
    for path in &paths {
        let reference = oracle("file", Some(path));
        let mut data = reference.as_slice();
        let png_len = number(&mut data);
        let rgba_len = number(&mut data);
        number(&mut data);
        let image = take(&mut data, png_len);
        let rgba = take(&mut data, rgba_len);
        let expected = take(&mut data, 12800);
        let (info, actual_rgba, thumb) = decode(image).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(actual_rgba, rgba, "{}", path.display());
        let errors = difference(&thumb, expected);
        assert!(errors.iter().all(|&e| e < 2.0), "{}: {errors:?}", path.display());
        for c in 0..3 {
            worst[c] = worst[c].max(errors[c]);
        }
        // Time only File open + read + decode + resize + CRC; not Pillow, output storage or observer.
        let mut window = vec![0; png::WINDOW_BYTES];
        let mut small = vec![0; png::SMALL_BYTES];
        let mut crc = !0;
        let start = Instant::now();
        let result = std::fs::File::open(path).map_err(|_| "open failed").and_then(|mut file| {
            png::decode(&mut file, &mut window, &mut small,
                &mut |line| crc = png::crc32_update(crc, line), &mut |_| {})
        });
        result.unwrap();
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        total += elapsed;
        maximum = maximum.max(elapsed);
        assert_eq!(!crc, !png::crc32_update(!0, &thumb));
        println!("png {}: bytes={png_len} {}x{} color={} depth={} ms={elapsed:.3} crc32={:08X}",
            path.display(), info.width, info.height, info.color, info.depth, !crc);
    }
    println!("PNG PC: covers={} total_ms={total:.3} mean_ms={:.3} max_ms={maximum:.3} worst_MAE={worst:?}",
        paths.len(), total / paths.len() as f64);
}
