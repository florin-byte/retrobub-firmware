use super::*;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Card(PathBuf);
impl Card {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("gb435b-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(root.join("games/lists")).unwrap();
        Self(root)
    }
    fn write(&self, path: &str, data: impl AsRef<[u8]>) { fs::write(self.0.join(path), data).unwrap(); }
    fn list(&self, name: &str, data: impl AsRef<[u8]>) { self.write(&format!("games/lists/{name}.txt"), data); }
    fn read(&self, name: &str) -> Vec<u8> { fs::read(self.0.join(format!("games/lists/{name}.txt"))).unwrap() }
    fn index(&self, data: &[u8]) { self.write("games/index.rbg", data); }
}
impl Drop for Card { fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); } }

fn fixture() -> Vec<u8> {
    let mut bytes = games_index::build(
        &[("Game-Bub.GB", "GB"), ("Game-Bub.GB", "GBC"), ("Game-Bub.GBA", "GBA")],
        &[
            ("Alpha Bomber", 0, "roms/gb/00 Top 20/Alpha.gb", 0),
            ("Beta", 1, "roms/gbc/Top 20/Beta.gbc", games_index::NO_THUMB),
            ("Bomber Again", 2, "roms/gba/Puzzle/Bomber.gba", 1),
            ("Duplicate A", 0, "roms/gb/a/Same.gb", 2),
            ("Duplicate B", 2, "roms/gba/b/Same.gb", games_index::NO_THUMB),
            ("Gamma", 0, "roms/gb/Hidden Gems/Gamma.gb", 3),
        ]);
    let start = 136 + 3 * 40;
    for (n, genres) in [0x12, 0x11, 6, 0, 0, 0x43].iter().enumerate() { bytes[start + n * 80 + 71] = *genres; }
    // Arcade Classics: one with a genre, one without.
    for n in [2, 4] { bytes[start + n * 80 + 76] = 1; }
    bytes
}
fn selected(card: &Card, filter: Filter, cores: Option<&[u8]>) -> Vec<u16> {
    let mut index = Index::open(Cursor::new(fixture())).unwrap();
    select(&mut index, &card.0, &filter, cores).unwrap()
}

#[test]
fn formats_fallback_ambiguity_folders_search_and_console() {
    let card = Card::new();
    card.list("Test", "\u{feff}# comment\r\n  E:\\roms\\gb\\00 Top 20\\Alpha.gb \r\n9\told/Beta.gbc\r\nSame.gb\nMissing.gb\nroms/gba/Puzzle/\nsearch: gamma\n");
    assert_eq!(selected(&card, Filter::List("test".into()), None), [0, 1, 2, 5]);
    assert_eq!(selected(&card, Filter::List("test".into()), Some(&[0, 1])), [0, 1, 5]);
    assert_eq!(selected(&card, Filter::List("test".into()), Some(&[0])), [0, 5]);
    card.list("Ambiguous", "old/Same.gb\n");
    assert_eq!(selected(&card, Filter::List("Ambiguous".into()), Some(&[0])), []);
    card.list("Exact", "roms/gb/a/Same.gb\n");
    assert_eq!(selected(&card, Filter::List("Exact".into()), None), [3]);
    assert_eq!(selected(&card, Filter::Folder("Top 20".into()), None), [0, 1]);
    assert_eq!(selected(&card, Filter::Folder("Puzzle".into()), None), []);
    assert_eq!(selected(&card, Filter::Search("bomber".into()), None), [0, 2]);
    assert_eq!(selected(&card, Filter::Genre(1), None), [0, 1]);
    assert_eq!(selected(&card, Filter::Genre(0), None), [3]);
    assert_eq!(selected(&card, Filter::Genre(6), None), [2]);
    assert_eq!(selected(&card, Filter::Genre(16), None), [2, 4]);
    let mut index = Index::open(Cursor::new(fixture())).unwrap();
    assert_eq!(index.game(0).unwrap().genres, 0x12);
    let cores = index.cores_of("Game-Bub.GB").unwrap();
    assert_eq!(select(&mut index, &card.0, &Filter::All, Some(&cores)).unwrap(), [0, 1, 3, 5]);
}

