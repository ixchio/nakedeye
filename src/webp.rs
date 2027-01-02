// Pictures in the WebP format: VP8 (close enough, for photos) and VP8L (exact), and how clear each
// pixel is. Any byte may be wrong. What the decoders have to do is in RFC 6386 and RFC 9649.
use crate::brotli::{Bits, Code};
use crate::image::{MOST, px};
use crate::raster::Bitmap;
use std::array::from_fn;

/// Red, green, blue and how solid.
type C = [u8; 4];

fn le(d: &[u8], at: usize, n: usize) -> usize {
    (0..n).map(|k| (*d.get(at + k).unwrap_or(&0) as usize) << (8 * k)).sum()
}

pub fn read(d: &[u8]) -> Option<Bitmap> {
    let (mut at, mut canvas, mut from, mut solid) = (12, None, (0, 0), None);
    while let Some(name) = d.get(at..at + 4) {
        let len = le(d, at + 4, 4);
        let body = d.get(at + 8..(at + 8 + len).min(d.len()))?;
        match name {
            b"VP8X" => canvas = Some((le(body, 4, 3) + 1, le(body, 7, 3) + 1)),
            b"ALPH" => solid = Some(body),
            // the first picture of a moving one
            b"ANMF" => {
                from = (le(body, 0, 3) * 2, le(body, 3, 3) * 2);
                at += 24;
                continue;
            }
            b"VP8 " | b"VP8L" => {
                let (w, h, all) = if name == b"VP8L" { exact(body) } else { photo(body, solid) }?;
                let (cw, ch) = canvas.filter(|c| c.0.saturating_mul(c.1) <= MOST).unwrap_or((w, h));
                let mut out = Bitmap { w: cw, h: ch, px: vec![[0; 4]; cw * ch] };
                for (k, c) in all.iter().enumerate() {
                    let (x, y) = (from.0 + k % w, from.1 + k / w);
                    if x < cw && y < ch {
                        out.px[y * cw + x] = px(*c);
                    }
                }
                return Some(out);
            }
            _ => {}
        }
        at += 8 + len + (len & 1);
    }
    None
}

// ---------- exact pictures ----------

/// Where "so many pixels ago" means one close by: rows up, and 8 less columns to the left.
const NEAR: [u8; 120] = [
    0x18, 0x07, 0x17, 0x19, 0x28, 0x06, 0x27, 0x29, 0x16, 0x1a, 0x26, 0x2a, 0x38, 0x05, 0x37, 0x39, 0x15, 0x1b, 0x36, 0x3a, 0x25, 0x2b, 0x48, 0x04, 0x47, 0x49, 0x14, 0x1c, 0x35, 0x3b,
    0x46, 0x4a, 0x24, 0x2c, 0x58, 0x45, 0x4b, 0x34, 0x3c, 0x03, 0x57, 0x59, 0x13, 0x1d, 0x56, 0x5a, 0x23, 0x2d, 0x44, 0x4c, 0x55, 0x5b, 0x33, 0x3d, 0x68, 0x02, 0x67, 0x69, 0x12, 0x1e,
    0x66, 0x6a, 0x22, 0x2e, 0x54, 0x5c, 0x43, 0x4d, 0x65, 0x6b, 0x32, 0x3e, 0x78, 0x01, 0x77, 0x79, 0x53, 0x5d, 0x11, 0x1f, 0x64, 0x6c, 0x42, 0x4e, 0x76, 0x7a, 0x21, 0x2f, 0x75, 0x7b,
    0x31, 0x3f, 0x63, 0x6d, 0x52, 0x5e, 0x00, 0x74, 0x7c, 0x41, 0x4f, 0x10, 0x20, 0x62, 0x6e, 0x30, 0x73, 0x7d, 0x51, 0x5f, 0x40, 0x72, 0x7e, 0x61, 0x6f, 0x50, 0x71, 0x7f, 0x60, 0x70,
];

fn exact(d: &[u8]) -> Option<(usize, usize, Vec<C>)> {
    let mut b = Bits { b: d, at: 0 };
    if b.get(8) != 0x2f {
        return None;
    }
    let (w, h) = (b.get(14) + 1, b.get(14) + 1);
    let clear = b.get(1) == 1;
    b.get(3);
    let mut all = whole(&mut b, w, h)?;
    if !clear {
        all.iter_mut().for_each(|c| c[3] = 255);
    }
    Some((w, h, all))
}

