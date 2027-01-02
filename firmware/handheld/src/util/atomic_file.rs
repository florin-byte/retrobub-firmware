//! Atomic replacement of files on the SD card.
//!
//! Data is written to `<path>.tmp` first and renamed over the destination only once it is
//! complete, so an interrupted write (power loss, card removed, I/O error) leaves the previous
//! version of the file intact instead of a truncated one.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// The temporary path used while writing `dst`.
pub fn tmp_path(dst: &Path) -> PathBuf {
    let mut s = dst.as_os_str().to_owned();
    s.push(".tmp");
    PathBuf::from(s)
}

/// Finish an atomic write: flush and sync `file` (opened on `tmp`), then rename `tmp` over `dst`.
///
/// FAT cannot rename over an existing file, so if the rename fails the destination is removed
/// and the rename retried. Between those two steps only `tmp` holds the data.
pub fn finalize(mut file: File, tmp: &Path, dst: &Path) -> io::Result<()> {
    file.flush()?;
    if let Err(e) = file.sync_all() {
        // Best effort: the data has been written, this only forces it out of the FAT cache.
        log::warn!("sync_all failed for {}: {}", tmp.display(), e);
    }
    drop(file);
    match fs::rename(tmp, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            let _ = fs::remove_file(dst);
            fs::rename(tmp, dst)
        }
    }
}

/// The path the previous version of `dst` is kept at by [`finalize_keeping_previous`].
pub fn backup_path(dst: &Path) -> PathBuf {
    let mut s = dst.as_os_str().to_owned();
    s.push(".bak");
    PathBuf::from(s)
}

/// Whether the file at `path` already holds the `size` bytes that `source` gives (`source(from, buffer)` fills the
/// buffer with the bytes from `from` on). Stops at the first difference. Half of `buffer` is for each side.
pub fn holds(path: &Path, size: u64, buffer: &mut [u8], mut source: impl FnMut(u64, &mut [u8])) -> bool {
    let Ok(mut file) = File::open(path) else { return false };
    if !file.metadata().is_ok_and(|m| m.len() == size) {
        return false;
    }
    // Whole sectors, so that the card's driver reads them together.
    let half = buffer.len() / 2 / 512 * 512;
    let (new, old) = buffer.split_at_mut(half);
    let mut at = 0;
    while at < size {
        let n = (size - at).min(half as u64) as usize;
        source(at, &mut new[..n]);
        if file.read_exact(&mut old[..n]).is_err() || new[..n] != old[..n] {
            return false;
        }
        at += n as u64;
    }
    true
}

/// A writer that compares what it is given with a file instead of writing it.
pub struct Compare {
    file: io::BufReader<File>,
    same: bool,
}

impl Compare {
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Compare { file: io::BufReader::with_capacity(256, File::open(path)?), same: true })
    }

    /// Whether everything was the same, to the end of the file.
    pub fn same(mut self) -> bool {
        self.same && matches!(self.file.read(&mut [0u8; 1]), Ok(0))
    }
}

