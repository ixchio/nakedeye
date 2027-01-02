// Fonts: TrueType and OpenType outlines, also packed as WOFF or WOFF2, with variable weights, kerning
// and ligatures (icon fonts are made of those). Any byte in them may be wrong: reading past the end
// gives zeros.
use crate::{brotli, goods};
use std::io::{Read, Seek, SeekFrom};
use std::{cell::{Cell, RefCell}, collections::HashMap, fs::File, path::Path, rc::Rc};

/// A piece of an outline, with y growing downwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

fn u8_(d: &[u8], at: usize) -> usize {
    d.get(at).map_or(0, |b| *b as usize)
}
fn u16_(d: &[u8], at: usize) -> usize {
    u8_(d, at) << 8 | u8_(d, at + 1)
}
fn i16_(d: &[u8], at: usize) -> f32 {
    u16_(d, at) as u16 as i16 as f32
}
fn u32_(d: &[u8], at: usize) -> usize {
    u16_(d, at) << 16 | u16_(d, at + 2)
}
fn from(d: &[u8], at: usize) -> &[u8] {
    d.get(at..).unwrap_or(&[])
}

/// A glyph as stored: points by contour, or parts that are glyphs themselves.
#[derive(Clone, Default)]
struct Raw {
    ends: Vec<usize>,
    points: Vec<(f32, f32, bool)>,
    parts: Vec<(usize, [f32; 6])>,
}

#[derive(Clone)]
pub struct Font {
    data: Rc<Vec<u8>>,
    tables: Vec<([u8; 4], usize, usize)>,
    ready: Rc<Vec<Raw>>,
    advances: Rc<Vec<f32>>,
    upem: f32,
    pub ascent: f32, // these in parts of the font size
    pub descent: f32,
    pub gap: f32,
    pub line_at: f32,
    pub line_w: f32,
    chars: (usize, usize), // where the character map is, and its format
    symbol: bool,
    kerns: Vec<(bool, usize)>, // in `kern` or in GPOS
    ligs: Vec<usize>,
    axes: Vec<([u8; 4], f32, f32, f32)>,
    cff: Option<Cff>,
    /// whether it has glyphs that bring their own colors, like emoji
    pub colorful: bool,
    /// how far to go along each axis (weight and so on), from -1 to 1
    pub coords: Vec<f32>,
    widths: RefCell<HashMap<usize, f32>>,
    left: Cell<usize>, // how much may still be done for one glyph, which can be made of parts made of parts
    all: Cell<usize>,  // and for all of them
}

const TAGS: &[u8] = b"cmapheadhheahmtxmaxpnameOS/2postcvt fpgmglyflocaprepCFF VORGEBDTEBLCgasphdmxkernLTSHPCLTVDMXvheavmtxBASEGDEFGPOSGSUBEBSCJSTFMATHCBDTCBLCCOLRCPALSVG sbixacntavarbdatblocbslncvarfdscfeatfmtxfvargvarhstyjustlcarmortmorxopbdproptrakZapfSilfGlatGlocFeatSill";

impl Font {
    fn new() -> Font {
        Font {
            data: Rc::default(),
            tables: vec![],
            ready: Rc::default(),
            advances: Rc::default(),
            upem: 1000.0,
            ascent: 0.0,
            descent: 0.0,
            gap: 0.0,
            line_at: 0.1,
            line_w: 0.05,
            chars: (0, 0),
            symbol: false,
            kerns: vec![],
            ligs: vec![],
            axes: vec![],
            cff: None,
            colorful: false,
            coords: vec![],
            widths: RefCell::default(),
            left: Cell::new(0), all: Cell::new(200_000_000),
        }
    }

    /// Whether the font in a file has this letter. Of a big file, only the part that says so is read.
    pub fn knows(file: &Path, c: char) -> bool {
        let look = || {
            let mut f = File::open(file).ok()?;
            let mut read = |at: usize, n: usize| {
                let mut d = vec![];
                f.seek(SeekFrom::Start(at as u64)).ok()?;
                (&mut f).take(n as u64).read_to_end(&mut d).ok()?;
                Some(d)
            };
            let head = read(0, 16)?;
            let head = read(if head.starts_with(b"ttcf") { u32_(&head, 12) } else { 0 }, 1036)?;
            let e = (12..1036).step_by(16).find(|e| head.get(*e..e + 4) == Some(b"cmap"))?;
            let map = read(u32_(&head, e + 8), u32_(&head, e + 12).min(4 << 20))?;
            let mut font = Font::new();
            font.tables.push((*b"cmap", 0, map.len()));
            font.data = Rc::new(map);
            font.map();
            Some(font.glyph(c) != 0)
        };
        look() == Some(true)
    }

    pub fn load(d: &[u8]) -> Option<Font> {
        let mut f = Font::new();
        match d.get(..4)? {
            b"wOF2" | b"wOF0" => f.woff2(d)?,
            b"wOFF" => {
                let mut data = vec![];
                for k in 0..u16_(d, 12) {
                    let e = 44 + 20 * k;
                    let (at, packed, len) = (u32_(d, e + 4), u32_(d, e + 8), u32_(d, e + 12));
                    let t = d.get(at..at + packed)?;
                    let start = data.len();
                    if packed < len {
                        data.extend(miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(t, 32 << 20).ok()?);
                    } else {
                        data.extend(t);
                    }
                    f.tables.push((d.get(e..e + 4)?.try_into().ok()?, start, data.len()));
                }
                f.data = Rc::new(data);
            }
            tag => {
                let base = if tag == b"ttcf" { u32_(d, 12) } else { 0 };
                for k in 0..u16_(d, base + 4) {
                    let e = base + 12 + 16 * k;
                    let at = u32_(d, e + 8).min(d.len());
                    f.tables.push((d.get(e..e + 4)?.try_into().ok()?, at, (at + u32_(d, e + 12)).min(d.len())));
                }
                f.data = Rc::new(d.to_vec());
            }
        }
        f.setup()?;
        Some(f)
    }

    fn table(&self, tag: &[u8; 4]) -> &[u8] {
        self.tables.iter().find(|t| t.0 == *tag).and_then(|t| self.data.get(t.1..t.2)).unwrap_or(&[])
    }