/// A picture and what was done to it to make it smaller, which is undone.
fn whole(b: &mut Bits, w: usize, h: usize) -> Option<Vec<C>> {
    if w * h > MOST {
        return None;
    }
    let (mut steps, mut wide) = (vec![], w);
    while b.get(1) == 1 {
        let kind = b.get(2);
        let (mut k, mut map) = (0, vec![]);
        if kind < 2 {
            k = b.get(3) + 2;
            map = part(b, wide.div_ceil(1 << k), h.div_ceil(1 << k), false)?;
        } else if kind == 3 {
            let n = b.get(8) + 1;
            map = part(b, n, 1, false)?;
            for i in 1..n {
                map[i] = add(map[i], map[i - 1]);
            }
            k = [3, 3, 2, 2].get(n - 1).copied().unwrap_or((n <= 16) as usize);
        }
        if steps.len() > 3 {
            return None;
        }
        steps.push((kind, k, wide, map));
        if kind == 3 {
            wide = wide.div_ceil(1 << k);
        }
    }
    let mut all = part(b, wide, h, true)?;
    for (kind, k, w, map) in steps.iter().rev() {
        let (k, w) = (*k, *w);
        if *kind == 3 {
            // (narrow pictures of few colors have up to 8 pixels in one)
            let (now, bits) = (w.div_ceil(1 << k), 8 >> k);
            all = (0..w * h).map(|i| {
                let (x, y) = (i % w, i / w);
                let n = all[y * now + (x >> k)][1] as usize >> ((x & ((1 << k) - 1)) * bits) & ((1 << bits) - 1);
                map.get(n).copied().unwrap_or([0; 4])
            }).collect();
            continue;
        }
        let tiles = w.div_ceil(1 << k);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if *kind == 2 {
                    let g = all[i][1];
                    all[i] = add(all[i], [g, 0, g, 0]);
                    continue;
                }
                let t = map[(y >> k) * tiles + (x >> k)];
                if *kind == 1 {
                    let part = |t: u8, c: u8| (t as i8 as i32 * c as i8 as i32 >> 5) as u8;
                    let c = &mut all[i];
                    c[0] = c[0].wrapping_add(part(t[2], c[1]));
                    c[2] = c[2].wrapping_add(part(t[1], c[1])).wrapping_add(part(t[0], c[0]));
                    continue;
                }
                let guess = if i == 0 {
                    [0, 0, 0, 255]
                } else if y == 0 {
                    all[i - 1]
                } else if x == 0 {
                    all[i - w]
                } else {
                    guess(t[1] & 15, all[i - 1], all[i - w], all[i - w + 1], all[i - w - 1])
                };
                all[i] = add(all[i], guess);
            }
        }
    }
    Some(all)
}

fn add(a: C, b: C) -> C {
    from_fn(|i| a[i].wrapping_add(b[i]))
}

/// What a pixel may look like, going by those to the left, above, above to the right and to the left.
fn guess(how: u8, l: C, t: C, tr: C, tl: C) -> C {
    let mid = |a: C, b: C| -> C { from_fn(|i| ((a[i] as u32 + b[i] as u32) / 2) as u8) };
    let fit = |f: &dyn Fn(usize) -> i32| -> C { from_fn(|i| f(i).clamp(0, 255) as u8) };
    match how {
        1 => l,
        2 => t,
        3 => tr,
        4 => tl,
        5 => mid(mid(l, tr), t),
        6 => mid(l, tl),
        7 => mid(l, t),
        8 => mid(tl, t),
        9 => mid(t, tr),
        10 => mid(mid(l, tl), mid(t, tr)),
        11 => {
            let far = |a: C| (0..4).map(|i| a[i].abs_diff(tl[i]) as u32).sum::<u32>();
            if far(t) < far(l) { l } else { t }
        }
        12 => fit(&|i| l[i] as i32 + t[i] as i32 - tl[i] as i32),
        13 => {
            let m = mid(l, t);
            fit(&|i| m[i] as i32 + (m[i] as i32 - tl[i] as i32) / 2)
        }
        _ => [0, 0, 0, 255],
    }
}

