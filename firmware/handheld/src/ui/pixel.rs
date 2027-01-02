//! The pixel of the overlay the FPGA shows the UI in: 1 bit of opacity and 5 bits a color.

use super::draw::Pixel;

#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug, Default)]
#[repr(transparent)]
pub struct Argb1555(u16);

impl Argb1555 {
    #![allow(dead_code)]
    pub const TRANSPARENT: Self = Argb1555(0);

    const A_MASK: u16 = 0b1000_0000_0000_0000;
    const R_MASK: u16 = 0b0111_1100_0000_0000;
    const G_MASK: u16 = 0b0000_0011_1110_0000;
    const B_MASK: u16 = 0b0000_0000_0001_1111;

    /// An opaque pixel from 8 bits a color.
    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self(
            Self::A_MASK
                | (((r as u16) << 7) & Self::R_MASK)
                | (((g as u16) << 2) & Self::G_MASK)
                | ((b as u16) >> 3),
        )
    }

    /// A pixel from its raw 16 bits, as `as_u16` gives them.
    pub const fn from_raw(raw: u16) -> Self {
        Self(raw)
    }

    /// Return the red component in the range 0..=255
    pub fn red(self) -> u8 {
        ((self.0 & Self::R_MASK) >> 7) as u8
    }

    /// Return the green component in the range 0..=255
    pub fn green(self) -> u8 {
        ((self.0 & Self::G_MASK) >> 2) as u8
    }

    /// Return the blue component in the range 0..=255
    pub fn blue(self) -> u8 {
        ((self.0 & Self::B_MASK) << 3) as u8
    }

    pub fn as_u16(self) -> u16 {
        self.0
    }
}

impl Pixel for Argb1555 {
    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Argb1555::from_rgb(r, g, b)
    }

    /// The three colors are mixed in one multiplication, 5 bits each (this is how the UI's colors
    /// were mixed when Slint's software renderer drew it, and every screen is checked against the
    /// pictures of that time).
    fn blend_pre(self, rgba: [u8; 4]) -> Self {
        let [red, green, blue, alpha] = rgba;
        let a = (((u8::MAX - alpha) as u32) + 4) >> 3;

        // 000000ggggg000000rrrrr00000bbbbb
        let expanded = (self.0 & (Self::R_MASK | Self::B_MASK)) as u32 | (((self.0 & Self::G_MASK) as u32) << 16);

        // 0gggggggg000rrrrrrrr00bbbbbbbb00
        let c = ((red as u32) << 12) | ((green as u32) << 23) | ((blue as u32) << 2);

        // 0ggggg000000rrrrr00000bbbbb00000
        let c = c & 0b01111100000011111000001111100000;

        let res = expanded * a + c;
        let res_a = (((alpha as u16) << 8) | self.0) & Self::A_MASK;

        Self(res_a | ((res >> 21) as u16 & Self::G_MASK) | ((res >> 5) as u16 & (Self::R_MASK | Self::B_MASK)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opaque_color_replaces_the_pixel_and_a_clear_one_leaves_it() {
        let under = Argb1555::from_rgb(0x10, 0x80, 0xF0);
        assert_eq!(under.blend_pre([0xFF, 0, 0x40, 0xFF]), Argb1555::from_rgb(0xFF, 0, 0x40));
        assert_eq!(under.blend_pre([0, 0, 0, 0]), under);
        assert_eq!((under.red(), under.green(), under.blue()), (0x10, 0x80, 0xF0));
    }

    #[test]
    fn half_of_white_over_black_is_gray_and_opaque() {
        let mixed = Argb1555::from_rgb(0, 0, 0).blend([0xFF, 0xFF, 0xFF], 0x80);
        assert_eq!((mixed.red(), mixed.green(), mixed.blue()), (0x80, 0x80, 0x80));
        assert_eq!(mixed.as_u16() & 0x8000, 0x8000);
        // Over nothing, a color less than half opaque stays without the opacity bit.
        assert_eq!(Argb1555::TRANSPARENT.blend([0xFF, 0xFF, 0xFF], 0x40).as_u16() & 0x8000, 0);
    }
}
