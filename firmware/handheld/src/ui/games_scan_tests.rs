use super::*;
use super::super::games_index::Index;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicU32;

const FIXTURE: &str = include_str!("../../host_tests/ui/assets/games_scan_fixture.txt");
const GOLDEN: &[u8] = include_bytes!("../../host_tests/ui/assets/games_scan_fixture.rbg");
const PYTHON: &str = "/srv/storage/gamebub/tools/venv-games/bin/python";
static NEXT: AtomicU32 = AtomicU32::new(0);

struct Card(PathBuf);

impl Card {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "gb434e-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn scan(&self) -> Summary {
        scan(&self.0, &AtomicBool::new(false), |_| {}).unwrap()
    }

    fn index(&self) -> Vec<u8> {
        fs::read(self.0.join("games/index.rbg")).unwrap()
    }

    fn fixture() -> Self {
        let card = Self::new();
        for line in FIXTURE.lines().filter(|l| !l.is_empty()) {
            let fields: Vec<&str> = line.split('|').collect();
            match fields[0] {
                "file" => card.write(fields[1], []),
                "cue" => card.write(fields[1], format!("{}\n", fields[2])),
                "core" => {
                    card.write(&format!("cores/{}/core.json", fields[1]), format!(
                        "{{\"metadata\":{{\"id\":\"{}\",\"name\":\"Test core\"}}}}", fields[2]
                    ));
                    let extensions = fields[3].split(',').map(|s| format!("\"{s}\""))
                        .collect::<Vec<_>>().join(",");
                    card.write(&format!("cores/{}/files.json", fields[1]), format!(
                        "{{\"files\":[{{\"extensions\":[{extensions}],\"user_selected\":true,\"id\":0}}]}}"
                    ));
                }
                _ => panic!("unknown fixture entry"),
            }
        }
        card
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn oracle(card: &Card) -> Vec<u8> {
    if !Path::new(PYTHON).exists() {
        return GOLDEN.to_vec();
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../scripts/rev2/make_games_index.py");
    let result = Command::new(PYTHON).arg(script).arg(&card.0).output().unwrap();
    assert!(result.status.success(), "{}\n{}", String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr));
    card.index()
}

fn same(actual: &[u8], expected: &[u8]) {
    let mismatch = actual.iter().zip(expected).position(|(a, b)| a != b);
    assert!(mismatch.is_none() && actual.len() == expected.len(),
        "index differs at {mismatch:?}; lengths {} / {}", actual.len(), expected.len());
}

#[test]
fn fixture_matches_python_and_committed_witness() {
    let card = Card::fixture();
    // The fixture includes a stale work directory: cleanup precedes the walk.
    card.scan();
    let actual = card.index();
    // After a change of the format: the witness is written anew by the script, never by the scan.
    if std::env::var_os("UPDATE_GOLDEN").is_some() && Path::new(PYTHON).exists() {
        let witness = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/games_scan_fixture.rbg");
        fs::write(witness, oracle(&card)).unwrap();
        return;
    }
    same(&actual, GOLDEN);
    same(&actual, &oracle(&card));
    assert!(!card.0.join(TMP).exists());
}

/// Two cores take `.bin`. For a core without folder names of its own, the folder named as the last
/// part of its id decides, as the script and the card page do.
#[test]
fn a_folder_named_after_a_new_core_decides_a_shared_extension() {
    let card = Card::new();
    for (id, extensions) in [("Wenwald.2600", "\"a26\",\"bin\""), ("Retro-Bub.MD", "\"md\",\"bin\"")] {
        card.write(&format!("cores/{id}/core.json"), format!("{{\"metadata\":{{\"id\":\"{id}\",\"name\":\"Test core\"}}}}"));
        card.write(&format!("cores/{id}/files.json"),
            format!("{{\"files\":[{{\"extensions\":[{extensions}],\"user_selected\":true,\"id\":0}}]}}"));
    }
    for file in ["roms/2600/Pitfall.bin", "roms/megadrive/Sonic.bin", "roms/Atari/Unknown.bin", "roms/Atari/River Raid.a26"] {
        card.write(file, []);
    }
    assert_eq!(card.scan().games, 3);
    same(&card.index(), &oracle(&card));
}

#[test]
fn empty_card_has_the_same_index_as_python() {
    let card = Card::new();
    assert_eq!(card.scan().games, 0);
    if Path::new(PYTHON).exists() {
        same(&card.index(), &oracle(&card));
    }
}

#[test]
fn covers_follow_paths_and_other_user_files_are_untouched() {
    let card = Card::fixture();
    let summary = card.scan();
    let mut index = card.index();
    let nc = u16::from_le_bytes([index[10], index[11]]) as usize;
    for i in 0..summary.games as usize {
        put32(&mut index, 136 + nc * 40 + i * 80 + 72, i as u32);
    }
    card.write("games/index.rbg", &index);
    card.write("games/thumbs.rbt", b"RBT1\x50\x00\x50\x00\xff\xff\x00\x00\x00\x00\x00\x00 covers must not be changed");
    card.write("games/recent.txt", b"recent must not be changed");
    card.write("games/favorites.txt", b"favorites must not be changed");
    let mut old = Index::open(std::io::Cursor::new(index)).unwrap();
    let path = "roms/gba/The Legend of Zelda.gba";
    let before = old.find(path).unwrap().unwrap();
    card.write("roms/gb/000 new.gb", []);
    card.write("roms/gb/001 new.gb", []);
    fs::remove_file(card.0.join("another/Same.gb")).unwrap();
    let result = card.scan();
    assert_eq!(result.covers, summary.games - 1);
    assert_eq!(result.games, summary.games + 1);
    let mut new = Index::open(std::io::Cursor::new(card.index())).unwrap();
    let after = new.find(path).unwrap().unwrap();
    assert_ne!(before, after);
    assert_eq!(new.game(after).unwrap().thumb, before);
    let added = new.find("roms/gb/000 new.gb").unwrap().unwrap();
    assert_eq!(new.game(added).unwrap().thumb, NONE);
    assert_eq!(fs::read(card.0.join("games/thumbs.rbt")).unwrap(), b"RBT1\x50\x00\x50\x00\xff\xff\x00\x00\x00\x00\x00\x00 covers must not be changed");
    assert_eq!(fs::read(card.0.join("games/recent.txt")).unwrap(), b"recent must not be changed");
    assert_eq!(fs::read(card.0.join("games/favorites.txt")).unwrap(), b"favorites must not be changed");
}

#[test]
fn allocation_refusal_changes_nothing_including_recovery_files() {
    let card = Card::new();
    card.write("games/index.rbg.old", b"old list");
    card.write("games/index.rbg.new", b"staged list");
    card.write("games/scan.tmp/keep", b"stale work");
    for budget in [0, WORK] {
        assert_eq!(scan_memory(&card.0, &AtomicBool::new(false), |_| {}, budget, || usize::MAX), Err(Error::Memory));
        assert_eq!(fs::read(card.0.join("games/index.rbg.old")).unwrap(), b"old list");
        assert_eq!(fs::read(card.0.join("games/index.rbg.new")).unwrap(), b"staged list");
        assert!(card.0.join("games/scan.tmp/keep").exists());
    }
}

#[test]
fn error_and_cancellation_keep_the_previous_list() {
    let card = Card::fixture();
    card.scan();
    let old = card.index();
    card.write("cores/Someone.Extra/core.json", b"malformed");
    assert!(scan(&card.0, &AtomicBool::new(false), |_| {}).is_err());
    same(&card.index(), &old);
    assert!(!card.0.join(TMP).exists());
    assert_eq!(scan(&card.0, &AtomicBool::new(true), |_| {}), Err(Error::Cancelled));
    same(&card.index(), &old);
}

#[test]
fn commit_recovers_at_every_interruption_point() {
    for point in 0..=4 {
        let card = Card::new();
        card.write("games/index.rbg", b"old list");
        card.write("games/index.rbg.old", b"stale backup");
        card.write("games/index.rbg.new", b"new list");
        let result = commit(&card.0, |step| {
            if step == point { Err(io::ErrorKind::Other.into()) } else { Ok(()) }
        });
        assert!(result.is_err());
        recover(&card.0).unwrap();
        assert_eq!(card.index(), if point < 3 { &b"old list"[..] } else { &b"new list"[..] });
        assert!(!card.0.join("games/index.rbg.new").exists());
        // A second boot is harmless, including a retained backup after the second rename.
        recover(&card.0).unwrap();
    }
}

#[test]
fn errors_writing_the_candidate_keep_the_old_index() {
    let card = Card::fixture();
    card.scan();
    let old = card.index();
    for step in 0..=2 {
        faults::IO.with(|fault| fault.set(Some(step)));
        let result = scan(&card.0, &AtomicBool::new(false), |_| {});
        faults::IO.with(|fault| fault.set(None));
        assert_eq!(result, Err(Error::Io));
        same(&card.index(), &old);
        assert!(!card.0.join("games/index.rbg.new").exists());
        assert!(!card.0.join(TMP).exists());
    }
}

#[test]
fn cancellation_at_each_pass_keeps_the_old_list() {
    let card = Card::fixture();
    card.scan();
    let old = card.index();
    for stage in [Stage::Scanning, Stage::Sorting, Stage::Titles, Stage::Writing] {
        faults::CANCEL.with(|fault| fault.set(Some(stage)));
        let result = scan(&card.0, &AtomicBool::new(false), |_| {});
        faults::CANCEL.with(|fault| fault.set(None));
        assert_eq!(result, Err(Error::Cancelled));
        same(&card.index(), &old);
        assert!(!card.0.join("games/index.rbg.new").exists());
        assert!(!card.0.join(TMP).exists());
    }
}

#[test]
fn bounded_arenas_accept_three_thousand_and_refuse_five_thousand() {
    assert_eq!(std::mem::size_of::<Entry>(), 20);
    for (count, expected) in [(3000, Ok(3000)), (5000, Err(Error::Limit(LIMIT)))] {
        let card = Card::new();
        card.write("games/index.rbg", b"old list");
        for i in 0..count {
            card.write(&format!("roms/gb/Game {i:05}.gb"), []);
        }
        tracking::start();
        let result = scan(&card.0, &AtomicBool::new(false), |_| {}).map(|s| s.games);
        let (peak, blocks, largest, live) = tracking::stop();
        assert_eq!(result, expected);
        println!("{count} games: own heap peak={peak}, allocations={blocks}, largest={largest}, live={live}");
        // A scan that made the list also takes the two blocks of the PNG decoder, after the sort block.
        assert_eq!(blocks, if result.is_ok() { 4 } else { 2 });
        assert_eq!(live, 0);
        assert_eq!(peak, SORT_SIZES[0] + WORK);
        assert_eq!(largest, SORT_SIZES[0]);
        if count == 5000 {
            same(&card.index(), b"old list");
        }
    }
}

#[test]
fn unicode_normalization_and_ascii_are_python_compatible() {
    let mut arena = [0; 2048];
    let mut output = [0; 256];
    for (input, expected) in [("E\u{301}", "É"), ("\u{1100}\u{1161}", "가"),
        ("a\u{315}\u{300}", "à\u{315}"), ("A\u{30a}\u{301}", "Ǻ")]
    {
        let n = nfc(input, &mut output, &mut arena).unwrap();
        assert_eq!(&output[..n], expected.as_bytes());
    }
    assert!(fold_eq("Straße", "STRASSE"));
    let n = ascii("Pokémon ﬁ 한글 日本", &mut output).unwrap();
    assert_eq!(&output[..n], b"Pokemon fi ?????? ??");
}

#[test]
fn cue_headers_after_short_comments_and_casefolded_names() {
    let card = Card::new();
    let mut buffer = [0; 512];
    let mut arena = [0; 2048];
    for (cue, wanted, expected) in [
        (";\nFILE \"Tést.bin\" BINARY\n", "tést.bin", (true, true)),
        ("R\nFI\nFILE data.bin BINARY\n", "DATA.BIN", (true, true)),
        ("FILE \"Straße.bin\" BINARY\n", "strasse.bin", (true, true)),
        ("\u{b}FILE data.bin BINARY", "data.bin", (true, true)),
        ("\u{2003}FILE\u{a0}data.bin BINARY", "data.bin", (true, true)),
        ("FILE \"bad\nFILE data.bin BINARY", "data.bin", (true, true)),
        ("FILE \"\" BINARY\n", "data.bin", (true, false)),
        ("REM no data\n", "data.bin", (false, false)),
    ] {
        card.write("test.cue", cue);
        let file = open(&card.0, "test.cue").unwrap();
        assert_eq!(cue_names(&mut Json::new(file, &mut buffer), wanted, &mut arena).unwrap(), expected);
    }
}

#[test]
fn unused_long_json_fields_do_not_limit_core_metadata() {
    let card = Card::new();
    card.write("cores/Test/core.json", format!(
        "{{\"metadata\":{{\"description\":\"{}\",\"id\":\"Test.Core\",\"name\":\"Test\"}}}}",
        "description ".repeat(1000)
    ));
    card.write(
        "cores/Test/files.json",
        br#"{"files":[{"id":0,"user_selected":true,"extensions":["test"]}]}"#,
    );
    card.write("roms/Example.test", []);
    assert_eq!(card.scan().games, 1);
    if Path::new(PYTHON).exists() {
        same(&card.index(), &oracle(&card));
    }
}

#[cfg(unix)]
#[test]
fn symlinks_are_not_games_or_directories_to_follow() {
    let card = Card::new();
    card.write("roms/Real.gb", []);
    std::os::unix::fs::symlink("Real.gb", card.0.join("roms/Linked.gb")).unwrap();
    std::os::unix::fs::symlink("roms", card.0.join("loop")).unwrap();
    assert_eq!(card.scan().games, 1);
}

/// Kept ignored so the required --ignored acceptance command measures the real card separately.
#[test]
#[ignore = "requires the read-only GB-419 card snapshot"]
fn real_card_name_copy_matches_python() {
    let source = Path::new("/srv/storage/gamebub/fpga/gb419/idx2/card");
    if !source.is_dir() {
        println!("real card snapshot absent; skipped");
        return;
    }
    assert!(Path::new(PYTHON).exists(), "real-card oracle requires the approved Python interpreter");
    let card = Card::new();
    let mut pending = vec![source.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_symlink() {
                continue;
            }
            let relative = path.strip_prefix(source).unwrap();
            if path.is_dir() {
                fs::create_dir_all(card.0.join(relative)).unwrap();
                pending.push(path);
            } else if relative.components().next().unwrap().as_os_str() != "games" {
                let keep = path.extension().is_some_and(|s| s.eq_ignore_ascii_case("json")
                    || s.eq_ignore_ascii_case("cue"));
                let contents = if keep { fs::read(&path).unwrap() } else { Vec::new() };
                card.write(relative.to_str().unwrap(), contents);
            }
        }
    }
    io_counts::reset();
    let start = Instant::now();
    let result = card.scan();
    let elapsed = start.elapsed();
    let operations = io_counts::get();
    println!("real card I/O: {operations:?}");
    let actual = card.index();
    same(&actual, &oracle(&card));
    println!("real card: {} games, PC scan {:.3} s, {} index bytes", result.games,
        elapsed.as_secs_f64(), actual.len());
}