/// Pixels as they are stored: each one new, or so many from before, or one that was seen lately.
fn part(b: &mut Bits, w: usize, h: usize, main: bool) -> Option<Vec<C>> {
    let lately = if b.get(1) == 1 { b.get(4) } else { 0 };
    let (mut tile, mut map) = (0, vec![]);
    if main && b.get(1) == 1 {
        tile = b.get(3) + 2;
        map = part(b, w.div_ceil(1 << tile), h.div_ceil(1 << tile), false)?;
    }
    let of = |c: &C| c[0] as usize * 256 + c[1] as usize;
    let groups = map.iter().map(of).max().unwrap_or(0) + 1;
    if lately > 11 || groups > 10_000 {
        return None;
    }
    let mut codes = vec![];
    for k in 0..groups * 5 {
        codes.push(code(b, [280 + ((1 << lately) & !1), 256, 256, 256, 40][k % 5])?);
    }
    let mut seen = vec![[0; 4]; 1 << lately];
    let (mut out, mut x, mut y): (Vec<C>, _, _) = (Vec::with_capacity(w * h), 0, 0);
    while out.len() < w * h {
        if b.at > b.b.len() * 8 {
            // cut off: what there is
            out.resize(w * h, [0; 4]);
            break;
        }
        let g = map.get((y >> tile) * w.div_ceil(1 << tile) + (x >> tile)).map_or(0, of) * 5;
        let s = b.read(&codes[g])?;
        let from = out.len();
        if s < 256 {
            let [r, blue, a] = [b.read(&codes[g + 1])?, b.read(&codes[g + 2])?, b.read(&codes[g + 3])?];
            out.push([r as u8, s as u8, blue as u8, a as u8]);
        } else if s < 280 {
            let number = |b: &mut Bits, s: usize| if s < 4 { s + 1 } else { ((2 + (s & 1)) << ((s - 2) / 2)) + b.get((s - 2) / 2) + 1 };
            let n = number(b, s - 256);
            let s = b.read(&codes[g + 4])?;
            let back = match number(b, s) {
                far @ 121.. => far - 120,
                k => ((NEAR[k - 1] >> 4) as usize * w + 8).saturating_sub(NEAR[k - 1] as usize & 15).max(1),
            };
            let start = from.checked_sub(back)?;
            (start..start + n.min(w * h - from)).for_each(|i| out.push(out[i]));
        } else {
            out.push(*seen.get(s - 280)?);
        }
        if lately > 0 {
            for c in &out[from..] {
                seen[(u32::from_be_bytes([c[3], c[0], c[1], c[2]]).wrapping_mul(0x1e35a7bd) >> (32 - lately)) as usize] = *c;
            }
        }
        x += out.len() - from;
        while x >= w {
            (x, y) = (x - w, y + 1);
        }
    }
    Some(out)
}

fn code(b: &mut Bits, n: usize) -> Option<Code> {
    let mut all = vec![0u8; n];
    if b.get(1) == 1 {
        let two = b.get(1) == 1;
        let wide = b.get(1);
        *all.get_mut(b.get(1 + 7 * wide))? = 1;
        if two {
            *all.get_mut(b.get(8))? = 1;
        }
        return Some(Code::new(&all));
    }
    let mut first = [0u8; 19];
    let k = b.get(4) + 4;
    for i in &[17usize, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15][..k] {
        first[*i] = b.get(3) as u8;
    }
    let first = Code::new(&first);
    let mut left = n;
    if b.get(1) == 1 {
        let k = 2 + 2 * b.get(3);
        left = 2 + b.get(k);
    }
    let (mut at, mut last) = (0, 8);
    while at < n && left > 0 {
        left -= 1;
        let (many, l) = match b.read(&first)? {
            16 => (3 + b.get(2), last),
            17 => (3 + b.get(3), 0),
            18 => (11 + b.get(7), 0),
            l => (1, l as u8),
        };
        if l > 0 {
            last = l;
        }
        all.get_mut(at..at + many)?.fill(l);
        at += many;
    }
    Some(Code::new(&all))
}

/// How solid each pixel is.
fn solidity(d: &[u8], w: usize, h: usize) -> Option<Vec<u8>> {
    let how = *d.first()?;
    let mut all: Vec<u8> = match how & 3 {
        0 => d[1..].to_vec(),
        _ => whole(&mut Bits { b: &d[1..], at: 0 }, w, h)?.iter().map(|c| c[1]).collect(),
    };
    all.resize(w * h, 0);
    let how = how >> 2 & 3;
    for i in 1..if how > 0 { w * h } else { 0 } {
        let (x, y) = (i % w, i / w);
        let (l, t) = (all[i - 1], all[i.saturating_sub(w)]);
        let guess = match how {
            _ if y == 0 => l,
            _ if x == 0 => t,
            1 => l,
            2 => t,
            _ => (l as i32 + t as i32 - all[i - w - 1] as i32).clamp(0, 255) as u8,
        };
        all[i] = all[i].wrapping_add(guess);
    }
    Some(all)
}