#[test]
fn empty_query_and_punctuation_use_the_games_search() {
    let card = Card::new();
    card.list("Search", "search: Bomber!!!Again\n");
    assert_eq!(selected(&card, Filter::List("Search".into()), None), [2]);
    card.list("Search", "search:\n");
    assert_eq!(selected(&card, Filter::List("Search".into()), None), [0, 1, 2, 3, 4, 5]);
}

#[test]
fn line_and_list_limits_hidden_files_and_names() {
    let card = Card::new();
    card.list("._x", "Alpha.gb\n");
    card.list(".hidden", "Alpha.gb\n");
    let mut lines = "# comment\n\n".to_string();
    lines.push_str(&format!("{}\n", "x".repeat(513)));
    for _ in 1..LINES_MAX { lines.push_str("missing.gb\n"); }
    lines.push_str("Alpha.gb\n");
    card.list("Limit", lines);
    assert_eq!(selected(&card, Filter::List("Limit".into()), None), []);
    assert_eq!(lists(&card.0).unwrap().len(), 2);
    assert!(matches!(create(&card.0, "limit"), Err(Error::NameTaken)));
    for bad in ["", ".dot", "x/y", "x\\y", "x:y", "x*y", "x?y", "x\"y", "x<y", "x>y", "x|y", " x", "x\n"] {
        assert!(matches!(create(&card.0, bad), Err(Error::InvalidName)), "{bad:?}");
    }
    assert!(matches!(create(&card.0, &"x".repeat(25)), Err(Error::InvalidName)));
    create(&card.0, &"é".repeat(24)).unwrap();
    while lists(&card.0).unwrap().len() < LISTS_MAX {
        create(&card.0, &format!("List{:02}", lists(&card.0).unwrap().len())).unwrap();
    }
    assert!(matches!(create(&card.0, "Extra"), Err(Error::ListLimit)));
}

#[test]
fn direct_removal_preserves_comments_missing_lines_order_and_line_endings() {
    let card = Card::new(); card.index(&fixture());
    let original = b"\xef\xbb\xbf# keep\r\nold/Alpha.gb\r\n0\troms/gb/00 Top 20/Alpha.gb\nmissing.gb\r\nBeta.gbc";
    card.list("Test", original);
    toggle(&mut open_index(&card.0).unwrap(), &card.0, "Test", "roms/gb/00 Top 20/Alpha.gb", false).unwrap();
    assert_eq!(card.read("Test"), b"\xef\xbb\xbf# keep\r\nmissing.gb\r\nBeta.gbc");
    toggle(&mut open_index(&card.0).unwrap(), &card.0, "Test", "roms/gb/Hidden Gems/Gamma.gb", true).unwrap();
    assert_eq!(card.read("Test"), b"\xef\xbb\xbf# keep\r\nmissing.gb\r\nBeta.gbc\nroms/gb/Hidden Gems/Gamma.gb\n");
    let before = card.read("Test");
    toggle(&mut open_index(&card.0).unwrap(), &card.0, "Test", "roms/gb/Hidden Gems/Gamma.gb", true).unwrap();
    assert_eq!(card.read("Test"), before);
}

#[test]
fn indirect_rules_and_search_only_lists_have_distinct_errors() {
    let card = Card::new(); card.index(&fixture());
    card.list("Mixed", "Alpha.gb\nroms/gb/00 Top 20/\n");
    assert!(matches!(toggle(&mut open_index(&card.0).unwrap(), &card.0, "Mixed", "Alpha.gb", false), Err(Error::Indirect)));
    card.list("Mixed", "Alpha.gb\nsearch: alpha\n");
    assert!(matches!(toggle(&mut open_index(&card.0).unwrap(), &card.0, "Mixed", "Alpha.gb", false), Err(Error::Indirect)));
    create_search(&card.0, "Query", "bomber").unwrap();
    assert!(matches!(toggle(&mut open_index(&card.0).unwrap(), &card.0, "Query", "Alpha.gb", true), Err(Error::SearchOnly)));
    let all = contains(&mut open_index(&card.0).unwrap(), &card.0, "roms/gb/00 Top 20/Alpha.gb").unwrap();
    assert!(!all.iter().any(|l| l.name == "Query"));
    assert!(all.iter().find(|l| l.name == "Mixed").unwrap().on);
    rename(&card.0, "Mixed", "Renamed").unwrap();
    assert!(matches!(rename(&card.0, "Renamed", "QUERY"), Err(Error::NameTaken)));
    delete(&card.0, "Renamed").unwrap();
    assert!(matches!(delete(&card.0, "Favorites"), Err(Error::FavoritesProtected)));
}