#[test]
fn review_cases_damaged_list_leftover_core_folder_stale_old_and_folder_names() {
    let card = Card::fixture();
    let first = card.scan();
    let list = card.index();

    // A folder under /cores without core.json is not a core and does not stop the scan.
    card.write("cores/__MACOSX/note.txt", b"x");
    assert_eq!(card.scan(), first);
    assert_eq!(card.index(), list);

    // A damaged old list or covers file: the scan still runs, no cover is kept.
    card.write("games/thumbs.rbt", b"RBT1\x50\x00\x50\x00\x05\x00\x00\x00\x00\x00\x00\x00");
    for bad in [&b""[..], &b"RBG1"[..], &list[..list.len() / 2]] {
        card.write("games/index.rbg", bad);
        let again = card.scan();
        assert_eq!((again.games, again.covers), (first.games, 0));
        assert_eq!(card.index(), list);
    }

    // An old list left after the new one is in place is removed, not kept for later.
    card.write("games/index.rbg.old", b"stale");
    recover(&card.0).unwrap();
    assert!(!card.0.join("games/index.rbg.old").exists());
    assert_eq!(card.index(), list);
    // Without a list the old one comes back.
    fs::rename(card.0.join("games/index.rbg"), card.0.join("games/index.rbg.old")).unwrap();
    recover(&card.0).unwrap();
    assert_eq!(card.index(), list);

    // A folder is entered whatever its name looks like, and a folder named like a game is not one.
    card.write("roms/gb/Vol. 2/Inside.gb", []);
    card.write("roms/gb/Folder.gb/readme.txt", b"x");
    assert_eq!(card.scan().games, first.games + 1);
}

