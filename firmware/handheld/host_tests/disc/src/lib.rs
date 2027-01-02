#[cfg(test)]
#[path = "../../../src/core/dc_region.rs"]
mod dc_region;

#[cfg(test)]
#[path = "../../../src/core/disc.rs"]
mod disc;

// disc.rs reads CHDs through these two (GB-264).
#[cfg(test)]
#[path = "../../../src/core/chd.rs"]
mod chd;

#[cfg(test)]
#[path = "../../../src/core/chd_codec.rs"]
mod chd_codec;

#[cfg(test)]
#[path = "../../../src/core/diag_log.rs"]
mod diag_log;

#[cfg(test)]
#[path = "../../../src/core/rtc.rs"]
mod rtc;

#[cfg(test)]
/// Held by a test that turns the helper thread of long CHD reads off, and by the tests that need it on.
static HELPER_SWITCH: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// GB-423: a long read, whose next hunk a helper thread prepares, gives the bytes the sectors
/// read one at a time give; so does a read that goes back, and one after a short read.
#[test]
fn long_chd_reads_match_single_sectors() {
    use disc::{DiscImage, SECTOR_SIZE};
    let _serial = HELPER_SWITCH.lock().unwrap();
    for name in ["a-default.chd", "a-lz.chd", "a-zl.chd", "a-fl.chd", "a-none.chd"] {
        let mut single = DiscImage::open(&chd_fixture(name)).unwrap();
        single.lend_chd_work(chd_work());
        let mut long = DiscImage::open(&chd_fixture(name)).unwrap();
        long.lend_chd_work(chd_work());
        let mut spare = vec![0; disc::CHD_SPARE];
        let mut spare2 = vec![0; disc::CHD_SPARE];
        let mut sector = [0u8; SECTOR_SIZE];
        let mut one = [0u8; SECTOR_SIZE];
        let before = chd::PROBE_US[7].load(std::sync::atomic::Ordering::Relaxed);
        for (first, count, skew) in [(0u64, 28usize, 0usize), (28, 28, 0), (56, 200, 0), (3, 61, 13), (40, 9, 2351), (300, 1202, 0), (7, 8, 0), (1490, 40, 5)] {
            let offset = first * SECTOR_SIZE as u64 + skew as u64;
            let length = count * SECTOR_SIZE;
            let mut got = vec![0u8; length];
            long.read_at_with(offset, length, &mut sector, &mut spare, |at, bytes| {
                got[at..at + bytes.len()].copy_from_slice(bytes);
                Ok(())
            }).unwrap();
            let mut want = Vec::with_capacity(length + SECTOR_SIZE);
            for s in 0..=count as u64 {
                single.read_sector_with(150 + (first + s) as u32, &mut one, &mut spare2).unwrap();
                want.extend_from_slice(&one);
            }
            assert!(got == want[skew..skew + length], "{name}: {count} sectors from {first} + {skew}");
            // and a single sector after the long read, from the hunk it left cached or another
            long.read_sector_with(150 + first as u32, &mut sector, &mut spare).unwrap();
            single.read_sector_with(150 + first as u32, &mut one, &mut spare2).unwrap();
            assert!(sector == one, "{name}: sector {first} after the long read");
        }
        let ahead = chd::PROBE_US[7].load(std::sync::atomic::Ordering::Relaxed) - before;
        assert!(ahead > 100, "{name}: the helper prepared {ahead} hunks");
    }
}

#[cfg(test)]
fn chd_work() -> disc::ChdWork {
    chd::WORK_PIECES.map(|bytes| Box::leak(vec![0u32; bytes / 4].into_boxed_slice()) as &mut [u32])
}

#[cfg(test)]
fn chd_fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chd").join(name)
}

#[cfg(test)]
mod borrowed_chd_work {
    use super::{chd_fixture, chd_work, disc::{DiscImage, CHD_SPARE, SECTOR_SIZE}};

    #[test]
    fn missing_or_short_work_is_an_error() {
        let mut image = DiscImage::open(&chd_fixture("a-default.chd")).unwrap();
        let mut sector = [0; SECTOR_SIZE];
        let mut spare = vec![0; CHD_SPARE];
        assert!(image.needs_chd_work());
        assert!(image.read_sector_with(150, &mut sector, &mut spare).is_err());
        for short in 0..3 {
            let mut work = chd_work();
            let len = work[short].len();
            work[short] = &mut std::mem::take(&mut work[short])[..len - 1];
            image.lend_chd_work(work);
            assert!(image.read_sector_with(150, &mut sector, &mut spare).is_err());
            assert!(image.take_chd_work().is_some());
        }
    }

    #[test]
    fn exact_work_pieces_and_reclaimed_cache() {
        let mut image = DiscImage::open(&chd_fixture("a-lz.chd")).unwrap();
        let work = chd_work();
        assert_eq!(work.each_ref().map(|w| w.len() * 4), super::chd::WORK_PIECES);
        image.lend_chd_work(work);
        assert!(!image.needs_chd_work());
        let mut sector = [0; SECTOR_SIZE];
        let mut spare = vec![0; CHD_SPARE];
        image.read_sector_with(150, &mut sector, &mut spare).unwrap();
        let expected = sector;
        let work = image.take_chd_work().unwrap();
        work[0].fill(0);
        assert!(image.needs_chd_work());
        assert!(image.read_sector_with(150, &mut sector, &mut spare).is_err());
        image.lend_chd_work(work);
        image.read_sector_with(150, &mut sector, &mut spare).unwrap();
        assert_eq!(sector, expected);
        // Replacing the pieces must invalidate the cache too.
        image.lend_chd_work(chd_work());
        image.read_sector_with(150, &mut sector, &mut spare).unwrap();
        assert_eq!(sector, expected);
    }
}

