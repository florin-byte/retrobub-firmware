//! GB-436: the JPEG decoder of the wallpaper, and the file it makes.

use crate::ui::{pixel::Argb1555, shell, wallpaper};
use crate::util::jpeg::{decode_cover, JpegError};
use std::path::{Path, PathBuf};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixture/wallpaper/");
/// There is one wallpaper, and the row of consoles is drawn over it.
use crate::carousel_tests::ONE;

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{FIXTURES}{name}.jpg")).unwrap()
}

fn decode(data: &[u8], w: usize, h: usize) -> Result<Vec<[i32; 3]>, JpegError> {
    let mut out = Vec::new();
    decode_cover(data, w, h, &mut out)?;
    assert_eq!(out.len(), w * h * 2);
    Ok(out.chunks(2).map(|b| {
        let v = u16::from_le_bytes([b[0], b[1]]) as i32;
        assert!(v & 0x8000 != 0);
        [10, 5, 0].map(|s| ((v >> s) & 31) * 8 + 4)
    }).collect())
}

#[test]
fn every_kind_of_jpeg_fills_the_screen() {
    for (name, pw, ph) in [("g_420", 800, 480), ("g_422", 500, 340), ("g_444", 479, 319), ("g_small", 100, 70), ("g_tall", 300, 900),
                           ("g_big", 2000, 1400), ("g_restart", 481, 323), ("g_optimized", 640, 480)] {
        for (w, h) in [(240usize, 160usize), (360, 240)] {
            let px = decode(&file(name), w, h).unwrap();
            // The picture covers the screen and is cropped evenly.
            let scale = f64::min(pw as f64 / w as f64, ph as f64 / h as f64);
            let (left, top) = ((pw as f64 - w as f64 * scale) / 2.0, (ph as f64 - h as f64 * scale) / 2.0);
            let (mut worst, mut sum) = (0, 0i64);
            for (i, got) in px.iter().enumerate() {
                let x = (left + ((i % w) as f64 + 0.5) * scale) / pw as f64 * 255.0;
                let y = (top + ((i / w) as f64 + 0.5) * scale) / ph as f64 * 255.0;
                for (g, want) in got.iter().zip([x as i32, y as i32, 255 - x as i32]) {
                    worst = worst.max((g - want).abs());
                    sum += (g - want).abs() as i64;
                }
            }
            let mean = sum as f64 / (px.len() * 3) as f64;
            assert!(worst <= 20 && mean < 5.0, "{name} {w}x{h}: worst {worst}, mean {mean}");
        }
    }
    assert!(decode(&file("gray"), 240, 160).unwrap().iter().all(|p| p[0] == p[1] && p[1] == p[2]));
}

#[test]
fn what_cannot_be_used_says_why() {
    let error = |data: &[u8]| decode(data, 240, 160).unwrap_err().to_string();
    assert!(error(&file("progressive")).contains("progressive"));
    assert!(error(&file("long")).contains("crop"));
    assert!(error(b"\x89PNG").contains("not a JPEG"));
    assert!(decode(b"", 240, 160).is_err());
}