/// A PNG made by Pillow: a gradient, so that a wrong row or column shows.
fn png(card: &Card, path: &str, width: u32, height: u32) {
    let path = card.0.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let code = "import sys\nfrom PIL import Image\nw, h = int(sys.argv[2]), int(sys.argv[3])\n\
        im = Image.new('RGBA', (w, h))\n\
        im.putdata([(x * 255 // w, y * 255 // h, (x + y) % 256, 255 if x > w // 8 else 0) for y in range(h) for x in range(w)])\n\
        im.save(sys.argv[1])\n";
    let done = Command::new(PYTHON).args(["-c", code, path.to_str().unwrap(), &width.to_string(), &height.to_string()])
        .status().unwrap();
    assert!(done.success());
}

/// What the decoder alone makes of a PNG: the scan has to store exactly this.
fn picture(card: &Card, path: &str, width: u32, height: u32) -> Vec<u8> {
    let mut window = vec![0; crate::png_thumb::WINDOW_BYTES];
    let mut small = vec![0; crate::png_thumb::SMALL_BYTES];
    let mut out = Vec::new();
    let mut file = fs::File::open(card.0.join(path)).unwrap();
    // Console pictures lose their empty margins; covers are taken whole.
    let part = if width == 80 { None } else { crate::png_thumb::content(&mut file, &mut window, &mut small).unwrap() };
    std::io::Seek::rewind(&mut file).unwrap();
    crate::png_thumb::decode_box(&mut file, &mut window, &mut small,
        width, height, part, &mut |row| out.extend_from_slice(row), &mut |_| {}).unwrap();
    assert_eq!(out.len(), (width * height * 2) as usize);
    out
}

