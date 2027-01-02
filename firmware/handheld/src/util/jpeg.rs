//! A small JPEG decoder for the wallpaper.
//!
//! The console has no PSRAM and not much free memory, so we never load the whole picture.
//! Instead, we read the file once, decode it one strip at a time (one row of MCUs, just a few KB)
//! and write out each line as soon as we have what we need for it. The picture is scaled to fill
//! the screen, with the edges cropped evenly, and saved as little-endian `Argb1555` pixels.
//!
//! Big pictures get a shortcut, borrowed from libjpeg: we shrink them while decoding by using
//! only the top left `B x B` values of each block (B = 8, 4, 2 or 1). That gives us 1/1, 1/2,
//! 1/4 or 1/8 of the original size for much less work. We pick the smallest of these that's
//! still big enough for the screen, so an 800x480 picture is decoded at 400x240.
//!
//! What works: baseline and extended sequential Huffman JPEGs, 8-bit, grayscale or color
//! (1 or 3 components), sampling factors of 1 or 2, and restart intervals.
//! What doesn't: progressive and arithmetic-coded JPEGs.

use std::io::{Read, Write};

#[derive(Debug)]
pub enum JpegError {
    Io(std::io::Error),
    Format(&'static str),
}

impl std::fmt::Display for JpegError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JpegError::Io(e) => write!(f, "read error: {}", e),
            JpegError::Format(s) => f.write_str(s),
        }
    }
}

impl From<std::io::Error> for JpegError {
    fn from(e: std::io::Error) -> Self {
        JpegError::Io(e)
    }
}

type Res<T> = Result<T, JpegError>;

/// The most memory the strips of a picture may take. A picture of the usual shapes needs up to
/// 17 KB (one a little under twice the size of the larger screen).
const STRIP_MAX: usize = 40 * 1024;

const ZZ: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61,
    54, 47, 55, 62, 63,
];

// 1-D inverse DCT of the first B of 8 coefficients, times sqrt(B / 8), in Q12 (row = output sample).
const M8: [i32; 64] = [
    1448, 2009, 1892, 1703, 1448, 1138, 784, 400, 1448, 1703, 784, -400, -1448, -2009, -1892, -1138, 1448, 1138, -784,
    -2009, -1448, 400, 1892, 1703, 1448, 400, -1892, -1138, 1448, 1703, -784, -2009, 1448, -400, -1892, 1138, 1448,
    -1703, -784, 2009, 1448, -1138, -784, 2009, -1448, -400, 1892, -1703, 1448, -1703, 784, 400, -1448, 2009, -1892,
    1138, 1448, -2009, 1892, -1703, 1448, -1138, 784, -400,
];
const M4: [i32; 16] = [1448, 1892, 1448, 784, 1448, 784, -1448, -1892, 1448, -784, -1448, 1892, 1448, -1892, 1448, -784];
const M2: [i32; 4] = [1448, 1448, 1448, -1448];
const M1: [i32; 1] = [1448];

fn matrix(b: usize) -> &'static [i32] {
    match b {
        8 => &M8,
        4 => &M4,
        2 => &M2,
        _ => &M1,
    }
}

/// The bytes of the file, a few at a time.
struct Src<R: Read> {
    r: R,
    buf: [u8; 512],
    pos: usize,
    len: usize,
    err: Option<std::io::Error>,
}

impl<R: Read> Src<R> {
    fn new(r: R) -> Self {
        Src { r, buf: [0; 512], pos: 0, len: 0, err: None }
    }

