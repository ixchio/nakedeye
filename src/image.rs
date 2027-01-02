// Pictures: how big they are, and what is in them. Any byte in them may be wrong.
use crate::css;
use crate::raster::{Bitmap, Px, dim};
use std::{borrow::Cow, cell::{Cell, RefCell}, collections::HashMap, rc::Rc};

/// The pictures of a page, by address.
#[derive(Default)]
pub struct Album {
    files: HashMap<String, Vec<u8>>,
    shown: RefCell<HashMap<(Rc<str>, usize, usize), Option<Rc<Bitmap>>>>,
    held: Cell<usize>,
}

/// The most pixels a picture may have.
pub const MOST: usize = 50_000_000;

impl Album {
    pub fn add(&mut self, url: &str, data: Vec<u8>) {
        self.files.insert(url.into(), data);
    }

    pub fn data(&self, url: &str) -> Option<Cow<'_, [u8]>> {
        inline(url).map(Cow::from).or_else(|| self.files.get(url).map(|d| Cow::from(&d[..])))
    }

    pub fn size(&self, url: &str) -> [Option<f32>; 3] {
        self.data(url).map_or([None; 3], |d| size(&d))
    }

    /// The picture at the size it is shown in.
    pub fn at(&self, url: &Rc<str>, w: usize, h: usize) -> Option<Rc<Bitmap>> {
        self.made(url, w, h, self.data(url))
    }

    /// The same for a picture that isn't a file of the page.
    pub fn made(&self, url: &Rc<str>, w: usize, h: usize, data: Option<Cow<'_, [u8]>>) -> Option<Rc<Bitmap>> {
        let key = (url.clone(), w, h);
        if let Some(b) = self.shown.borrow().get(&key) {
            return b.clone();
        }
        let got = data.and_then(|d| if w * h > MOST { None } else { read(&d, w, h) }).map(Rc::new);
        self.held.set(self.held.get() + w * h);
        let mut all = self.shown.borrow_mut();
        if self.held.get() > MOST {
            all.clear();
            self.held.set(w * h);
        }
        all.insert(key, got.clone());
        got
    }
}

/// What is in a `data:` address.
pub fn inline(url: &str) -> Option<Vec<u8>> {
    let (kind, body) = url.strip_prefix("data:")?.split_once(',')?;
    let plain = unescape(body);
    Some(if kind.ends_with("base64") { base64(&plain) } else { plain })
}