    /// Finds the best of the lists that say which glyph a letter has.
    fn map(&mut self) {
        let cmap = self.table(b"cmap");
        let mut best = (0, 0, 0, false);
        for k in 0..u16_(cmap, 2).min(64) {
            let (platform, kind, at) = (u16_(cmap, 4 + 8 * k), u16_(cmap, 6 + 8 * k), u32_(cmap, 8 + 8 * k));
            let format = u16_(cmap, at);
            let rank = match (platform, kind) {
                (3, 10) | (0, 4 | 6) => 5,
                (3, 1) | (0, 0..=3) => 4,
                (3, 0) => 3,
                _ => 1,
            };
            if rank > best.0 && matches!(format, 0 | 4 | 6 | 12) {
                best = (rank, at, format, (platform, kind) == (3, 0));
            }
        }
        (self.chars, self.symbol) = ((best.1, best.2), best.3);
    }

    fn setup(&mut self) -> Option<()> {
        self.map();
        let head = self.table(b"head");
        let upem = u16_(head, 18) as f32;
        let (hhea, os2, post) = (self.table(b"hhea"), self.table(b"OS/2"), self.table(b"post"));
        let mut m = [i16_(hhea, 4), -i16_(hhea, 6), i16_(hhea, 8)];
        if u16_(os2, 62) & 128 != 0 || m[0] + m[1] == 0.0 {
            m = [i16_(os2, 68), -i16_(os2, 70), i16_(os2, 72)];
        }
        if m[0] + m[1] <= 0.0 {
            m = [u16_(os2, 74) as f32, u16_(os2, 76) as f32, 0.0];
        }
        let line = (i16_(post, 8), i16_(post, 10));
        let hmtx = self.table(b"hmtx");
        let advances = if self.advances.is_empty() { Rc::new((0..u16_(hhea, 34).min(hmtx.len() / 4)).map(|k| u16_(hmtx, k * 4) as f32).collect()) } else { self.advances.clone() };

        let gpos = self.table(b"GPOS");
        let mut kerns: Vec<(bool, usize)> = lookups(gpos, &[b"kern"], 2, 9).into_iter().map(|at| (true, at)).collect();
        if kerns.is_empty() {
            let kern = self.table(b"kern");
            let mut at = 4;
            for _ in 0..u16_(kern, 2).min(8) {
                if u16_(kern, at + 4) & 0xff01 == 1 {
                    kerns.push((false, at));
                }
                at += u16_(kern, at + 2).max(6);
            }
        }
        let colorful = [b"COLR", b"CBDT", b"sbix"].iter().any(|t| !self.table(t).is_empty());
        // (an emoji can be made of several: a family, or a flag)
        let ligs = lookups(self.table(b"GSUB"), &[b"liga", b"rlig", if colorful { b"ccmp" } else { b"clig" }], 4, 7);

        let fvar = self.table(b"fvar");
        let fixed = |at: usize| u32_(fvar, at) as u32 as i32 as f32 / 65536.0;
        let axes = (0..u16_(fvar, 8).min(64)).filter_map(|k| {
            let at = u16_(fvar, 4) + k * u16_(fvar, 10);
            Some((fvar.get(at..at + 4)?.try_into().ok()?, fixed(at + 4), fixed(at + 8), fixed(at + 12)))
        }).collect();
        let cff = Cff::new(self.table(b"CFF "));
        if upem == 0.0 || (cff.is_none() && !colorful && self.ready.is_empty() && self.table(b"glyf").is_empty()) {
            return None;
        }
        self.upem = upem;
        [self.ascent, self.descent, self.gap] = m.map(|x| x / upem);
        if line.1 > 0.0 {
            (self.line_at, self.line_w) = (-line.0 / upem, line.1 / upem);
        }
        (self.advances, self.colorful) = (advances, colorful);
        (self.kerns, self.ligs, self.axes, self.cff) = (kerns, ligs, axes, cff);
        Some(())
    }

    // ---------- WOFF2 ----------

    fn woff2(&mut self, d: &[u8]) -> Option<()> {
        let mut at = 48;
        let var = |at: &mut usize| {
            let mut v = 0usize;
            loop {
                let b = u8_(d, *at);
                *at += 1;
                v = (v << 7 | b & 127) & 0xffff_ffff;
                if b < 128 {
                    return v;
                }
            }
        };
        let (mut list, mut sum) = (vec![], 0usize);
        for _ in 0..u16_(d, 12) {
            let flags = u8_(d, at);
            at += 1;
            let k = (flags & 63) * 4;
            let tag: [u8; 4] = if k == 252 {
                at += 4;
                d.get(at - 4..at)?.try_into().ok()?
            } else {
                TAGS.get(k..k + 4)?.try_into().ok()?
            };
            let mut len = var(&mut at);
            // these two are taken apart unless it says otherwise, the others only if it does
            let shaped = flags >> 6 != if matches!(&tag, b"glyf" | b"loca") { 3 } else { 0 };
            if shaped {
                len = var(&mut at);
            }
            list.push((tag, sum, sum + len, shaped));
            sum += len;
        }
        // (our own fonts are unpacked already)
        let (data, gaps) = if d[3] == b'2' { brotli::unpack(d.get(at..at + u32_(d, 20))?, 64 << 20, goods::font(5))? } else { (d.get(at..)?.to_vec(), vec![]) };
        for (tag, a, b, shaped) in list {
            // only names may be missing, and only what makes letters bolder may have gaps
            let from = match &tag {
                b"glyf" => a,
                b"CFF " => {
                    let d = data.get(a..b)?;
                    a + after(d, after(d, after(d, u8_(d, 2))))
                }
                _ => b,
            };
            if data.len() < b && &tag > b"maxp" && &tag != b"sbix" {
                continue;
            }
            if data.len() < b || from < b && gaps.iter().any(|g| g.0 < b && g.1 > from) {
                return None;
            }
            match &tag {
                b"glyf" if shaped => self.ready = Rc::new(unshape(&data[a..b])),
                b"hmtx" if shaped => {
                    self.tables.push((tag, a, b));
                    // flags, then the advances of all glyphs that have their own
                    let h = self.tables.iter().find(|t| t.0 == *b"hhea").map_or(0, |t| u16_(&data, t.1 + 34));
                    self.advances = Rc::new((0..h).map(|k| u16_(&data[a..b], 1 + 2 * k) as f32).collect());
                }
                _ => self.tables.push((tag, a, b)),
            }
        }
        self.data = Rc::new(data);
        Some(())
    }

    // ---------- characters ----------

    /// The glyph of a character; 0 when the font has none.
    pub fn glyph(&self, c: char) -> usize {
        let c = c as usize;
        let g = self.find(c);
        if g == 0 && self.symbol && c < 256 { self.find(0xf000 + c) } else { g }
    }