#[test]
fn migration_is_once_and_keeps_old_file() {
    let card = Card::new();
    let old = b"13\troms/gb/00 Top 20/Alpha.gb\n999\tmissing.gb\n";
    card.write("games/favorites.txt", old);
    migrate_favorites(&card.0).unwrap();
    assert_eq!(card.read("Favorites"), b"roms/gb/00 Top 20/Alpha.gb\nmissing.gb\n");
    card.write("games/favorites.txt", "changed\n");
    migrate_favorites(&card.0).unwrap();
    assert_eq!(card.read("Favorites"), b"roms/gb/00 Top 20/Alpha.gb\nmissing.gb\n");
    assert_eq!(fs::read(card.0.join("games/favorites.txt")).unwrap(), b"changed\n");
}

#[test]
fn previews_are_spread_and_skip_missing_art() {
    let mut index = Index::open(Cursor::new(fixture())).unwrap();
    assert_eq!(covers(&mut index, &[0, 1, 2, 3, 4, 5]).unwrap(), [0, 1, 2, 3]);
    assert_eq!(covers(&mut index, &[1, 4]).unwrap(), [0u32; 0]);
    assert_eq!(covers(&mut index, &[0, 5]).unwrap(), [0, 3]);
}

#[test]
fn every_toggle_io_failure_propagates_and_recovers_old_or_new() {
    let card = Card::new(); card.index(&fixture());
    let before = b"# keep\r\nmissing.gb\r\n";
    let after = b"# keep\r\nmissing.gb\r\nAlpha.gb\n";
    card.list("Test", before);
    let mut index = open_index(&card.0).unwrap();
    fault::start(usize::MAX);
    toggle(&mut index, &card.0, "Test", "Alpha.gb", true).unwrap();
    let steps = fault::stop();
    drop(index);
    for fail in 0..steps {
        card.list("Test", before);
        recover(&card.0).unwrap();
        let mut index = open_index(&card.0).unwrap();
        fault::start(fail);
        let result = toggle(&mut index, &card.0, "Test", "Alpha.gb", true);
        fault::stop();
        assert!(result.is_err(), "step {fail}/{steps}");
        recover(&card.0).unwrap();
        let bytes = card.read("Test");
        assert!(bytes == before || bytes == after, "step {fail}/{steps}: {bytes:?}");
    }
}

#[test]
fn every_list_and_index_read_failure_is_an_error() {
    let card = Card::new(); card.index(&fixture()); card.list("Test", "Alpha.gb\n");
    fault::start(usize::MAX);
    let mut index = open_index(&card.0).unwrap();
    select(&mut index, &card.0, &Filter::List("Test".into()), None).unwrap();
    let steps = fault::stop();
    for fail in 0..steps {
        fault::start(fail);
        let result = open_index(&card.0).and_then(|mut index| select(&mut index, &card.0, &Filter::List("Test".into()), None));
        fault::stop();
        assert!(result.is_err(), "step {fail}/{steps}");
    }
}