#[test]
fn a_damaged_file_is_an_error_or_a_picture() {
    let good = file("g_restart");
    let mut seed = 1u32;
    let mut next = |n: usize| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); (seed >> 8) as usize % n };
    for round in 0..1500 {
        let mut data = good.clone();
        // Half of them in the headers, where the sizes and the tables are.
        for _ in 0..1 + next(4) {
            let at = if round % 2 == 0 { next(700) } else { next(data.len()) };
            data[at] = next(256) as u8;
        }
        if round % 5 == 0 { data.truncate(next(data.len())); }
        let _ = decode(&data, 240, 160);
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wallpaper_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn line(y: i32, x: i32, n: usize) -> (Vec<Argb1555>, Argb1555) {
    let c = shell::with(|s| s.theme.colors());
    let mut px = vec![Argb1555::TRANSPARENT; n];
    wallpaper::paint(y, x, &mut px, &c, 160);
    (px, c.bg)
}

fn put(dir: &Path, name: &str) { std::fs::write(dir.join(format!("{name}.jpg")), file(name)).unwrap(); }

#[test]
fn the_wallpaper_from_the_folder_to_the_screen() {
    use std::sync::atomic::Ordering::Relaxed;
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    let dir = folder("a");
    put(&dir, "g_420");
    put(&dir, "gray");
    put(&dir, "progressive");
    for other in ["._g_420.jpg", "notes.txt", "Zelda.JPEG"] { std::fs::write(dir.join(other), b"x").unwrap(); }
    assert_eq!(wallpaper::files(&dir), ["g_420.jpg", "gray.jpg", "progressive.jpg", "Zelda.JPEG"]);
    // Nothing in the flash yet: the background of the theme.
    wallpaper::enable(240, 160);
    assert!(!wallpaper::on());
    assert!(line(100, 0, 240).0[..].iter().all(|p| *p == line(100, 0, 240).1));
    wallpaper::bake(&dir, "g_420.jpg", 240, 160).unwrap();
    let (whole, bg) = line(100, 0, 240);
    assert!(whole[..].iter().all(|p| *p != bg));
    // Every color as the plain sum gives it.
    let pixels = { let mut out = Vec::new(); decode_cover(&file("g_420")[..], 240, 160, &mut out).unwrap(); out };
    for (x, got) in whole.iter().enumerate() {
        let at = (100 * 240 + x) * 2;
        let wp = u16::from_le_bytes([pixels[at], pixels[at + 1]]);
        let part = |s: u32| ((((wp >> s) & 31) * 3 + ((bg.as_u16() >> s) & 31) * 5 + 4) / 8) << s;
        assert_eq!(got.as_u16(), 0x8000 | part(10) | part(5) | part(0));
    }
    // A part of a line has the pixels it has in the whole one.
    assert!(line(100, 30, 50).0[..] == whole[30..80]);
    // One that cannot be used leaves the one there was, now and after a restart.
    assert!(wallpaper::bake(&dir, "progressive.jpg", 240, 160).is_err());
    assert!(line(100, 0, 240).0 == whole);
    // So does a power cut at any moment of the next one.
    for writes in [0, 1, 7, 18] {
        wallpaper::flash::WRITES.store(writes, Relaxed);
        assert!(wallpaper::bake(&dir, "gray.jpg", 240, 160).is_err(), "{writes}");
        wallpaper::flash::WRITES.store(usize::MAX, Relaxed);
        wallpaper::enable(240, 160);
        assert!(line(100, 0, 240).0 == whole, "{writes}");
    }
    // Many changes: each time the last one, also after a restart.
    for name in ["gray.jpg", "g_420.jpg", "gray.jpg", "gray.jpg", "g_420.jpg"] {
        wallpaper::bake(&dir, name, 240, 160).unwrap();
        wallpaper::enable(240, 160);
        assert_eq!(line(100, 0, 240).0 == whole, name == "g_420.jpg");
    }
    // None, then a restart with the picture still there.
    wallpaper::disable();
    assert!(line(100, 0, 240).0[..].iter().all(|p| *p == bg));
    // The larger screen fits; a picture of another screen's size is not shown.
    wallpaper::enable(360, 240);
    assert!(!wallpaper::on());
    wallpaper::bake(&dir, "g_420.jpg", 360, 240).unwrap();
    assert!(line(239, 0, 360).0[..].iter().all(|p| *p != bg));
    // The firmware's own needs no card.
    std::fs::remove_dir_all(&dir).unwrap();
    for (w, h) in [(360, 240), (240, 160)] {
        wallpaper::bake(&dir, wallpaper::OWN, w, h).unwrap();
        let sky = |px: &[Argb1555]| px.iter().filter(|p| p.as_u16() & 31 > p.as_u16() >> 10 & 31).count();
        assert!(sky(&line(2, 0, w).0) > w * 9 / 10 && sky(&line(h as i32 - 3, 0, w).0) < w / 10);
    }
    wallpaper::disable();
}

#[test]
fn names() {
    assert_eq!(wallpaper::label("Sunset.jpg"), "Sunset");
    assert_eq!(wallpaper::label("a.b.jpeg"), "a.b");
    assert_eq!(wallpaper::label(wallpaper::OWN), "Green hill");
    assert_eq!(wallpaper::label("ăâîșțăâîșțăâîșțăâ.jpg"), "ăâîșțăâîșțăâîșț~");
    let dir = folder("b");
    for i in 0..60 { std::fs::write(dir.join(format!("{:02}.jpg", 59 - i)), b"").unwrap(); }
    let files = wallpaper::files(&dir);
    assert_eq!((files.len(), files[0].as_str(), files[39].as_str()), (40, "00.jpg", "39.jpg"));
    std::fs::remove_dir_all(dir).unwrap();
}