    fn find(&self, c: usize) -> usize {
        let m = from(self.table(b"cmap"), self.chars.0);
        match self.chars.1 {
            0 if c < 256 && !m.is_empty() => u8_(m, 6 + c),
            6 => {
                let k = c.wrapping_sub(u16_(m, 6));
                if k < u16_(m, 8) { u16_(m, 10 + 2 * k) } else { 0 }
            }
            4 if c < 65536 => {
                let n = u16_(m, 6); // segments, times two
                let (mut a, mut b) = (0, n / 2);
                while a < b {
                    let k = (a + b) / 2;
                    if u16_(m, 14 + 2 * k) < c { a = k + 1 } else { b = k }
                }
                let at = 2 * a;
                let start = u16_(m, 16 + n + at);
                if at >= n || c < start {
                    return 0;
                }
                let (delta, range) = (u16_(m, 16 + 2 * n + at), u16_(m, 16 + 3 * n + at));
                if range == 0 {
                    return (c + delta) & 0xffff;
                }
                let g = u16_(m, 16 + 3 * n + at + range + 2 * (c - start));
                if g == 0 { 0 } else { (g + delta) & 0xffff }
            }
            12 => {
                let (mut a, mut b) = (0, u32_(m, 12).min(m.len() / 12));
                while a < b {
                    let k = (a + b) / 2;
                    if u32_(m, 20 + 12 * k) < c { a = k + 1 } else { b = k }
                }
                let start = u32_(m, 16 + 12 * a);
                if c < start || u32_(m, 20 + 12 * a) < c { 0 } else { u32_(m, 24 + 12 * a) + c - start }
            }
            _ => 0,
        }
    }

    /// How much closer (or farther) two glyphs stand.
    pub fn kern(&self, a: usize, b: usize) -> f32 {
        for &(new, at) in &self.kerns {
            let d = from(self.table(if new { b"GPOS" } else { b"kern" }), at);
            let v = if new { pair(d, a, b) } else { old_pair(d, a, b) };
            if let Some(v) = v {
                return v / self.upem;
            }
        }
        0.0
    }

    pub fn kerned(&self) -> bool {
        !self.kerns.is_empty()
    }

    pub fn joins(&self) -> bool {
        !self.ligs.is_empty()
    }

    /// The glyph that stands for the first few of these, and how many it takes.
    pub fn ligature(&self, g: &[usize]) -> Option<(usize, usize)> {
        let all = self.table(b"GSUB");
        for &at in &self.ligs {
            let d = from(all, at);
            let Some(k) = covered(from(d, u16_(d, 2)), *g.first()?) else { continue };
            let set = from(d, u16_(d, 6 + 2 * k));
            for l in 0..u16_(set, 0).min(4000) {
                let one = from(set, u16_(set, 2 + 2 * l));
                let n = u16_(one, 2);
                if n > 1 && n <= g.len() && (1..n).all(|k| u16_(one, 2 + 2 * k) == g[k]) {
                    return Some((u16_(one, 0), n));
                }
            }
        }
        None
    }

    // ---------- variations ----------

    /// Sets the weight (and the optical size) of a variable font.
    pub fn vary(&mut self, weight: f32, size: f32) {
        let avar = self.table(b"avar");
        let mut at = 8;
        self.coords = self.axes.iter().map(|(tag, min, normal, max)| {
            let v = match tag {
                b"wght" => weight,
                b"opsz" => size,
                _ => *normal,
            }
            .clamp(*min, max.max(*min));
            let mut x = if v < *normal { (v - normal) / (normal - min) } else if v > *normal { (v - normal) / (max - normal) } else { 0.0 };
            let n = u16_(avar, at);
            let pair = |k: usize| (i16_(avar, at + 2 + 4 * k) / 16384.0, i16_(avar, at + 4 + 4 * k) / 16384.0);
            for k in 1..n {
                let ((a, b), (c, d)) = (pair(k - 1), pair(k));
                if x >= a && x <= c && c > a {
                    x = b + (x - a) / (c - a) * (d - b);
                    break;
                }
            }
            at += 2 + 4 * n;
            x
        }).collect();
        if self.coords.iter().all(|c| *c == 0.0) {
            self.coords.clear();
        }
        self.widths.borrow_mut().clear();
    }

    pub fn variable(&self) -> bool {
        self.axes.iter().any(|a| a.0 == *b"wght")
    }

    pub fn sized(&self) -> bool {
        self.axes.iter().any(|a| a.0 == *b"opsz")
    }

    /// Moves the points of a glyph (the last four stand for its metrics) along the axes.
    fn shift(&self, g: usize, points: &mut [(f32, f32, bool)], ends: &[usize]) {
        let v = self.table(b"gvar");
        if self.coords.is_empty() || v.is_empty() || g >= u16_(v, 12) {
            return;
        }
        let axes = u16_(v, 4);
        let offset = |k: usize| if u16_(v, 14) & 1 == 1 { u32_(v, 20 + 4 * k) } else { 2 * u16_(v, 20 + 2 * k) };
        let (a, b) = (offset(g), offset(g + 1));
        let Some(d) = v.get(u32_(v, 16) + a..u32_(v, 16) + b.max(a)).filter(|d| d.len() > 4) else { return };
        let mut at = u16_(d, 2);
        let count = u16_(d, 0);
        let n = points.len();
        if !self.afford((count & 0xfff) * (n + axes)) {
            return;
        }
        let shared = if count & 0x8000 != 0 { numbers(d, &mut at, n) } else { None };
        let was: Vec<(f32, f32, bool)> = points.to_vec();
        let mut h = 4;
        for _ in 0..count & 0xfff {
            let (size, index) = (u16_(d, h), u16_(d, h + 2));
            h += 4;
            let (mut peak, mut peaks) = (h, d);
            if index & 0x8000 != 0 {
                h += 2 * axes;
            } else {
                (peak, peaks) = (u32_(v, 8) + (index & 0xfff) * 2 * axes, v);
            }
            let between = h;
            if index & 0x4000 != 0 {
                h += 4 * axes;
            }
            let mut k = 1.0;
            for x in 0..axes {
                let p = i16_(peaks, peak + 2 * x) / 16384.0;
                let c = self.coords.get(x).copied().unwrap_or(0.0);
                let (lo, hi) = if index & 0x4000 != 0 { (i16_(d, between + 2 * x) / 16384.0, i16_(d, between + 2 * (axes + x)) / 16384.0) } else { (p.min(0.0), p.max(0.0)) };
                if p == 0.0 || c == p {
                    continue;
                }
                k *= if c <= lo || c >= hi { 0.0 } else if c < p { (c - lo) / (p - lo) } else { (hi - c) / (hi - p) };
            }
            let next = at + size;
            if k != 0.0 {
                let own = if index & 0x2000 != 0 { numbers(d, &mut at, n) } else { shared.clone() };
                let m = own.as_ref().map_or(n, |o| o.len());
                let (xs, ys) = (deltas(d, &mut at, m), deltas(d, &mut at, m));
                match own {
                    None => points.iter_mut().zip(xs.iter().zip(&ys)).for_each(|(p, (x, y))| {
                        p.0 += x * k;
                        p.1 += y * k;
                    }),
                    Some(o) => {
                        let mut moved: Vec<Option<(f32, f32)>> = vec![None; n];
                        for (i, p) in o.iter().enumerate() {
                            if let (Some(m), Some(x), Some(y)) = (moved.get_mut(*p), xs.get(i), ys.get(i)) {
                                *m = Some((*x, *y));
                            }
                        }
                        let mut start = 0;
                        for &end in ends {
                            between_moved(&was, &mut moved, start, end);
                            start = end + 1;
                        }
                        points.iter_mut().zip(moved).for_each(|(p, m)| {
                            let (x, y) = m.unwrap_or_default();
                            p.0 += x * k;
                            p.1 += y * k;
                        });
                    }
                }
            }
            at = next;
        }
    }