#[test]
fn exact_line_limit_accepts_bom_crlf_and_preserves_oversized_comments() {
    let card = Card::new(); card.index(&fixture());
    let text = format!("\u{feff}{}Alpha.gb\r\n#{}\r\nmissing.gb\n", " ".repeat(504), "x".repeat(2000));
    card.list("Long", &text);
    assert_eq!(selected(&card, Filter::List("Long".into()), None), [0]);
    toggle(&mut open_index(&card.0).unwrap(), &card.0, "Long", "Alpha.gb", false).unwrap();
    assert_eq!(card.read("Long"), format!("#{}\r\nmissing.gb\n", "x".repeat(2000)).as_bytes());
}

#[test]
fn adding_at_the_line_cap_is_distinct_from_creating_at_the_list_cap() {
    let card = Card::new(); card.index(&fixture());
    card.list("Full", "missing.gb\n".repeat(LINES_MAX));
    assert!(matches!(toggle(&mut open_index(&card.0).unwrap(), &card.0, "Full", "Alpha.gb", true), Err(Error::LineLimit)));
    assert_eq!(card.read("Full"), "missing.gb\n".repeat(LINES_MAX).as_bytes());
}

fn large_fixture(n: usize) -> Vec<u8> {
    let titles: Vec<String> = (0..n).map(|i| format!("Game {i:05}")).collect();
    let paths: Vec<String> = (0..n).map(|i| format!("roms/gb/Top 20/Game{i:05}.gb")).collect();
    let games: Vec<(&str, u8, &str, u32)> = (0..n).map(|i| (titles[i].as_str(), (i % 2) as u8, paths[i].as_str(), i as u32)).collect();
    games_index::build(&[("Game-Bub.GB", "GB"), ("Game-Bub.GB", "GBC")], &games)
}
fn measure<T>(label: &str, f: impl FnOnce() -> T) -> T {
    tracking::start();
    let value = f();
    let (peak, largest, _) = tracking::stop();
    assert!(peak > 0, "{label}: the allocator is not watched");
    eprintln!("lists, {label}: peak={peak}, largest={largest}");
    assert!(largest <= 24 * 1024, "{label}: block {largest}");
    assert!(peak <= 40 * 1024, "{label}: peak {peak}");
    value
}

#[test]
fn memory_at_8192_games_and_24_lists_of_500_lines() {
    let card = Card::new();
    let bytes = large_fixture(8192); card.index(&bytes);
    let mut list = String::new();
    for i in 0..500 { list.push_str(&format!("roms/gb/Top 20/Game{i:05}.gb\n")); }
    card.list("Favorites", &list);
    for i in 1..24 { card.list(&format!("List{i:02}"), &list); }
    let mut index = Index::open(Cursor::new(&bytes)).unwrap();
    let selected = measure("select list", || select(&mut index, &card.0, &Filter::List("Favorites".into()), None).unwrap());
    assert_eq!(selected.len(), 500);
    let selected = measure("select all", || select(&mut index, &card.0, &Filter::All, None).unwrap());
    assert_eq!(selected.len(), 8192);
    let membership = measure("contains", || contains(&mut open_index(&card.0).unwrap(), &card.0, "roms/gb/Top 20/Game00000.gb").unwrap());
    assert_eq!(membership.len(), 24);
    assert!(membership.iter().all(|m| m.on));
    measure("toggle remove", || toggle(&mut open_index(&card.0).unwrap(), &card.0, "Favorites", "roms/gb/Top 20/Game00000.gb", false).unwrap());
    measure("toggle add", || toggle(&mut open_index(&card.0).unwrap(), &card.0, "Favorites", "roms/gb/Top 20/Game00000.gb", true).unwrap());
    let cover = measure("covers", || covers(&mut index, &selected).unwrap());
    assert_eq!(cover, [0, 2730, 5460, 8191]);
    let over = measure("overview", || overview(&mut index, &card.0, None).unwrap());
    assert_eq!((over.games, over.lists.len()), (8192, 24));
    assert!(over.lists.iter().all(|l| l.count == 500));
}

#[test]
fn games_above_the_limit_of_an_index_are_not_listed() {
    let card = Card::new();
    let bytes = large_fixture(9000);
    let mut index = Index::open(Cursor::new(&bytes)).unwrap();
    let selected = select(&mut index, &card.0, &Filter::All, None).unwrap();
    assert_eq!((selected.len(), selected.last()), (8192, Some(&8191)));
}