/// The list without its cover numbers.
fn bare(mut index: Vec<u8>) -> Vec<u8> {
    let nc = u16::from_le_bytes([index[10], index[11]]) as usize;
    for i in 0..get32(&index, 12) as usize {
        put32(&mut index, 136 + nc * 40 + i * 80 + 72, NONE);
    }
    index
}

/// The script's list for the card as it is. The script writes its own list and covers on the
/// card, so what the console made is put back afterwards.
fn script_list(card: &Card) -> Vec<u8> {
    let files = ["games/index.rbg", "games/thumbs.rbt"].map(|name| (name, fs::read(card.0.join(name)).ok()));
    let list = bare(oracle(card));
    for (name, bytes) in files {
        match bytes {
            Some(bytes) => card.write(name, bytes),
            None => { let _ = fs::remove_file(card.0.join(name)); }
        }
    }
    list
}

fn thumb_of(card: &Card, path: &str) -> u32 {
    let mut index = Index::open(std::io::Cursor::new(card.index())).unwrap();
    let game = index.find(path).unwrap().unwrap();
    index.game(game).unwrap().thumb
}

/// The same PNG gives a console picture of the same size at the same place on the console and in
/// the card page, margins cut away in both. (The colours are not equal: the page scales with a
/// Lanczos filter, the console with a box filter that needs no memory.) The page stores the
/// picture alone, the console the whole box around it.
#[test]
fn a_console_picture_is_as_large_as_the_one_the_page_makes() {
    let card = Card::fixture();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors()
        .find(|p| p.join("web/card/test/console-picture.mjs").exists()).unwrap().to_path_buf();
    for name in ["GBA", "MD", "Other", "Jaguar"] {
        let source = root.join(format!("assets/consoles/{name}.png"));
        fs::create_dir_all(card.0.join("check")).unwrap();
        fs::copy(&source, card.0.join(format!("check/{name}.png"))).unwrap();
        for (width, height) in [(96usize, 64usize), (192, 128)] {
            let made = Command::new("node").arg(root.join("web/card/test/console-picture.mjs"))
                .args([source.to_str().unwrap(), &width.to_string(), &height.to_string()]).output().unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            let page: Vec<u8> = made.stdout.chunks(2)
                .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()).collect();
            let (w, h) = (u16::from_le_bytes([page[4], page[5]]) as usize, u16::from_le_bytes([page[6], page[7]]) as usize);
            assert!(w == width || h == height, "{name}: {w} x {h} does not fill the box");
            let console = picture(&card, &format!("check/{name}.png"), width as u32, height as u32);
            let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
            for y in 0..height {
                for x in 0..width {
                    if console[(y * width + x) * 2 + 1] & 0x80 != 0 {
                        (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x + 1), bottom.max(y + 1));
                    }
                }
            }
            // One pixel of difference at an edge is the filter.
            let near = |a: usize, b: usize| a.abs_diff(b) <= 1;
            assert!(near(left, (width - w) / 2) && near(top, (height - h) / 2)
                && near(right, (width - w) / 2 + w) && near(bottom, (height - h) / 2 + h),
                "{name} {width}: console {left},{top}..{right},{bottom}, page {w} x {h}");
        }
    }
}