    // ---------- outlines ----------

    fn raw(&self, g: usize) -> Raw {
        if !self.ready.is_empty() {
            return self.ready.get(g).cloned().unwrap_or_default();
        }
        let loca = self.table(b"loca");
        let long = u16_(self.table(b"head"), 50) != 0;
        let at = |k: usize| if long { u32_(loca, 4 * k) } else { 2 * u16_(loca, 2 * k) };
        let Some(d) = self.table(b"glyf").get(at(g)..at(g + 1).max(at(g))).filter(|d| d.len() > 10) else { return Raw::default() };
        let n = i16_(d, 0);
        if n < 0.0 {
            return Raw { parts: parts(d, &mut 10).0, ..Raw::default() };
        }
        let mut top = 0;
        let ends = (0..n as usize).map(|k| {
            top = top.max(u16_(d, 10 + 2 * k));
            top
        }).collect();
        let mut r = Raw { ends, ..Raw::default() };
        let count = r.ends.last().map_or(0, |e| e + 1);
        let mut p = 10 + 2 * r.ends.len();
        p += 2 + u16_(d, p);
        let mut flags = vec![];
        while flags.len() < count && p < d.len() {
            let f = u8_(d, p);
            p += 1;
            let again = if f & 8 != 0 {
                p += 1;
                u8_(d, p - 1)
            } else {
                0
            };
            flags.extend(std::iter::repeat_n(f, again + 1));
        }
        let mut axis = |short: usize, same: usize| {
            let mut v = 0.0;
            flags.iter().map(|f| {
                if f & short != 0 {
                    v += u8_(d, p) as f32 * if f & same != 0 { 1.0 } else { -1.0 };
                    p += 1;
                } else if f & same == 0 {
                    v += i16_(d, p);
                    p += 2;
                }
                v
            }).collect::<Vec<f32>>()
        };
        let (x, y) = (axis(2, 16), axis(4, 32));
        r.points = flags.iter().zip(x.iter().zip(&y)).map(|(f, (x, y))| (*x, *y, f & 1 == 1)).collect();
        r.points.resize(count.min(70000), (0.0, 0.0, true));
        r
    }

    fn stored(&self, g: usize) -> f32 {
        self.advances.get(g).or(self.advances.last()).copied().unwrap_or(0.0)
    }

    /// How far the next glyph is, in parts of the font size.
    pub fn advance(&self, g: usize) -> f32 {
        if self.coords.is_empty() {
            return self.stored(g) / self.upem;
        }
        if let Some(w) = self.widths.borrow().get(&g) {
            return *w;
        }
        let w = (self.stored(g) + self.contours(g, 0, &mut |_, _| {})) / self.upem;
        self.widths.borrow_mut().insert(g, w);
        w
    }

    /// Whether there is room for so much more. (A broken font can ask for more than any computer has.)
    fn afford(&self, n: usize) -> bool {
        let n = n.min(self.left.get());
        self.left.set(self.left.get() - n);
        self.all.set(self.all.get().saturating_sub(n));
        self.left.get() > 0
    }

    /// Hands out the contours of a glyph; returns how much its advance changed along the axes.
    fn contours(&self, g: usize, depth: u32, out: &mut dyn FnMut(&[(f32, f32, bool)], &[usize])) -> f32 {
        if depth == 0 {
            self.left.set(self.all.get().min(1_600_000));
        }
        let mut r = self.raw(g);
        if !self.afford(16 * (r.points.len() + 1)) {
            return 0.0;
        }
        let phantom = [(0.0, 0.0, true), (self.stored(g), 0.0, true), (0.0, 0.0, true), (0.0, 0.0, true)];
        if r.parts.is_empty() {
            let n = r.points.len();
            r.points.extend(phantom);
            self.shift(g, &mut r.points, &r.ends);
            let wider = r.points[n + 1].0 - r.points[n].0 - self.stored(g);
            r.points.truncate(n);
            out(&r.points, &r.ends);
            return wider;
        }
        let mut at: Vec<(f32, f32, bool)> = r.parts.iter().map(|(_, m)| (m[4], m[5], true)).chain(phantom).collect();
        self.shift(g, &mut at, &[]);
        if depth < 6 && self.left.get() > 0 {
            for ((g, m), p) in r.parts.iter().zip(&at) {
                self.contours(*g, depth + 1, &mut |points, ends| {
                    let moved: Vec<_> = points.iter().map(|(x, y, on)| (x * m[0] + y * m[2] + p.0, x * m[1] + y * m[3] + p.1, *on)).collect();
                    out(&moved, ends);
                });
            }
        }
        let n = r.parts.len();
        at[n + 1].0 - at[n].0 - self.stored(g)
    }

    /// The picture of a glyph, as Google's and Apple's emoji have them: a PNG file.
    pub fn picture(&self, g: usize) -> Option<&[u8]> {
        let (list, data) = (self.table(b"CBLC"), self.table(b"CBDT"));
        // (the last size is the biggest)
        let s = 48 * u32_(list, 4).wrapping_sub(1).min(1 << 16) + 8;
        let all = u32_(list, s);
        for e in (0..u32_(list, s + 8).min(1 << 12)).map(|k| all + 8 * k) {
            let first = u16_(list, e);
            if !(first..=u16_(list, e + 2)).contains(&g) {
                continue;
            }
            let sub = all + u32_(list, e + 4);
            let at = u32_(list, sub + 4) + match u16_(list, sub) {
                1 => u32_(list, sub + 8 + 4 * (g - first)),
                3 => u16_(list, sub + 8 + 2 * (g - first)),
                _ => return None,
            } + match u16_(list, sub + 2) { 17 => 5, 18 => 8, _ => 0 };
            return data.get(at + 4..at + 4 + u32_(data, at));
        }
        let all = self.table(b"sbix");
        let s = from(all, u32_(all, 4 + 4 * u32_(all, 4).min(1 << 16)));
        let p = s.get(u32_(s, 4 + 4 * g) + 8..u32_(s, 8 + 4 * g))?;
        p.starts_with(b"\x89PNG").then_some(p)
    }