#[test]
fn recovery_itself_can_be_interrupted_at_every_step() {
    let card = Card::new();
    card.write("games/lists/.Test.txt.old", "old\n");
    card.write("games/lists/.Test.txt.new", "new\n");
    fault::start(usize::MAX);
    recover(&card.0).unwrap();
    let steps = fault::stop();
    for fail in 0..steps {
        fs::remove_file(card.0.join("games/lists/Test.txt")).unwrap();
        card.write("games/lists/.Test.txt.old", "old\n");
        card.write("games/lists/.Test.txt.new", "new\n");
        fault::start(fail);
        assert!(recover(&card.0).is_err());
        fault::stop();
        recover(&card.0).unwrap();
        assert_eq!(card.read("Test"), b"old\n");
    }
}

#[test]
fn the_overview_counts_every_list_genre_and_chosen_folder_of_a_console() {
    let card = Card::new();
    card.write("games/folders.txt", "+Top 20\n-Hidden Gems\n+Puzzle\n+Nowhere\n");
    card.list("Favorites", "roms/gb/00 Top 20/Alpha.gb\nroms/gba/Puzzle/Bomber.gba\nroms/gone/Gamma.gb\nroms/gone/Same.gb\n");
    card.list("Bombs", "search: bomber\n");
    let mut index = Index::open(Cursor::new(fixture())).unwrap();
    let over = overview(&mut index, &card.0, None).unwrap();
    assert_eq!(over.games, 6);
    // 0x12: two genres, a game in each; 0x11: the same one twice, counted once.
    assert_eq!(over.genres[..7], [1, 2, 1, 1, 1, 0, 1]);
    assert_eq!(over.genres[16], 2);
    // Those with a genre's name are not lists of folders.
    let folders: Vec<_> = over.folders.iter().map(|f| (f.name.as_str(), f.count)).collect();
    assert_eq!(folders, [("Top 20", 2), ("Nowhere", 0)]);
    // Gamma was moved and is found by its name; Same.gb is there twice and is not guessed.
    let lists: Vec<_> = over.lists.iter().map(|l| (l.name.as_str(), l.kind, l.count)).collect();
    assert_eq!(lists, [("Favorites", Kind::Games, 3), ("Bombs", Kind::Search, 2)]);
    let of_gba = overview(&mut index, &card.0, Some(&[2])).unwrap();
    assert_eq!((of_gba.games, of_gba.lists[0].count, of_gba.lists[1].count, of_gba.folders[0].count), (2, 1, 1, 0));
    // What each list shows is what was counted.
    for list in &over.lists {
        assert_eq!(selected(&card, Filter::List(list.name.clone()), None).len(), list.count as usize);
    }
}

#[test]
fn only_eight_searches_of_a_list_are_used() {
    let card = Card::new();
    card.list("Many", "search: nothing\n".repeat(SEARCHES_MAX) + "search: alpha\n");
    assert!(selected(&card, Filter::List("Many".into()), None).is_empty());
    card.list("Many", "search: nothing\n".repeat(SEARCHES_MAX - 1) + "search: alpha\n");
    assert_eq!(selected(&card, Filter::List("Many".into()), None), [0]);
}

fn folder_index(names: &[(String, usize)]) -> Vec<u8> {
    let mut paths = Vec::new();
    for (name, count) in names {
        for n in 0..*count { paths.push(format!("roms/gb/{name}/Game{n}.gb")); }
    }
    let games: Vec<_> = paths.iter().map(|p| ("Game", 0, p.as_str(), games_index::NO_THUMB)).collect();
    games_index::build(&[("Game-Bub.GB", "GB")], &games)
}