fn unescape(s: &str) -> Vec<u8> {
    let (b, mut i, mut out) = (s.as_bytes(), 0, vec![]);
    while i < b.len() {
        let hex = |k: usize| b.get(i + k).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(1), hex(2)) {
            (b'%', Some(a), Some(c)) => {
                out.push((a * 16 + c) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

pub fn base64(d: &[u8]) -> Vec<u8> {
    let (mut hold, mut n, mut out) = (0u32, 0, Vec::with_capacity(d.len() * 3 / 4));
    for c in d {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        hold = hold << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((hold >> n) as u8);
        }
    }
    out
}

fn read(d: &[u8], w: usize, h: usize) -> Option<Bitmap> {
    let b = if d.starts_with(b"\x89PNG") {
        png(d)?
    } else if d.starts_with(b"\xff\xd8") {
        jpeg(d)?
    } else if d.starts_with(b"GIF8") {
        gif(d)?
    } else if d.starts_with(b"RIFF") {
        crate::webp::read(d)?
    } else {
        return Some(crate::svg::picture(d, w, h)).filter(|b| b.w > 0);
    };
    Some(b.scaled(w, h))
}

/// A color whose strength is told apart from it.
pub fn px(c: [u8; 4]) -> Px {
    let [r, g, b, _] = dim([c[0], c[1], c[2], 255], c[3]);
    [r, g, b, c[3]]
}

fn png(d: &[u8]) -> Option<Bitmap> {
    let (w, h) = (be(d, 16, 4), be(d, 20, 4));
    let (depth, kind, laced) = (*d.get(24)? as usize, *d.get(25)?, *d.get(28)? == 1);
    let parts = match kind {
        0 | 3 => 1,
        4 => 2,
        2 => 3,
        6 => 4,
        _ => return None,
    };
    if w == 0 || h == 0 || w.saturating_mul(h) > MOST || !matches!(depth, 1 | 2 | 4 | 8 | 16) {
        return None;
    }
    let (mut at, mut data, mut colors, mut clear) = (8, vec![], &[][..], &[][..]);
    while let Some(name) = d.get(at + 4..at + 8) {
        let end = at + 8 + be(d, at, 4);
        let body = d.get(at + 8..end.min(d.len())).unwrap_or(&[]);
        match name {
            b"IDAT" => data.extend_from_slice(body),
            b"PLTE" => colors = body,
            b"tRNS" => clear = body,
            b"IEND" => break,
            _ => {}
        }
        at = end + 4;
    }
    let bits = depth * parts;
    let limit = (w * bits / 8 + 8) * h + 1000;
    let mut raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data, limit).unwrap_or_else(|e| e.output);
    let mut out = Bitmap { w, h, px: vec![[0; 4]; w * h] };
    let passes: &[[usize; 4]] = if laced { &[[0, 0, 8, 8], [4, 0, 8, 8], [0, 4, 4, 8], [2, 0, 4, 4], [0, 2, 2, 4], [1, 0, 2, 2], [0, 1, 1, 2]] } else { &[[0, 0, 1, 1]] };
    let far = bits.div_ceil(8);
    let mut from = 0;
    for &[x0, y0, dx, dy] in passes {
        let (pw, ph) = (w.saturating_sub(x0).div_ceil(dx), h.saturating_sub(y0).div_ceil(dy));
        let long = (pw * bits).div_ceil(8);
        if pw == 0 {
            continue;
        }
        for y in 0..ph {
            let start = from + 1;
            if start + long > raw.len() {
                return Some(out);
            }
            let (before, now) = raw.split_at_mut(start);
            let (how, row) = (before[start - 1], &mut now[..long]);
            let above = if y == 0 { &[][..] } else { &before[start - 1 - long..start - 1] };
            for k in 0..long {
                let a = if k >= far { row[k - far] as i32 } else { 0 };
                let b = above.get(k).map_or(0, |x| *x as i32);
                let c = if k >= far { above.get(k - far).map_or(0, |x| *x as i32) } else { 0 };
                let guess = match how {
                    1 => a,
                    2 => b,
                    3 => (a + b) / 2,
                    4 => {
                        let (p, q, r) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
                        if p <= q && p <= r { a } else if q <= r { b } else { c }
                    }
                    _ => 0,
                };
                row[k] = row[k].wrapping_add(guess as u8);
            }
            from = start + long;
            let one = |k: usize| match depth {
                16 => be(row, k * 2, 2),
                8 => row[k] as usize,
                _ => row[k * depth / 8] as usize >> (8 - depth - k * depth % 8) & ((1 << depth) - 1),
            };
            let full = |v: usize| match depth {
                16 => (v >> 8) as u8,
                8 => v as u8,
                _ => (v * 255 / ((1 << depth) - 1)) as u8,
            };
            for x in 0..pw {
                let v = |k: usize| one(x * parts + k);
                let c = match kind {
                    3 => {
                        let i = v(0);
                        let c = colors.get(i * 3..i * 3 + 3).unwrap_or(&[0, 0, 0]);
                        [c[0], c[1], c[2], clear.get(i).copied().unwrap_or(255)]
                    }
                    0 | 4 => {
                        let g = full(v(0));
                        [g, g, g, if kind == 4 { full(v(1)) } else if clear.len() >= 2 && be(clear, 0, 2) == v(0) { 0 } else { 255 }]
                    }
                    _ => {
                        let gone = kind == 2 && clear.len() >= 6 && (0..3).all(|k| be(clear, 2 * k, 2) == v(k));
                        [full(v(0)), full(v(1)), full(v(2)), if kind == 6 { full(v(3)) } else if gone { 0 } else { 255 }]
                    }
                };
                out.px[(y0 + y * dy) * w + x0 + x * dx] = px(c);
            }
        }
    }
    Some(out)
}

fn gif(d: &[u8]) -> Option<Bitmap> {
    let (w, h) = (le(d, 6, 2), le(d, 8, 2));
    if w * h == 0 || w * h > MOST {
        return None;
    }
    let mut out = Bitmap { w, h, px: vec![[0; 4]; w * h] };
    let table = |flags: u8| if flags & 128 != 0 { 3 << ((flags & 7) + 1) } else { 0 };
    let mut at = 13;
    let mut colors = d.get(at..at + table(*d.get(10)?))?;
    at += colors.len();
    let mut clear = None;
    loop {
        match *d.get(at)? {
            0x21 => {
                if d.get(at + 1) == Some(&0xf9) && d.get(at + 3)? & 1 == 1 {
                    clear = Some(*d.get(at + 6)? as usize);
                }
                at += 2;
                while *d.get(at)? != 0 {
                    at += d[at] as usize + 1;
                }
                at += 1;
            }
            0x2c => break,
            _ => return Some(out),
        }
    }
    let (left, top, iw, ih, flags) = (le(d, at + 1, 2), le(d, at + 3, 2), le(d, at + 5, 2), le(d, at + 7, 2), *d.get(at + 9)?);
    at += 10;
    if flags & 128 != 0 {
        colors = d.get(at..at + table(flags))?;
        at += colors.len();
    }
    if iw * ih > MOST {
        return Some(out);
    }
    let first = (*d.get(at)? as usize).clamp(2, 11);
    at += 1;
    let mut data = vec![];
    while let Some(n) = d.get(at).map(|n| *n as usize).filter(|n| *n > 0) {
        data.extend_from_slice(d.get(at + 1..(at + 1 + n).min(d.len()))?);
        at += n + 1;
    }
    // each code stands for an earlier one and one more color
    let (stop, mut size, mut hold, mut n, mut last) = (1usize << first, first + 1, 0usize, 0, None::<usize>);
    let mut words: Vec<(u16, u8, u8)> = (0..stop + 2).map(|k| (0, k as u8, k as u8)).collect();
    let (mut seen, mut run) = (vec![], vec![]);
    'all: for b in data {
        hold |= (b as usize) << n;
        n += 8;
        while n >= size {
            let code = hold & ((1 << size) - 1);
            hold >>= size;
            n -= size;
            if code == stop {
                words.truncate(stop + 2);
                (size, last) = (first + 1, None);
                continue;
            }
            if code == stop + 1 || code > words.len() || seen.len() >= iw * ih {
                break 'all;
            }
            if let Some(l) = last {
                if words.len() < 4096 {
                    let start = if code < words.len() { words[code].1 } else { words[l].1 };
                    words.push((l as u16, words[l].1, start));
                }
            }
            let code = code.min(words.len() - 1);
            let mut k = code;
            while k > stop + 1 {
                run.push(words[k].2);
                k = words[k].0 as usize;
            }
            seen.push(k as u8);
            seen.extend(run.drain(..).rev());
            last = Some(code);
            if words.len() == 1 << size && size < 12 {
                size += 1;
            }
        }
    }
    let rows: Vec<usize> = if flags & 64 != 0 { [(0, 8), (4, 8), (2, 4), (1, 2)].iter().flat_map(|&(a, s)| (a..ih).step_by(s)).collect() } else { (0..ih).collect() };
    for (row, y) in seen.chunks(iw.max(1)).zip(rows) {
        for (x, c) in row.iter().enumerate() {
            let i = *c as usize;
            if let (true, true, Some(p)) = (left + x < w, Some(i) != clear, out.px.get_mut((top + y) * w + left + x)) {
                let c = colors.get(i * 3..i * 3 + 3).unwrap_or(&[0, 0, 0]);
                *p = [c[0], c[1], c[2], 255];
            }
        }
    }
    Some(out)
}

// ---------- photos ----------

struct Bits<'a> {
    d: &'a [u8],
    at: usize,
    hold: u64,
    n: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.n <= 48 {
            let mut b = self.d.get(self.at).copied().unwrap_or(0);
            if b == 255 {
                if self.d.get(self.at + 1) == Some(&0) {
                    self.at += 2;
                } else {
                    b = 0; // (the next part starts here)
                }
            } else {
                self.at += 1;
            }
            self.hold = self.hold << 8 | b as u64;
            self.n += 8;
        }
    }

    fn get(&mut self, k: u32) -> i32 {
        if self.n < k {
            self.fill();
        }
        self.n -= k;
        (self.hold >> self.n) as i32 & ((1 << k) - 1)
    }

    /// A number of so many bits, where the lower half of them stands for negative ones.
    fn signed(&mut self, k: u32) -> i32 {
        if k == 0 {
            return 0;
        }
        let v = self.get(k);
        if v < 1 << (k - 1) { v - (1 << k) + 1 } else { v }
    }

    fn code(&mut self, t: &Codes) -> u8 {
        self.fill();
        let e = t.short[(self.hold >> (self.n - 9)) as usize & 511];
        if e.0 > 0 {
            self.n -= e.0 as u32;
            return e.1;
        }
        let v = (self.hold >> (self.n - 16)) as u32 & 0xffff;
        for (len, code, sym) in &t.long {
            if v >> (16 - len) == *code {
                self.n -= len;
                return *sym;
            }
        }
        self.n -= 16;
        0
    }
}