#[cfg(test)]
mod rtc_tests {
    use super::rtc::{pack, valid_address};

    #[test]
    fn packs_bcd_fields() {
        // 25 Nov 2026, 19:47:03
        assert_eq!(pack(2026, 11, 25, 19, 47, 3), [0x2519_4703, 0x0000_2611]);
        assert_eq!(pack(2000, 1, 1, 0, 0, 0), [0x0100_0000, 0x0000_0001]);
        assert_eq!(pack(2099, 12, 31, 23, 59, 59), [0x3123_5959, 0x0000_9912]);
    }

    #[test]
    fn checks_the_address() {
        assert!(valid_address(0x10));
        assert!(!valid_address(0x12));
        assert!(!valid_address(0xF000_0000));
        assert!(!valid_address(0xEFFF_FFFC));
    }
}

#[cfg(test)]
mod diag_log_tests {
    use super::diag_log::validate_diag_log;
    use serde_json::json;

    #[test]
    fn accepts_valid_entries() {
        let entries = validate_diag_log(&json!([
            {"name": "ctrl", "address": "0xF40"},
            {"name": "ticks", "address": "0xF58"}
        ]))
        .unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "ctrl");
        assert_eq!(entries[0].address, 0xF40);
    }

    #[test]
    fn rejects_name_longer_than_twelve_characters() {
        assert!(validate_diag_log(&json!([
            {"name": "thirteen_chars", "address": "0x480"}
        ]))
        .is_err());
    }

    #[test]
    fn rejects_unaligned_address() {
        assert!(validate_diag_log(&json!([
            {"name": "ctrl", "address": "0x481"}
        ]))
        .is_err());
    }

    #[test]
    fn rejects_more_than_twenty_four_entries() {
        let entries = (0..25)
            .map(|index| json!({"name": format!("d{index}"), "address": "0x480"}))
            .collect::<Vec<_>>();
        assert!(validate_diag_log(&json!(entries)).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::disc::{DiscImage, SECTOR_SIZE};
    use std::{fs, path::{Path, PathBuf}};

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(name)
    }

    fn read(image: &mut DiscImage, offset: u64, length: usize) -> Vec<u8> {
        let mut bytes = vec![0xa5; length];
        let mut sector = [0xa5; SECTOR_SIZE];
        image.read_at(offset, length, &mut sector, |at, data| {
            bytes[at..at + data.len()].copy_from_slice(data);
            Ok(())
        }).unwrap();
        bytes
    }

    fn check_generated(name: &str) {
        let dir = fixture(name);
        let mut image = DiscImage::open(&dir.join("test.cue")).unwrap();
        assert_eq!(image.toc(), fs::read(dir.join("toc.bin")).unwrap());
        assert_eq!(image.lead_out(), 1650);
        let physical = if name == "single" {
            fs::read(dir.join("disc.bin")).unwrap()
        } else {
            ["data.bin", "left.bin", "right.bin"].iter()
                .flat_map(|p| fs::read(dir.join(p)).unwrap()).collect()
        };
        // Independent mapping: virtual pregap is inserted at logical sector 1050.
        let mut expected = physical[..1050 * SECTOR_SIZE].to_vec();
        expected.extend(vec![0; 150 * SECTOR_SIZE]);
        expected.extend_from_slice(&physical[1050 * SECTOR_SIZE..]);
        expected.extend(vec![0; 5 * SECTOR_SIZE]);
        for (i, want) in expected.chunks_exact(SECTOR_SIZE).enumerate() {
            assert_eq!(read(&mut image, (i * SECTOR_SIZE) as u64, SECTOR_SIZE), want, "sector {i}");
        }
        // Full unaligned transfer crosses all sectors, files, stored and virtual gaps.
        assert_eq!(read(&mut image, 17, expected.len() - 31), expected[17..expected.len() - 14]);
        for boundary in [600, 750, 1050, 1200, 1500] {
            let offset = boundary * SECTOR_SIZE - 19;
            assert_eq!(read(&mut image, offset as u64, 3 * SECTOR_SIZE + 43),
                       expected[offset..offset + 3 * SECTOR_SIZE + 43]
            );
        }
        // Seek back and forth forces rotation of the secondary file handle.
        for index in [1300, 780, 2, 1499, 751, 1] {
            assert_eq!(read(&mut image, (index * SECTOR_SIZE) as u64, SECTOR_SIZE),
                       expected[index * SECTOR_SIZE..(index + 1) * SECTOR_SIZE]);
        }
        let mut sector = [1; SECTOR_SIZE];
        image.read_sector(0, &mut sector).unwrap();
        assert_eq!(sector, [0; SECTOR_SIZE]);
        assert_eq!(read(&mut image, u64::MAX - 10, 10), vec![0; 10]);
        assert!(image.read_at(u64::MAX, 2, &mut sector, |_, _| Ok(())).is_err());
    }

    #[test]
    fn generated_multi() { check_generated("multi"); }
    #[test]
    fn generated_single() { check_generated("single"); }

    // Each test owns a separate directory, including on parallel Windows test runs.
    fn case(name: &str) -> PathBuf {
        let path = fixture("cases").join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn edc(bytes: &[u8]) -> u32 {
        let mut value = 0u32;
        for &b in bytes {
            value ^= b as u32;
            for _ in 0..8 {
                value = (value >> 1) ^ if value & 1 != 0 { 0xd8018001 } else { 0 };
            }
        }
        value
    }

    fn check_iso(mut image: DiscImage, payload: &[u8]) {
        let raw = read(&mut image, 0, 2 * SECTOR_SIZE);
        for i in 0..2 {
            let sector = &raw[i * SECTOR_SIZE..(i + 1) * SECTOR_SIZE];
            assert_eq!(&sector[..12], &[0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0]);
            assert_eq!(&sector[12..16], &[0, 2, i as u8, 1]);
            assert_eq!(&sector[16..2064], &payload[i * 2048..(i + 1) * 2048]);
            assert_eq!(u32::from_le_bytes(sector[2064..2068].try_into().unwrap()), edc(&sector[..2064]));
            assert_eq!(&sector[2068..2076], &[0; 8]);
            assert!(sector[2076..2248].iter().any(|&b| b != 0));
            assert!(sector[2248..].iter().any(|&b| b != 0));
        }
    }

    #[test]
    fn iso_and_mode1_2048() {
        let dir = case("iso");
        let payload: Vec<_> = (0..4096).map(|i| (i * 23 + 3) as u8).collect();
        fs::write(dir.join("data.iso"), &payload).unwrap();
        check_iso(DiscImage::open(&dir.join("data.iso")).unwrap(), &payload);
        fs::write(dir.join("test.cue"), "FILE \"data.iso\" BINARY\n TRACK 01 MODE1/2048\n INDEX 01 00:00:00\n").unwrap();
        check_iso(DiscImage::open(&dir.join("test.cue")).unwrap(), &payload);
    }

    #[test]
    fn raw_bin_rounds_down_and_mode2_is_unchanged() {
        let dir = case("raw");
        let raw: Vec<_> = (0..2 * SECTOR_SIZE + 17).map(|i| (i * 7) as u8).collect();
        fs::write(dir.join("raw.bin"), &raw).unwrap();
        let mut image = DiscImage::open(&dir.join("raw.bin")).unwrap();
        assert_eq!(image.lead_out(), 152);
        assert_eq!(read(&mut image, 0, 2 * SECTOR_SIZE), raw[..2 * SECTOR_SIZE]);
        assert_eq!(read(&mut image, (2 * SECTOR_SIZE) as u64, SECTOR_SIZE), vec![0; SECTOR_SIZE]);
        fs::write(dir.join("mode2.bin"), &raw[..2 * SECTOR_SIZE]).unwrap();
        fs::write(dir.join("test.cue"), "FILE \"mode2.bin\" BINARY\n TRACK 01 MODE2/2352\n INDEX 01 00:00:00\n").unwrap();
        let mut image = DiscImage::open(&dir.join("test.cue")).unwrap();
        assert_eq!(read(&mut image, 0, 2 * SECTOR_SIZE), raw[..2 * SECTOR_SIZE]);
    }

    #[test]
    fn malformed_images_return_errors() {
        let dir = case("errors");
        fs::write(dir.join("bad.bin"), [0; 2353]).unwrap();
        for text in [
            "FILE \"missing.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
            "FILE \"bad.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
            "FILE \"bad.bin\" BINARY\n TRACK 01 MODE1/2048\n INDEX 01 00:00:00\n",
            "TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
        ] {
            fs::write(dir.join("bad.cue"), text).unwrap();
            assert!(DiscImage::open(&dir.join("bad.cue")).is_err());
        }
        fs::write(dir.join("valid.bin"), [0; 2352]).unwrap();
        for indexes in ["INDEX 01 00:01:00", "INDEX 00 00:00:01\nINDEX 01 00:00:00", "INDEX 01 999999999:00:00"] {
            fs::write(dir.join("bad.cue"), format!("FILE \"valid.bin\" BINARY\nTRACK 01 AUDIO\n{indexes}\n")).unwrap();
            assert!(DiscImage::open(&dir.join("bad.cue")).is_err());
        }
        // GB-264: CHDs are read now; a missing one and one that is not a CHD are errors, not panics.
        assert!(DiscImage::open(&dir.join("disc.CHD")).is_err());
        fs::write(dir.join("fake.chd"), [0x55; 4096]).unwrap();
        assert!(DiscImage::open(&dir.join("fake.chd")).is_err());
    }

    #[test]
    fn maximum_track_count_and_toc() {
        let dir = case("99");
        fs::write(dir.join("tracks.bin"), vec![0; 99 * SECTOR_SIZE]).unwrap();
        let mut cue = "FILE \"tracks.bin\" BINARY\n".to_string();
        for i in 0..99 {
            cue.push_str(&format!(" TRACK {:02} AUDIO\n INDEX 01 00:{:02}:{:02}\n", i + 1, i / 75, i % 75));
        }
        fs::write(dir.join("test.cue"), &cue).unwrap();
        let image = DiscImage::open(&dir.join("test.cue")).unwrap();
        let toc = image.toc();
        assert_eq!(toc.len(), 1600);
        assert_eq!(&toc[..4], &0x9963u32.to_le_bytes());
        cue.push_str("TRACK 100 AUDIO\nINDEX 01 00:01:23\n");
        fs::write(dir.join("test.cue"), cue).unwrap();
        assert!(DiscImage::open(&dir.join("test.cue")).is_err());
    }
}

#[cfg(test)]
mod allocations {
    use std::{alloc::{GlobalAlloc, Layout, System}, cell::Cell};
    thread_local! {
        static COUNT: Cell<Option<usize>> = const { Cell::new(None) };
        /// The largest single request while it is `Some`.
        static LARGEST: Cell<Option<usize>> = const { Cell::new(None) };
    }
    fn size(bytes: usize) {
        LARGEST.with(|l| {
            if let Some(n) = l.get() { l.set(Some(n.max(bytes))); }
        });
    }
    struct Counting;
    #[global_allocator]
    static ALLOCATOR: Counting = Counting;
    fn record() {
        COUNT.with(|count| {
            if let Some(n) = count.get() { count.set(Some(n + 1)); }
        });
    }
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            record();
            size(layout.size());
            System.alloc(layout)
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            System.dealloc(ptr, layout)
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            record();
            self::size(size);
            System.realloc(ptr, layout, size)
        }
    }
    #[test]
    fn reads_do_not_allocate_after_opening_the_file() {
        use super::disc::{DiscImage, SECTOR_SIZE};
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/single/test.cue");
        let mut image = DiscImage::open(&path).unwrap();
        let mut sector = [0; SECTOR_SIZE];
        image.read_sector(150, &mut sector).unwrap();
        COUNT.with(|n| n.set(Some(0)));
        let result = image.read_at(13, 1502 * SECTOR_SIZE, &mut sector, |_, _| Ok(()));
        let allocations = COUNT.with(|n| n.replace(None).unwrap());
        result.unwrap();
        assert_eq!(allocations, 0);

        for name in ["a-default.chd", "a-lz.chd", "a-zl.chd", "a-fl.chd", "a-none.chd"] {
            let mut image = DiscImage::open(&super::chd_fixture(name)).unwrap();
            image.lend_chd_work(super::chd_work());
            let mut spare = vec![0; super::disc::CHD_SPARE];
            // Count from the first read, including decoder and map use. (Without the helper
            // thread of long reads: starting a thread allocates its stack.)
            let _serial = super::HELPER_SWITCH.lock().unwrap();
            super::disc::CHD_HELPER.store(false, std::sync::atomic::Ordering::Relaxed);
            COUNT.with(|n| n.set(Some(0)));
            let result = image.read_at_with(13, 1502 * SECTOR_SIZE, &mut sector, &mut spare, |_, _| Ok(()));
            let backwards = image.read_sector_with(150, &mut sector, &mut spare);
            let allocations = COUNT.with(|n| n.replace(None).unwrap());
            super::disc::CHD_HELPER.store(true, std::sync::atomic::Ordering::Relaxed);
            result.unwrap();
            backwards.unwrap();
            assert_eq!(allocations, 0, "{name}");
        }
    }

    /// Real CHDs (`DISC_REAL_CHDS`): opening one asks the heap for no piece over 4 KB
    /// (a console that has run a few cores has ~12 KB in one piece).
    #[test]
    #[ignore]
    fn opening_a_chd_takes_small_pieces() {
        let list = std::env::var("DISC_REAL_CHDS").expect("DISC_REAL_CHDS");
        for path in list.split('|').filter(|p| !p.is_empty()) {
            LARGEST.with(|l| l.set(Some(0)));
            let image = super::disc::DiscImage::open(std::path::Path::new(path));
            let largest = LARGEST.with(|l| l.replace(None).unwrap());
            image.unwrap();
            println!("{path}: largest request {largest} B");
            assert!(largest <= 4096, "{path}: {largest} B");
        }
    }

    /// A real CHD (first path of `DISC_REAL_CHDS`): nothing is allocated once it is open.
    #[test]
    #[ignore]
    fn chd_reads_do_not_allocate_after_opening_the_file() {
        use super::disc::{DiscImage, SECTOR_SIZE};
        let list = std::env::var("DISC_REAL_CHDS").expect("DISC_REAL_CHDS");
        let path = list.split('|').find(|p| !p.is_empty()).expect("a path");
        let mut image = DiscImage::open(std::path::Path::new(path)).unwrap();
        image.lend_chd_work(super::chd_work());
        let mut sector = [0; SECTOR_SIZE];
        let mut spare = vec![0u8; super::disc::CHD_SPARE];
        image.read_sector_with(150, &mut sector, &mut spare).unwrap();
        // The image's helper thread starts at its first long read (its stack is from the heap).
        image.read_at_with(13, 64 * SECTOR_SIZE, &mut sector, &mut spare, |_, _| Ok(())).unwrap();
        COUNT.with(|n| n.set(Some(0)));
        // sequential, then a jump back and one far ahead (map checkpoints)
        let a = image.read_at_with(13, 3000 * SECTOR_SIZE, &mut sector, &mut spare, |_, _| Ok(()));
        let b = image.read_at_with(0, 16 * SECTOR_SIZE, &mut sector, &mut spare, |_, _| Ok(()));
        let c = image.read_at_with(40_000 * SECTOR_SIZE as u64, 64 * SECTOR_SIZE, &mut sector, &mut spare, |_, _| Ok(()));
        let allocations = COUNT.with(|n| n.replace(None).unwrap());
        a.unwrap();
        b.unwrap();
        c.unwrap();
        assert_eq!(allocations, 0);
    }
}

