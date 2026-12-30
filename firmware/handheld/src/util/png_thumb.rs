//! GB-434f: bounded, non-interlaced PNG -> 80x80 ARGB1555 probe, without dependencies or allocations.
//!
//! The caller lends a 32768-byte inflate window and SMALL_BYTES bytes (any alignment). Tables,
//! bit/input state, palette (only for indexed PNG), two packed rows and one thumbnail row of sums
//! live there. Output is delivered in 80 little-endian rows, so no third image allocation is needed.
//! Callback output is provisional until decode returns Ok: a trailing checksum can still fail.
//! Both chunk CRC32 and zlib Adler32 are checked, including ancillary chunks. This deliberately
//! includes their cost in the probe, rather than silently accepting a damaged cover.
//! No stack array exceeds 384 bytes; the stack frames of a console build are checked with scripts/rev2/check_stack_realign.py.

use std::io::Read;

pub const WINDOW_BYTES: usize = 32768;
pub const SMALL_BYTES: usize = 13056;
pub const SIDE: usize = 80;
/// The widest picture made: a console icon on rev4 (192 x 128).
pub const MAX_SIDE: usize = 192;
const MAX_DIMENSION: u32 = 16384;
/// Above this a picture is not a cover; decoding it would hold the thread for minutes.
const MAX_PIXELS: u64 = 4_000_000;
pub type Result<T> = core::result::Result<T, &'static str>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub depth: u8,
    pub color: u8,
}

impl Info {
    fn channels(self) -> usize {
        match self.color {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        }
    }

    fn row_bytes(self) -> usize {
        (self.width as usize * self.channels() * self.depth as usize).div_ceil(8)
    }
}

const CRC_TABLE: [u32; 16] = [
    0x00000000, 0x1db71064, 0x3b6e20c8, 0x26d930ac,
    0x76dc4190, 0x6b6b51f4, 0x4db26158, 0x5005713c,
    0xedb88320, 0xf00f9344, 0xd6d6a3e8, 0xcb61b38c,
    0x9b64c2b0, 0x86d3d2d4, 0xa00ae278, 0xbdbdf21c,
];

/// Incremental IEEE CRC32. Start with !0 and complement after the last row.
pub fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc ^= byte as u32;
        crc = (crc >> 4) ^ CRC_TABLE[(crc & 15) as usize];
        crc = (crc >> 4) ^ CRC_TABLE[(crc & 15) as usize];
    }
    crc
}

#[repr(C)]
struct Input {
    buffer: [u8; 512],
    pos: usize,
    len: usize,
    remaining: u32,
    kind: [u8; 4],
    crc: u32,
}

struct Chunks<'a, R> {
    reader: &'a mut R,
    state: &'a mut Input,
}

fn exact(reader: &mut impl Read, bytes: &mut [u8]) -> Result<()> {
    reader.read_exact(bytes).map_err(|_| "PNG read failed or truncated file")
}

fn be32(reader: &mut impl Read) -> Result<u32> {
    let mut bytes = [0; 4];
    exact(reader, &mut bytes)?;
    Ok(u32::from_be_bytes(bytes))
}

