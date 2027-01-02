//! Where the card has room for new files (GB-439).
//!
//! FAT32 has no map of what is free. It keeps one number, "look from here", and a new cluster is found by walking
//! the table of the whole card from there, one sector at a time. When that number points at a small hole before the
//! games, the hole is used and the next new file walks past every game: 36,714 reads for a save of 2 KB on a card
//! with 150 GB in use, which kept the console on the exit of a game for up to 9 seconds.
//!
//! So the table is read once, in large pieces and while the worker has nothing else to do, and the number is set to
//! the beginning of a large free area. New files then go there one after the other. The number is only where to look:
//! FatFs still checks that a cluster is free before it takes it, so a computer that has written to the card since
//! cannot make it do harm. FatFs keeps the number on the card, so the next start finds the area at once.

/// A cluster's entry in a FAT32 table.
const ENTRY: u32 = 4;
pub const SECTOR: u32 = 512;
const PER_SECTOR: u32 = SECTOR / ENTRY;

/// The search for a large free area in a FAT32 table. It asks for sectors and is given what they hold.
pub struct Search {
    entries: u32,
    sectors: u32,
    /// The sector the search began at, and how many it has been given.
    first: u32,
    done: u32,
    /// Free clusters, one after the other, that are enough to stop.
    enough: u32,
    run: (u32, u32),
    best: (u32, u32),
}

impl Search {
    /// `entries`: of the table, with its two reserved ones. `hint`: the last cluster that was taken.
    pub fn new(entries: u32, hint: u32, enough: u32) -> Self {
        let sectors = entries.div_ceil(PER_SECTOR);
        let first = if hint < entries.saturating_sub(1) { (hint + 1) / PER_SECTOR } else { 0 };
        Search { entries, sectors, first, done: 0, enough: enough.max(1), run: (0, 0), best: (0, 0) }
    }

    /// The next sectors to read, counted from the beginning of the table: which, and how many (at most `most`).
    /// None: the search is over.
    pub fn next(&self, most: u32) -> Option<(u32, u32)> {
        if self.best.1 >= self.enough || self.done >= self.sectors {
            return None;
        }
        let at = (self.first + self.done) % self.sectors;
        Some((at, most.min(self.sectors - self.done).min(self.sectors - at)))
    }

    /// What the sectors of `next` hold.
    pub fn give(&mut self, data: &[u8]) {
        let Some((at, count)) = self.next(data.len() as u32 / SECTOR) else { return };
        if at == 0 {
            // From the end of the table to its beginning: not the same area.
            self.run = (0, 0);
        }
        let mut cluster = at * PER_SECTOR;
        for entry in data[..(count * SECTOR) as usize].chunks_exact(ENTRY as usize) {
            let value = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]) & 0x0FFF_FFFF;
            if value == 0 && cluster >= 2 && cluster < self.entries {
                if self.run.1 == 0 {
                    self.run.0 = cluster;
                }
                self.run.1 += 1;
                if self.run.1 > self.best.1 {
                    self.best = self.run;
                }
            } else {
                self.run.1 = 0;
            }
            cluster += 1;
        }
        self.done += count;
    }

    /// The first cluster of the area and its length, once `next` has nothing more to ask.
    pub fn found(&self) -> Option<(u32, u32)> {
        (self.best.1 > 0).then_some(self.best)
    }

    pub fn sectors_read(&self) -> u32 {
        self.done
    }
}

/// The area that was found, and how far new files have come in it.
pub struct Area {
    end: u32,
    last: u32,
}

impl Area {
    pub fn new((start, length): (u32, u32)) -> Self {
        Area { end: start + length, last: start - 1 }
    }

    /// FatFs's number as it is now; what it should be. Cutting a file short moves it back to where the file was,
    /// into a small hole, and the next long walk would follow.
    pub fn keep(&mut self, now: u32) -> u32 {
        if now >= self.last && now < self.end {
            self.last = now;
        }
        self.last
    }

    pub fn full(&self) -> bool {
        self.last + 1 >= self.end
    }

}

#[cfg(target_os = "espidf")]
pub use console::{begin, finish, step, stop};

#[cfg(target_os = "espidf")]
mod console {
    use super::{Area, Search, SECTOR};
    use esp_idf_svc::sys;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    /// An area this large is enough: every save and state for a long time.
    const ENOUGH_BYTES: u32 = 1 << 30;
    const FS_FAT32: u8 = 3;

    extern "C" {
        // FatFs's own way to the card; not in the bindings.
        fn ff_disk_read(drive: u8, buffer: *mut u8, sector: sys::LBA_t, count: u32) -> u32;
    }

    enum State {
        Looking(Search, std::time::Instant),
        Found(Area),
    }