#[cfg(test)]
mod next_disc {
    use super::disc::{cue_file_name, next_disc_name};
    use std::{collections::HashSet, path::Path};

    fn choose(current: &str, names: &[&str], references: &[&str]) -> Option<String> {
        let references: HashSet<_> = references.iter().map(|s| s.to_lowercase()).collect();
        next_disc_name(Path::new(current), names.iter().map(|s| Ok(s.to_string())), &references).unwrap()
    }

    #[test]
    fn alphabetical_order_and_wrap() {
        let names = ["Disc 3.iso", "Disc 1.cue", "Disc 2.iso", "Disc 10.iso"];
        assert_eq!(choose("/games/Disc 1.cue", &names, &[]).as_deref(), Some("Disc 10.iso"));
        assert_eq!(choose("Disc 2.iso", &names, &[]).as_deref(), Some("Disc 3.iso"));
        assert_eq!(choose("Disc 3.iso", &names, &[]).as_deref(), Some("Disc 1.cue"));
    }

    #[test]
    fn single_disc_and_empty_folder() {
        assert_eq!(choose("disc.cue", &["disc.cue", "track.bin"], &["track.bin"]), None);
        assert_eq!(choose("disc.iso", &["disc.iso"], &[]), None);
        assert_eq!(choose("disc.iso", &[], &[]), None);
    }

