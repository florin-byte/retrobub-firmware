//! GB-434: a bounded, boot-time card theme; parsing and RGB conversion also run on the host.

use super::shell::Theme;
use std::io::Read;
use std::sync::OnceLock;

/// GB-434: one set of UI colors, as 0xRRGGBB (see `shell::Theme` for what each is used for).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ThemeColors {
    pub(crate) bg: u32,
    pub(crate) surface: u32,
    pub(crate) surface_alt: u32,
    pub(crate) fg: u32,
    pub(crate) text: u32,
    pub(crate) text_dim: u32,
    pub(crate) text_secondary: u32,
    pub(crate) border: u32,
    pub(crate) border_dim: u32,
    pub(crate) highlight: u32,
    pub(crate) status_bg: u32,
    /// GB-434: built-in themes use 0 for the same color as fg.
    pub(crate) status_fg: u32,
    pub(crate) icon: u32,
    pub(crate) logo_face: u32,
    pub(crate) logo_shadow: u32,
    pub(crate) level: u32,
    pub(crate) icon_dim: u32,
    pub(crate) track: u32,
}

/// GB-434: colors of logo.png.
pub(crate) const LOGO_FACE: u32 = 0x810F97;
pub(crate) const LOGO_SHADOW: u32 = 0x5B0B6A;

/// GB-434: bytes, including whitespace, comments and both palettes.
pub(crate) const MAX_BYTES: usize = 4096;

const NAMES: [&str; 18] = [
    "bg", "surface", "surface_alt", "fg", "text", "text_dim", "text_secondary", "border",
    "border_dim", "highlight", "status_bg", "status_fg", "icon", "logo_face", "logo_shadow",
    "level", "icon_dim", "track",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CardTheme {
    light: ThemeColors,
    dark: ThemeColors,
}

impl CardTheme {
    pub(crate) fn colors(&self, dark: bool) -> &ThemeColors {
        if dark { &self.dark } else { &self.light }
    }

    pub(crate) fn theme(&self, dark: bool) -> Theme {
        let c = self.colors(dark);
        let rgb = |v: u32| [(v >> 16) as u8, (v >> 8) as u8, v as u8];
        let rgba = |v: u32| [(v >> 16) as u8, (v >> 8) as u8, v as u8, 255];
        Theme {
            bg: rgb(c.bg), surface: rgb(c.surface), surface_alt: rgb(c.surface_alt),
            fg: rgba(c.fg), text: rgb(c.text), text_dim: rgb(c.text_dim),
            text_secondary: rgb(c.text_secondary), border: rgb(c.border),
            border_dim: rgb(c.border_dim), highlight: rgb(c.highlight),
            status_bg: rgb(c.status_bg), status_fg: rgba(c.status_fg), icon: rgb(c.icon),
            logo_face: rgb(c.logo_face), logo_shadow: rgb(c.logo_shadow),
            level: rgb(c.level), icon_dim: rgb(c.icon_dim), track: rgb(c.track),
            style: None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Error {
    pub(crate) line: usize,
    pub(crate) reason: &'static str,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.reason)
    }
}

// GB-434: resolve dependencies only after every explicit value is known, independent of line order.
fn resolve(v: &[Option<u32>; 18]) -> ThemeColors {
    let bg = v[0].unwrap();
    let text = v[4].unwrap();
    let text_dim = v[5].unwrap_or(text);
    let fg = v[3].unwrap_or(text);
    ThemeColors {
        bg, surface: v[1].unwrap_or(bg), surface_alt: v[2].unwrap_or(bg), fg, text, text_dim,
        text_secondary: v[6].unwrap_or(text_dim), border: v[7].unwrap_or(text),
        border_dim: v[8].unwrap_or(text_dim), highlight: v[9].unwrap_or(text_dim),
        status_bg: v[10].unwrap_or(bg), status_fg: v[11].unwrap_or(fg),
        icon: v[12].unwrap_or(text), logo_face: v[13].unwrap_or(LOGO_FACE),
        logo_shadow: v[14].unwrap_or(LOGO_SHADOW), level: v[15].unwrap_or(text),
        icon_dim: v[16].unwrap_or(text_dim), track: v[17].unwrap_or(text_dim),
    }
}

pub(crate) fn parse(bytes: &[u8]) -> Result<CardTheme, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error {
            line: 1 + bytes[..MAX_BYTES].iter().filter(|&&b| b == b'\n').count(),
            reason: "file exceeds 4096 bytes",
        });
    }
    let text = std::str::from_utf8(bytes).map_err(|e| Error {
        line: 1 + bytes[..e.valid_up_to()].iter().filter(|&&b| b == b'\n').count(),
        reason: "text is not UTF-8",
    })?;
    // A file saved by Notepad starts with a byte order mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut light = [None; 18];
    let mut dark = [None; 18];
    let mut in_dark = false;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        let error = |reason| Error { line: index + 1, reason };
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.eq_ignore_ascii_case("[dark]") {
            in_dark = true;
            continue;
        }
        if line.starts_with('[') {
            return Err(error("unknown section; expected [dark]"));
        }
        let (name, value) = line.split_once('=').ok_or_else(|| error("expected name = RRGGBB"))?;
        let slot = NAMES.iter().position(|n| n.eq_ignore_ascii_case(name.trim()))
            .ok_or_else(|| error("unknown color name"))?;
        let value = value.trim();
        let value = value.strip_prefix('#').unwrap_or(value);
        if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(error("expected exactly six hexadecimal RGB digits, optionally prefixed by #"));
        }
        let color = u32::from_str_radix(value, 16).map_err(|_| error("invalid RGB value"))?;
        if in_dark { dark[slot] = Some(color); } else { light[slot] = Some(color); }
    }
    let end = text.lines().count().max(1);
    if light[0].is_none() {
        return Err(Error { line: end, reason: "missing required bg before [dark]" });
    }
    if light[4].is_none() {
        return Err(Error { line: end, reason: "missing required text before [dark]" });
    }
    // GB-434: dark overrides explicit base values; derived colors follow the resulting palette.
    for (dark, light) in dark.iter_mut().zip(light) {
        *dark = dark.or(light);
    }
    Ok(CardTheme { light: resolve(&light), dark: resolve(&dark) })
}