    /// The next byte; `None` at the end of the file or after a read error.
    fn next(&mut self) -> Option<u8> {
        if self.pos >= self.len {
            if self.err.is_some() {
                return None;
            }
            loop {
                match self.r.read(&mut self.buf) {
                    Ok(0) => return None,
                    Ok(n) => {
                        self.len = n;
                        self.pos = 0;
                        break;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        self.err = Some(e);
                        return None;
                    }
                }
            }
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Some(b)
    }

    fn byte(&mut self) -> Res<u8> {
        match self.next() {
            Some(b) => Ok(b),
            None => match self.err.take() {
                Some(e) => Err(JpegError::Io(e)),
                None => Err(JpegError::Format("unexpected end of file")),
            },
        }
    }

    fn u16(&mut self) -> Res<u16> {
        let h = self.byte()? as u16;
        let l = self.byte()? as u16;
        Ok((h << 8) | l)
    }

    fn skip(&mut self, n: usize) -> Res<()> {
        for _ in 0..n {
            self.byte()?;
        }
        Ok(())
    }
}

/// A byte of a marker segment that must lie inside it: `left` counts what the segment has left.
fn rd<R: Read>(src: &mut Src<R>, left: &mut usize) -> Res<u8> {
    if *left == 0 {
        return Err(JpegError::Format("damaged JPEG"));
    }
    *left -= 1;
    src.byte()
}

fn rd16<R: Read>(src: &mut Src<R>, left: &mut usize) -> Res<u16> {
    let h = rd(src, left)? as u16;
    let l = rd(src, left)? as u16;
    Ok((h << 8) | l)
}

/// The entropy-coded data, bit by bit. A marker ends it: zeros follow.
struct Bits<R: Read> {
    src: Src<R>,
    acc: u32,
    n: u32,
    marker: u8,
}

impl<R: Read> Bits<R> {
    fn fill(&mut self) {
        while self.n <= 24 {
            let b: u8 = if self.marker != 0 {
                0
            } else {
                match self.src.next() {
                    None => 0,
                    Some(0xFF) => loop {
                        match self.src.next() {
                            None => break 0,
                            Some(0) => break 0xFF,
                            Some(0xFF) => continue,
                            Some(m) => {
                                self.marker = m;
                                break 0;
                            }
                        }
                    },
                    Some(v) => v,
                }
            };
            self.acc = (self.acc << 8) | b as u32;
            self.n += 8;
        }
    }

    /// `k` (0 to 16) bits.
    fn get(&mut self, k: u32) -> u32 {
        if k == 0 {
            return 0;
        }
        if self.n < k {
            self.fill();
        }
        let v = (self.acc >> (self.n - k)) & ((1u32 << k) - 1);
        self.n -= k;
        v
    }