#[test]
fn covers_and_console_pictures_are_made_from_png_files_on_the_card() {
    let card = Card::fixture();
    png(&card, "roms/gba/The Legend of Zelda.png", 300, 420);
    png(&card, "roms/gb/Imgs/Same.png", 500, 250);
    png(&card, "roms/gbc/Imgs/Same.png", 64, 64);
    // muOS folders are not looked at.
    png(&card, "MUOS/info/catalogue/gba/box/Supermario.png", 64, 64);
    // Not pictures of games: a PNG that is no PNG, one for no game.
    card.write("roms/gba/Supermario.png", b"not a PNG");
    png(&card, "roms/gba/Nobody.png", 20, 20);
    png(&card, "games/consoles/MD.png", 400, 400);
    png(&card, "games/consoles/Retro-Bub.SMS.png", 96, 30);
    card.write("games/consoles/Retro-Bub.Saturn.rbi", b"the user's own stays");
    png(&card, "games/consoles/Retro-Bub.Saturn.png", 50, 50);

    let summary = card.scan();
    assert_eq!((summary.made, summary.covers, summary.icons), (3, 3, 2));
    // Apart from the cover numbers the list is the script's.
    same(&bare(card.index()), &script_list(&card));
    let thumbs = fs::read(card.0.join("games/thumbs.rbt")).unwrap();
    assert_eq!(&thumbs[..16], b"RBT1\x50\x00\x50\x00\x03\x00\x00\x00\x00\x00\x00\x00");
    assert_eq!(thumbs.len(), 16 + 3 * 12800);
    let mut seen = [false; 3];
    for (game, source) in [
        ("roms/gba/The Legend of Zelda.gba", "roms/gba/The Legend of Zelda.png"),
        ("roms/gb/Same.gb", "roms/gb/Imgs/Same.png"),
        ("roms/gbc/Same.gbc", "roms/gbc/Imgs/Same.png"),
    ] {
        let number = thumb_of(&card, game) as usize;
        assert!(number < 3 && !seen[number], "{game}");
        seen[number] = true;
        assert!(thumbs[16 + number * 12800..16 + (number + 1) * 12800] == picture(&card, source, 80, 80)[..], "{game}");
    }
    for game in ["roms/gba/Supermario.gba", "roms/gb/Dr. Mario (World).gb", "another/Same.gb"] {
        assert_eq!(thumb_of(&card, game), NONE, "{game}");
    }
    for (id, source) in [("Retro-Bub.MD", "games/consoles/MD.png"), ("Retro-Bub.SMS", "games/consoles/Retro-Bub.SMS.png")] {
        let icon = fs::read(card.0.join(format!("games/consoles/{id}.rbi"))).unwrap();
        assert_eq!(&icon[..8], b"RBI1\x60\x00\x40\x00");
        assert!(icon[8..] == picture(&card, source, 96, 64)[..], "{id}");
        crate::ui::games_index::read_picture(std::io::Cursor::new(icon), 96, 64).unwrap();
    }
    // The empty left eighth of the test pictures is cut away before the picture is fitted.
    let (mut window, mut small) = (vec![0; crate::png_thumb::WINDOW_BYTES], vec![0; crate::png_thumb::SMALL_BYTES]);
    let mut file = fs::File::open(card.0.join("games/consoles/MD.png")).unwrap();
    assert_eq!(crate::png_thumb::content(&mut file, &mut window, &mut small).unwrap(), Some([51, 0, 349, 400]));
    let md = fs::read(card.0.join("games/consoles/Retro-Bub.MD.rbi")).unwrap();
    let opaque = |x: usize, y: usize| md[8 + (y * 96 + x) * 2 + 1] & 0x80 != 0;
    // 349 x 400 fits the 96 x 64 box as 56 x 64, centered: columns 20..76.
    assert!(!opaque(19, 32) && opaque(20, 32) && opaque(75, 32) && !opaque(76, 32) && opaque(20, 0) && opaque(75, 63));
    assert_eq!(fs::read(card.0.join("games/consoles/Retro-Bub.Saturn.rbi")).unwrap(), b"the user's own stays");
    assert!(!card.0.join("games/consoles/icon.tmp").exists());

    // A second scan keeps the covers by path, makes nothing and changes no picture.
    let index = card.index();
    let again = card.scan();
    assert_eq!((again.made, again.covers, again.icons), (0, 3, 0));
    same(&card.index(), &index);
    assert!(fs::read(card.0.join("games/thumbs.rbt")).unwrap() == thumbs);
}