    struct Card {
        fs: *mut sys::FATFS,
        state: State,
    }
    // SAFETY: the file system is only touched with its own lock held, and `stop` forgets it before it goes away.
    unsafe impl Send for Card {}

    static CARD: Mutex<Option<Card>> = Mutex::new(None);

    fn card() -> MutexGuard<'static, Option<Card>> {
        CARD.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn search(fs: &sys::FATFS) -> State {
        let enough = ENOUGH_BYTES / (fs.csize as u32 * SECTOR);
        State::Looking(Search::new(fs.n_fatent, fs.last_clst, enough), std::time::Instant::now())
    }

    /// Start looking on a card that has been mounted. To be called once the console has started: the search uses
    /// the buffer that the boot design is loaded with.
    pub fn begin(sdmmc: *const sys::sdmmc_card_t) {
        // The internal flash has a FAT file system as well: the drive is asked for, not assumed.
        // SAFETY: the card is mounted.
        let drive = unsafe { sys::ff_diskio_get_pdrv_card(sdmmc) };
        if drive > 9 {
            return;
        }
        let path = [(b'0' + drive) as core::ffi::c_char, b':' as core::ffi::c_char, 0];
        // Any open object of FatFs leads to its file system.
        let mut dir = sys::FF_DIR::default();
        // SAFETY: `dir` and `path` are valid for the call, and `dir` is closed below.
        if unsafe { sys::f_opendir(&mut dir, path.as_ptr()) } != 0 {
            return;
        }
        let fs = dir.obj.fs;
        // SAFETY: the directory is open, so `fs` is mounted.
        unsafe {
            if !fs.is_null() && (*fs).fs_type == FS_FAT32 && (*fs).ssize as u32 == SECTOR && (*fs).csize != 0 {
                *card() = Some(Card { fs, state: search(&*fs) });
            }
            sys::f_closedir(&mut dir);
        }
    }

    /// The card is about to be unmounted.
    pub fn stop() {
        *card() = None;
    }

    /// Put the number back if something has moved it out of the area. Reads nothing.
    fn keep() {
        let mut guard = card();
        let Some(Card { fs, state }) = guard.as_mut() else { return };
        let State::Found(area) = state else { return };
        // SAFETY: see `Card`.
        unsafe {
            let drive = (**fs).ldrv as i32;
            if sys::ff_mutex_take(drive) == 0 {
                return;
            }
            let kept = area.keep((**fs).last_clst);
            if kept != (**fs).last_clst {
                (**fs).last_clst = kept;
                (**fs).fsi_flag |= 1;
            }
            sys::ff_mutex_give(drive);
            if area.full() {
                *state = search(&**fs);
            }
        }
    }

    /// Before something is written that needs room: a search that is not over yet, because a game was started as soon
    /// as the console was on, is brought to its end at once. That is a short wait, in large pieces; FatFs's own walk
    /// is the long one. Costs nothing when the area is known. Not while the caller holds `SCRATCH`.
    pub fn finish() {
        if !matches!(card().as_ref(), Some(Card { state: State::Looking(..), .. })) {
            keep();
            return;
        }
        let since = std::time::Instant::now();
        while step() {}
        let text = format!("free-space waited ms={}", since.elapsed().as_millis() as u32);
        log::info!("{text}");
        #[cfg(feature = "menu-probe")]
        crate::link::log_memory_now(&text);
    }