    #[test]
    fn cue_tracks_excluded_and_standalone_bin_included() {
        let names = ["a.cue", "b.bin", "c.bin", "d.cue"];
        assert_eq!(choose("a.cue", &names, &["b.bin"]).as_deref(), Some("c.bin"));
        assert_eq!(choose("c.bin", &names, &["b.bin"]).as_deref(), Some("d.cue"));
    }

    #[test]
    fn case_insensitive_names_extensions_and_references() {
        let names = ["Alpha.CUE", "beta.ISO", "TRACK.BIN", "Zeta.BiN"];
        assert_eq!(choose("ALPHA.cue", &names, &["track.bin"]).as_deref(), Some("beta.ISO"));
        assert_eq!(choose("BETA.iso", &names, &["track.bin"]).as_deref(), Some("Zeta.BiN"));
        assert_eq!(choose("zeta.bin", &names, &["track.bin"]).as_deref(), Some("Alpha.CUE"));
    }

    #[test]
    fn unrelated_files_ignored() {
        assert_eq!(choose("a.iso", &["a.iso", "b.txt", "c.zip", "d", "e.iso.bak"], &[]), None);
    }

    /// GB-264: a CHD is a disc like a cue or an iso.
    #[test]
    fn chd_is_a_disc() {
        assert_eq!(choose("a.iso", &["a.iso", "b.txt", "c.CHD"], &[]).as_deref(), Some("c.CHD"));
        assert_eq!(choose("c.chd", &["a.cue", "c.chd"], &[]).as_deref(), Some("a.cue"));
    }