impl<R: Read> Chunks<'_, R> {
    fn header(&mut self) -> Result<u32> {
        let len = be32(self.reader)?;
        if len > 0x7fff_ffff {
            return Err("invalid PNG chunk length");
        }
        exact(self.reader, &mut self.state.kind)?;
        if !self.state.kind.iter().all(u8::is_ascii_alphabetic) || self.state.kind[2] & 32 != 0 {
            return Err("invalid PNG chunk type");
        }
        self.state.pos = 0;
        self.state.len = 0;
        self.state.remaining = len;
        self.state.crc = crc32_update(!0, &self.state.kind);
        Ok(len)
    }

    fn empty(&self) -> bool {
        self.state.pos == self.state.len && self.state.remaining == 0
    }

    fn byte(&mut self) -> Result<u8> {
        if self.state.pos == self.state.len {
            let len = (self.state.remaining as usize).min(self.state.buffer.len());
            if len == 0 {
                return Err("PNG chunk ends early");
            }
            exact(self.reader, &mut self.state.buffer[..len])?;
            self.state.crc = crc32_update(self.state.crc, &self.state.buffer[..len]);
            self.state.remaining -= len as u32;
            self.state.pos = 0;
            self.state.len = len;
        }
        let byte = self.state.buffer[self.state.pos];
        self.state.pos += 1;
        Ok(byte)
    }

    fn end(&mut self) -> Result<()> {
        if !self.empty() {
            return Err("unconsumed PNG chunk");
        }
        if be32(self.reader)? != !self.state.crc {
            return Err("PNG chunk CRC mismatch");
        }
        Ok(())
    }

    fn skip(&mut self) -> Result<()> {
        while !self.empty() {
            self.byte()?;
        }
        self.end()
    }

    fn idat(&mut self) -> Result<u8> {
        while self.empty() {
            self.end()?;
            self.header()?;
            if self.state.kind != *b"IDAT" {
                return Err("PNG IDAT ends before zlib stream");
            }
        }
        self.byte()
    }

    fn finish(&mut self) -> Result<()> {
        if !self.empty() {
            return Err("extra compressed PNG data");
        }
        self.end()?;
        let mut ended_idat = false;
        loop {
            let len = self.header()?;
            match &self.state.kind {
                b"IEND" if len == 0 => return self.end(),
                b"IDAT" if !ended_idat && len == 0 => self.end()?,
                kind if kind[0] & 32 != 0 => {
                    ended_idat = true;
                    self.skip()?;
                }
                _ => return Err("unexpected critical PNG chunk after IDAT"),
            }
        }
    }
}

#[repr(C)]
struct Huffman<const N: usize> {
    count: [u16; 16],
    symbols: [u16; N],
}

impl<const N: usize> Huffman<N> {
    // Canonical counts and sorted symbols, as in disc-codec, with smaller distance storage.
    fn build(&mut self, lengths: &[u8], code_lengths: bool) -> Result<()> {
        self.count.fill(0);
        if lengths.len() > N || lengths.iter().any(|&v| v > 15) {
            return Err("invalid Huffman lengths");
        }
        for &len in lengths {
            self.count[len as usize] += 1;
        }
        let mut left = 1i32;
        for len in 1..16 {
            left = (left << 1) - self.count[len] as i32;
            if left < 0 {
                return Err("oversubscribed Huffman tree");
            }
        }
        let used = lengths.len() - self.count[0] as usize;
        if left != 0 && (code_lengths || (used != 0 && !(used == 1 && self.count[1] == 1))) {
            return Err("incomplete Huffman tree");
        }
        let mut offsets = [0u16; 16];
        for i in 1..15 {
            offsets[i + 1] = offsets[i] + self.count[i];
        }
        for (symbol, &len) in lengths.iter().enumerate() {
            if len != 0 {
                self.symbols[offsets[len as usize] as usize] = symbol as u16;
                offsets[len as usize] += 1;
            }
        }
        Ok(())
    }
}

#[repr(C)]
struct Bits {
    value: u32,
    count: u32,
}

impl Bits {
    fn take(&mut self, chunks: &mut Chunks<'_, impl Read>, need: u32) -> Result<u32> {
        while self.count < need {
            self.value |= (chunks.idat()? as u32) << self.count;
            self.count += 8;
        }
        let result = self.value & ((1 << need) - 1);
        self.value >>= need;
        self.count -= need;
        Ok(result)
    }