    /// The glyphs a colorful glyph is made of, as Microsoft's emoji are, each with its color (if it has one).
    pub fn layers(&self, g: usize) -> Vec<(usize, Option<[u8; 4]>)> {
        let (t, colors) = (self.table(b"COLR"), self.table(b"CPAL"));
        let base = u32_(t, 4);
        let Some(e) = (0..u16_(t, 2)).map(|k| base + 6 * k).find(|e| u16_(t, *e) == g) else { return vec![] };
        (0..u16_(t, e + 4).min(1000)).map(|k| {
            let l = u32_(t, 8) + 4 * (u16_(t, e + 2) + k);
            let at = u32_(colors, 8) + 4 * (u16_(colors, 12) + u16_(t, l + 2));
            (u16_(t, l), colors.get(at..at + 4).filter(|_| u16_(t, l + 2) < 0xffff).map(|c| [c[2], c[1], c[0], c[3]]))
        }).collect()
    }

    /// The outline of a glyph for a font size of 1.
    pub fn outline(&self, g: usize) -> Vec<Seg> {
        let k = 1.0 / self.upem;
        if let Some(c) = &self.cff {
            return c.outline(self.table(b"CFF "), g, k);
        }
        let mut path = vec![];
        self.contours(g, 0, &mut |points, ends| {
            let mut start = 0;
            for &end in ends {
                let Some(c) = points.get(start..end + 1).filter(|c| c.len() > 1) else {
                    start = end + 1;
                    continue;
                };
                start = end + 1;
                let p = |i: usize| c[i % c.len()];
                let mid = |a: (f32, f32, bool), b: (f32, f32, bool)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                // start on the curve: at the first point that is, or halfway between two that are not
                let first = c.iter().position(|p| p.2);
                let (s, from) = match first {
                    Some(i) => ((c[i].0, c[i].1), i + 1),
                    None => (mid(c[0], c[c.len() - 1]), 0),
                };
                path.push(Seg::Move(s.0 * k, -s.1 * k));
                let n = if first.is_some() { c.len() - 1 } else { c.len() };
                for i in from..from + n {
                    let a = p(i);
                    if a.2 {
                        if i == from || p(i - 1).2 {
                            path.push(Seg::Line(a.0 * k, -a.1 * k));
                        }
                        continue;
                    }
                    let b = p(i + 1);
                    let to = if i + 1 == from + n { s } else if b.2 { (b.0, b.1) } else { mid(a, b) };
                    path.push(Seg::Quad(a.0 * k, -a.1 * k, to.0 * k, -to.1 * k));
                }
                path.push(Seg::Close);
            }
        });
        path
    }
}

/// The parts of a composite glyph, and whether instructions follow.
fn parts(d: &[u8], p: &mut usize) -> (Vec<(usize, [f32; 6])>, bool) {
    let mut out = vec![];
    loop {
        let (flags, g) = (u16_(d, *p), u16_(d, *p + 2));
        *p += 4;
        let (x, y) = if flags & 1 != 0 { (i16_(d, *p), i16_(d, *p + 2)) } else { (u8_(d, *p) as u8 as i8 as f32, u8_(d, *p + 1) as u8 as i8 as f32) };
        *p += if flags & 1 != 0 { 4 } else { 2 };
        let mut m = [1.0, 0.0, 0.0, 1.0, x, y];
        if flags & 2 == 0 {
            (m[4], m[5]) = (0.0, 0.0);
        }
        let mut f = || {
            *p += 2;
            i16_(d, *p - 2) / 16384.0
        };
        if flags & 8 != 0 {
            m[0] = f();
            m[3] = m[0];
        } else if flags & 0x40 != 0 {
            (m[0], m[3]) = (f(), f());
        } else if flags & 0x80 != 0 {
            (m[0], m[1], m[2], m[3]) = (f(), f(), f(), f());
        }
        out.push((g, m));
        if flags & 0x20 == 0 || *p >= d.len() || out.len() > 64 {
            return (out, flags & 0x100 != 0);
        }
    }
}

/// WOFF2 keeps the numbers of all glyphs apart by kind, which packs better.
fn unshape(d: &[u8]) -> Vec<Raw> {
    let mut at = [0; 6];
    let mut sum = 36;
    for (k, a) in at.iter_mut().enumerate() {
        *a = sum;
        sum += u32_(d, 8 + 4 * k);
    }
    let [contours, mut counts, mut flags, mut data, mut joint, _] = at;
    let short = |p: &mut usize| {
        let b = u8_(d, *p);
        *p += 1;
        match b {
            253 => {
                *p += 2;
                u16_(d, *p - 2)
            }
            254 => {
                *p += 1;
                u8_(d, *p - 1) + 506
            }
            255 => {
                *p += 1;
                u8_(d, *p - 1) + 253
            }
            _ => b,
        }
    };
    (0..u16_(d, 4)).map(|g| {
        let n = u16_(d, contours + 2 * g);
        if n == 0xffff {
            let (parts, told) = parts(d, &mut joint);
            if told {
                short(&mut data);
            }
            return Raw { parts, ..Raw::default() };
        }
        let mut r = Raw::default();
        if n == 0 || flags >= d.len() {
            return r;
        }
        let mut sum = 0;
        for _ in 0..n {
            sum += short(&mut counts);
            r.ends.push(sum.max(1) - 1);
        }
        let (mut x, mut y) = (0.0, 0.0);
        for _ in 0..sum.min(70000) {
            let f = u8_(d, flags);
            flags += 1;
            let (on, f) = (f < 128, f & 127);
            let b = |k: usize| u8_(d, data + k);
            let sign = |f: usize, v: usize| if f & 1 == 1 { v as f32 } else { -(v as f32) };
            let (dx, dy, used) = match f {
                0..10 => (0.0, sign(f, ((f & 14) << 7) + b(0)), 1),
                10..20 => (sign(f, (((f - 10) & 14) << 7) + b(0)), 0.0, 1),
                20..84 => (sign(f, 1 + ((f - 20) & 48) + (b(0) >> 4)), sign(f >> 1, 1 + (((f - 20) & 12) << 2) + (b(0) & 15)), 1),
                84..120 => (sign(f, 1 + ((f - 84) / 12 << 8) + b(0)), sign(f >> 1, 1 + (((f - 84) % 12 >> 2) << 8) + b(1)), 2),
                120..124 => (sign(f, (b(0) << 4) + (b(1) >> 4)), sign(f >> 1, ((b(1) & 15) << 8) + b(2)), 3),
                _ => (sign(f, (b(0) << 8) + b(1)), sign(f >> 1, (b(2) << 8) + b(3)), 4),
            };
            data += used;
            (x, y) = (x + dx, y + dy);
            r.points.push((x, y, on));
        }
        short(&mut data); // instructions, which are for small sizes on old screens
        r
    }).collect()
}