    /// Read one piece of the table. True while there is more to do. For the worker, between its messages and while
    /// no core is loaded.
    pub fn step() -> bool {
        keep();
        let mut guard = card();
        let Some(Card { fs, state }) = guard.as_mut() else { return false };
        let State::Looking(search, since) = state else { return false };
        // Somebody else is using the buffer: later.
        let Some(mut buffer) = crate::bitstream::SCRATCH.take() else { return false };
        let fs = *fs;
        // SAFETY: see `Card`. FatFs's lock is held while the card is read and the number is changed.
        let (more, read) = unsafe {
            let drive = (*fs).ldrv as i32;
            if sys::ff_mutex_take(drive) == 0 {
                return false;
            }
            let result = match search.next(buffer.len() as u32 / SECTOR) {
                Some((at, count)) => {
                    let read = ff_disk_read((*fs).pdrv, buffer.as_mut_ptr(), (*fs).fatbase + at as sys::LBA_t, count) == 0;
                    if read {
                        search.give(&buffer[..(count * SECTOR) as usize]);
                    }
                    (read, read)
                }
                None => {
                    if let Some((start, _)) = search.found() {
                        (*fs).last_clst = start - 1;
                        // FatFs writes it to the card with its next change there.
                        (*fs).fsi_flag |= 1;
                    }
                    (false, true)
                }
            };
            sys::ff_mutex_give(drive);
            result
        };
        if more {
            return true;
        }
        let found = search.found().filter(|_| read);
        let text = format!("free-space {found:?} sectors={} ms={}", search.sectors_read(), since.elapsed().as_millis() as u32);
        match found {
            Some(found) => *state = State::Found(Area::new(found)),
            // A card that is full or cannot be read: as it was before.
            None => *guard = None,
        }
        // The log takes other locks.
        drop(guard);
        drop(buffer);
        log::info!("{text}");
        #[cfg(feature = "menu-probe")]
        crate::link::log_memory_now(&text);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the search finds in a table, and the sectors it reads for it, in pieces of `most` sectors.
    fn look(table: &[u32], hint: u32, enough: u32, most: u32) -> (Option<(u32, u32)>, u32) {
        let mut bytes: Vec<u8> = table.iter().flat_map(|v| v.to_le_bytes()).collect();
        // What follows the table on the card is not a part of it, even if it is zero.
        bytes.resize(bytes.len().next_multiple_of(SECTOR as usize), 0);
        let mut search = Search::new(table.len() as u32, hint, enough);
        while let Some((at, count)) = search.next(most) {
            assert!(count > 0);
            search.give(&bytes[(at * SECTOR) as usize..((at + count) * SECTOR) as usize]);
        }
        (search.found(), search.sectors_read())
    }

    fn table(entries: usize, free: &[std::ops::Range<usize>]) -> Vec<u32> {
        let mut table = vec![0x0FFF_FFFF; entries];
        for range in free {
            table[range.clone()].fill(0);
        }
        table
    }

    #[test]
    fn passes_small_holes_and_finds_the_area() {
        let t = table(100_000, &[10..11, 500..520, 60_000..100_000]);
        for most in [1, 3, 32] {
            assert_eq!(look(&t, 9, 1000, most).0.unwrap().0, 60_000);
            // From inside the area: a few sectors.
            let (found, read) = look(&t, 70_000, 1000, most);
            assert!(found.unwrap().0 == 69_888 && read <= 40, "{found:?} {read}");
        }
    }

    #[test]
    fn begins_again_at_the_start_of_the_table() {
        let t = table(50_000, &[300..9_000]);
        assert_eq!(look(&t, 40_000, 1000, 32).0.unwrap().0, 300);
        // The end and the beginning of the table are not one area.
        let t = table(1_000, &[2..100, 900..1_000]);
        assert_eq!(look(&t, 500, 150, 32).0, Some((900, 100)));
    }

    #[test]
    fn no_large_area_gives_the_largest() {
        let t = table(20_000, &[50..60, 7_000..7_400, 15_000..15_100]);
        assert_eq!(look(&t, 2, 1000, 32), (Some((7_000, 400)), 157));
        assert_eq!(look(&table(20_000, &[]), 2, 1000, 32).0, None);
    }

    #[test]
    fn a_number_that_means_nothing_and_the_reserved_entries() {
        let mut t = table(5_000, &[2..5_000]);
        t[0] = 0;
        t[1] = 0;
        for hint in [0, 1, 4_999, 5_000, u32::MAX] {
            let (start, length) = look(&t, hint, 1000, 32).0.unwrap();
            assert!(start >= 2 && start + length <= 5_000, "{hint}: {start} {length}");
        }
        assert_eq!(look(&t, u32::MAX, 10_000, 32).0, Some((2, 4_998)));
    }

    #[test]
    fn the_number_stays_in_the_area() {
        let mut area = Area::new((100, 50));
        assert_eq!(area.keep(99), 99);
        assert_eq!(area.keep(110), 110);
        // A file cut short: before the area, in the part that is used, or past its end.
        for moved in [5, 105, 150, 4_000, 0, u32::MAX] {
            assert_eq!(area.keep(moved), 110);
        }
        assert!(!area.full());
        assert_eq!(area.keep(149), 149);
        assert!(area.full());
    }

    #[test]
    fn what_it_finds_is_free() {
        let mut seed = 1u32;
        let mut random = |n: u32| { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (seed >> 8) % n };
        for _ in 0..300 {
            let entries = 3 + random(3_000);
            let mut t = vec![0u32; entries as usize];
            let mut used = false;
            for v in t.iter_mut() {
                if random(40) == 0 { used = !used }
                // The upper four bits are not a part of the entry.
                *v = if used { 1 + random(0x0FFF_FFFE) } else { random(16) << 28 };
            }
            (t[0], t[1]) = (1, 1);
            let (found, _) = look(&t, random(entries + 5), 1 + random(200), 1 + random(8));
            match found {
                Some((start, length)) => assert!(t[start as usize..(start + length) as usize].iter().all(|v| v & 0x0FFF_FFFF == 0)),
                None => assert!(t.iter().all(|v| v & 0x0FFF_FFFF != 0)),
            }
        }
    }
}