static CARD: OnceLock<Option<CardTheme>> = OnceLock::new();

pub(crate) fn get() -> Option<&'static CardTheme> {
    CARD.get().and_then(Option::as_ref)
}

// GB-434: one extra byte detects oversize input, even when file metadata is stale.
fn read(reader: &mut impl Read, buffer: &mut [u8; MAX_BYTES + 1]) -> Result<CardTheme, Error> {
    let mut used = 0;
    while used < buffer.len() {
        match reader.read(&mut buffer[used..]) {
            Ok(0) => break,
            Ok(n) => used += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Error {
                line: 1 + buffer[..used].iter().filter(|&&b| b == b'\n').count(),
                reason: "could not read file",
            }),
        }
    }
    parse(&buffer[..used])
}

pub(crate) fn init(mounted: bool) {
    CARD.get_or_init(|| {
        if !mounted { return None; }
        let mut file = match std::fs::File::open("/sdcard/settings/theme.txt") {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => {
                log::warn!("Card theme: line 1: cannot open /settings/theme.txt: {e}");
                return None;
            }
        };
        // GB-434: read once at boot into a block that goes back to the heap: neither 4 KB of
        // stack nor 4 KB kept for good.
        let mut buffer: Box<[u8; MAX_BYTES + 1]> = vec![0u8; MAX_BYTES + 1].into_boxed_slice().try_into().unwrap();
        match read(&mut file, &mut buffer) {
            Ok(theme) => Some(theme),
            Err(e) => {
                log::warn!("Card theme /settings/theme.txt: {e}");
                None
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(text: &str) -> CardTheme { parse(text.as_bytes()).unwrap() }

    #[test]
    fn comments_case_whitespace_and_crlf() {
        let t = theme("  # comment\r\n; another\r\n\r\n BG = #f0E1d2 \r\nTeXT = 123aBc\r\n");
        assert_eq!(t.light.bg, 0xF0E1D2);
        assert_eq!(t.light.text, 0x123ABC);
        assert_eq!(t.light, t.dark);
    }

    #[test]
    fn minimal_palette_derives_every_missing_color() {
        let t = theme("bg=102030\ntext=abcdef");
        assert_eq!(t.light, ThemeColors {
            bg: 0x102030, surface: 0x102030, surface_alt: 0x102030,
            fg: 0xABCDEF, text: 0xABCDEF, text_dim: 0xABCDEF, text_secondary: 0xABCDEF,
            border: 0xABCDEF, border_dim: 0xABCDEF, highlight: 0xABCDEF,
            status_bg: 0x102030, status_fg: 0xABCDEF, icon: 0xABCDEF,
            logo_face: LOGO_FACE, logo_shadow: LOGO_SHADOW,
            level: 0xABCDEF, icon_dim: 0xABCDEF, track: 0xABCDEF,
        });
    }

    #[test]
    fn dependencies_use_explicit_values_regardless_of_line_order() {
        let t = theme("text_dim=345678\nfg=567890\ntext=abcdef\nbg=102030");
        assert_eq!(t.light.text_secondary, 0x345678);
        assert_eq!(t.light.border_dim, 0x345678);
        assert_eq!(t.light.highlight, 0x345678);
        assert_eq!(t.light.icon_dim, 0x345678);
        assert_eq!(t.light.track, 0x345678);
        assert_eq!(t.light.status_fg, 0x567890);
        assert_eq!(t.light.icon, 0xABCDEF);
    }

    #[test]
    fn dark_overrides_then_derives_with_explicit_base_inheritance() {
        let t = theme("bg=eeeeee\ntext=111111\nsurface=dddddd\n[DaRk]\nbg=222222\ntext=ffffff\ntext_dim=aaaaaa");
        assert_eq!(t.light.fg, 0x111111);
        assert_eq!(t.dark.bg, 0x222222);
        assert_eq!(t.dark.fg, 0xFFFFFF);
        assert_eq!(t.dark.status_fg, 0xFFFFFF);
        assert_eq!(t.dark.text_secondary, 0xAAAAAA);
        assert_eq!(t.dark.surface, 0xDDDDDD);
        assert_eq!(t.dark.surface_alt, 0x222222);
        assert_eq!(theme("bg=eeeeee\ntext=111111\n[dark]").dark, theme("bg=eeeeee\ntext=111111").light);
    }

    #[test]
    fn every_field_can_be_overridden_including_opaque_black() {
        let mut text = String::new();
        for (i, name) in NAMES.iter().enumerate() {
            text.push_str(&format!("{name}={:06x}\n", i + 1));
        }
        let t = theme(&text).theme(false);
        assert_eq!(t, Theme {
            bg: [0, 0, 1], surface: [0, 0, 2], surface_alt: [0, 0, 3], fg: [0, 0, 4, 255],
            text: [0, 0, 5], text_dim: [0, 0, 6], text_secondary: [0, 0, 7], border: [0, 0, 8],
            border_dim: [0, 0, 9], highlight: [0, 0, 10], status_bg: [0, 0, 11],
            status_fg: [0, 0, 12, 255], icon: [0, 0, 13], logo_face: [0, 0, 14],
            logo_shadow: [0, 0, 15], level: [0, 0, 16], icon_dim: [0, 0, 17], track: [0, 0, 18], style: None,
        });
        let t = theme("bg=ffffff\ntext=000000\nstatus_fg=000000").theme(true);
        assert_eq!(t.fg, [0, 0, 0, 255]);
        assert_eq!(t.status_fg, [0, 0, 0, 255]);
    }

    #[test]
    fn unknown_name_and_section_report_line() {
        let e = parse(b"bg=ffffff\ntext=000000\n; comment\nbogus=123456").unwrap_err();
        assert_eq!(e, Error { line: 4, reason: "unknown color name" });
        let e = parse(b"bg=ffffff\n[light]").unwrap_err();
        assert_eq!(e.line, 2);
        assert!(e.reason.contains("section"));
    }

    #[test]
    fn malformed_values_and_assignments_are_rejected() {
        for value in ["", "#12345", "1234567", "gg0000", "0x1234", "#123456 ; comment", "##123456", "é1234"] {
            let input = format!("bg=ffffff\ntext={value}");
            let e = parse(input.as_bytes()).unwrap_err();
            assert_eq!(e.line, 2, "{value}");
            assert!(e.reason.contains("six hexadecimal"));
        }
        assert_eq!(parse(b"bg ffffff").unwrap_err().line, 1);
        assert_eq!(parse(b"# ok\n\xff").unwrap_err(), Error { line: 2, reason: "text is not UTF-8" });
    }

    #[test]
    fn required_colors_must_be_in_base_palette() {
        for input in ["", "text=ffffff", "text=ffffff\n[dark]\nbg=000000"] {
            assert!(parse(input.as_bytes()).unwrap_err().reason.contains("missing required bg"));
        }
        assert!(parse(b"bg=000000").unwrap_err().reason.contains("missing required text"));
    }

    #[test]
    fn duplicates_use_last_assignment() {
        let t = theme("bg=000000\ntext=ffffff\nbg=123456\n[dark]\ntext=aaaaaa\ntext=bbbbbb");
        assert_eq!(t.light.bg, 0x123456);
        assert_eq!(t.dark.text, 0xBBBBBB);
    }

    #[test]
    fn fixed_buffer_reader_accepts_limit_and_refuses_one_byte_more() {
        let mut bytes = b"bg=ffffff\ntext=000000\n#".to_vec();
        bytes.resize(MAX_BYTES, b' ');
        let mut buffer = [0; MAX_BYTES + 1];
        assert!(read(&mut &bytes[..], &mut buffer).is_ok());
        bytes.push(b' ');
        let e = read(&mut &bytes[..], &mut buffer).unwrap_err();
        assert_eq!(e, Error { line: 3, reason: "file exceeds 4096 bytes" });
        assert_eq!(parse(&bytes).unwrap_err(), e);
        bytes.resize(MAX_BYTES * 2, b' ');
        let mut reader = &bytes[..];
        assert_eq!(read(&mut reader, &mut buffer).unwrap_err(), e);
        assert_eq!(reader.len(), MAX_BYTES - 1);
    }

    #[test]
    fn reader_handles_short_reads_interruption_and_io_error() {
        struct Short { data: &'static [u8], interrupt: bool }
        impl Read for Short {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                if self.interrupt {
                    self.interrupt = false;
                    return Err(std::io::ErrorKind::Interrupted.into());
                }
                (&mut self.data).read(&mut out[..1])
            }
        }
        let mut buffer = [0; MAX_BYTES + 1];
        let mut reader = Short { data: b"bg=ffffff\ntext=000000", interrupt: true };
        assert_eq!(read(&mut reader, &mut buffer).unwrap(), theme("bg=ffffff\ntext=000000"));
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::Other.into())
            }
        }
        assert_eq!(read(&mut Broken, &mut buffer).unwrap_err(), Error { line: 1, reason: "could not read file" });
    }

    #[test]
    fn documented_example_is_valid_and_has_both_palettes() {
        let doc = include_str!("../../../../docs/rev2/THEME.md");
        let input = doc.split("```ini\n").nth(1).unwrap().split("```").next().unwrap();
        let t = theme(input);
        assert_ne!(t.light, t.dark);
        assert_eq!(t.light.bg, 0xFAF3E0);
        assert_eq!(t.dark.bg, 0x18251F);
    }
}