    #[test]
    fn quoted_cue_file_lines_only() {
        assert_eq!(cue_file_name("  FiLe \"Track 01.BIN\" BINARY"), Some("Track 01.BIN"));
        for line in ["REM FILE \"no.bin\"", "FILE no.bin BINARY", "FILE \"broken", "TRACK 01 AUDIO", ""] {
            assert_eq!(cue_file_name(line), None);
        }
    }

    #[test]
    fn listing_errors_abort_selection() {
        let names = [Ok("b.iso".to_string()), Err(std::io::ErrorKind::PermissionDenied.into())];
        assert!(next_disc_name(Path::new("a.iso"), names, &HashSet::new()).is_err());
    }
}

/// Real images, outside the repository: `DISC_REAL_CUES` lists cue paths separated by `|`.
/// Run with `-- --ignored --nocapture`; prints each table of contents and reads the disc's ends.
#[cfg(test)]
mod real_images {
    use super::disc::{DiscImage, SECTOR_SIZE};
    use std::path::Path;

    #[test]
    #[ignore]
    fn open_and_read() {
        let list = std::env::var("DISC_REAL_CUES").expect("DISC_REAL_CUES");
        for path in list.split('|').filter(|p| !p.is_empty()) {
            let mut image = DiscImage::open(Path::new(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            let toc = image.toc();
            let word = |i: usize| u32::from_le_bytes(toc[4 * i..4 * i + 4].try_into().unwrap());
            let tracks = (word(0) & 0xff) as usize;
            let audio = (0..tracks).filter(|n| word(7 + 4 * n) >> 31 != 0).count();
            println!("{path}\n  tracks={tracks} audio={audio} lead-out LBA={} ({:06x})", word(1), word(2));
            println!("  track 2: first={} index1={} msf={:06x}", word(8), word(10), word(11) & 0xff_ffff);
            let mut sector = [0u8; SECTOR_SIZE];
            image.read_sector(150, &mut sector).unwrap();
            assert_eq!(&sector[..12], &[0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0], "{path}: sync");
            println!("  sector 0 header: {}", String::from_utf8_lossy(&sector[16..32]));
            // every track: its index 1 sector and its last sector must be readable
            for n in 0..tracks {
                image.read_sector(word(6 + 4 * n), &mut sector).unwrap_or_else(|e| panic!("{path} track {}: {e}", n + 1));
                image.read_sector(word(5 + 4 * n), &mut sector).unwrap_or_else(|e| panic!("{path} track {}: {e}", n + 1));
            }
        }
    }
}

// GB-321: the game's cheats (`src/core/cheats.rs`), with the types of core.json it reads.
#[cfg(test)]
mod ui {
    #[path = "../../../../src/ui/cheats_data.rs"]
    mod cheats_data;
    pub use cheats_data::{CheatsPage, CheatsPageCell};
}

#[cfg(test)]
mod util {
    #[path = "../../../../src/util/atomic_file.rs"]
    pub mod atomic_file;
    #[path = "../../../../src/util/free_space.rs"]
    pub mod free_space;
}

#[cfg(test)]
mod game {
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    pub enum CheatFormat {
        Nes,
        Sms,
        Snes,
        Md,
        Unknown,
    }

    #[derive(Clone)]
    pub struct CoreCheats {
        pub format: CheatFormat,
        pub address: u32,
        pub clear: u32,
        pub max_codes: u32,
        pub folder: Option<String>,
    }

    #[path = "../../../../src/core/cheats.rs"]
    pub mod cheats;
}

/// Real CHD images, outside the repository: `DISC_REAL_CHDS` lists paths separated by `|`.
/// Run with `-- --ignored --nocapture`. Every sector of every track is read; the reader checks the
/// CRC-16 of each hunk it decompresses (sector data and subcode), so a wrong decode of any hunk fails.
#[cfg(test)]
mod real_chd {
    use super::disc::{DiscImage, SECTOR_SIZE};
    use std::path::Path;

    #[test]
    #[ignore]
    fn whole_image_decodes() {
        let list = std::env::var("DISC_REAL_CHDS").expect("DISC_REAL_CHDS");
        for path in list.split('|').filter(|p| !p.is_empty()) {
            let started = std::time::Instant::now();
            let mut image = DiscImage::open(Path::new(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            image.lend_chd_work(super::chd_work());
            let opened = started.elapsed();
            let toc = image.toc();
            let word = |i: usize| u32::from_le_bytes(toc[4 * i..4 * i + 4].try_into().unwrap());
            let tracks = (word(0) & 0xff) as usize;
            let audio = (0..tracks).filter(|n| word(7 + 4 * n) >> 31 != 0).count();
            let lead_out = word(1);
            println!("{path}\n  tracks={tracks} audio={audio} lead-out LBA={lead_out}, work space {:?} bytes, open {:?}",
                super::chd::WORK_PIECES, opened);
            let mut sector = [0u8; SECTOR_SIZE];
            let mut spare = vec![0u8; super::disc::CHD_SPARE];
            // without the lent space a CHD read is an error, not a panic
            assert!(image.read_sector(150, &mut sector).is_err());
            image.read_sector_with(150, &mut sector, &mut spare).unwrap();
            assert_eq!(&sector[..12], &[0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0], "{path}: sync");
            assert_eq!(&sector[16..31], b"SEGA SEGASATURN", "{path}: Saturn header");
            let started = std::time::Instant::now();
            let mut nonzero_audio = 0u64;
            for lba in 150..lead_out {
                image.read_sector_with(lba, &mut sector, &mut spare).unwrap_or_else(|e| panic!("{path} LBA {lba}: {e}"));
                if lba >= word(4 + 4) && sector.iter().any(|&b| b != 0) {
                    nonzero_audio += 1;
                }
            }
            let secs = started.elapsed().as_secs_f64();
            let sectors = (lead_out - 150) as f64;
            println!("  {} sectors decoded in {:.1} s on this PC = {:.0} sectors/s ({:.1}x the 150 sectors/s of a 2x drive); sectors with data after track 1's start: {nonzero_audio}",
                sectors, secs, sectors / secs, sectors / secs / 150.0);
            // backwards and random access: the map checkpoints
            for lba in [lead_out - 1, 150, lead_out / 2, 151, lead_out - 300] {
                image.read_sector_with(lba, &mut sector, &mut spare).unwrap_or_else(|e| panic!("{path} LBA {lba}: {e}"));
            }
        }
    }
}

/// A CHD against the cue sheet it was made from (`chdman createcd`): `DISC_PAIRS` lists
/// `<cue>|<chd>` pairs separated by `;`. Both must give the same table of contents and the same
/// bytes for every sector, read forwards and then in a scattered order.
#[cfg(test)]
mod chd_pairs {
    use super::disc::{DiscImage, CHD_SPARE, SECTOR_SIZE};
    use std::path::Path;

    #[test]
    #[ignore]
    fn a_chd_reads_as_its_cue_sheet() {
        let list = std::env::var("DISC_PAIRS").expect("DISC_PAIRS");
        for pair in list.split(';').filter(|p| !p.is_empty()) {
            let (cue, chd) = pair.split_once('|').expect("<cue>|<chd>");
            let mut plain = DiscImage::open(Path::new(cue)).unwrap_or_else(|e| panic!("{cue}: {e}"));
            let mut packed = DiscImage::open(Path::new(chd)).unwrap_or_else(|e| panic!("{chd}: {e}"));
            packed.lend_chd_work(super::chd_work());
            assert_eq!(plain.toc(), packed.toc(), "{chd}: table of contents");
            let lead_out = plain.lead_out();
            let mut spare = vec![0u8; CHD_SPARE];
            let (mut a, mut b) = ([0u8; SECTOR_SIZE], [0u8; SECTOR_SIZE]);
            let scattered = (0..lead_out - 150).map(|n| 150 + (n * 7919) % (lead_out - 150));
            for lba in (150..lead_out).chain(scattered) {
                plain.read_sector(lba, &mut a).unwrap_or_else(|e| panic!("{cue} LBA {lba}: {e}"));
                packed.read_sector_with(lba, &mut b, &mut spare).unwrap_or_else(|e| panic!("{chd} LBA {lba}: {e}"));
                assert!(a == b, "{chd}: LBA {lba} differs");
            }
            println!("{chd}: {} sectors as {cue}", lead_out - 150);
        }
    }
}

#[cfg(test)]
mod gdrom_tests {
    use super::{chd_work, disc::{DiscImage, CHD_SPARE, SECTOR_SIZE}};
    use std::{fs, path::{Path, PathBuf}};

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/gd").join(name)
    }

    fn open(name: &str) -> DiscImage {
        let mut image = DiscImage::open(&fixture(name)).unwrap();
        if image.needs_chd_work() { image.lend_chd_work(chd_work()); }
        image
    }

    fn sector(image: &mut DiscImage, fad: u32) -> Vec<u8> {
        let mut data = vec![0xa5; SECTOR_SIZE];
        let mut buffer = [0; SECTOR_SIZE];
        let mut spare = vec![0; CHD_SPARE];
        image.read_at_with((fad as u64 - 150) * SECTOR_SIZE as u64,
            SECTOR_SIZE, &mut buffer, &mut spare, |at, bytes| {
                data[at..at + bytes.len()].copy_from_slice(bytes);
                Ok(())
            }).unwrap();
        data
    }

    fn check_info(image: &DiscImage, name: &str) {
        let table = image.gdrom_table();
        let reference = fs::read(fixture(name)).unwrap();
        // Every information-block byte, including unused bytes, matches Python.
        assert_eq!(&table[..0xffc], &reference[..0xffc]);
        assert_eq!(&table[0x800..0x804], &[0; 4]);
        assert_eq!(&table[0xffc..], &0x4443_0001u32.to_le_bytes());
    }

    #[test]
    fn gdrom_cue_and_chd_layout_and_reference_table() {
        for name in ["disc.cue", "disc.chd", "cooked.chd", "stored.cue", "stored.chd"] {
            let mut image = open(name);
            let stored = name.starts_with("stored");
            check_info(&image, if stored { "stored.info" } else { "disc.info" });
            assert_eq!(image.lead_out(), 45170);
            let toc = image.toc();
            let word = |n: usize| u32::from_le_bytes(toc[n * 4..n * 4 + 4].try_into().unwrap());
            assert_eq!(word(8), 157); // track 2, its actual file (not CHD PAD)
            assert_eq!(word(9), 161);
            assert_eq!(word(12), 45150);
            assert_eq!(word(18), 45161 + if stored { 3 } else { 0 });
            for (file, first, count) in [(1, 150, 7), (2, 157, 5), (3, 45150, 11), (4, 45161, 9)] {
                let expected = fs::read(fixture(&format!("t{file}.bin"))).unwrap();
                for n in 0..count {
                    let got = sector(&mut image, first + n);
                    if name == "cooked.chd" && (file == 1 || file == 3) {
                        // Cooked tracks regenerate EDC/ECC; check MSF, mode and payload.
                        assert_eq!(&got[..2064], &expected[n as usize * SECTOR_SIZE..n as usize * SECTOR_SIZE + 2064], "{name} FAD {}", first + n);
                    } else {
                        assert_eq!(&got, &expected[n as usize * SECTOR_SIZE..(n as usize + 1) * SECTOR_SIZE], "{name} FAD {}", first + n);
                    }
                }
            }
            for fad in [162, 163, 32768, 45149, 45170] {
                assert_eq!(sector(&mut image, fad), vec![0; SECTOR_SIZE], "{name} gap FAD {fad}");
            }
            // Explicit MSF and FAD-encoded payload at the two requested positions.
            for (fad, msf) in [(150u32, [0x00, 0x02, 0x00, 1]), (45150, [0x10, 0x02, 0x00, 1])] {
                let got = sector(&mut image, fad);
                assert_eq!(&got[12..16], &msf);
                assert_eq!(&got[16..32], &fad.to_le_bytes().repeat(4));
            }
        }
    }

    #[test]
    fn gdrom_virtual_pregap_does_not_skip_chd_frames() {
        let mut image = open("virtual.chd");
        for fad in 45150..45153 {
            assert_eq!(sector(&mut image, fad), vec![0; SECTOR_SIZE]);
        }
        assert_eq!(&sector(&mut image, 45153)[16..32], &45150u32.to_le_bytes().repeat(4));
        assert_eq!(&sector(&mut image, 45163)[16..32], &45160u32.to_le_bytes().repeat(4));
        let toc = image.toc();
        assert_eq!(u32::from_le_bytes(toc[14 * 4..15 * 4].try_into().unwrap()), 45153);
    }

    #[test]
    fn cd_dreamcast_table_matches_reference() {
        let image = open("cd.cue");
        check_info(&image, "cd.info");
        assert_eq!(&image.gdrom_table()[0x400..0x403], &[0x10, 1, 2]);
    }

    /// GDROM_CHECK=<path.chd> cargo test ... inspect_gdrom -- --ignored --nocapture
    /// Prints only track placement, two sector samples and words 0..263.
    #[test]
    #[ignore]
    fn inspect_gdrom() {
        let path = std::env::var_os("GDROM_CHECK").expect("GDROM_CHECK=<path.chd>");
        let mut image = DiscImage::open(Path::new(&path)).unwrap();
        if image.needs_chd_work() { image.lend_chd_work(chd_work()); }
        let toc = image.toc();
        let word = |n: usize| u32::from_le_bytes(toc[n * 4..n * 4 + 4].try_into().unwrap());
        for i in 0..(word(0) & 0xff) as usize {
            let base = 4 + 4 * i;
            println!("track {} {} FAD {} sectors {}", i + 1,
                if word(base + 3) >> 31 != 0 { "audio" } else { "data" },
                word(base), word(base + 1) - word(base) + 1);
        }
        for fad in [150, 45150] {
            let data = sector(&mut image, fad);
            println!("FAD {fad} MSF {:02x?} data {:02x?}", &data[12..15], &data[16..32]);
        }
        for (i, bytes) in image.gdrom_table()[..264 * 4].chunks_exact(4).enumerate() {
            println!("{i:03}: {:08x}", u32::from_le_bytes(bytes.try_into().unwrap()));
        }
    }
}

/// Tool, not a test: GD_IN=<disc image> GD_OUT=<dir> cargo test gd_extract -- --ignored
/// Writes IP.BIN, the root directory's listing and the boot file of a GD-ROM.
#[cfg(test)]
#[test]
#[ignore]
fn gd_extract() {
    use std::io::Write;
    let input = std::env::var("GD_IN").unwrap();
    let out = std::path::PathBuf::from(std::env::var("GD_OUT").unwrap());
    let mut image = disc::DiscImage::open(std::path::Path::new(&input)).unwrap();
    if image.needs_chd_work() {
        image.lend_chd_work(chd_work());
    }
    let mut spare = vec![0u8; disc::CHD_SPARE];
    let mut user = |image: &mut disc::DiscImage, extent: u32| -> Vec<u8> {
        let mut s = [0u8; disc::SECTOR_SIZE];
        image.read_sector_with(extent + 150, &mut s, &mut spare).unwrap();
        s[16..16 + 2048].to_vec()
    };
    let mut ip = Vec::new();
    for i in 0..16 {
        ip.extend(user(&mut image, 45000 + i));
    }
    std::fs::write(out.join("IP.BIN"), &ip).unwrap();
    let boot = String::from_utf8_lossy(&ip[0x60..0x70]).trim().to_string();
    let pvd = user(&mut image, 45016);
    assert_eq!(&pvd[1..6], b"CD001");
    let root = u32::from_le_bytes(pvd[158..162].try_into().unwrap());
    let root_len = u32::from_le_bytes(pvd[166..170].try_into().unwrap());
    let mut dir = Vec::new();
    for i in 0..root_len.div_ceil(2048) {
        dir.extend(user(&mut image, root + i));
    }
    let mut list = std::fs::File::create(out.join("root.txt")).unwrap();
    let mut at = 0;
    while at < dir.len() {
        let len = dir[at] as usize;
        if len == 0 {
            at = (at / 2048 + 1) * 2048;
            continue;
        }
        let extent = u32::from_le_bytes(dir[at + 2..at + 6].try_into().unwrap());
        let size = u32::from_le_bytes(dir[at + 10..at + 14].try_into().unwrap());
        let flags = dir[at + 25];
        let name = String::from_utf8_lossy(&dir[at + 33..at + 33 + dir[at + 32] as usize]).to_string();
        writeln!(list, "{extent:8} {size:10} {flags:02x} {name}").unwrap();
        let plain = name.split(';').next().unwrap();
        if plain.eq_ignore_ascii_case(&boot) {
            let mut data = Vec::new();
            for i in 0..size.div_ceil(2048) {
                data.extend(user(&mut image, extent + i));
            }
            data.truncate(size as usize);
            std::fs::write(out.join("BOOT.BIN"), &data).unwrap();
        }
        at += len;
    }
}

/// Tool, not a test: GD_A=<image> GD_B=<image> cargo test gd_compare -- --ignored
/// The two images must give the same tables and the same sectors (a spread of them, and whole runs).
#[cfg(test)]
#[test]
#[ignore]
fn gd_compare() {
    let open = |var: &str| {
        let mut image = disc::DiscImage::open(std::path::Path::new(&std::env::var(var).unwrap())).unwrap();
        if image.needs_chd_work() {
            image.lend_chd_work(chd_work());
        }
        image
    };
    let (mut a, mut b) = (open("GD_A"), open("GD_B"));
    println!("TOC equal: {}", a.toc() == b.toc());
    assert_eq!(a.gdrom_table(), b.gdrom_table(), "GD-ROM table");
    assert_eq!(a.lead_out(), b.lead_out(), "lead-out");
    let end = a.lead_out();
    println!("lead-out {end}");
    let mut spare = vec![0u8; disc::CHD_SPARE];
    let (mut sa, mut sb) = ([0u8; disc::SECTOR_SIZE], [0u8; disc::SECTOR_SIZE]);
    let mut checked = 0u32;
    let mut lbas: Vec<u32> = (0..end).step_by(97).collect();
    for start in [150u32, 14500, 14700, 14864, 45150, 118000, 300000, end.saturating_sub(700)] {
        lbas.extend(start..(start + 600).min(end));
    }
    for lba in lbas {
        a.read_sector_with(lba, &mut sa, &mut spare).unwrap();
        b.read_sector_with(lba, &mut sb, &mut spare).unwrap();
        assert!(sa == sb, "sector {lba} differs");
        checked += 1;
    }
    println!("{checked} sectors equal");
}