#[test]
fn new_folders_count_all_batches_rank_and_respect_existing_choices() {
    let card = Card::new();
    let mut names: Vec<_> = (0..300).map(|n| (format!("Disc {n:03}"), 1)).collect();
    for n in 0..45 { names.push((format!("List {n:02}"), 3 + n)); }
    names.extend([("00 Top 20".into(), 2), ("01 Top 20".into(), 3), ("Puzzle".into(), 100),
        ("x".repeat(41), 50), ("é".repeat(21), 50), ("é".repeat(20), 4), ("123".into(), 5)]);
    card.index(&folder_index(&names));
    card.write("games/folders.txt", "\u{feff}# ignored\r\n- List 44\r\n+ List 43\n- Top 20\n");
    tracking::start();
    let found = new_folders(&card.0).unwrap();
    let (peak, largest, _) = tracking::stop();
    eprintln!("GB-435d folders: peak={peak}, largest={largest}");
    assert!(peak <= 24 * 1024 && largest <= 16 * 1024);
    assert_eq!(found.len(), 29);
    assert_eq!(found[0], ("List 42".into(), 45));
    assert_eq!(found[28], ("List 14".into(), 17));
    assert!(!found.iter().any(|(name, _)| name.starts_with("Disc")));
    // Small eligible folders after hundreds of disc directories still have their full counts.
    card.write("games/folders.txt", "");
    let sparse: Vec<_> = names.into_iter().filter(|(name, _)| !name.starts_with("List")).collect();
    card.index(&folder_index(&sparse));
    assert_eq!(new_folders(&card.0).unwrap(), [("Top 20".into(), 5), ("é".repeat(20), 4)]);
}

#[test]
fn folder_states_match_script_limits_duplicates_signs_and_sorted_text() {
    let card = Card::new();
    card.write("games/folders.txt", format!("\u{feff}# keep\ninvalid\n+No space\n+ {}\n- Zebra\n+ Alpha\n+ Zebra\n- Zebra\n", "é".repeat(21)));
    save_folders(&card.0, &[("Zebra".into(), true), ("Beta".into(), false), ("Alpha".into(), false)]).unwrap();
    assert_eq!(fs::read_to_string(card.0.join("games/folders.txt")).unwrap(), "+ Alpha\n- Beta\n- Zebra\n");
    let choices: Vec<_> = (0..40).map(|n| (format!("Name {n:02}"), n % 2 == 0)).collect();
    save_folders(&card.0, &choices).unwrap();
    assert_eq!(folder_states(&card.0, false).unwrap().len(), 32);
    card.index(&folder_index(&[("Other".into(), 4)]));
    assert!(new_folders(&card.0).unwrap().is_empty());
    assert!(save_folders(&card.0, &[("bad\nname".into(), true)]).is_err());
    assert!(save_folders(&card.0, &[("é".repeat(21), true)]).is_err());
    // Duplicates update a stored sign even after the limit; invalid lines consume no slots.
    let mut text = "invalid\n".repeat(35);
    for n in 0..33 { text.push_str(&format!("+ Name {n:02}\n")); }
    text.push_str("- Name 00\n");
    card.write("games/folders.txt", text);
    let states = folder_states(&card.0, false).unwrap();
    assert_eq!(states.len(), 32);
    assert_eq!(states[0], ("Name 00".into(), false));
    assert_eq!(states[31].0, "Name 31");
}

#[test]
fn unknown_core_folder_uses_the_core_id_everywhere() {
    let card = Card::new();
    let paths = ["other/New/00 Best/a.bin", "other/New/Best/b.bin", "other/New/Best/c.bin", "roms/Wrong/Bad/d.bin"];
    let games: Vec<_> = paths.iter().map(|p| ("Game", 0, *p, games_index::NO_THUMB)).collect();
    let bytes = games_index::build(&[("Maker.New", "NEW")], &games);
    card.index(&bytes);
    assert_eq!(new_folders(&card.0).unwrap(), [("Best".into(), 3)]);
    save_folders(&card.0, &[("Best".into(), true)]).unwrap();
    let mut index = Index::open(Cursor::new(&bytes)).unwrap();
    assert_eq!(select(&mut index, &card.0, &Filter::Folder("Best".into()), None).unwrap(), [0, 1, 2]);
    assert_eq!(overview(&mut index, &card.0, None).unwrap().folders[0].count, 3);
}