    fn symbol<const N: usize>(
        &mut self,
        chunks: &mut Chunks<'_, impl Read>,
        tree: &Huffman<N>,
    ) -> Result<usize> {
        let (mut code, mut first, mut index) = (0usize, 0usize, 0usize);
        for len in 1..16 {
            code |= self.take(chunks, 1)? as usize;
            let count = tree.count[len] as usize;
            if code < first + count {
                return Ok(tree.symbols[index + code - first] as usize);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("invalid Huffman symbol")
    }

    fn align(&mut self) {
        self.value = 0;
        self.count = 0;
    }
}

const LBASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99,
    115, 131, 163, 195, 227, 258,
];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025,
    1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DEXT: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

#[repr(C)]
struct Inflate {
    bits: Bits,
    literals: Huffman<288>,
    distances: Huffman<32>,
    lengths: [u8; 320],
    mode: u32,
    last: u32,
    pending: usize,
    distance: usize,
    produced: usize,
    adler_a: u32,
    adler_b: u32,
}

impl Inflate {
    fn start(&mut self, chunks: &mut Chunks<'_, impl Read>) -> Result<()> {
        let cmf = chunks.idat()?;
        let flg = chunks.idat()?;
        if cmf & 15 != 8 || cmf >> 4 > 7 || flg & 32 != 0 || (cmf as u16 * 256 + flg as u16) % 31 != 0 {
            return Err("invalid zlib header or preset dictionary");
        }
        self.adler_a = 1;
        Ok(())
    }

    #[inline(never)]
    fn tables(&mut self, chunks: &mut Chunks<'_, impl Read>, kind: u32) -> Result<()> {
        if kind == 1 {
            self.lengths[..144].fill(8);
            self.lengths[144..256].fill(9);
            self.lengths[256..280].fill(7);
            self.lengths[280..288].fill(8);
            self.literals.build(&self.lengths[..288], false)?;
            self.lengths[..32].fill(5);
            return self.distances.build(&self.lengths[..32], false);
        }
        const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
        let nl = self.bits.take(chunks, 5)? as usize + 257;
        let nd = self.bits.take(chunks, 5)? as usize + 1;
        let nc = self.bits.take(chunks, 4)? as usize + 4;
        if nl > 286 {
            return Err("invalid deflate code counts");
        }
        self.lengths.fill(0);
        for &index in &ORDER[..nc] {
            self.lengths[index] = self.bits.take(chunks, 3)? as u8;
        }
        self.literals.build(&self.lengths[..19], true)?;
        let mut i = 0;
        while i < nl + nd {
            let symbol = self.bits.symbol(chunks, &self.literals)?;
            if symbol < 16 {
                self.lengths[i] = symbol as u8;
                i += 1;
            } else {
                let (value, repeat) = match symbol {
                    16 if i != 0 => (self.lengths[i - 1], 3 + self.bits.take(chunks, 2)? as usize),
                    17 => (0, 3 + self.bits.take(chunks, 3)? as usize),
                    18 => (0, 11 + self.bits.take(chunks, 7)? as usize),
                    _ => return Err("invalid deflate length repeat"),
                };
                if i + repeat > nl + nd {
                    return Err("deflate length repeat exceeds table");
                }
                self.lengths[i..i + repeat].fill(value);
                i += repeat;
            }
        }
        if self.lengths[256] == 0 {
            return Err("missing deflate end code");
        }
        self.literals.build(&self.lengths[..nl], false)?;
        self.distances.build(&self.lengths[nl..nl + nd], false)
    }

    fn block(&mut self, chunks: &mut Chunks<'_, impl Read>) -> Result<()> {
        self.last = self.bits.take(chunks, 1)?;
        let kind = self.bits.take(chunks, 2)?;
        match kind {
            0 => {
                self.bits.align();
                let len = self.bits.take(chunks, 16)?;
                let inverse = self.bits.take(chunks, 16)?;
                if len ^ inverse != 65535 {
                    return Err("invalid stored deflate length");
                }
                self.pending = len as usize;
                self.mode = 1;
            }
            1 | 2 => {
                self.tables(chunks, kind)?;
                self.mode = 2;
            }
            _ => return Err("reserved deflate block type"),
        }
        Ok(())
    }

    fn emit(&mut self, window: &mut [u8], byte: u8) -> u8 {
        window[self.produced & (WINDOW_BYTES - 1)] = byte;
        self.produced += 1;
        self.adler_a += byte as u32;
        if self.adler_a >= 65521 {
            self.adler_a -= 65521;
        }
        self.adler_b += self.adler_a;
        if self.adler_b >= 65521 {
            self.adler_b -= 65521;
        }
        byte
    }