// ---------- photos ----------

/// The chances that the format starts from: of the ways to guess 4x4 pixels (10x10x9), that a chance of
/// a number is a new one (4x8x3x11), those chances (4x8x3x11), and how coarse the numbers are (128, 128x2).
const TABLES: &[u8; 3396] = include_bytes!("webp.bin");

/// Yes or no, each as likely as said, packed together.
struct Coin<'a> {
    d: &'a [u8],
    hold: u64,
    n: u32, // how many bits it holds
    range: u32,
}

impl Coin<'_> {
    fn new(d: &[u8]) -> Coin<'_> {
        Coin { d, hold: 0, n: 0, range: 255 }
    }

    fn bit(&mut self, p: u8) -> bool {
        if self.n < 8 {
            while self.n < 56 {
                let (first, rest) = self.d.split_first().unwrap_or((&0, &[]));
                self.hold |= (*first as u64) << (56 - self.n);
                self.d = rest;
                self.n += 8;
            }
        }
        let split = 1 + ((self.range - 1) * p as u32 >> 8);
        let cut = (split as u64) << 56;
        let yes = self.hold >= cut;
        if yes {
            self.hold -= cut;
            self.range -= split;
        } else {
            self.range = split;
        }
        let k = self.range.leading_zeros() - 24;
        self.range <<= k;
        self.hold <<= k;
        self.n -= k;
        yes
    }

    fn get(&mut self, n: usize) -> i32 {
        (0..n).fold(0, |v, _| v * 2 + self.bit(128) as i32)
    }

    /// A number that may be left out, and may be below zero.
    fn maybe(&mut self, n: usize) -> i32 {
        if !self.bit(128) {
            return 0;
        }
        let v = self.get(n);
        if self.bit(128) { -v } else { v }
    }

    /// The numbers of a block from number `k` on, times `q`. Returns where they ended.
    fn block(&mut self, odds: &[u8], around: usize, q: [i32; 2], from: usize, out: &mut [i32; 16]) -> usize {
        let (mut k, mut around, mut more) = (from, around, false);
        while k < 16 {
            let p = &odds[([0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7][k] * 3 + around) * 11..][..11];
            // (after a zero there is always another number)
            if !more && !self.bit(p[0]) {
                return k;
            }
            more = !self.bit(p[1]);
            around = 0;
            if !more {
                around = 2;
                let v = if !self.bit(p[2]) {
                    around = 1;
                    1
                } else if !self.bit(p[3]) {
                    if self.bit(p[4]) { 3 + self.bit(p[5]) as i32 } else { 2 }
                } else if !self.bit(p[6]) {
                    if self.bit(p[7]) { 7 + 2 * self.bit(165) as i32 + self.bit(145) as i32 } else { 5 + self.bit(159) as i32 }
                } else {
                    let c = self.bit(p[8]) as usize;
                    let c = c * 2 + self.bit(p[9 + c]) as usize;
                    let odds: &[u8] = [&[173, 148, 140][..], &[176, 155, 140, 135], &[180, 157, 141, 134, 130], &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129]][c];
                    odds.iter().fold(0, |v, p| v * 2 + self.bit(*p) as i32) + 3 + (8 << c)
                };
                let v = if self.bit(128) { -v } else { v };
                out[[0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15][k]] = (v * q[(k > 0) as usize]) as i16 as i32;
            }
            k += 1;
        }
        16
    }
}

/// Brightness or one of the two colors, with a row above it, a column to the left and four to the right.
struct Plane {
    wide: usize,
    px: Vec<u8>,
}

impl Plane {
    fn new(w: usize, h: usize) -> Plane {
        let wide = w + 5;
        let mut px = vec![129; wide * (h + 1)];
        px[..wide].fill(127);
        Plane { wide, px }
    }

    fn at(&self, x: usize, y: usize) -> usize {
        (y + 1) * self.wide + x + 1
    }