#[test]
fn folder_read_and_write_failures_are_reported_and_recover_atomically() {
    let card = Card::new();
    let original = b"- Existing\n";
    card.write("games/folders.txt", original);
    card.index(&folder_index(&[("New".into(), 3)]));
    fault::start(usize::MAX);
    assert_eq!(new_folders(&card.0).unwrap(), [("New".into(), 3)]);
    let calls = fault::stop();
    for at in 0..calls {
        fault::start(at);
        let result = new_folders(&card.0);
        fault::stop();
        assert!(result.is_err(), "read boundary {at}");
        assert_eq!(fs::read(card.0.join("games/folders.txt")).unwrap(), original);
    }
    let choices = [("Existing".into(), true), ("New".into(), true)];
    fault::start(usize::MAX);
    save_folders(&card.0, &choices).unwrap();
    let calls = fault::stop();
    let complete = b"- Existing\n+ New\n";
    for at in 0..calls {
        card.write("games/folders.txt", original);
        fault::start(at);
        let result = save_folders(&card.0, &choices);
        fault::stop();
        assert!(result.is_err(), "write boundary {at}");
        recover(&card.0).unwrap();
        let actual = fs::read(card.0.join("games/folders.txt")).unwrap();
        assert!(actual == original || actual == complete, "write boundary {at}");
        assert!(!card.0.join("games/.folders.txt.old").exists());
        assert!(!card.0.join("games/.folders.txt.new").exists());
    }
}

#[test]
fn new_folder_ties_and_save_memory_are_bounded() {
    let card = Card::new();
    let names: Vec<_> = (0..100).rev().map(|n| (format!("List {n:03}"), 3)).collect();
    card.index(&folder_index(&names));
    let found = new_folders(&card.0).unwrap();
    assert_eq!(found.len(), 32);
    assert_eq!(found[0], ("List 000".into(), 3));
    assert_eq!(found[31], ("List 031".into(), 3));
    tracking::start();
    save_folders(&card.0, &found.iter().map(|(name, _)| (name.clone(), true)).collect::<Vec<_>>()).unwrap();
    let (peak, largest, _) = tracking::stop();
    eprintln!("GB-435d save folders: peak={peak}, largest={largest}");
    assert!(peak <= 24 * 1024 && largest <= 16 * 1024);
}

#[test]
fn a_persons_own_old_and_new_files_are_left_alone() {
    let card = Card::new(); card.index(&fixture());
    card.list("Test", "Alpha.gb\n");
    card.write("games/lists/Test.txt.old", "mine\n");
    card.write("games/lists/Gone.txt.old", "mine\n");
    card.write("games/lists/Gone.txt.new", "mine\n");
    toggle(&mut open_index(&card.0).unwrap(), &card.0, "Test", "roms/gb/Hidden Gems/Gamma.gb", true).unwrap();
    recover(&card.0).unwrap();
    for name in ["Test.txt.old", "Gone.txt.old", "Gone.txt.new"] {
        assert_eq!(fs::read(card.0.join("games/lists").join(name)).unwrap(), b"mine\n");
    }
    assert!(!card.0.join("games/lists/Gone.txt").exists());
    let names: Vec<_> = lists(&card.0).unwrap().into_iter().map(|l| l.name).collect();
    assert_eq!(names, ["Favorites", "Test"]);
}

#[test]
fn taking_a_game_out_copies_the_rest_of_the_file_to_the_byte() {
    let card = Card::new(); card.index(&fixture());
    let long = format!("# {}\r\n", "x".repeat(1500));
    let game = "roms/gb/00 Top 20/Alpha.gb";
    let text = format!("\u{feff}{game}\r\n{long}Alpha.gb\nmissing.gb\n{long}{game}");
    card.list("Test", &text);
    toggle(&mut open_index(&card.0).unwrap(), &card.0, "Test", game, false).unwrap();
    assert_eq!(String::from_utf8(card.read("Test")).unwrap(), format!("{long}missing.gb\n{long}"));
}