/// Point numbers as gvar packs them; None for all of them.
fn numbers(d: &[u8], at: &mut usize, most: usize) -> Option<Vec<usize>> {
    let mut n = u8_(d, *at);
    *at += 1;
    if n & 128 != 0 {
        n = (n & 127) << 8 | u8_(d, *at);
        *at += 1;
    }
    if n == 0 {
        return None;
    }
    let (mut out, mut v) = (vec![], 0);
    while out.len() < n.min(most) && *at < d.len() {
        let c = u8_(d, *at);
        *at += 1;
        for _ in 0..(c & 127) + 1 {
            let wide = c & 128 != 0;
            v += if wide { u16_(d, *at) } else { u8_(d, *at) };
            *at += 1 + wide as usize;
            out.push(v);
        }
    }
    out.truncate(n);
    Some(out)
}

fn deltas(d: &[u8], at: &mut usize, n: usize) -> Vec<f32> {
    let mut out = vec![];
    while out.len() < n && *at < d.len() {
        let c = u8_(d, *at);
        *at += 1;
        for _ in 0..(c & 63) + 1 {
            out.push(if c & 128 != 0 {
                0.0
            } else if c & 64 != 0 {
                *at += 2;
                i16_(d, *at - 2)
            } else {
                *at += 1;
                u8_(d, *at - 1) as u8 as i8 as f32
            });
        }
    }
    out.resize(n, 0.0);
    out
}

/// Points nobody said anything about go along with the nearest ones on their contour.
fn between_moved(was: &[(f32, f32, bool)], moved: &mut [Option<(f32, f32)>], start: usize, end: usize) {
    if end >= moved.len() || start > end {
        return;
    }
    let set: Vec<usize> = (start..=end).filter(|&i| moved[i].is_some()).collect();
    for (k, &a) in set.iter().enumerate() {
        let b = set[(k + 1) % set.len()];
        let (da, db) = (moved[a].unwrap_or_default(), moved[b].unwrap_or_default());
        let one = |a: f32, b: f32, da: f32, db: f32, x: f32| {
            let (a, b, da, db) = if a <= b { (a, b, da, db) } else { (b, a, db, da) };
            if a == b {
                if da == db { da } else { 0.0 }
            } else if x <= a {
                da
            } else if x >= b {
                db
            } else {
                da + (x - a) / (b - a) * (db - da)
            }
        };
        let mut i = a;
        loop {
            i = if i == end { start } else { i + 1 };
            if i == b {
                break;
            }
            let (p, q, x) = (was[a], was[b], was[i]);
            moved[i] = Some((one(p.0, q.0, da.0, db.0, x.0), one(p.1, q.1, da.1, db.1, x.1)));
        }
    }
}

// ---------- pairs and ligatures ----------

/// Where the tables of one kind are that the named features use.
fn lookups(d: &[u8], names: &[&[u8; 4]], kind: usize, far: usize) -> Vec<usize> {
    let (features, list) = (u16_(d, 6), u16_(d, 8));
    let mut use_ = vec![];
    for k in 0..u16_(d, features) {
        let e = features + 2 + 6 * k;
        if names.iter().any(|n| d.get(e..e + 4) == Some(&n[..])) {
            let f = features + u16_(d, e + 4);
            use_.extend((0..u16_(d, f + 2).min(200)).map(|k| u16_(d, f + 4 + 2 * k)));
        }
    }
    use_.sort();
    use_.dedup();
    let mut out = vec![];
    for l in use_ {
        let at = list + u16_(d, list + 2 + 2 * l);
        for k in 0..u16_(d, at + 4).min(200) {
            let mut s = at + u16_(d, at + 6 + 2 * k);
            let mut t = u16_(d, at);
            if t == far {
                (t, s) = (u16_(d, s + 2), s + u32_(d, s + 4));
            }
            if t == kind {
                out.push(s);
            }
        }
    }
    out
}

/// Which entry of a coverage table a glyph has.
fn covered(d: &[u8], g: usize) -> Option<usize> {
    let wide = u16_(d, 0) == 2;
    let (mut a, mut b) = (0, u16_(d, 2));
    while a < b {
        let k = (a + b) / 2;
        let last = if wide { u16_(d, 6 + 6 * k) } else { u16_(d, 4 + 2 * k) };
        if last < g { a = k + 1 } else { b = k }
    }
    if a >= u16_(d, 2) {
        return None;
    }
    if wide {
        let start = u16_(d, 4 + 6 * a);
        (g >= start).then(|| u16_(d, 8 + 6 * a) + g - start)
    } else {
        (u16_(d, 4 + 2 * a) == g).then_some(a)
    }
}

fn class(d: &[u8], g: usize) -> usize {
    if u16_(d, 0) == 1 {
        let k = g.wrapping_sub(u16_(d, 2));
        return if k < u16_(d, 4) { u16_(d, 6 + 2 * k) } else { 0 };
    }
    let (mut a, mut b) = (0, u16_(d, 2));
    while a < b {
        let k = (a + b) / 2;
        if u16_(d, 6 + 6 * k) < g { a = k + 1 } else { b = k }
    }
    if a < u16_(d, 2) && u16_(d, 4 + 6 * a) <= g { u16_(d, 8 + 6 * a) } else { 0 }
}

fn pair(d: &[u8], a: usize, b: usize) -> Option<f32> {
    let k = covered(from(d, u16_(d, 2)), a)?;
    let (v1, v2) = (u16_(d, 4), u16_(d, 6));
    let size = |v: usize| 2 * v.count_ones() as usize;
    let advance = size(v1 & 3);
    let value = |at: usize| if v1 & 4 != 0 { i16_(d, at + advance) } else { 0.0 };
    if u16_(d, 0) == 1 {
        let set = u16_(d, 10 + 2 * k);
        let step = 2 + size(v1) + size(v2);
        let (mut x, mut y) = (0, u16_(d, set));
        let n = y;
        while x < y {
            let m = (x + y) / 2;
            if u16_(d, set + 2 + step * m) < b { x = m + 1 } else { y = m }
        }
        let at = set + 2 + step * x;
        return (x < n && u16_(d, at) == b).then(|| value(at + 2));
    }
    let (c1, c2) = (class(from(d, u16_(d, 8)), a), class(from(d, u16_(d, 10)), b));
    let (n1, n2) = (u16_(d, 12), u16_(d, 14));
    if c1 >= n1 || c2 >= n2 {
        return None;
    }
    // (a table that says nothing about a pair leaves it to the next one)
    Some(value(16 + (c1 * n2 + c2) * (size(v1) + size(v2)))).filter(|v| *v != 0.0)
}