    /// Guesses `n` by `n` pixels from those around them.
    fn square(&mut self, x: usize, y: usize, n: usize, how: u8) {
        let (o, w) = (self.at(x, y), self.wide);
        let mut sum = 0;
        for k in 0..n {
            sum += if y > 0 { self.px[o - w + k] as usize } else { 0 } + if x > 0 { self.px[o - 1 + k * w] as usize } else { 0 };
        }
        let of = n * ((x > 0) as usize + (y > 0) as usize);
        let flat = if of == 0 { 128 } else { (sum + of / 2) / of };
        for i in 0..n * n {
            let (x, y) = (i % n, o + i / n * w);
            let (l, t) = (self.px[y - 1], self.px[o - w + x]);
            self.px[y + x] = match how {
                0 => flat as u8,
                1 => (l as i32 + t as i32 - self.px[o - w - 1] as i32).clamp(0, 255) as u8,
                2 => t,
                _ => l,
            };
        }
    }

    /// Guesses 4 by 4 pixels, mostly by going on with the edges in some direction.
    fn small(&mut self, x: usize, y: usize, how: u8, right: [u8; 4]) {
        if how == 1 {
            return self.square(x, y, 4, 1);
        }
        let (o, w) = (self.at(x, y), self.wide);
        // the edge, from the lowest pixel at the left to the last one above, with both ends twice
        let mut e = [0u32; 15];
        for k in 0..4 {
            e[4 - k] = self.px[o - 1 + k * w] as u32;
            e[6 + k] = self.px[o - w + k] as u32;
            e[10 + k] = right[k] as u32;
        }
        e[5] = self.px[o - w - 1] as u32;
        (e[0], e[14]) = (e[1], e[13]);
        // where on it each pixel comes from: 16 and more mean between two, the rest mean around one
        const WAYS: [[u8; 16]; 8] = [
            [6, 7, 8, 9, 6, 7, 8, 9, 6, 7, 8, 9, 6, 7, 8, 9],
            [4, 4, 4, 4, 3, 3, 3, 3, 2, 2, 2, 2, 1, 1, 1, 1],
            [7, 8, 9, 10, 8, 9, 10, 11, 9, 10, 11, 12, 10, 11, 12, 13],
            [5, 6, 7, 8, 4, 5, 6, 7, 3, 4, 5, 6, 2, 3, 4, 5],
            [21, 22, 23, 24, 5, 6, 7, 8, 4, 21, 22, 23, 3, 5, 6, 7],
            [22, 23, 24, 25, 7, 8, 9, 10, 23, 24, 25, 11, 8, 9, 10, 12],
            [20, 5, 6, 7, 19, 4, 20, 5, 18, 3, 19, 4, 17, 2, 18, 3],
            [19, 3, 18, 2, 18, 2, 17, 1, 17, 1, 16, 16, 16, 16, 16, 16],
        ];
        let flat = (e[1..5].iter().sum::<u32>() + e[6..10].iter().sum::<u32>() + 4) >> 3;
        for i in 0..16 {
            let v = match WAYS.get((how as usize).wrapping_sub(2)).map(|w| w[i] as usize) {
                None => flat,
                Some(k @ 16..) => (e[k - 16] + e[k - 15] + 1) >> 1,
                Some(k) => (e[k - 1] + 2 * e[k] + e[k + 1] + 2) >> 2,
            };
            self.px[o + i / 4 * w + i % 4] = v as u8;
        }
    }

    /// Adds what the guess missed, which is stored as waves.
    fn add(&mut self, x: usize, y: usize, c: &[i32]) {
        if c.iter().all(|c| *c == 0) {
            return;
        }
        let turn = |a: i32, b: i32, c: i32, d: i32| {
            let (big, small) = (|v: i32| (v * 20091 >> 16) + v, |v: i32| v * 35468 >> 16);
            let (e, f) = (small(b) - big(d), big(b) + small(d));
            [a + c + f, a - c + e, a - c - e, a + c - f].map(|v| v as i16 as i32)
        };
        let t: [_; 4] = from_fn(|k| turn(c[k], c[4 + k], c[8 + k], c[12 + k]));
        let o = self.at(x, y);
        for k in 0..4 {
            for (j, v) in turn(t[0][k] + 4, t[1][k], t[2][k], t[3][k]).iter().enumerate() {
                let p = &mut self.px[o + k * self.wide + j];
                *p = (*p as i32 + (v >> 3)).clamp(0, 255) as u8;
            }
        }
    }