#[derive(Clone)]
struct Codes {
    short: Vec<(u8, u8)>,
    long: Vec<(u32, u32, u8)>,
}

struct Part {
    id: u8,
    h: usize,
    v: usize,
    q: usize,
    tables: (usize, usize),
    before: i32,
    wide: usize, // in blocks
    blocks: Vec<[i16; 64]>,
}

const ZIG: [u8; 64] = [0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63];

fn jpeg(d: &[u8]) -> Option<Bitmap> {
    let mut at = 2;
    let mut q = [[1u16; 64]; 4];
    let none = Codes { short: vec![(0, 0); 512], long: vec![] };
    let mut codes = vec![none; 8];
    let (mut w, mut h, mut parts, mut slow, mut every, mut plain) = (0, 0, Vec::<Part>::new(), false, 0, false);
    let (mut mh, mut mv) = (1, 1);
    let mut rounds = 0;
    while at + 4 <= d.len() && rounds < 100 {
        if d[at] != 255 || matches!(d[at + 1], 0 | 1 | 0xd0..=0xd8 | 255) {
            at += 1;
            continue;
        }
        let kind = d[at + 1];
        let end = (at + 2 + be(d, at + 2, 2)).min(d.len());
        let s = d.get(at + 4..end).unwrap_or(&[]);
        at = end.max(at + 4);
        match kind {
            0xd9 => break,
            0xdd => every = be(s, 0, 2),
            0xee => plain = s.starts_with(b"Adobe") && s.get(11) == Some(&0),
            0xdb => {
                let mut i = 0;
                while i < s.len() {
                    let (wide, t) = ((s[i] >> 4) as usize + 1, (s[i] & 3) as usize);
                    (0..64).for_each(|k| q[t][ZIG[k] as usize] = be(s, i + 1 + k * wide, wide) as u16);
                    i += 1 + 64 * wide;
                }
            }
            0xc4 => {
                let mut i = 0;
                while i + 17 <= s.len() {
                    let t = &mut codes[((s[i] >> 4 & 1) * 4 + (s[i] & 3)) as usize];
                    *t = Codes { short: vec![(0, 0); 512], long: vec![] };
                    let (mut code, mut k) = (0u32, i + 17);
                    for len in 1..=16u32 {
                        for _ in 0..s[i + len as usize] {
                            let sym = s.get(k).copied().unwrap_or(0);
                            k += 1;
                            if len <= 9 {
                                let a = (code << (9 - len)) as usize;
                                t.short.iter_mut().skip(a).take(1 << (9 - len)).for_each(|e| *e = (len as u8, sym));
                            } else {
                                t.long.push((len, code, sym));
                            }
                            code += 1;
                        }
                        code <<= 1;
                    }
                    i = k;
                }
            }
            0xc0..=0xc2 if parts.is_empty() => {
                slow = kind == 0xc2;
                (h, w) = (be(s, 1, 2), be(s, 3, 2));
                if w * h == 0 || w * h > MOST || s.first() != Some(&8) {
                    return None;
                }
                let all: Vec<&[u8]> = s.get(6..)?.chunks_exact(3).take(4).collect();
                let size = |c: &&[u8]| (((c[1] >> 4) as usize).clamp(1, 4), ((c[1] & 15) as usize).clamp(1, 4));
                (mh, mv) = all.iter().map(size).fold((1, 1), |a, c| (a.0.max(c.0), a.1.max(c.1)));
                let (mx, my) = (w.div_ceil(8 * mh), h.div_ceil(8 * mv));
                for c in &all {
                    let (ch, cv) = size(c);
                    parts.push(Part { id: c[0], h: ch, v: cv, q: (c[2] & 3) as usize, tables: (0, 4), before: 0, wide: mx * ch, blocks: vec![[0; 64]; mx * ch * my * cv] });
                }
            }
            0xda => {
                rounds += 1; // (each goes over the whole photo, and takes only ten bytes to ask for)
                let n = *s.first()? as usize;
                let mut on = vec![];
                for c in s.get(1..1 + 2 * n)?.chunks(2) {
                    let k = parts.iter().position(|p| p.id == c[0])?;
                    parts[k].tables = ((c[1] >> 4 & 3) as usize, 4 + (c[1] & 3) as usize);
                    on.push(k);
                }
                let t = s.get(1 + 2 * n..4 + 2 * n)?;
                let (from, to, high, low) = if slow { (t[0] as usize, (t[1] as usize).min(63), t[2] >> 4, (t[2] & 15).min(13)) } else { (0, 63, 0, 0) };
                let mut b = Bits { d, at, hold: 0, n: 0 };
                let (mut skip, mut left) = (0i32, every);
                // (one part alone is stored in its own rows of blocks, without those outside of the picture)
                let single = on.len() == 1;
                let p = &parts[*on.first()?];
                let (nx, ny) = if single { ((w * p.h).div_ceil(8 * mh), (h * p.v).div_ceil(8 * mv)) } else { (w.div_ceil(8 * mh), h.div_ceil(8 * mv)) };
                for m in 0..nx * ny {
                    if every > 0 && left == 0 {
                        // start afresh after the next mark
                        (b.hold, b.n, skip, left) = (0, 0, 0, every);
                        while b.at + 1 < d.len() && !(d[b.at] == 255 && matches!(d[b.at + 1], 0xd0..=0xd7)) {
                            if d[b.at] == 255 && !matches!(d[b.at + 1], 0 | 255) {
                                break;
                            }
                            b.at += 1;
                        }
                        b.at += 2;
                        parts.iter_mut().for_each(|p| p.before = 0);
                    }
                    left = left.wrapping_sub(1);
                    for &k in &on {
                        let p = &mut parts[k];
                        let (bh, bv) = if single { (1, 1) } else { (p.h, p.v) };
                        for j in 0..bh * bv {
                            let (x, y) = (m % nx * bh + j % bh, m / nx * bv + j / bh);
                            let Some(c) = p.blocks.get_mut(y * p.wide + x) else { continue };
                            let (dc, ac) = (&codes[p.tables.0], &codes[p.tables.1]);
                            let mut i = from;
                            if i == 0 {
                                if high > 0 {
                                    c[0] |= (b.get(1) << low) as i16;
                                } else {
                                    let k = b.code(dc).min(15) as u32;
                                    p.before = p.before.wrapping_add(b.signed(k));
                                    c[0] = (p.before << low) as i16;
                                }
                                i = 1;
                            }
                            if high > 0 {
                                refine(&mut b, ac, c, i, to, 1 << low, &mut skip);
                                continue;
                            }
                            if skip > 0 {
                                skip -= 1;
                                continue;
                            }
                            while i <= to {
                                let v = b.code(ac);
                                let (run, size) = ((v >> 4) as usize, (v & 15) as u32);
                                if size == 0 {
                                    if run < 15 {
                                        skip = (1 << run) - 1 + if run > 0 { b.get(run as u32) } else { 0 };
                                        break;
                                    }
                                    i += 16;
                                    continue;
                                }
                                i += run;
                                let x = b.signed(size);
                                if let Some(z) = ZIG.get(i) {
                                    c[*z as usize] = (x << low) as i16;
                                }
                                i += 1;
                            }
                        }
                    }
                }
                at = b.at;
                parts.iter_mut().for_each(|p| p.before = 0);
            }
            _ => {}
        }
    }
    if parts.is_empty() {
        return None;
    }
    // from waves to brightness, each part on a sheet of its own
    let sheets: Vec<(usize, usize, Vec<u8>)> = parts.iter().map(|p| {
        let (sw, sh) = (p.wide * 8, p.blocks.len() / p.wide * 8);
        let mut out = vec![0; sw * sh];
        for (k, c) in p.blocks.iter().enumerate() {
            let at = k / p.wide * 8 * sw + k % p.wide * 8;
            let all = waves(c, &q[p.q]);
            for y in 0..8 {
                out[at + y * sw..][..8].copy_from_slice(&all[y * 8..][..8]);
            }
        }
        (sw, sh, out)
    }).collect();
    let mut px = Vec::with_capacity(w * h);
    let n = parts.len();
    let mut line = vec![vec![0u8; w]; n];
    for y in 0..h {
        for (k, p) in parts.iter().enumerate() {
            let (sw, sh, s) = &sheets[k];
            if p.h == mh && p.v == mv {
                line[k].copy_from_slice(&s[y * sw..][..w]);
                continue;
            }
            // (colors are stored coarser than brightness: in between, they run into each other)
            let (fx, fy) = (p.h * 128 / mh, p.v * 128 / mv);
            let (edge, low) = ((w * p.h).div_ceil(mh).max(1) - 1, (h * p.v).div_ceil(mv).max(1).min(*sh) - 1);
            let v = (2 * y + 1) * fy;
            let (y0, ty) = if v < 128 { (0, 0) } else { ((v - 128) >> 8, (v - 128) & 255) };
            let (a, b) = (&s[y0.min(low) * sw..][..*sw], &s[(y0 + 1).min(low) * sw..][..*sw]);
            for (x, o) in line[k].iter_mut().enumerate() {
                let u = (2 * x + 1) * fx;
                let (x0, tx) = if u < 128 { (0, 0) } else { ((u - 128) >> 8, (u - 128) & 255) };
                let (i, j) = (x0.min(edge), (x0 + 1).min(edge));
                let mix = |r: &[u8]| r[i] as usize * (256 - tx) + r[j] as usize * tx;
                *o = ((mix(a) * (256 - ty) + mix(b) * ty + 32768) >> 16) as u8;
            }
        }
        px.extend((0..w).map(|x| {
            let v = line[0][x];
            if n < 3 {
                return [v, v, v, 255];
            }
            let (b, r) = (line[1][x], line[2][x]);
            let c = if plain && n == 3 { [v, b, r] } else {
                let (y, b, r) = (v as f32, b as f32 - 128.0, r as f32 - 128.0);
                if plain { [v, line[1][x], line[2][x]] } else { [y + 1.402 * r, y - 0.344_14 * b - 0.714_14 * r, y + 1.772 * b].map(|x| (x + 0.5) as u8) }
            };
            // (with a fourth part, all are about ink, and stored upside down)
            let k = if n == 4 { line[3][x] } else { 255 };
            let [r, g, b, _] = dim([c[0], c[1], c[2], 255], k);
            [r, g, b, 255]
        }));
    }
    Some(Bitmap { w, h, px })
}