fn old_pair(d: &[u8], a: usize, b: usize) -> Option<f32> {
    let want = a << 16 | b;
    let (mut x, mut y) = (0, u16_(d, 6));
    let n = y;
    while x < y {
        let m = (x + y) / 2;
        if u32_(d, 14 + 6 * m) < want { x = m + 1 } else { y = m }
    }
    (x < n && u32_(d, 14 + 6 * x) == want).then(|| i16_(d, 18 + 6 * x))
}

// ---------- CFF ----------

/// Outlines as PostScript fonts have them: small programs.
#[derive(Clone)]
struct Cff {
    glyphs: (usize, usize), // where the programs are listed, and how many there are
    shared: (usize, usize),
    own: Vec<(usize, usize)>,
    select: usize,
}

/// One entry of an index that starts at `at`.
fn entry(d: &[u8], at: usize, k: usize) -> &[u8] {
    let (n, size) = (u16_(d, at), u8_(d, at + 2));
    let off = |k: usize| (0..size).fold(0, |v, i| v << 8 | u8_(d, at + 3 + k * size + i));
    let base = at + 2 + (n + 1) * size;
    if k >= n || size > 4 { &[] } else { d.get(base + off(k)..base + off(k + 1)).unwrap_or(&[]) }
}

fn after(d: &[u8], at: usize) -> usize {
    let (n, size) = (u16_(d, at), u8_(d, at + 2));
    if n == 0 || size > 4 {
        return at + 2;
    }
    at + 2 + (n + 1) * size + (0..size).fold(0, |v, i| v << 8 | u8_(d, at + 3 + n * size + i))
}

/// The numbers a dictionary gives for one key.
fn lookup(d: &[u8], key: usize) -> Vec<f32> {
    let (mut p, mut v) = (0, vec![]);
    while p < d.len() {
        let b = u8_(d, p);
        p += 1;
        match b {
            0..=21 => {
                let k = if b == 12 {
                    p += 1;
                    1200 + u8_(d, p - 1)
                } else {
                    b
                };
                if k == key {
                    return v;
                }
                v.clear();
            }
            28 => {
                v.push(i16_(d, p));
                p += 2;
            }
            29 => {
                v.push(u32_(d, p) as u32 as i32 as f32);
                p += 4;
            }
            30 => {
                while p < d.len() && u8_(d, p) & 15 != 15 && u8_(d, p) >> 4 != 15 {
                    p += 1;
                }
                p += 1;
                v.push(0.0);
            }
            32..=246 => v.push(b as f32 - 139.0),
            247..=250 => {
                v.push((b as f32 - 247.0) * 256.0 + u8_(d, p) as f32 + 108.0);
                p += 1;
            }
            251..=254 => {
                v.push(-(b as f32 - 251.0) * 256.0 - u8_(d, p) as f32 - 108.0);
                p += 1;
            }
            _ => {}
        }
    }
    vec![]
}

struct Pen {
    x: f32,
    y: f32,
    k: f32,
    open: bool,
    stems: usize,
    stack: Vec<f32>,
    path: Vec<Seg>,
    steps: usize,
}

impl Pen {
    fn go(&mut self, dx: f32, dy: f32) -> (f32, f32) {
        (self.x, self.y) = (self.x + dx, self.y + dy);
        (self.x * self.k, -self.y * self.k)
    }
    fn start(&mut self, dx: f32, dy: f32) {
        if self.open {
            self.path.push(Seg::Close);
        }
        self.open = true;
        let (x, y) = self.go(dx, dy);
        self.path.push(Seg::Move(x, y));
        self.stack.clear();
    }
    fn line(&mut self, dx: f32, dy: f32) {
        let (x, y) = self.go(dx, dy);
        self.path.push(Seg::Line(x, y));
    }
    fn curve(&mut self, v: [f32; 6]) {
        let (a, b) = self.go(v[0], v[1]);
        let (c, d) = self.go(v[2], v[3]);
        let (e, f) = self.go(v[4], v[5]);
        self.path.push(Seg::Cubic(a, b, c, d, e, f));
    }
}

impl Cff {
    fn new(d: &[u8]) -> Option<Cff> {
        if d.len() < 8 {
            return None;
        }
        let top = after(d, u8_(d, 2));
        let texts = after(d, top);
        let shared = after(d, texts);
        let t = entry(d, top, 0);
        let one = |t: &[u8], k: usize| lookup(t, k).first().map_or(0, |x| *x as usize);
        let glyphs = one(t, 17);
        let private = |t: &[u8]| {
            let p = lookup(t, 18);
            let (size, at) = (p.first().map_or(0, |x| *x as usize), p.get(1).map_or(0, |x| *x as usize));
            let subs = one(d.get(at..at + size).unwrap_or(&[]), 19);
            if subs == 0 { (0, 0) } else { (at + subs, u16_(d, at + subs)) }
        };
        let fonts = one(t, 1236);
        let own = if fonts == 0 { vec![private(t)] } else { (0..u16_(d, fonts)).map(|k| private(entry(d, fonts, k))).collect() };
        (glyphs > 0).then(|| Cff { glyphs: (glyphs, u16_(d, glyphs)), shared: (shared, u16_(d, shared)), own, select: one(t, 1237) })
    }

    fn outline(&self, d: &[u8], g: usize, k: f32) -> Vec<Seg> {
        if g >= self.glyphs.1 {
            return vec![];
        }
        let s = from(d, self.select);
        let font = match (self.select, u8_(s, 0)) {
            (0, _) => 0,
            (_, 0) => u8_(s, 1 + g),
            _ => (0..u16_(s, 1)).find(|k| u16_(s, 6 + 3 * k) > g).map_or(0, |k| u8_(s, 5 + 3 * k)),
        };
        let mut pen = Pen { x: 0.0, y: 0.0, k, open: false, stems: 0, stack: vec![], path: vec![], steps: 0 };
        self.run(d, entry(d, self.glyphs.0, g), self.own.get(font).copied().unwrap_or((0, 0)), &mut pen, 0);
        if pen.open {
            pen.path.push(Seg::Close);
        }
        pen.path
    }

