//! Dreamcast: the console's region follows the disc.
//!
//! The boot ROM starts a disc only if the console's region is one the disc is
//! made for. The region is in the flash image: the factory record
//! `00RLBDreamcast` at 0x1A000 and its copy at 0x1A0A0, R the region
//! (`0` Japan, `1` USA, `2` Europe), L the language, B the broadcast
//! standard (`0` NTSC, `1` PAL). The disc says where it may run in its first
//! sector: `SEGA SEGAKATANA ` and, at 0x30, the area symbols `J`, `U`, `E`,
//! each at its own place (a space where the area is missing).
//!
//! The flash file is not changed: after it has been sent to the core, the
//! two records are sent again with the region and the broadcast standard of
//! the disc when the file's own region is not one of the disc's.

/// Where the factory record and its copy are in the flash image.
pub const RECORDS: [u32; 2] = [0x1A000, 0x1A0A0];
/// A record's bytes read and sent again (whole 32-bit words).
pub const RECORD_BYTES: usize = 8;

/// The area symbols of a disc from its first sector (raw, 2352 bytes: the
/// user data is after the 16 bytes of sync and header), `None` if it is not a
/// Dreamcast disc.
pub fn area_symbols(sector: &[u8]) -> Option<[u8; 3]> {
    let ip = sector.get(0x10..0x10 + 0x40)?;
    (&ip[..16] == b"SEGA SEGAKATANA ").then(|| [ip[0x30], ip[0x31], ip[0x32]])
}

/// The record to send in place of `record`, `None` if it stays: the record is
/// not the factory one, or its region is one of the disc's. Of several areas
/// the USA comes first, then Europe, then Japan.
pub fn record_for(symbols: [u8; 3], record: &[u8; RECORD_BYTES]) -> Option<[u8; RECORD_BYTES]> {
    let digits_ok = record[..5].iter().all(|b| b.is_ascii_digit());
    if !digits_ok || &record[5..8] != b"Dre" || !(b'0'..=b'2').contains(&record[2]) {
        return None;
    }
    let has = [symbols[0] == b'J', symbols[1] == b'U', symbols[2] == b'E'];
    if has[(record[2] - b'0') as usize] {
        return None;
    }
    let region = if has[1] { 1 } else if has[2] { 2 } else if has[0] { 0 } else { return None };
    let mut out = *record;
    out[2] = b'0' + region;
    out[4] = if region == 2 { b'1' } else { b'0' };
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sector(symbols: &[u8; 8]) -> Vec<u8> {
        let mut s = vec![0u8; 2352];
        s[0x10..0x20].copy_from_slice(b"SEGA SEGAKATANA ");
        s[0x40..0x48].copy_from_slice(symbols);
        s
    }

    #[test]
    fn the_symbols_are_read_from_a_dreamcast_disc_only() {
        assert_eq!(area_symbols(&sector(b" U      ")), Some(*b" U "));
        assert_eq!(area_symbols(&sector(b"JUE     ")), Some(*b"JUE"));
        assert_eq!(area_symbols(&vec![0u8; 2352]), None);
        assert_eq!(area_symbols(&[0u8; 20]), None);
    }

    #[test]
    fn a_disc_of_the_console_s_region_changes_nothing() {
        assert_eq!(record_for(*b" U ", b"00111Dre"), None);
        assert_eq!(record_for(*b"JUE", b"00111Dre"), None);
        assert_eq!(record_for(*b"  E", b"00211Dre"), None);
    }

    #[test]
    fn another_region_s_disc_sets_region_and_broadcast() {
        assert_eq!(record_for(*b"  E", b"00111Dre"), Some(*b"00211Dre"));
        assert_eq!(record_for(*b"  E", b"00110Dre"), Some(*b"00211Dre"));
        assert_eq!(record_for(*b" U ", b"00211Dre"), Some(*b"00110Dre"));
        assert_eq!(record_for(*b"J  ", b"00111Dre"), Some(*b"00010Dre"));
        assert_eq!(record_for(*b"J E", b"00111Dre"), Some(*b"00211Dre"));
    }

    #[test]
    fn what_is_not_a_factory_record_or_names_no_area_stays() {
        assert_eq!(record_for(*b"  E", &[0xFF; 8]), None);
        assert_eq!(record_for(*b"  E", b"00911Dre"), None);
        assert_eq!(record_for(*b"  E", b"00111Xre"), None);
        assert_eq!(record_for(*b"   ", b"00111Dre"), None);
    }
}