/// One more bit for numbers that are there, and new ones in between.
fn refine(b: &mut Bits, ac: &Codes, c: &mut [i16; 64], mut i: usize, to: usize, bit: i16, skip: &mut i32) {
    let more = |b: &mut Bits, x: &mut i16| {
        if b.get(1) == 1 && *x & bit == 0 {
            *x = x.wrapping_add(if *x > 0 { bit } else { -bit });
        }
    };
    if *skip == 0 {
        while i <= to {
            let v = b.code(ac);
            let (mut run, size) = ((v >> 4) as i32, v & 15);
            let mut new = 0;
            if size == 0 {
                if run < 15 {
                    *skip = (1 << run) + if run > 0 { b.get(run as u32) } else { 0 };
                    break;
                }
            } else {
                new = if b.get(1) == 1 { bit } else { -bit };
            }
            while i <= to {
                let x = &mut c[ZIG[i] as usize];
                i += 1;
                if *x != 0 {
                    more(b, x);
                } else {
                    if run == 0 {
                        *x = new;
                        break;
                    }
                    run -= 1;
                }
            }
        }
    }
    if *skip > 0 {
        while i <= to {
            let x = &mut c[ZIG[i] as usize];
            i += 1;
            if *x != 0 {
                more(b, x);
            }
        }
        *skip -= 1;
    }
}