    /// Runs a program; true when the glyph is done.
    fn run(&self, d: &[u8], code: &[u8], own: (usize, usize), pen: &mut Pen, depth: u32) -> bool {
        let mut p = 0;
        while p < code.len() {
            pen.steps += 1;
            if pen.steps > 50_000 || depth > 10 {
                return true;
            }
            let b = u8_(code, p);
            p += 1;
            match b {
                28 => {
                    pen.stack.push(i16_(code, p));
                    p += 2;
                    continue;
                }
                32..=246 => {
                    pen.stack.push(b as f32 - 139.0);
                    continue;
                }
                247..=250 => {
                    pen.stack.push((b as f32 - 247.0) * 256.0 + u8_(code, p) as f32 + 108.0);
                    p += 1;
                    continue;
                }
                251..=254 => {
                    pen.stack.push(-(b as f32 - 251.0) * 256.0 - u8_(code, p) as f32 - 108.0);
                    p += 1;
                    continue;
                }
                255 => {
                    pen.stack.push(u32_(code, p) as u32 as i32 as f32 / 65536.0);
                    p += 4;
                    continue;
                }
                10 | 29 => {
                    let (at, n) = if b == 10 { own } else { self.shared };
                    let bias = if n < 1240 { 107 } else if n < 33900 { 1131 } else { 32768 };
                    let k = pen.stack.pop().unwrap_or(0.0) as i32 + bias;
                    if k >= 0 && at > 0 && self.run(d, entry(d, at, k as usize), own, pen, depth + 1) {
                        return true;
                    }
                    continue;
                }
                11 => return false,
                14 => return true,
                _ => {}
            }
            let s = std::mem::take(&mut pen.stack);
            let n = s.len();
            let v = |k: usize| s.get(k).copied().unwrap_or(0.0);
            match b {
                1 | 3 | 18 | 23 => pen.stems += n / 2,
                19 | 20 => {
                    pen.stems += n / 2;
                    p += pen.stems.div_ceil(8);
                }
                // (a width may come first)
                21 => pen.start(v(n.max(2) - 2), v(n.max(2) - 1)),
                22 => pen.start(v(n.max(1) - 1), 0.0),
                4 => pen.start(0.0, v(n.max(1) - 1)),
                5 => s.chunks_exact(2).for_each(|c| pen.line(c[0], c[1])),
                6 | 7 => s.iter().enumerate().for_each(|(k, x)| if (k % 2 == 0) == (b == 6) { pen.line(*x, 0.0) } else { pen.line(0.0, *x) }),
                8 | 24 | 25 => {
                    let lines = if b == 25 { n.saturating_sub(6) / 2 } else { 0 };
                    s[..lines * 2].chunks_exact(2).for_each(|c| pen.line(c[0], c[1]));
                    for c in s[lines * 2..].chunks_exact(6) {
                        pen.curve([c[0], c[1], c[2], c[3], c[4], c[5]]);
                    }
                    if b == 24 && n % 6 >= 2 {
                        pen.line(v(n - 2), v(n - 1));
                    }
                }
                26 | 27 => {
                    let odd = n % 4 == 1;
                    let mut first = if odd { v(0) } else { 0.0 };
                    for c in s[odd as usize..].chunks_exact(4) {
                        pen.curve(if b == 26 { [first, c[0], c[1], c[2], 0.0, c[3]] } else { [c[0], first, c[1], c[2], c[3], 0.0] });
                        first = 0.0;
                    }
                }
                30 | 31 => {
                    let mut flat = b == 31;
                    let sets = n / 4;
                    for (k, c) in s.chunks_exact(4).enumerate() {
                        let end = if k + 1 == sets && n % 4 == 1 { v(n - 1) } else { 0.0 };
                        pen.curve(if flat { [c[0], 0.0, c[1], c[2], end, c[3]] } else { [0.0, c[0], c[1], c[2], c[3], end] });
                        flat = !flat;
                    }
                }
                12 => {
                    let f = u8_(code, p);
                    p += 1;
                    match f {
                        34 => {
                            pen.curve([v(0), 0.0, v(1), v(2), v(3), 0.0]);
                            pen.curve([v(4), 0.0, v(5), -v(2), v(6), 0.0]);
                        }
                        35 => {
                            pen.curve([v(0), v(1), v(2), v(3), v(4), v(5)]);
                            pen.curve([v(6), v(7), v(8), v(9), v(10), v(11)]);
                        }
                        36 => {
                            pen.curve([v(0), v(1), v(2), v(3), v(4), 0.0]);
                            pen.curve([v(5), 0.0, v(6), v(7), v(8), -(v(1) + v(3) + v(7))]);
                        }
                        37 => {
                            let (dx, dy) = (v(0) + v(2) + v(4) + v(6) + v(8), v(1) + v(3) + v(5) + v(7) + v(9));
                            pen.curve([v(0), v(1), v(2), v(3), v(4), v(5)]);
                            let (x, y) = if dx.abs() > dy.abs() { (v(10), -dy) } else { (-dx, v(10)) };
                            pen.curve([v(6), v(7), v(8), v(9), x, y]);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_web_fonts_draw_like_open_ones() {
        // the built-in fonts as web fonts, and as they are in the program
        let packed: [&[u8]; 5] = [include_bytes!("fonts/sans.woff2"), include_bytes!("fonts/sans-bold.woff2"), include_bytes!("fonts/serif.woff2"), include_bytes!("fonts/serif-bold.woff2"), include_bytes!("fonts/mono.woff2")];
        for (k, p) in packed.iter().enumerate() {
            let (a, b) = (Font::load(p).unwrap(), Font::load(crate::goods::font(k)).unwrap());
            for c in (' '..='~').chain("\u{e9}\u{df}\u{2013}\u{201c}\u{2026}\u{20ac}".chars()) {
                let (g, h) = (a.glyph(c), b.glyph(c));
                assert_eq!((g, a.advance(g)), (h, b.advance(h)), "{k} {c}");
                assert_eq!(format!("{:?}", a.outline(g)), format!("{:?}", b.outline(h)), "{k} {c}");
                assert!(c == ' ' || g > 0 && !a.outline(g).is_empty(), "{k} {c}");
            }
            // (a font cut short or broken is refused, or drawn as far as it goes)
            for n in (0..p.len()).step_by(97) {
                let mut odd = p.to_vec();
                odd[n] ^= 0x55;
                for f in [Font::load(&p[..n]), Font::load(&odd)].into_iter().flatten() {
                    ('a'..='z').for_each(|c| drop(f.outline(f.glyph(c))));
                }
            }
        }
    }
}