    #[inline(never)]
    fn next(&mut self, chunks: &mut Chunks<'_, impl Read>, window: &mut [u8]) -> Result<Option<u8>> {
        loop {
            if self.mode == 3 {
                return Ok(None);
            }
            if self.mode == 0 {
                self.block(chunks)?;
            }
            if self.mode == 1 {
                if self.pending != 0 {
                    self.pending -= 1;
                    let byte = self.bits.take(chunks, 8)? as u8;
                    return Ok(Some(self.emit(window, byte)));
                }
            } else {
                if self.pending != 0 {
                    let byte = window[(self.produced - self.distance) & (WINDOW_BYTES - 1)];
                    self.pending -= 1;
                    return Ok(Some(self.emit(window, byte)));
                }
                let symbol = self.bits.symbol(chunks, &self.literals)?;
                if symbol < 256 {
                    return Ok(Some(self.emit(window, symbol as u8)));
                }
                if symbol != 256 {
                    let index = symbol - 257;
                    if index >= LBASE.len() {
                        return Err("invalid deflate length symbol");
                    }
                    self.pending = LBASE[index] as usize
                        + self.bits.take(chunks, LEXT[index] as u32)? as usize;
                    let index = self.bits.symbol(chunks, &self.distances)?;
                    if index >= DBASE.len() {
                        return Err("invalid deflate distance symbol");
                    }
                    self.distance = DBASE[index] as usize
                        + self.bits.take(chunks, DEXT[index] as u32)? as usize;
                    if self.distance > self.produced.min(WINDOW_BYTES) {
                        return Err("deflate distance exceeds history");
                    }
                    continue;
                }
            }
            if self.last == 0 {
                self.mode = 0;
            } else {
                self.mode = 3;
                self.bits.align();
                let mut expected = 0u32;
                for _ in 0..4 {
                    expected = (expected << 8) | chunks.idat()? as u32;
                }
                if expected != (self.adler_b << 16) | self.adler_a {
                    return Err("zlib Adler32 mismatch");
                }
                return Ok(None);
            }
        }
    }