#[test]
fn stopping_keeps_the_covers_made_and_the_next_scan_continues() {
    let card = Card::fixture();
    png(&card, "roms/gb/123.png", 100, 100);
    png(&card, "roms/gba/Supermario.png", 100, 60);
    // B before the first cover: the list is in place, no picture is made.
    faults::CANCEL.with(|fault| fault.set(Some(Stage::Covers)));
    let stopped = scan(&card.0, &AtomicBool::new(false), |_| {});
    faults::CANCEL.with(|fault| fault.set(None));
    assert_eq!(stopped.map(|s| (s.made, s.covers)), Ok((0, 0)));
    assert!(!card.0.join("games/thumbs.rbt").exists());
    assert_eq!(card.index(), bare(card.index()));
    same(&card.index(), &script_list(&card));

    // B in the middle of the second picture: the first stays, the second waits for the next scan.
    let reads = std::cell::Cell::new(0u32);
    {
        // How many reads the first picture takes: a scan of it alone.
        let alone = Card::new();
        alone.write("a.gb", []);
        png(&alone, "a.png", 100, 100);
        faults::ART_READ.with(|fault| fault.set(Some(u32::MAX)));
        assert_eq!(alone.scan().made, 1);
        reads.set(u32::MAX - faults::ART_READ.with(|fault| fault.replace(None)).unwrap());
        assert!(reads.get() > 2);
    }
    faults::ART_READ.with(|fault| fault.set(Some(reads.get() + 2)));
    let partial = scan(&card.0, &AtomicBool::new(false), |_| {}).unwrap();
    faults::ART_READ.with(|fault| fault.set(None));
    assert_eq!((partial.made, partial.covers), (1, 1));
    assert_eq!(fs::metadata(card.0.join("games/thumbs.rbt")).unwrap().len(), 16 + 12800);

    // A picture that was written but not counted (power loss) gives its place to the next one.
    let mut thumbs = fs::read(card.0.join("games/thumbs.rbt")).unwrap();
    thumbs.extend_from_slice(&[0xAA; 5000]);
    card.write("games/thumbs.rbt", &thumbs);
    let rest = card.scan();
    assert_eq!((rest.made, rest.covers), (1, 2));
    let thumbs = fs::read(card.0.join("games/thumbs.rbt")).unwrap();
    assert_eq!(get32(&thumbs, 8), 2);
    assert_eq!(thumbs.len(), 16 + 2 * 12800);
    let (first, second) = (thumb_of(&card, "roms/gb/123.gb") as usize, thumb_of(&card, "roms/gba/Supermario.gba") as usize);
    assert_eq!(first + second, 1);
    assert!(thumbs[16 + first * 12800..][..12800] == picture(&card, "roms/gb/123.png", 80, 80)[..]);
    assert!(thumbs[16 + second * 12800..][..12800] == picture(&card, "roms/gba/Supermario.png", 80, 80)[..]);
}