/// Eight by eight pixels from how much of each wave is in them.
fn waves(c: &[i16; 64], q: &[u16; 64]) -> [u8; 64] {
    let first = c[0] as f32 * q[0] as f32 / 8.0 + 128.5;
    if c[1..].iter().all(|x| *x == 0) {
        return [first as u8; 64];
    }
    let mut f: [f32; 64] = std::array::from_fn(|k| c[k] as f32 * q[k] as f32);
    for (step, jump) in [(8, 1), (1, 8)] {
        for k in 0..8 {
            let at = |i: usize| k * jump + i * step;
            let s: [f32; 8] = std::array::from_fn(|i| f[at(i)]);
            let p = (s[2] + s[6]) * 0.541_196_1;
            let (c, d) = (p - s[6] * 1.847_759, p + s[2] * 0.765_366_9);
            let (a, b) = (s[0] + s[4], s[0] - s[4]);
            let x = [a + d, b + c, b - c, a - d];
            let p5 = (s[7] + s[3] + s[5] + s[1]) * 1.175_875_6;
            let p1 = p5 - (s[7] + s[1]) * 0.899_976_2;
            let p2 = p5 - (s[5] + s[3]) * 2.562_915_4;
            let (p3, p4) = ((s[7] + s[3]) * -1.961_570_6, (s[5] + s[1]) * -0.390_180_64);
            let t = [s[1] * 1.501_321_1 + p1 + p4, s[3] * 3.072_711 + p2 + p3, s[5] * 2.053_119_9 + p2 + p4, s[7] * 0.298_631_34 + p1 + p3];
            for i in 0..4 {
                f[at(i)] = x[i] + t[i];
                f[at(7 - i)] = x[i] - t[i];
            }
        }
    }
    f.map(|x| (x / 8.0 + 128.5) as u8)
}