    /// Softens an edge of `n` pixels: the outer edge of a square or one within.
    fn soften(&mut self, x: usize, y: usize, n: usize, down: bool, f: &Soft, simple: bool, outer: bool) {
        let (o, w) = (self.at(x, y), self.wide);
        let (step, along) = if down { (w, 1) } else { (1, w) };
        let limit = (f.limit + if outer { 4 } else { 0 }) * 2 + 1;
        for i in (0..n).map(|k| o + k * along - 4 * step) {
            // four pixels on each side
            let p: [i32; 8] = from_fn(|k| self.px[i + k * step] as i32);
            let far = |a: usize, b: usize| (p[a] - p[b]).abs();
            let fit = |v: i32| v.clamp(-128, 127);
            if 4 * far(3, 4) + far(2, 5) > limit || !simple && (0..7).any(|k| k != 3 && far(k, k + 1) > f.inner) {
                continue;
            }
            let sharp = simple || far(2, 3) > f.sharp || far(4, 5) > f.sharp;
            let mut put = |k: usize, by: i32| {
                self.px[i + (3 - k) * step] = (p[3 - k] + by).clamp(0, 255) as u8;
                self.px[i + (4 + k) * step] = (p[4 + k] - by).clamp(0, 255) as u8;
            };
            let gap = 3 * (p[4] - p[3]);
            if outer && !sharp {
                let a = fit(gap + fit(p[2] - p[5]));
                (0..3).for_each(|k| put(k, ((27 - 9 * k as i32) * a + 63) >> 7));
                continue;
            }
            let a = gap + if sharp { fit(p[2] - p[5]) } else { 0 };
            let (a1, a2) = (((a + 4) >> 3).clamp(-16, 15), ((a + 3) >> 3).clamp(-16, 15));
            if !sharp {
                put(1, (a1 + 1) >> 1);
            }
            self.px[i + 3 * step] = (p[3] + a2).clamp(0, 255) as u8;
            self.px[i + 4 * step] = (p[4] - a1).clamp(0, 255) as u8;
        }
    }
}

/// How much the edges of a square are softened; `within`: also those of the blocks in it.
struct Soft {
    limit: i32,
    inner: i32,
    sharp: i32,
    within: bool,
}