#[test]
fn a_damaged_cover_file_is_left_alone_and_the_scan_succeeds() {
    let card = Card::fixture();
    png(&card, "roms/gb/123.png", 100, 100);
    for damaged in [&b"RBT1\x50\x00\x50\x00\xff\xff\x00\x00\x00\x00\x00\x00 too short"[..], b"RBT1\x40\x00\x40\x00\0\0\0\0\0\0\0\0"] {
        card.write("games/thumbs.rbt", damaged);
        let summary = card.scan();
        assert_eq!((summary.made, summary.covers), (0, 0));
        assert_eq!(fs::read(card.0.join("games/thumbs.rbt")).unwrap(), damaged);
        assert_eq!(card.index(), bare(card.index()));
    }
}

#[test]
fn a_cover_file_without_a_whole_header_is_made_anew_and_a_broken_list_is_not_grown() {
    let card = Card::fixture();
    png(&card, "roms/gb/123.png", 100, 100);
    card.write("games/thumbs.rbt", b"RB");
    assert_eq!(card.scan().made, 1);
    assert_eq!(fs::metadata(card.0.join("games/thumbs.rbt")).unwrap().len(), 16 + 12800);

    // A core whose id is no plain file name gets no picture.
    card.write("cores/Odd/core.json", "{\"metadata\":{\"id\":\"../Odd\",\"name\":\"Odd\"}}");
    card.write("cores/Odd/files.json", "{\"files\":[{\"extensions\":[\"odd\"],\"user_selected\":true,\"id\":0}]}");
    png(&card, "games/consoles/Odd.png", 50, 50);
    let summary = card.scan();
    assert_eq!(summary.icons, 0);
    assert!(!card.0.join("games/Odd.rbi").exists());
}