    /// At a restart interval: drop the bits left and pass the RSTn marker.
    fn restart(&mut self) -> Res<()> {
        self.n = 0;
        self.acc = 0;
        if self.marker == 0 {
            loop {
                let b = self.src.byte()?;
                if b == 0xFF {
                    let b2 = self.src.byte()?;
                    if b2 != 0 && b2 != 0xFF {
                        break;
                    }
                }
            }
        }
        self.marker = 0;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Huff {
    mincode: [i32; 17],
    maxcode: [i32; 17],
    valptr: [u16; 17],
    symbols: [u8; 256],
    set: bool,
}

const NO_HUFF: Huff = Huff { mincode: [0; 17], maxcode: [-1; 17], valptr: [0; 17], symbols: [0; 256], set: false };

fn build(counts: &[u8; 16], symbols: &[u8]) -> Huff {
    let mut h = NO_HUFF;
    h.set = true;
    let mut code: i32 = 0;
    let mut k: usize = 0;
    for l in 1..=16usize {
        h.valptr[l] = k as u16;
        h.mincode[l] = code;
        let c = counts[l - 1] as i32;
        code += c;
        k += c as usize;
        h.maxcode[l] = if c > 0 { code - 1 } else { -1 };
        code <<= 1;
    }
    h.symbols[..symbols.len()].copy_from_slice(symbols);
    h
}

fn decode_huff<R: Read>(bits: &mut Bits<R>, t: &Huff) -> Res<u8> {
    let mut code: i32 = 0;
    for l in 1..=16usize {
        code = (code << 1) | bits.get(1) as i32;
        if t.maxcode[l] >= 0 && code <= t.maxcode[l] && code >= t.mincode[l] {
            let i = (t.valptr[l] as i32 + code - t.mincode[l]) as usize;
            return Ok(t.symbols[i & 0xFF]);
        }
    }
    Err(JpegError::Format("damaged JPEG data"))
}

fn extend(v: i32, t: u32) -> i32 {
    if v < (1 << (t - 1)) {
        v - (1 << t) + 1
    } else {
        v
    }
}

#[derive(Clone, Copy)]
struct Comp {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    td: usize,
    ta: usize,
    pred: i32,
}

const NO_COMP: Comp = Comp { id: 0, h: 1, v: 1, tq: 0, td: 0, ta: 0, pred: 0 };

/// The scaled inverse DCT of one block, into `plane` (`stride` wide) at (`ox`, `oy`).
fn idct_block(coef: &[i32; 64], b: usize, plane: &mut [u8], stride: usize, ox: usize, oy: usize) {
    let m = matrix(b);
    let mut tmp = [0i32; 64];
    for u in 0..b {
        for y in 0..b {
            let mut acc = 0i32;
            for v in 0..b {
                acc += m[y * b + v] * coef[v * 8 + u];
            }
            tmp[y * b + u] = (acc + 2048) >> 12;
        }
    }
    for y in 0..b {
        for x in 0..b {
            let mut acc = 0i32;
            for u in 0..b {
                acc += m[x * b + u] * tmp[y * b + u];
            }
            let v = ((acc + 2048) >> 12) + 128;
            plane[(oy + y) * stride + ox + x] = v.clamp(0, 255) as u8;
        }
    }
}

fn clamp8(v: i32) -> u32 {
    v.clamp(0, 255) as u32
}

/// Takes the JPEG from `input`, scales it to fill a `tw` x `th` area (trimming the edges evenly)
/// and writes the result to `out` one line at a time, top to bottom, as little-endian
/// `Argb1555` pixels.
pub fn decode_cover<R: Read, W: Write>(input: R, tw: usize, th: usize, out: &mut W) -> Res<()> {
    if tw == 0 || th == 0 {
        return Err(JpegError::Format("no target size"));
    }
    let mut src = Src::new(input);
    if src.u16()? != 0xFFD8 {
        return Err(JpegError::Format("not a JPEG file"));
    }
    // On the heap: together they are most of a small stack.
    let mut qt = vec![[0u16; 64]; 4];
    let mut qt_set = [false; 4];
    let mut hdc = vec![NO_HUFF; 4];
    let mut hac = vec![NO_HUFF; 4];
    let mut ri: usize = 0;
    let mut width: usize = 0;
    let mut height: usize = 0;
    let mut comps = [NO_COMP; 3];
    let mut ncomp: usize = 0;

    // The headers, up to the start of the scan.
    loop {
        let mut b = src.byte()?;
        while b != 0xFF {
            b = src.byte()?;
        }
        let mut m = src.byte()?;
        while m == 0xFF {
            m = src.byte()?;
        }
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            continue;
        }
        if m == 0xD9 {
            return Err(JpegError::Format("no image data"));
        }
        let len = src.u16()? as usize;
        if len < 2 {
            return Err(JpegError::Format("damaged JPEG"));
        }
        let mut left = len - 2;
        match m {
            0xDB => {
                while left > 0 {
                    let pq = rd(&mut src, &mut left)?;
                    let t = (pq & 15) as usize;
                    if t > 3 {
                        return Err(JpegError::Format("damaged JPEG"));
                    }
                    for k in 0..64 {
                        qt[t][k] = if pq >> 4 != 0 { rd16(&mut src, &mut left)? } else { rd(&mut src, &mut left)? as u16 };
                    }
                    qt_set[t] = true;
                }
            }
            0xC0 | 0xC1 => {
                if rd(&mut src, &mut left)? != 8 {
                    return Err(JpegError::Format("only 8-bit JPEGs are supported"));
                }
                height = rd16(&mut src, &mut left)? as usize;
                width = rd16(&mut src, &mut left)? as usize;
                let n = rd(&mut src, &mut left)? as usize;
                if (n != 1 && n != 3) || width == 0 || height == 0 {
                    return Err(JpegError::Format("unsupported JPEG (components)"));
                }
                for i in 0..n {
                    let id = rd(&mut src, &mut left)?;
                    let hv = rd(&mut src, &mut left)?;
                    let tq = rd(&mut src, &mut left)? as usize;
                    let h = (hv >> 4) as usize;
                    let v = (hv & 15) as usize;
                    if !(1..=2).contains(&h) || !(1..=2).contains(&v) || tq > 3 {
                        return Err(JpegError::Format("unsupported JPEG (sampling)"));
                    }
                    comps[i] = Comp { id, h, v, tq, td: 0, ta: 0, pred: 0 };
                }
                ncomp = n;
            }
            0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF => {
                return Err(JpegError::Format("progressive JPEG: save it as a baseline JPEG"));
            }
            0xC4 => {
                while left >= 17 {
                    let tc = rd(&mut src, &mut left)?;
                    let mut counts = [0u8; 16];
                    let mut total: usize = 0;
                    for i in 0..16 {
                        counts[i] = rd(&mut src, &mut left)?;
                        total += counts[i] as usize;
                    }
                    if total > 256 {
                        return Err(JpegError::Format("damaged JPEG"));
                    }
                    let mut syms = [0u8; 256];
                    for i in 0..total {
                        syms[i] = rd(&mut src, &mut left)?;
                    }
                    let idx = (tc & 15) as usize;
                    if idx > 3 {
                        return Err(JpegError::Format("damaged JPEG"));
                    }
                    let t = build(&counts, &syms[..total]);
                    if tc >> 4 != 0 {
                        hac[idx] = t;
                    } else {
                        hdc[idx] = t;
                    }
                }
            }
            0xDD => {
                ri = rd16(&mut src, &mut left)? as usize;
            }
            0xDA => {
                let ns = rd(&mut src, &mut left)? as usize;
                if ncomp == 0 || ns != ncomp {
                    return Err(JpegError::Format("unsupported JPEG (scans)"));
                }
                for _ in 0..ns {
                    let cid = rd(&mut src, &mut left)?;
                    let tt = rd(&mut src, &mut left)?;
                    for c in comps.iter_mut().take(ncomp) {
                        if c.id == cid {
                            c.td = (tt >> 4) as usize;
                            c.ta = (tt & 15) as usize;
                        }
                    }
                }
                src.skip(left)?;
                break;
            }
            _ => {}
        }
        src.skip(left)?;
    }

    for c in comps.iter().take(ncomp) {
        if !qt_set[c.tq] {
            return Err(JpegError::Format("damaged JPEG (no quantization table)"));
        }
        if c.td > 3 || c.ta > 3 || !hdc[c.td].set || !hac[c.ta].set {
            return Err(JpegError::Format("damaged JPEG (no Huffman table)"));
        }
    }
    let mut qn = vec![[0i32; 64]; 3];
    for i in 0..ncomp {
        for k in 0..64 {
            qn[i][ZZ[k] as usize] = qt[comps[i].tq][k] as i32;
        }
    }

    let hmax = comps.iter().take(ncomp).map(|c| c.h).max().unwrap_or(1);
    let vmax = comps.iter().take(ncomp).map(|c| c.v).max().unwrap_or(1);
    // The largest reduction that leaves the picture at least as large as the target.
    let mut n_red: usize = 1;
    for cand in [8usize, 4, 2, 1] {
        if (width + cand - 1) / cand >= tw && (height + cand - 1) / cand >= th {
            n_red = cand;
            break;
        }
    }
    let b = 8 / n_red;
    let mcux = (width + hmax * 8 - 1) / (hmax * 8);
    let mcuy = (height + vmax * 8 - 1) / (vmax * 8);
    let sw = (width + n_red - 1) / n_red;
    let sh = (height + n_red - 1) / n_red;
    let mut pw = [0usize; 3];
    let mut bh = [0usize; 3];
    let mut planes: Vec<Vec<u8>> = Vec::with_capacity(ncomp);
    for i in 0..ncomp {
        pw[i] = mcux * comps[i].h * b;
        bh[i] = comps[i].v * b;
    }
    // A very wide or very tall picture is not reduced, and its strips may not fit in the memory.
    let room: usize = (0..ncomp).map(|i| pw[i] * bh[i]).sum();
    if room > STRIP_MAX {
        return Err(JpegError::Format("the picture is too long, crop it"));
    }
    for i in 0..ncomp {
        let mut plane = Vec::new();
        plane.try_reserve_exact(pw[i] * bh[i]).map_err(|_| JpegError::Format("not enough memory"))?;
        plane.resize(pw[i] * bh[i], 0u8);
        planes.push(plane);
    }
    let band_h = vmax * b;
    // How the target maps on the picture: 16.16 fixed point, one step per target pixel.
    let step: u64 = std::cmp::min(sw as u64 * 65536 / tw as u64, sh as u64 * 65536 / th as u64).max(1);
    let sx0: u64 = (sw as u64 * 65536).saturating_sub(tw as u64 * step) / 2;
    let sy0: u64 = (sh as u64 * 65536).saturating_sub(th as u64 * step) / 2;

    let mut bits = Bits { src, acc: 0, n: 0, marker: 0 };
    let mut row = vec![0u8; tw * 2];
    let mut ty: usize = 0;
    let mut count: usize = 0;

    for my in 0..mcuy {
        for mx in 0..mcux {
            if ri != 0 && count != 0 && count % ri == 0 {
                bits.restart()?;
                for c in comps.iter_mut().take(ncomp) {
                    c.pred = 0;
                }
            }
            count += 1;
            for ci in 0..ncomp {
                let c = comps[ci];
                for by in 0..c.v {
                    for bx in 0..c.h {
                        let mut coef = [0i32; 64];
                        let t = decode_huff(&mut bits, &hdc[c.td])? as u32;
                        if t > 16 {
                            return Err(JpegError::Format("damaged JPEG data"));
                        }
                        let diff = if t == 0 {
                            0
                        } else {
                            let raw = bits.get(t) as i32;
                            extend(raw, t)
                        };
                        let pred = comps[ci].pred.saturating_add(diff);
                        comps[ci].pred = pred;
                        coef[0] = (pred as i64 * qn[ci][0] as i64).clamp(-32768, 32767) as i32;
                        let mut k: usize = 1;
                        while k < 64 {
                            let rs = decode_huff(&mut bits, &hac[c.ta])?;
                            let r = (rs >> 4) as usize;
                            let s = (rs & 15) as u32;
                            if s == 0 {
                                if r == 15 {
                                    k += 16;
                                    continue;
                                }
                                break;
                            }
                            k += r;
                            if k > 63 {
                                break;
                            }
                            let pos = ZZ[k] as usize;
                            let raw = bits.get(s) as i32;
                            coef[pos] = (extend(raw, s) * qn[ci][pos]).clamp(-32768, 32767);
                            k += 1;
                        }
                        let ox = (mx * c.h + bx) * b;
                        let oy = by * b;
                        idct_block(&coef, b, &mut planes[ci], pw[ci], ox, oy);
                    }
                }
            }
        }

        // The lines of the target that this band of the picture covers.
        while ty < th {
            let sy_full = ((sy0 + ty as u64 * step + step / 2) >> 16) as usize;
            if sy_full >= (my + 1) * band_h && my + 1 < mcuy {
                break;
            }
            let sy = sy_full.min(sh - 1);
            let ly = sy.saturating_sub(my * band_h).min(band_h - 1);
            let yrow = (ly * comps[0].v / vmax) * pw[0];
            for tx in 0..tw {
                let sx = (((sx0 + tx as u64 * step + step / 2) >> 16) as usize).min(sw - 1);
                let yv = planes[0][yrow + sx * comps[0].h / hmax] as i32;
                let (r, g, bl): (u32, u32, u32) = if ncomp == 1 {
                    let v = yv as u32;
                    (v, v, v)
                } else {
                    let cbi = (ly * comps[1].v / vmax) * pw[1] + sx * comps[1].h / hmax;
                    let cri = (ly * comps[2].v / vmax) * pw[2] + sx * comps[2].h / hmax;
                    let cb = planes[1][cbi] as i32 - 128;
                    let cr = planes[2][cri] as i32 - 128;
                    (
                        clamp8(yv + ((91881 * cr + 32768) >> 16)),
                        clamp8(yv - ((22554 * cb + 46802 * cr + 32768) >> 16)),
                        clamp8(yv + ((116130 * cb + 32768) >> 16)),
                    )
                };
                let px: u16 = 0x8000 | (((r >> 3) as u16) << 10) | (((g >> 3) as u16) << 5) | ((bl >> 3) as u16);
                row[tx * 2] = px as u8;
                row[tx * 2 + 1] = (px >> 8) as u8;
            }
            out.write_all(&row)?;
            ty += 1;
        }
    }
    // A damaged file may leave lines undone: finish the picture with the last one.
    while ty < th {
        out.write_all(&row)?;
        ty += 1;
    }
    Ok(())
}