fn be(d: &[u8], at: usize, n: usize) -> usize {
    (0..n).fold(0, |v, k| v << 8 | d.get(at + k).copied().unwrap_or(0) as usize)
}
fn le(d: &[u8], at: usize, n: usize) -> usize {
    (0..n).rev().fold(0, |v, k| v << 8 | d.get(at + k).copied().unwrap_or(0) as usize)
}

/// Width, height, and one divided by the other, without reading the whole file.
pub fn size(d: &[u8]) -> [Option<f32>; 3] {
    let fixed = |w: usize, h: usize| if w * h == 0 { [None; 3] } else { [Some(w as f32), Some(h as f32), Some(w as f32 / h as f32)] };
    if d.starts_with(b"\x89PNG") {
        return fixed(be(d, 16, 4), be(d, 20, 4));
    }
    if d.starts_with(b"GIF8") {
        return fixed(le(d, 6, 2), le(d, 8, 2));
    }
    if d.starts_with(b"\xff\xd8") {
        let mut at = 2;
        while at + 9 < d.len() {
            if d[at] != 255 {
                at += 1;
                continue;
            }
            match d[at + 1] {
                0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return fixed(be(d, at + 7, 2), be(d, at + 5, 2)),
                0xff => at += 1,
                0x01 | 0xd0..=0xd8 => at += 2,
                _ => at += 2 + be(d, at + 2, 2).max(2),
            }
        }
        return [None; 3];
    }
    if d.starts_with(b"RIFF") && d.get(8..12) == Some(b"WEBP") {
        return match d.get(12..16) {
            Some(b"VP8X") => fixed(le(d, 24, 3) + 1, le(d, 27, 3) + 1),
            Some(b"VP8L") => {
                let v = le(d, 21, 4);
                fixed((v & 0x3fff) + 1, (v >> 14 & 0x3fff) + 1)
            }
            _ => fixed(le(d, 26, 2) & 0x3fff, le(d, 28, 2) & 0x3fff),
        };
    }
    let text = String::from_utf8_lossy(&d[..d.len().min(8000)]);
    match text.find("<svg").and_then(|a| Some(&text[a..a + text[a..].find('>')?])) {
        Some(tag) => drawn(&|name| {
            let a = tag.match_indices(name).find(|m| tag[..m.0].ends_with(char::is_whitespace) && tag[m.0 + name.len()..].trim_start().starts_with('='))?.0;
            let v = tag[a + name.len()..].trim_start()[1..].trim_start();
            let q = v.chars().next().filter(|q| matches!(q, '"' | '\''))?;
            v[1..].split(q).next().map(|s| s.to_string())
        }),
        None => [None; 3],
    }
}

