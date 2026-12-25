//! GB-349, GB-408: pictures of the consoles, for the Easy menu. Each is at most 96 x 64 and is part
//! of the firmware image (`res/consoles/*.rbi`, made by `scripts/rev2/make_console_icons.py` from
//! `assets/consoles`): they are read where they are in the flash and take no memory, so the
//! selected console and its neighbors are drawn the same way and at once.

use super::draw::{Pixel, Rect, Span};

/// The place of a picture: it is drawn in the middle of it.
pub const W: i32 = 96;
pub const H: i32 = 64;

/// A picture as the games index has them (`RBI1`): "RBI1", width, height, then a pixel of 16 bits
/// per place, 0 for a transparent one.
pub struct Art(&'static [u8]);

impl Art {
    fn size(&self) -> (i32, i32) {
        (u16::from_le_bytes([self.0[4], self.0[5]]) as i32, u16::from_le_bytes([self.0[6], self.0[7]]) as i32)
    }

    fn pixel(&self, at: i32) -> u16 {
        let at = 8 + 2 * at as usize;
        u16::from_le_bytes([self.0[at], self.0[at + 1]])
    }
}

macro_rules! art {
    ($($name:ident = $file:literal;)*) => {
        $(static $name: Art = Art(include_bytes!(concat!("../../res/consoles/", $file, ".rbi")));)*
        #[cfg(test)]
        static ALL: &[&Art] = &[$(&$name),*];
    };
}

art! {
    GB = "GB";
    GBA = "GBA";
    NES = "NES";
    SNES = "SNES";
    SMS = "SMS";
    MD = "MD";
    GG = "GG";
    LYNX = "Lynx";
    SATURN = "Saturn";
    JAGUAR = "Jaguar";
    PSX = "PSX";
    DC = "DC";
    OTHER = "Other";
}

/// The picture of a console the firmware knows, by the last part of its core's id
/// ("Retro-Bub.SNES").
fn known_art(core_id: &str) -> Option<&'static Art> {
    let system = core_id.rsplit('.').next().unwrap_or("");
    let is = |names: &[&str]| names.iter().any(|name| system.eq_ignore_ascii_case(name));
    Some(if is(&["GB", "GBC", "DMG"]) {
        &GB
    } else if is(&["GBA"]) {
        &GBA
    } else if is(&["NES", "FDS"]) {
        &NES
    } else if is(&["SNES", "SFC"]) {
        &SNES
    } else if is(&["SMS", "SG1000"]) {
        &SMS
    } else if is(&["MD", "Genesis", "MegaDrive"]) {
        &MD
    } else if is(&["GG", "GameGear"]) {
        &GG
    } else if is(&["Lynx"]) {
        &LYNX
    } else if is(&["Saturn"]) {
        &SATURN
    } else if is(&["Jaguar"]) {
        &JAGUAR
    } else if is(&["PSX"]) {
        &PSX
    } else if is(&["Dreamcast", "DC"]) {
        &DC
    } else {
        return None;
    })
}

/// The picture of a core: its console's, or the one for a console the firmware does not know.
pub fn art(core_id: &str) -> &'static Art {
    known_art(core_id).unwrap_or(&OTHER)
}

/// The firmware has the picture of this core's console (the card is not asked for one).
pub fn known(core_id: &str) -> bool {
    known_art(core_id).is_some()
}

/// GB-408: the year a console first went on sale (Japan or North America, whichever came first),
/// by the last part of its core's id; none for a core this firmware does not know.
pub fn year(core_id: &str) -> Option<u16> {
    let system = core_id.rsplit('.').next().unwrap_or("");
    let is = |names: &[&str]| names.iter().any(|name| system.eq_ignore_ascii_case(name));
    Some(if is(&["GB", "GBC", "DMG", "Lynx"]) {
        1989
    } else if is(&["GBA"]) {
        2001
    } else if is(&["NES", "SG1000"]) {
        1983
    } else if is(&["SNES", "SFC", "GG", "GameGear"]) {
        1990
    } else if is(&["SMS"]) {
        1985
    } else if is(&["MD", "Genesis", "MegaDrive"]) {
        1988
    } else if is(&["Saturn", "PSX"]) {
        1994
    } else if is(&["Jaguar"]) {
        1993
    } else if is(&["Dreamcast", "DC"]) {
        1998
    } else {
        return None;
    })
}

/// The picture in the middle of the place with its top left corner at (`x`, `y`), each of its
/// pixels `scale` wide. `faded`: only every other pixel, as a console that is not the selected one.
pub fn draw<P: Pixel>(span: &mut Span<P>, art: &Art, x: i32, y: i32, scale: i32, faded: bool, clip: Rect) {
    let (w, h) = art.size();
    let (left, top) = (x + (W - w) * scale / 2, y + (H - h) * scale / 2);
    if span.y < top || span.y >= top + h * scale || !clip.has_line(span.y) {
        return;
    }
    let row = (span.y - top) / scale * w;
    let from = left.max(clip.x).max(span.x);
    let to = (left + w * scale).min(clip.right()).min(span.x + span.px.len() as i32);
    for at in from..to {
        if faded && (at + span.y) & 1 != 0 {
            continue;
        }
        if let Some([r, g, b]) = super::games_index::rgb(art.pixel(row + (at - left) / scale)) {
            span.px[(at - span.x) as usize] = P::from_rgb(r, g, b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_is_whole_and_fits_its_place() {
        for art in ALL {
            let (w, h) = art.size();
            assert_eq!(&art.0[..4], b"RBI1");
            assert!(w > 0 && h > 0 && w <= W && h <= H);
            assert_eq!(art.0.len(), 8 + 2 * (w * h) as usize);
        }
    }

    #[test]
    fn a_core_has_its_consoles_picture() {
        for id in ["Game-Bub.GB", "Game-Bub.GBA", "Retro-Bub.NES", "Retro-Bub.SNES", "Retro-Bub.SMS", "Retro-Bub.MD",
            "Retro-Bub.GG", "Retro-Bub.Lynx", "Retro-Bub.Saturn", "Retro-Bub.Jaguar", "Retro-Bub.PSX",
            "Retro-Bub.Dreamcast"]
        {
            assert!(known(id), "{id}");
            assert!(year(id).is_some(), "{id}");
        }
        assert!(!known("Someone.Else") && !known(""));
        assert!(core::ptr::eq(art("Someone.Else"), &OTHER));
        assert!(core::ptr::eq(art("retro-bub.saturn"), &SATURN));
        assert!(core::ptr::eq(art("Retro-Bub.Dreamcast"), &DC));
        assert_eq!(year("Retro-Bub.Dreamcast"), Some(1998));
    }
}