fn photo(d: &[u8], solid: Option<&[u8]>) -> Option<(usize, usize, Vec<C>)> {
    let first = le(d, 0, 3);
    let (w, h) = (le(d, 6, 2) & 0x3fff, le(d, 8, 2) & 0x3fff);
    if first & 1 == 1 || d.get(3..6)? != [0x9d, 1, 0x2a] || w * h == 0 || w * h > MOST {
        return None;
    }
    let (head, rest) = d.get(10..)?.split_at_checked(first >> 5)?;
    let b = &mut Coin::new(head);
    b.get(2);
    // up to four kinds of squares, each with its own coarseness and softness
    let (mut kinds, mut own, mut told, mut tree) = ([[0; 2]; 4], false, false, [255u8; 3]);
    if b.bit(128) {
        (told, own) = (b.bit(128), true);
        if b.bit(128) {
            own = b.bit(128);
            for k in 0..2 {
                kinds.iter_mut().for_each(|s| s[k] = b.maybe(7 - k));
            }
        }
        if told {
            tree = tree.map(|p| if b.bit(128) { b.get(8) as u8 } else { p });
        }
    }
    let simple = b.bit(128);
    let (level, keen) = (b.get(6), b.get(3));
    let mut shift = [0; 8];
    if b.bit(128) && b.bit(128) {
        shift = shift.map(|_| b.maybe(6));
    }
    let parts = 1 << b.get(2);
    let coarse = b.get(7);
    let off = [0; 5].map(|_| b.maybe(4));
    b.get(1);
    let mut odds: Vec<u8> = TABLES[1956..3012].to_vec();
    for (p, new) in odds.iter_mut().zip(&TABLES[900..]) {
        if b.bit(*new) {
            *p = b.get(8) as u8;
        }
    }
    let skips = if b.bit(128) { Some(b.get(8) as u8) } else { None };
    // what the numbers of each kind are times: those of brightness, their averages, and the colors
    let times = kinds.map(|s| {
        let q = s[0] + if own { 0 } else { coarse };
        let dc = |by: i32, most: i32| TABLES[3012 + (q + by).clamp(0, most) as usize] as i32;
        let ac = |by: i32| le(TABLES, 3140 + 2 * (q + by).clamp(0, 127) as usize, 2) as i32;
        [[dc(off[0], 127), ac(0)], [dc(off[1], 127) * 2, ((ac(off[2]) * 101581) >> 16).max(8)], [dc(off[3], 117), ac(off[4])]]
    });
    let mut at = 3 * (parts - 1);
    let mut rows: Vec<Coin> = vec![];
    for k in 0..parts {
        let from = at.min(rest.len());
        at = if k + 1 < parts { (from + le(rest, 3 * k, 3)).min(rest.len()) } else { rest.len() };
        rows.push(Coin::new(&rest[from..at]));
    }

    let (mw, mh) = (w.div_ceil(16), h.div_ceil(16));
    let mut planes = [Plane::new(mw * 16, mh * 16), Plane::new(mw * 8, mh * 8), Plane::new(mw * 8, mh * 8)];
    let mut softs = vec![];
    // how the squares above and to the left were guessed, and which of their blocks had numbers
    let (mut ways_up, mut any_up) = (vec![[0u8; 4]; mw], vec![[0u8; 9]; mw]);
    let (mut ways_left, mut any_left) = ([0u8; 4], [0u8; 9]);
    for i in 0..mw * mh {
        let (mx, my) = (i % mw, i / mw);
        if mx == 0 {
            (ways_left, any_left) = ([0; 4], [0; 9]);
        }
        let kind = if !told { 0 } else if b.bit(tree[0]) { 2 + b.bit(tree[2]) as usize } else { b.bit(tree[1]) as usize };
        let skip = skips.is_some_and(|p| b.bit(p));
        let small = !b.bit(145);
        let (up, left) = (&mut ways_up[mx], &mut ways_left);
        let mut ways = [0u8; 16];
        if small {
            for (i, way) in ways.iter_mut().enumerate() {
                let p = &TABLES[(up[i % 4] as usize * 10 + left[i / 4] as usize) * 9..][..9];
                let mut k = 0;
                while k >= 0 {
                    k = [-1i8, 2, -2, 4, -3, 6, 8, 12, -4, 10, -6, -7, -5, 14, -8, 16, -9, -10][k as usize + b.bit(p[k as usize / 2]) as usize];
                }
                *way = (-1 - k) as u8;
                (up[i % 4], left[i / 4]) = (*way, *way);
            }
        } else {
            ways[0] = if b.bit(156) { 3 - 2 * b.bit(128) as u8 } else { 2 * b.bit(163) as u8 };
            (*up, *left) = ([ways[0]; 4], [ways[0]; 4]);
        }
        let color = if !b.bit(142) { 0 } else if !b.bit(114) { 2 } else { 3 - 2 * b.bit(183) as u8 };

        // 16 blocks of brightness, 4 of each color
        let mut c = [[0i32; 16]; 24];
        let (up, left, mut any) = (&mut any_up[mx], &mut any_left, false);
        if skip {
            up[..8].fill(0);
            left[..8].fill(0);
            if !small {
                (up[8], left[8]) = (0, 0);
            }
        } else {
            let (row, times) = (&mut rows[my % parts], &times[kind]);
            if !small {
                let mut all = [0; 16];
                let n = row.block(&odds[264..], (up[8] + left[8]) as usize, times[1], 0, &mut all);
                (up[8], left[8]) = ((n > 0) as u8, (n > 0) as u8);
                let turn = |a: i32, b: i32, c: i32, d: i32| [a + d + b + c, a - d + b - c, a + d - b - c, a - d - b + c];
                let t: [_; 4] = from_fn(|k| turn(all[k], all[4 + k], all[8 + k], all[12 + k]));
                for y in 0..4 {
                    for (x, v) in turn(t[0][y] + 3, t[1][y], t[2][y], t[3][y]).iter().enumerate() {
                        c[y * 4 + x][0] = (v >> 3) as i16 as i32;
                    }
                }
            }
            for (i, c) in c.iter_mut().enumerate() {
                let (x, y, from, times, first) = if i > 15 {
                    (i / 4 * 2 - 4 + i % 2, i / 4 * 2 - 4 + i / 2 % 2, 528, times[2], 0)
                } else {
                    (i % 4, i / 4, if small { 792 } else { 0 }, times[0], !small as usize)
                };
                let n = row.block(&odds[from..], (up[x] + left[y]) as usize, times, first, c);
                (up[x], left[y]) = ((n > first) as u8, (n > first) as u8);
                any |= n > 1 || c[0] != 0;
            }
        }

        let (x, y, p) = (mx * 16, my * 16, &mut planes[0]);
        // all blocks at the right side share what is above the square to the right
        let o = p.at(x + 16, y) - p.wide;
        let right: [u8; 4] = from_fn(|k| p.px[if my > 0 && mx + 1 == mw { o - 1 } else { o + k }]);
        if !small {
            p.square(x, y, 16, ways[0]);
        }
        for (i, c) in c[..16].iter().enumerate() {
            let (x, y) = (x + i % 4 * 4, y + i / 4 * 4);
            if small {
                let o = p.at(x + 4, y) - p.wide;
                p.small(x, y, ways[i], if i % 4 == 3 { right } else { from_fn(|k| p.px[o + k]) });
            }
            p.add(x, y, c);
        }
        for (k, p) in planes[1..].iter_mut().enumerate() {
            p.square(mx * 8, my * 8, 8, color);
            for i in 0..4 {
                p.add(mx * 8 + i % 2 * 4, my * 8 + i / 2 * 4, &c[16 + k * 4 + i]);
            }
        }
        let much = (kinds[kind][1] + if own { 0 } else { level } + shift[0] + if small { shift[4] } else { 0 }).clamp(0, 63);
        let inner = if keen > 0 { (much >> (1 + (keen > 4) as i32)).min(9 - keen) } else { much }.max(1);
        softs.push(Soft { limit: if much * level > 0 { 2 * much + inner } else { 0 }, inner, sharp: (much >= 15) as i32 + (much >= 40) as i32, within: small || any });
    }

    // the edges come last, as squares are guessed from sharp ones
    for (i, f) in softs.iter().enumerate().filter(|(_, f)| f.limit > 0) {
        for (k, p) in planes.iter_mut().enumerate().take(if simple { 1 } else { 3 }) {
            let n = if k == 0 { 16 } else { 8 };
            let (x, y) = (i % mw * n, i / mw * n);
            for down in [false, true] {
                for at in (0..n).step_by(4) {
                    if if at > 0 { f.within } else if down { y > 0 } else { x > 0 } {
                        let (x, y) = if down { (x, y + at) } else { (x + at, y) };
                        p.soften(x, y, n, down, f, simple, at == 0);
                    }
                }
            }
        }
    }

    let solid = match solid {
        Some(s) => solidity(s, w, h)?,
        None => vec![],
    };
    // each color has a fourth of the pixels: the nearest counts most, and the next ones a little
    let near = |x: usize, n: usize| (x / 2, if x % 2 == 1 { (x / 2 + 1).min(n.div_ceil(2) - 1) } else { (x / 2).saturating_sub(1) });
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let (y1, y2) = near(y, h);
        for x in 0..w {
            let (x1, x2) = near(x, w);
            let mix = |p: &Plane| {
                let at = |x, y| p.px[p.at(x, y)] as i32;
                (9 * at(x1, y1) + 3 * (at(x2, y1) + at(x1, y2)) + at(x2, y2) + 8) >> 4
            };
            let (l, u, v) = ((planes[0].px[planes[0].at(x, y)] as i32 * 19077) >> 8, mix(&planes[1]), mix(&planes[2]));
            let fit = |v: i32| (v >> 6).clamp(0, 255) as u8;
            let (r, g, b) = (l + (v * 26149 >> 8) - 14234, l - (u * 6419 >> 8) - (v * 13320 >> 8) + 8708, l + (u * 33050 >> 8) - 17685);
            out.push([fit(r), fit(g), fit(b), solid.get(y * w + x).copied().unwrap_or(255)]);
        }
    }
    Some((w, h, out))
}

#[cfg(test)]
mod tests {
    /// A photo with see-through parts and a small exact picture, as the format's own library reads them.
    #[test]
    fn reads_both_kinds() {
        let sum = |d: &[u8]| super::read(d).map(|b| (b.w, b.h, b.px.iter().flatten().fold(0u32, |s, c| s.wrapping_mul(31) + *c as u32)));
        assert_eq!(sum(include_bytes!("../tests/photo.webp")), Some((31, 33, 3964172886)));
        assert_eq!(sum(include_bytes!("../tests/exact.webp")), Some((31, 33, 3680117010)));
        assert_eq!(sum(b"RIFF\x04\0\0\0WEBP"), None);
    }
}