/// How many numbers each pixel of a JPEG picture has: 1 for gray, 3 for colors.
pub fn parts(d: &[u8]) -> usize {
    let mut at = 2;
    while at + 9 < d.len() && d[at] == 255 {
        match d[at + 1] {
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return d[at + 9] as usize,
            0xff => at += 1,
            _ => at += 2 + be(d, at + 2, 2).max(2),
        }
    }
    0
}

/// The same for a drawing, from what its first tag says.
pub fn drawn(attr: &dyn Fn(&str) -> Option<String>) -> [Option<f32>; 3] {
    let side = |k: &str| attr(k).filter(|v| !v.contains('%')).and_then(|v| crate::css::px(v.trim(), 16.0)).filter(|v| *v > 0.0);
    let (w, h) = (side("width"), side("height"));
    let seen: Vec<f32> = attr("viewBox").unwrap_or_default().split([' ', ',']).filter_map(css::real).collect();
    let shape = if let [_, _, w, h] = seen[..] { (w * h > 0.0).then(|| w / h) } else { None };
    [w, h, w.zip(h).map(|(w, h)| w / h).or(shape)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gif_with_a_bad_code_ends_there() {
        // two by two, red and blue
        let head = b"GIF89a\x02\0\x02\0\x80\0\0\xff\0\0\0\0\xff\x2c\0\0\0\0\x02\0\x02\0\0\x02";
        let good = gif(&[&head[..], b"\x03\x44\x10\x05\0\x3b"].concat()).unwrap();
        assert_eq!((good.w, good.h), (2, 2));
        for (a, b) in (0..=255u8).flat_map(|a| [0, 0x5a, 0xff].map(|x| (a, a ^ x))) {
            let bad = [&head[..], &[2, a, b, 0, 0x3b]].concat();
            (0..=bad.len()).for_each(|n| drop(gif(&bad[..n])));
        }
    }
}