impl Write for Compare {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        for part in data.chunks(32) {
            let mut held = [0u8; 32];
            let held = &mut held[..part.len()];
            self.same = self.same && self.file.read_exact(held).is_ok() && held == part;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Open the temporary file of a battery save of at least `size` bytes, to be written from its beginning and then
/// given to [`finalize_keeping_previous`]. It is the version before the previous one (`<dst>.bak`), which is to be
/// replaced anyway, so the save needs no new room on the card: looking for it can take seconds (see `free_space`).
/// `dst` is not touched: it is the good copy until the new one is complete.
pub fn create_over_backup(dst: &Path, size: u64) -> io::Result<(File, PathBuf)> {
    let tmp = tmp_path(dst);
    let bak = backup_path(dst);
    // A longer one would leave its end behind the new data.
    let fits = dst.exists() && fs::metadata(&bak).is_ok_and(|m| m.is_file() && m.len() <= size);
    if fits {
        let _ = fs::remove_file(&tmp);
        if fs::rename(&bak, &tmp).is_ok() {
            if let Ok(file) = fs::OpenOptions::new().write(true).open(&tmp) {
                return Ok((file, tmp));
            }
        }
    }
    Ok((File::create(&tmp)?, tmp))
}

/// A save whose replacement was cut short between the last two steps (`dst` is already `<dst>.bak`, the new version
/// is complete and still has its temporary name): finish it. Called before a save is read.
pub fn recover(dst: &Path) {
    let tmp = tmp_path(dst);
    if !dst.exists() && tmp.is_file() && backup_path(dst).is_file() {
        match fs::rename(&tmp, dst) {
            Ok(()) => log::warn!("{} recovered: its last replacement was cut short", dst.display()),
            Err(e) => log::error!("{} not recovered: {}", dst.display(), e),
        }
    }
}

/// [`finalize`], keeping the previous version of `dst` as `<dst>.bak` (one generation; an older `.bak` is replaced).
/// Only for contents that differ: see [`holds`].
///
/// For battery saves: the version written before the last change stays on the card, so a save overwritten by
/// mistake (e.g. a save state from before the last in-game save, loaded and then exited) can be recovered by hand.
pub fn finalize_keeping_previous(mut file: File, tmp: &Path, dst: &Path) -> io::Result<()> {
    file.flush()?;
    if let Err(e) = file.sync_all() {
        log::warn!("sync_all failed for {}: {}", tmp.display(), e);
    }
    drop(file);
    if !dst.exists() {
        return fs::rename(tmp, dst);
    }
    let bak = backup_path(dst);
    let _ = fs::remove_file(&bak);
    if let Err(e) = fs::rename(dst, &bak) {
        // Without the backup, replace the file as before.
        log::warn!("could not keep {} as {}: {}", dst.display(), bak.display(), e);
        let _ = fs::remove_file(dst);
    } else {
        log::info!("previous {} kept as {}", dst.display(), bak.display());
    }
    // FAT cannot rename over an existing file; `dst` is gone at this point either way.
    fs::rename(tmp, dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("atomic-file-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir(&dir).unwrap();
            Dir(dir)
        }
        fn save(&self) -> PathBuf {
            self.0.join("game.sav")
        }
        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn store(dst: &Path, data: &[u8]) {
        let (mut file, tmp) = create_over_backup(dst, data.len() as u64).unwrap();
        file.write_all(data).unwrap();
        finalize_keeping_previous(file, &tmp, dst).unwrap();
    }

    fn same(dst: &Path, data: &[u8], buffer: usize) -> bool {
        holds(dst, data.len() as u64, &mut vec![0; buffer], |at, part| part.copy_from_slice(&data[at as usize..at as usize + part.len()]))
    }

    #[test]
    fn two_files_take_turns() {
        let dir = Dir::new("turns");
        let dst = dir.save();
        store(&dst, &[1; 2048]);
        assert_eq!(dir.names(), ["game.sav"]);
        store(&dst, &[2; 2048]);
        for n in 3..8u8 {
            store(&dst, &[n; 2048]);
            assert_eq!(dir.names(), ["game.sav", "game.sav.bak"]);
            assert_eq!(fs::read(&dst).unwrap(), [n; 2048]);
            assert_eq!(fs::read(backup_path(&dst)).unwrap(), [n - 1; 2048]);
        }
    }

    #[test]
    fn a_save_of_another_size() {
        let dir = Dir::new("size");
        let dst = dir.save();
        // Longer, shorter, longer: nothing of the old one may stay behind.
        for (n, size) in [(1u8, 100usize), (2, 5000), (3, 300), (4, 200), (5, 9000), (6, 10)] {
            store(&dst, &vec![n; size]);
            assert_eq!(fs::read(&dst).unwrap(), vec![n; size]);
        }
    }

    #[test]
    fn what_is_the_same() {
        let dir = Dir::new("same");
        let dst = dir.save();
        let data: Vec<u8> = (0..70_000u32).map(|n| (n * 7 >> 3) as u8).collect();
        assert!(!same(&dst, &data, 16384));
        store(&dst, &data);
        for buffer in [1024, 4096, 16384] {
            assert!(same(&dst, &data, buffer));
            assert!(!same(&dst, &data[..69_999], buffer));
            for at in [0, 511, 512, 8191, 8192, 69_999] {
                let mut other = data.clone();
                other[at] ^= 1;
                assert!(!same(&dst, &other, buffer), "{at}");
            }
        }
        let compare = |data: &[u8]| {
            let mut c = Compare::open(&dst).unwrap();
            data.chunks(13).for_each(|part| c.write_all(part).unwrap());
            c.same()
        };
        assert!(compare(&data) && !compare(&data[..69_999]) && !compare(&[&data[..], &[0]].concat()));
        let mut other = data.clone();
        other[40_000] ^= 1;
        assert!(!compare(&other));
    }

    #[test]
    fn a_replacement_that_was_cut_short() {
        let dir = Dir::new("cut");
        let dst = dir.save();
        store(&dst, &[1; 64]);
        store(&dst, &[2; 64]);
        // While the new one was written: the save is as it was, and the next one goes well.
        let (mut file, tmp) = create_over_backup(&dst, 64).unwrap();
        file.write_all(&[3; 20]).unwrap();
        drop(file);
        recover(&dst);
        assert_eq!(fs::read(&dst).unwrap(), [2; 64]);
        store(&dst, &[4; 64]);
        assert_eq!(fs::read(&dst).unwrap(), [4; 64]);
        assert_eq!(dir.names(), ["game.sav", "game.sav.bak"]);
        // Between the last two steps: the new one is complete.
        let (mut file, _) = create_over_backup(&dst, 64).unwrap();
        file.write_all(&[5; 64]).unwrap();
        drop(file);
        fs::rename(&dst, backup_path(&dst)).unwrap();
        assert!(tmp.exists());
        recover(&dst);
        assert_eq!(fs::read(&dst).unwrap(), [5; 64]);
        // A save the user has taken away stays away.
        fs::remove_file(&dst).unwrap();
        recover(&dst);
        assert!(!dst.exists());
    }
}