    fn byte(&mut self, chunks: &mut Chunks<'_, impl Read>, window: &mut [u8]) -> Result<u8> {
        self.next(chunks, window)?.ok_or("PNG decoded data ends early")
    }
}

#[repr(C)]
struct Work {
    input: Input,
    inflate: Inflate,
    sums: [[u32; 4]; MAX_SIDE],
}

/// Includes worst-case alignment padding. The remaining bytes hold two packed rows and, only for
/// indexed images, a 1024-byte RGBA palette. Scalars/references on the stack are bounded and small.
pub const STATE_BYTES: usize = core::mem::size_of::<Work>();
pub const STATE_ALIGNMENT: usize = core::mem::align_of::<Work>();
const _: () = assert!(STATE_BYTES + STATE_ALIGNMENT - 1 + 8192 <= SMALL_BYTES);

/// Guaranteed width for the given legal color/depth, independent of the slices' alignment.
/// The separate dimension limit is MAX_DIMENSION. RGBA8 is at least 1024; RGBA16 uses twice the bytes.
pub fn max_width(color: u8, depth: u8) -> usize {
    let palette = if color == 3 { 1024 } else { 0 };
    let row = (SMALL_BYTES - STATE_BYTES - (STATE_ALIGNMENT - 1) - palette) / 2;
    let info = Info { width: 1, height: 1, color, depth };
    (row * 8 / (info.channels() * depth.max(1) as usize)).min(MAX_DIMENSION as usize)
}

fn header(chunks: &mut Chunks<'_, impl Read>) -> Result<Info> {
    let mut signature = [0; 8];
    exact(chunks.reader, &mut signature)?;
    if signature != *b"\x89PNG\r\n\x1a\n" || chunks.header()? != 13 || chunks.state.kind != *b"IHDR" {
        return Err("invalid PNG signature or IHDR");
    }
    let mut data = [0; 13];
    for byte in &mut data {
        *byte = chunks.byte()?;
    }
    chunks.end()?;
    let info = Info {
        width: u32::from_be_bytes(data[..4].try_into().unwrap()),
        height: u32::from_be_bytes(data[4..8].try_into().unwrap()),
        depth: data[8],
        color: data[9],
    };
    if data[12] != 0 {
        return Err("interlaced PNG not supported");
    }
    let valid = match info.color {
        0 => matches!(info.depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(info.depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(info.depth, 8 | 16),
        _ => false,
    };
    if !valid || data[10] != 0 || data[11] != 0 {
        return Err("unsupported PNG color, depth, compression or filter method");
    }
    if info.width == 0 || info.height == 0 || info.width > MAX_DIMENSION || info.height > MAX_DIMENSION {
        return Err("PNG dimensions exceed probe limit");
    }
    if info.width as u64 * info.height as u64 > MAX_PIXELS {
        return Err("PNG too large");
    }
    if info.width as usize > max_width(info.color, info.depth) {
        return Err("PNG row exceeds fixed work space");
    }
    Ok(info)
}

#[derive(Clone, Copy)]
struct Transparency {
    key: [u16; 3],
    present: bool,
}

fn metadata(
    chunks: &mut Chunks<'_, impl Read>,
    info: Info,
    palette: &mut [u8],
) -> Result<(usize, Transparency)> {
    let mut entries = 0;
    let mut transparency = Transparency { key: [0; 3], present: false };
    let mut seen_palette = false;
    loop {
        let len = chunks.header()? as usize;
        match &chunks.state.kind {
            b"IDAT" => {
                if info.color == 3 && entries == 0 {
                    return Err("indexed PNG has no palette");
                }
                return Ok((entries, transparency));
            }
            b"PLTE" => {
                if seen_palette || transparency.present || len == 0 || len > 768 || len % 3 != 0
                    || matches!(info.color, 0 | 4)
                {
                    return Err("invalid PNG palette");
                }
                seen_palette = true;
                entries = len / 3;
                if info.color == 3 && entries > 1 << info.depth {
                    return Err("PNG palette exceeds bit depth");
                }
                for i in 0..entries {
                    for c in 0..3 {
                        let byte = chunks.byte()?;
                        if info.color == 3 {
                            palette[i * 4 + c] = byte;
                        }
                    }
                    if info.color == 3 {
                        palette[i * 4 + 3] = 255;
                    }
                }
                chunks.end()?;
            }
            b"tRNS" => {
                if transparency.present {
                    return Err("duplicate PNG transparency");
                }
                transparency.present = true;
                match info.color {
                    3 if entries != 0 && len != 0 && len <= entries => {
                        for i in 0..len {
                            palette[i * 4 + 3] = chunks.byte()?;
                        }
                    }
                    0 | 2 if len == if info.color == 0 { 2 } else { 6 } => {
                        for value in &mut transparency.key[..info.channels()] {
                            *value = (chunks.byte()? as u16) << 8 | chunks.byte()? as u16;
                        }
                    }
                    _ => return Err("invalid PNG transparency"),
                }
                chunks.end()?;
            }
            kind if kind[0] & 32 != 0 => chunks.skip()?,
            _ => return Err("unexpected critical PNG chunk before IDAT"),
        }
    }
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i32 + b as i32 - c as i32;
    let da = (p - a as i32).abs();
    let db = (p - b as i32).abs();
    let dc = (p - c as i32).abs();
    if da <= db && da <= dc {
        a
    } else if db <= dc {
        b
    } else {
        c
    }
}

fn unfilter(row: &mut [u8], previous: &[u8], bpp: usize, filter: u8) -> Result<()> {
    if filter > 4 {
        return Err("invalid PNG row filter");
    }
    for i in 0..row.len() {
        let a = if i >= bpp { row[i - bpp] } else { 0 };
        let b = previous[i];
        let c = if i >= bpp { previous[i - bpp] } else { 0 };
        let predictor = match filter {
            0 => 0,
            1 => a,
            2 => b,
            3 => ((a as u16 + b as u16) / 2) as u8,
            _ => paeth(a, b, c),
        };
        row[i] = row[i].wrapping_add(predictor);
    }
    Ok(())
}

/// A reconstructed source row. Pixel access returns RGBA8 (16-bit samples keep their high byte).
/// Tests can inspect every row with the exact same decoding path used by the console.
pub struct Row<'a> {
    pub info: Info,
    pub y: u32,
    bytes: &'a [u8],
    palette: &'a [u8],
    entries: usize,
    transparency: Transparency,
}

impl Row<'_> {
    pub fn rgba(&self, x: usize) -> Result<[u8; 4]> {
        if x >= self.info.width as usize {
            return Err("pixel outside PNG row");
        }
        let info = self.info;
        let mut samples = [0u16; 4];
        if info.depth < 8 {
            let bit = x * info.depth as usize;
            samples[0] = ((self.bytes[bit / 8] >> (8 - info.depth as usize - bit % 8))
                & ((1 << info.depth) - 1)) as u16;
        } else {
            let stride = (info.depth / 8) as usize;
            for (c, sample) in samples[..info.channels()].iter_mut().enumerate() {
                let at = (x * info.channels() + c) * stride;
                *sample = if stride == 2 {
                    u16::from_be_bytes([self.bytes[at], self.bytes[at + 1]])
                } else {
                    self.bytes[at] as u16
                };
            }
        }
        if info.color == 3 {
            let index = samples[0] as usize;
            if index >= self.entries {
                return Err("PNG pixel exceeds palette");
            }
            return Ok(self.palette[index * 4..index * 4 + 4].try_into().unwrap());
        }
        let convert = |sample: u16| -> u8 {
            if info.depth == 16 {
                (sample >> 8) as u8
            } else if info.depth < 8 {
                (sample * 255 / ((1 << info.depth) - 1)) as u8
            } else {
                sample as u8
            }
        };
        let mut pixel = [0, 0, 0, 255];
        match info.color {
            0 | 4 => {
                pixel[..3].fill(convert(samples[0]));
                if info.color == 4 {
                    pixel[3] = convert(samples[1]);
                } else if self.transparency.present && samples[0] == self.transparency.key[0] {
                    pixel[3] = 0;
                }
            }
            _ => {
                for c in 0..3 {
                    pixel[c] = convert(samples[c]);
                }
                if info.color == 6 {
                    pixel[3] = convert(samples[3]);
                } else if self.transparency.present && samples[..3] == self.transparency.key {
                    pixel[3] = 0;
                }
            }
        }
        Ok(pixel)
    }
}

// Pillow's thumbnail does not enlarge, and chooses the integer size with the smaller aspect error.
fn fitted(info: Info, box_w: u32, box_h: u32) -> (u32, u32) {
    let (w, h) = (info.width, info.height);
    if w <= box_w && h <= box_h {
        return (w, h);
    }
    let aspect = w as f64 / h as f64;
    if w as u64 * box_h as u64 <= h as u64 * box_w as u64 {
        let low = (box_h as u64 * w as u64 / h as u64).max(1) as u32;
        let high = (box_h as u64 * w as u64).div_ceil(h as u64).max(1) as u32;
        let side = box_h as f64;
        let width = if (aspect - low as f64 / side).abs() <= (aspect - high as f64 / side).abs() {
            low
        } else {
            high
        };
        (width.min(box_w), box_h)
    } else {
        let low = (box_w as u64 * h as u64 / w as u64).max(1) as u32;
        let high = (box_w as u64 * h as u64).div_ceil(w as u64).max(1) as u32;
        let side = box_w as f64;
        let height = if (aspect - side / low as f64).abs() <= (aspect - side / high as f64).abs() {
            low
        } else {
            high
        };
        (box_w, height.min(box_h))
    }
}

fn overlap(a: u32, b: u32, c: u32, d: u32) -> u32 {
    b.min(d).saturating_sub(a.max(c))
}

#[inline(never)]
fn accumulate(
    row: &Row<'_>, sums: &mut [[u32; 4]; MAX_SIDE], width: u32, weight_y: u32, left: u32, source_width: u32,
) -> Result<()> {
    for dx in 0..width {
        let start = dx * source_width;
        let end = (dx + 1) * source_width;
        let mut horizontal = [0u64; 4];
        for sx in start / width..end.div_ceil(width) {
            let weight = overlap(start, end, sx * width, (sx + 1) * width) as u64;
            let pixel = row.rgba((left + sx) as usize)?;
            let alpha = pixel[3] as u64;
            for c in 0..3 {
                horizontal[c] += pixel[c] as u64 * alpha * weight;
            }
            horizontal[3] += alpha * weight;
        }
        // Round the horizontal pass to RGBA premultiplied bytes, then accumulate the vertical pass.
        // 255*MAX_DIMENSION fits u32, even with a very thin image; the full image is never retained.
        for c in 0..4 {
            let divisor = source_width as u64 * if c == 3 { 1 } else { 255 };
            let value = ((horizontal[c] + divisor / 2) / divisor) as u32;
            sums[dx as usize][c] += value * weight_y;
        }
    }
    Ok(())
}

fn output_row(sums: &mut [[u32; 4]; MAX_SIDE], width: u32, height: u32, out: &mut [u8]) {
    out.fill(0);
    let left = (out.len() / 2 - width as usize) / 2;
    for x in 0..width as usize {
        let alpha = (sums[x][3] + height / 2) / height;
        let mut pixel = 0u16;
        if alpha >= 128 {
            pixel = 0x8000;
            for c in 0..3 {
                let premult = (sums[x][c] + height / 2) / height;
                let channel = ((premult * 255 + alpha / 2) / alpha).min(255);
                pixel |= ((channel >> 3) as u16) << (10 - 5 * c);
            }
        }
        out[(left + x) * 2..(left + x) * 2 + 2].copy_from_slice(&pixel.to_le_bytes());
        sums[x].fill(0);
    }
}

/// The 80 x 80 box art picture: rows of 160 bytes.
pub fn decode<R: Read>(
    reader: &mut R,
    window: &mut [u8],
    small: &mut [u8],
    output: &mut impl FnMut(&[u8; 160]),
    source: &mut impl FnMut(&Row<'_>),
) -> Result<Info> {
    decode_box(reader, window, small, SIDE as u32, SIDE as u32, None,
        &mut |line| output(line.try_into().unwrap()), source)
}

/// The part of a picture that is not empty margin, as [left, top, width, height]: what is not
/// transparent, or, in a picture without transparency, what differs from the colour of its first
/// pixel. None when that is the whole picture or nothing. One whole decode, nothing kept.
pub fn content<R: Read>(reader: &mut R, window: &mut [u8], small: &mut [u8]) -> Result<Option<[u32; 4]>> {
    // [left, top, right, bottom] of the opaque pixels and of those unlike the first pixel.
    let mut boxes = [[u32::MAX, u32::MAX, 0, 0]; 2];
    let (mut transparent, mut first, mut failed) = (false, None, false);
    let info = decode_box(reader, window, small, 1, 1, None, &mut |_| {}, &mut |row: &Row<'_>| {
        for x in 0..row.info.width {
            let Ok(pixel) = row.rgba(x as usize) else {
                failed = true;
                return;
            };
            let corner = *first.get_or_insert(pixel);
            let unlike = (0..3).map(|c| pixel[c].abs_diff(corner[c]) as u32).sum::<u32>() > 40;
            transparent |= pixel[3] < 128;
            for (found, area) in [pixel[3] >= 128, unlike].into_iter().zip(&mut boxes) {
                if found {
                    *area = [area[0].min(x), area[1].min(row.y), area[2].max(x + 1), area[3].max(row.y + 1)];
                }
            }
        }
    })?;
    if failed {
        return Err("PNG pixel exceeds palette");
    }
    let [left, top, right, bottom] = boxes[if transparent { 0 } else { 1 }];
    if right <= left || bottom <= top || (right - left == info.width && bottom - top == info.height) {
        return Ok(None);
    }
    Ok(Some([left, top, right - left, bottom - top]))
}

/// Decode into a row sink, optionally inspecting reconstructed source rows. Neither callback is
/// called with allocated data. The picture, or only its part `crop` = [left, top, width, height],
/// is scaled down to fit box_w x box_h (never enlarged), centered; all box_h output rows of
/// box_w * 2 bytes are emitted, including transparent padding.
/// On any error the caller must discard the provisional picture/CRC.
#[inline(never)]
pub fn decode_box<R: Read>(
    reader: &mut R,
    window: &mut [u8],
    small: &mut [u8],
    box_w: u32,
    box_h: u32,
    crop: Option<[u32; 4]>,
    output: &mut impl FnMut(&[u8]),
    source: &mut impl FnMut(&Row<'_>),
) -> Result<Info> {
    if window.len() < WINDOW_BYTES || small.len() < SMALL_BYTES {
        return Err("PNG work buffers too small");
    }
    if box_w == 0 || box_h == 0 || box_w as usize > MAX_SIDE || box_h as usize > MAX_SIDE {
        return Err("picture size not supported");
    }
    // SAFETY: Work contains only integers and arrays, all bit patterns are valid. Align only the
    // prefix, initialize in place, and keep rows/palette in the disjoint suffix. No large temporary.
    let padding = small.as_ptr().align_offset(STATE_ALIGNMENT);
    let (state, rest) = small[padding..SMALL_BYTES].split_at_mut(STATE_BYTES);
    let work = unsafe {
        core::ptr::write_bytes(state.as_mut_ptr(), 0, state.len());
        &mut *state.as_mut_ptr().cast::<Work>()
    };
    let mut chunks = Chunks { reader, state: &mut work.input };
    let info = header(&mut chunks)?;
    let palette_bytes = if info.color == 3 { 1024 } else { 0 };
    let (palette, rows) = rest.split_at_mut(palette_bytes);
    let (entries, transparency) = metadata(&mut chunks, info, palette)?;
    let bytes = info.row_bytes();
    let (mut previous, mut current) = rows[..bytes * 2].split_at_mut(bytes);
    previous.fill(0);
    work.inflate.start(&mut chunks)?;
    let [left, crop_top, crop_w, crop_h] = crop.unwrap_or([0, 0, info.width, info.height]);
    if crop_w == 0 || crop_h == 0 || left as u64 + crop_w as u64 > info.width as u64
        || crop_top as u64 + crop_h as u64 > info.height as u64
    {
        return Err("part outside the picture");
    }
    let (width, height) = fitted(Info { width: crop_w, height: crop_h, ..info }, box_w, box_h);
    let top = (box_h - height) / 2;
    let mut output_store = [0u8; MAX_SIDE * 2];
    let output_line = &mut output_store[..box_w as usize * 2];
    for _ in 0..top {
        output(output_line);
    }
    let mut dy = 0;
    for y in 0..info.height {
        let filter = work.inflate.byte(&mut chunks, window)?;
        for byte in current.iter_mut() {
            *byte = work.inflate.byte(&mut chunks, window)?;
        }
        let bpp = (info.channels() * info.depth as usize).div_ceil(8);
        unfilter(current, previous, bpp, filter)?;
        let row = Row { info, y, bytes: current, palette, entries, transparency };
        source(&row);
        if y >= crop_top && y - crop_top < crop_h {
            let start_y = (y - crop_top) * height;
            let end_y = start_y + height;
            while dy < height && dy * crop_h < end_y {
                let weight_y = overlap(start_y, end_y, dy * crop_h, (dy + 1) * crop_h);
                accumulate(&row, &mut work.sums, width, weight_y, left, crop_w)?;
                if (dy + 1) * crop_h > end_y {
                    break;
                }
                output_row(&mut work.sums, width, crop_h, output_line);
                output(output_line);
                dy += 1;
            }
        }
        core::mem::swap(&mut previous, &mut current);
    }
    if work.inflate.next(&mut chunks, window)?.is_some() {
        return Err("PNG decoded data exceeds dimensions");
    }
    chunks.finish()?;
    output_line.fill(0);
    for _ in top + height..box_h {
        output(output_line);
    }
    Ok(info)
}