/// Run with --ignored --nocapture. BENCH_THUMBS is a copy of a card's thumbs.rbt after a scan on
/// the console, BENCH_TSV has lines "cover<TAB>number in thumbs.rbt<TAB>png" and
/// "icon<TAB>rbi<TAB>png". What the console stored must be what the decoder makes on the computer.
/// Nothing is written.
#[test]
#[ignore = "needs a copy of a card scanned on the console"]
fn console_pictures_are_the_computers() {
    let (Some(list), Some(thumbs)) = (std::env::var_os("BENCH_TSV"), std::env::var_os("BENCH_THUMBS")) else {
        return;
    };
    let decoded = |path: &str, width: u32, height: u32| {
        let mut window = vec![0; crate::png_thumb::WINDOW_BYTES];
        let mut small = vec![0; crate::png_thumb::SMALL_BYTES];
        let mut out = Vec::new();
        let mut file = fs::File::open(path).unwrap();
        let part = if width == 80 { None } else { crate::png_thumb::content(&mut file, &mut window, &mut small).unwrap() };
        std::io::Seek::rewind(&mut file).unwrap();
        crate::png_thumb::decode_box(&mut file, &mut window, &mut small,
            width, height, part, &mut |row| out.extend_from_slice(row), &mut |_| {}).unwrap();
        out
    };
    let thumbs = fs::read(thumbs).unwrap();
    let (mut covers, mut icons) = (0, 0);
    for line in fs::read_to_string(list).unwrap().lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields[0] == "cover" {
            let number: usize = fields[1].parse().unwrap();
            assert!(thumbs[16 + number * 12800..][..12800] == decoded(fields[2], 80, 80)[..], "{}", fields[2]);
            covers += 1;
        } else {
            let icon = fs::read(fields[1]).unwrap();
            assert!(&icon[..8] == b"RBI1\x60\x00\x40\x00" && icon[8..] == decoded(fields[2], 96, 64)[..], "{}", fields[1]);
            icons += 1;
        }
    }
    println!("identical with the computer: {covers} covers, {icons} console pictures");
}

#[test]
fn genres_come_from_the_table_and_the_file_of_the_user() {
    let card = Card::new();
    for path in ["roms/gb/Unknown.gb", "roms/gb/Tetris.gb", "roms/gb/Pac-Man.gb", "roms/gb/RPG/Unknown.gb"] { card.write(path, []); }
    let genres = |paths: &[&str]| -> Vec<(u8, bool)> {
        card.scan();
        let mut index = Index::open(std::io::Cursor::new(card.index())).unwrap();
        paths.iter().map(|path| {
            let at = index.find(path).unwrap().unwrap();
            let game = index.game(at).unwrap();
            (game.genres, game.arcade)
        }).collect()
    };
    let paths = ["roms/gb/Unknown.gb", "roms/gb/Tetris.gb", "roms/gb/Pac-Man.gb", "roms/gb/RPG/Unknown.gb"];
    let plain = genres(&paths);
    assert_eq!((plain[0], plain[1], plain[2].1, plain[3]), ((0, false), (6, false), true, (0x54, false)));
    card.write("games/genres.txt", "\u{feff}# mine\r\nTetris (World).gb = Music, Arcade Classics\r\nUnknown = Sports\r\n");
    assert_eq!(genres(&paths), [(8, false), (15, true), plain[2], (8, false)]);
    // Without the file, what it said is gone.
    fs::remove_file(card.0.join("games/genres.txt")).unwrap();
    assert_eq!(genres(&paths), plain);
}
