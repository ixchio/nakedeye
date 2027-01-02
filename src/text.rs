// Which font each letter comes from, and how wide words are.
use crate::css::{self, Face};
use crate::font::Font;
use crate::style::{K, Style};
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    pub c: char,
    pub face: u16,
    pub id: u16,
    pub adv: f32,
}

/// A font at one weight, ready to draw.
pub struct Type {
    pub font: Font,
    pub bold: bool, // drawn heavier than it is
    pub slant: bool,
    of: (usize, u16, u16),
}

struct Offer {
    family: String,
    weight: (f32, f32),
    italic: bool,
    range: Vec<(u32, u32)>,
    url: Rc<str>,
    font: Option<Font>,
}

/// The fonts for one look: letters come from the first that has them.
pub struct Set {
    of: (Rc<str>, u16, bool, u16),
    list: Vec<(u16, Vec<(u32, u32)>)>,
    pub up: f32, // above and below the line, and the space between lines, in pixels
    pub down: f32,
    pub gap: f32,
    pub ex: f32,
    pub space: f32,
    pub line_at: f32,
    pub line_w: f32,
}

#[derive(Default)]
pub struct Fonts {
    offers: Vec<Offer>,
    pub types: Vec<Type>,
    sets: Vec<Rc<Set>>,
    own: usize, // the first of the built-in ones
    pub plain: bool, // two or three letters don't become one shape: who copies the text wants all of them
    files: Option<Vec<(PathBuf, usize)>>, // fonts of this computer, best first, and which offer each is by now
    spare: Vec<(u32, Option<usize>)>, // which offer has letters like these
}

const OWN: [(&str, f32, &[u8]); 5] = [
    ("sans", 400.0, include_bytes!("fonts/sans.woff2")),
    ("sans", 700.0, include_bytes!("fonts/sans-bold.woff2")),
    ("serif", 400.0, include_bytes!("fonts/serif.woff2")),
    ("serif", 700.0, include_bytes!("fonts/serif-bold.woff2")),
    ("mono", 400.0, include_bytes!("fonts/mono.woff2")),
];

/// The built-in font that stands for a name every computer knows.
fn stand_in(name: &str) -> Option<&'static str> {
    Some(match name {
        "sans-serif" | "system-ui" | "ui-sans-serif" | "-apple-system" | "blinkmacsystemfont" | "arial" | "helvetica" | "helvetica neue" | "segoe ui" | "verdana" | "tahoma" | "liberation sans" | "ui-rounded" => "sans",
        "monospace" | "ui-monospace" | "courier" | "courier new" | "consolas" | "menlo" | "monaco" | "sfmono-regular" | "liberation mono" => "mono",
        "serif" | "ui-serif" | "times" | "times new roman" | "georgia" | "cambria" | "liberation serif" => "serif",
        _ => return None,
    })
}

fn within(range: &[(u32, u32)], c: char) -> bool {
    range.is_empty() || range.iter().any(|r| (r.0..=r.1).contains(&(c as u32)))
}

/// Signs that steer the letters around them and have no shape of their own.
fn silent(c: char) -> bool {
    matches!(c as u32, 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x206f | 0xfe00..=0xfe0f | 0xfeff | 0xad) || c.is_control()
}

/// Signs that are meant to be colorful pictures, even if a font has them as letters.
fn emoji(c: char) -> bool {
    matches!(c as u32, 0x1f000.. | 0x231a..=0x231b | 0x23e9..=0x23f3 | 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267f | 0x2693 | 0x26a1 | 0x26aa..=0x26ab
        | 0x26bd..=0x26be | 0x26c4..=0x26c5 | 0x26ce | 0x26d4 | 0x26ea | 0x26f2..=0x26f5 | 0x26fa | 0x26fd | 0x2705 | 0x270a..=0x270b | 0x2728
        | 0x274c | 0x274e | 0x2753..=0x2757 | 0x2795..=0x2797 | 0x27b0 | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55)
}

/// The fonts of this computer: plain ones first.
fn installed() -> Vec<(PathBuf, usize)> {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let mut dirs: Vec<PathBuf> = if cfg!(windows) {
        vec![(var("WINDIR") + "\\Fonts").into(), (var("LOCALAPPDATA") + "\\Microsoft\\Windows\\Fonts").into()]
    } else if cfg!(target_os = "macos") {
        vec!["/System/Library/Fonts".into(), "/Library/Fonts".into(), (var("HOME") + "/Library/Fonts").into()]
    } else {
        vec!["/usr/share/fonts".into(), "/usr/local/share/fonts".into(), (var("HOME") + "/.local/share/fonts").into(), (var("HOME") + "/.fonts").into()]
    };
    let (mut all, mut left) = (vec![], 5000);
    while let Some(d) = dirs.pop() {
        for p in std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()) {
            left -= 1;
            if left < 0 {
                break;
            }
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            if name.ends_with(".ttf") || name.ends_with(".ttc") || name.ends_with(".otf") {
                // (two fonts have something for every letter, and it's not good to look at)
                let odd = ["bold", "italic", "oblique", "light", "thin", "black", "mono", "serif", "cond", "medium", "heavy"].iter().filter(|w| name.contains(*w)).count();
                all.push((odd + name.contains("unifont") as usize * 20 + name.contains("lastresort") as usize * 30, !name.contains("noto"), name, p));
            } else if p.is_dir() {
                dirs.push(p);
            }
        }
    }
    all.sort();
    all.into_iter().map(|f| (f.3, usize::MAX)).collect()
}

impl Fonts {
    pub fn new(faces: &[Face]) -> Fonts {
        let mut f = Fonts::default();
        for one in faces {
            if let Some(url) = one.urls.first() {
                f.offers.push(Offer { family: one.family.clone(), weight: one.weight, italic: one.italic, range: one.range.clone(), url: url.as_str().into(), font: None });
            }
        }
        f.own = f.offers.len();
        for (name, w, _) in OWN {
            f.offers.push(Offer { family: name.into(), weight: (w, w), italic: false, range: vec![], url: "".into(), font: None });
        }
        f
    }

    /// The offers of a family that come closest to a weight (several when each has its own letters).
    fn close(&self, family: &str, s: &Style, own: bool) -> Vec<usize> {
        let w = s.weight;
        let far = |k: usize| {
            let o = &self.offers[k];
            let (lo, hi) = o.weight;
            let (thin, heavy) = (w - hi, lo - w);
            let miss = if lo <= w && w <= hi {
                0.0
            } else if w > 500.0 {
                if heavy > 0.0 { heavy } else { 1000.0 + thin }
            } else if w < 400.0 {
                if thin > 0.0 { thin } else { 1000.0 + heavy }
            } else if heavy > 0.0 {
                if lo <= 500.0 { heavy } else { 2000.0 + heavy }
            } else {
                1000.0 + thin
            };
            miss + if o.italic != s.italic { 10_000.0 } else { 0.0 }
        };
        let range = if own { self.own..self.offers.len() } else { 0..self.own };
        let all: Vec<(usize, f32)> = range.filter(|&k| self.offers[k].family == family).map(|k| (k, far(k))).collect();
        let best = all.iter().fold(f32::MAX, |a, b| a.min(b.1));
        all.into_iter().filter(|x| x.1 == best).map(|x| x.0).collect()
    }

    fn names(s: &Style) -> Vec<String> {
        css::split(&s.family, b',').into_iter().map(|n| css::unquote(n).trim().to_string()).collect()
    }

    /// Adds the addresses of the fonts that these letters need.
    pub fn want(&self, s: &Style, text: &str, out: &mut Vec<Rc<str>>) {
        let all: Vec<usize> = Fonts::names(s).iter().take_while(|n| stand_in(n).is_none()).flat_map(|n| self.close(n, s, false)).collect();
        if all.is_empty() {
            return;
        }
        let mut seen = 0u128;
        for c in text.chars() {
            if c.is_ascii() {
                if seen >> c as u32 & 1 == 1 {
                    continue;
                }
                seen |= 1 << c as u32;
            }
            if let Some(&k) = all.iter().find(|&&k| within(&self.offers[k].range, c)) {
                let o = &self.offers[k];
                if o.font.is_none() && !out.contains(&o.url) {
                    out.push(o.url.clone());
                }
            }
        }
    }

    pub fn got(&mut self, url: &str, data: &[u8]) {
        let Some(font) = Font::load(data) else { return };
        for o in self.offers[..self.own].iter_mut().filter(|o| *o.url == *url) {
            o.font = Some(font.clone());
        }
        self.sets.clear();
    }

    /// A letter that neither the page's fonts nor the built-in ones have, from a font of this computer.
    fn help(&mut self, c: char, color: bool, s: &Style) -> Option<(u16, usize)> {
        let like = (c as u32 >> 7) << 1 | color as u32;
        let has = |f: &Fonts, k: usize| f.offers.get(k).and_then(|o| o.font.as_ref()).is_some_and(|f| f.glyph(c) != 0);
        let mut known = self.spare.iter().filter(|x| x.0 == like).peekable();
        let mut k = known.clone().find_map(|x| x.1.filter(|k| has(self, *k)));
        // (where one letter of a kind isn't found, the others aren't either; and the search ends at some point)
        if k.is_none() && known.all(|x| x.1.is_some()) && self.spare.len() < 60 {
            let files = self.files.get_or_insert_with(installed);
            let bright = |p: &PathBuf| p.to_string_lossy().to_ascii_lowercase().contains("emoji");
            let offers = &self.offers;
            let has = |f: &(PathBuf, usize)| offers.get(f.1).and_then(|o| o.font.as_ref()).map_or_else(|| Font::knows(&f.0, c), |f| f.glyph(c) != 0);
            let at = [color, !color].iter().find_map(|b| files.iter().position(|f| bright(&f.0) == *b && has(f)));
            k = at.and_then(|at| {
                if files[at].1 == usize::MAX {
                    let font = Font::load(&std::fs::read(&files[at].0).ok()?)?;
                    files[at].1 = self.offers.len();
                    self.offers.push(Offer { family: String::new(), weight: (400.0, 400.0), italic: false, range: vec![], url: "".into(), font: Some(font) });
                }
                Some(files[at].1)
            });
            self.spare.push((like, k));
        }
        let t = self.ready(k?, s)?;
        Some((t, self.types[t as usize].font.glyph(c)))
    }

    fn ready(&mut self, k: usize, s: &Style) -> Option<u16> {
        if k >= self.own && self.offers[k].font.is_none() {
            self.offers[k].font = Font::load(OWN[k - self.own].2);
        }
        let o = &self.offers[k];
        let font = o.font.as_ref()?;
        let weight = if font.variable() { s.weight.clamp(o.weight.0, o.weight.1.max(o.weight.0)) } else { o.weight.0 };
        let size = if font.sized() { s.size } else { 0.0 };
        let of = (k, weight as u16, size as u16);
        let (bold, slant) = (s.weight >= 600.0 && o.weight.1 < 600.0, s.italic && !o.italic);
        if let Some(t) = self.types.iter().position(|t| t.of == of && t.bold == bold && t.slant == slant) {
            return Some(t as u16);
        }
        let mut font = font.clone();
        font.vary(weight, s.size);
        self.types.push(Type { font, bold, slant, of });
        Some(self.types.len() as u16 - 1)
    }

    pub fn set(&mut self, s: &Style) -> Rc<Set> {
        let of = (s.family.clone(), s.weight as u16, s.italic, (s.size * 8.0) as u16);
        if let Some(x) = self.sets.iter().find(|x| x.of == of) {
            return x.clone();
        }
        let mut list: Vec<(u16, Vec<(u32, u32)>)> = vec![];
        let mut own = None;
        for n in Fonts::names(s) {
            let near = self.close(&n, s, false);
            if near.is_empty() && own.is_none() {
                own = stand_in(&n);
                for k in own.map(|n| self.close(n, s, true)).unwrap_or_default() {
                    list.extend(self.ready(k, s).map(|t| (t, vec![])));
                }
            }
            for k in near {
                if let Some(t) = self.ready(k, s) {
                    list.push((t, self.offers[k].range.clone()));
                }
            }
        }
        if own.is_none() {
            let f = &s.family;
            let name = if ["mono", "code", "courier"].iter().any(|w| f.contains(w)) { "mono" } else if f.contains("sans") { "sans" } else { "serif" };
            for k in self.close(name, s, true) {
                list.extend(self.ready(k, s).map(|t| (t, vec![])));
            }
        }
        if own != Some("sans") {
            for k in self.close("sans", s, true) {
                list.extend(self.ready(k, s).map(|t| (t, vec![])));
            }
        }
        // the first font with a space in it says how high lines are
        let first = list.iter().find(|l| within(&l.1, ' ')).or(list.first()).map_or(0, |l| l.0 as usize);
        let Some(t) = self.types.get(first) else {
            return Rc::new(Set { of, list, up: s.size, down: 0.2 * s.size, gap: 0.0, ex: 0.5 * s.size, space: 0.25 * s.size, line_at: 0.1, line_w: 0.05 });
        };
        let f = &t.font;
        let x = f.outline(f.glyph('x')).iter().fold(0.0f32, |a, s| if let crate::font::Seg::Line(_, y) | crate::font::Seg::Quad(.., y) | crate::font::Seg::Cubic(.., y) = s { a.min(*y) } else { a });
        let set = Rc::new(Set {
            of,
            up: (f.ascent * s.size).round(),
            down: (f.descent * s.size).round(),
            gap: f.gap * s.size,
            ex: if x < 0.0 { -x * s.size } else { 0.5 * s.size },
            space: f.advance(f.glyph(' ')) * s.size,
            line_at: f.line_at,
            line_w: f.line_w,
            list,
        });
        self.sets.push(set.clone());
        set
    }

    pub fn shape(&mut self, s: &Style, text: &str) -> Vec<Glyph> {
        let set = self.set(s);
        let mut out: Vec<Glyph> = Vec::with_capacity(text.len());
        let mut last = 0;
        let mut all = text.chars();
        while let Some(c) = all.next() {
            // (what joins several emoji to one is part of it, if their font knows it)
            let joint = out.last().and_then(|g| self.types.get(g.face as usize).filter(|t| t.font.colorful).map(|t| (g.face, t.font.glyph(c))));
            if let (Some((face, id)), '\u{200d}' | '\u{fe0f}' | '\u{20e3}') = (joint, c) {
                if c != '\u{fe0f}' && id != 0 {
                    out.push(Glyph { c, face, id: id as u16, adv: 0.0 });
                }
                continue;
            }
            if silent(c) {
                out.push(Glyph { c, face: u16::MAX, id: 0, adv: 0.0 });
                continue;
            }
            let like = if c == '\u{a0}' || c == '\t' { ' ' } else { c };
            let has = |k: &usize| {
                let (t, range) = &set.list[*k];
                within(range, like).then(|| self.types[*t as usize].font.glyph(like)).filter(|g| *g != 0).map(|g| (*k, *t, g))
            };
            // (most letters come from the font the last one came from, unless an earlier one has them)
            let color = emoji(c) || all.as_str().starts_with(if c.is_ascii() { "\u{fe0f}\u{20e3}" } else { "\u{fe0f}" });
            let mut got = (0..set.list.len()).find_map(|k| has(&k));
            // (a font that the page brings along comes first)
            if (color || !c.is_ascii()) && got.is_none_or(|g| color && self.types[g.1 as usize].of.0 >= self.own) {
                got = self.help(c, color, s).map(|(t, g)| (last, t, g)).or(got);
            }
            let (k, face, id) = got.unwrap_or((last, set.list.get(last).map_or(u16::MAX, |l| l.0), 0));
            last = k;
            let adv = match self.types.get(face as usize) {
                Some(t) if id != 0 => t.font.advance(id) * s.size,
                _ => if (c as u32) < 0x1100 { 0.6 * s.size } else { s.size },
            };
            out.push(Glyph { c, face: if id == 0 { u16::MAX } else { face }, id: id as u16, adv });
        }
        let mut k = 0;
        while k < out.len() {
            let g = out[k];
            let Some(t) = self.types.get(g.face as usize) else {
                k += 1;
                continue;
            };
            let end = k + out[k..].iter().take_while(|x| x.face == g.face).count();
            if s.letter == 0.0 && !s.apart && t.font.joins() {
                let mut ids: Vec<usize> = out[k..end].iter().map(|g| g.id as usize).collect();
                let (mut from, mut to) = (0, k);
                while from < ids.len() {
                    let (id, n) = t.font.ligature(&ids[from..(from + 40).min(ids.len())]).filter(|l| l.1 > 3 || !self.plain || t.font.colorful).unwrap_or((ids[from], 1));
                    let adv = if n > 1 { t.font.advance(id) * s.size } else { out[k + from].adv };
                    out[to] = Glyph { id: id as u16, adv, ..out[k + from] };
                    ids[to - k] = id;
                    (from, to) = (from + n, to + 1);
                }
                out.drain(to..end);
                k = self.kern(&mut out, k, to, s);
            } else {
                k = self.kern(&mut out, k, end, s);
            }
        }
        if s.letter != 0.0 || s.word != 0.0 {
            for g in out.iter_mut().filter(|g| !silent(g.c)) {
                g.adv += s.letter + if matches!(g.c, ' ' | '\u{a0}') { s.word } else { 0.0 };
            }
        }
        out
    }

    fn kern(&self, out: &mut [Glyph], from: usize, to: usize, s: &Style) -> usize {
        let f = &self.types[out[from].face as usize].font;
        if f.kerned() {
            for k in from..to.max(1) - 1 {
                out[k].adv += f.kern(out[k].id as usize, out[k + 1].id as usize) * s.size;
            }
        }
        to
    }

    /// How far a line reaches above and below where its letters stand.
    pub fn strut(&mut self, s: &Style) -> (f32, f32) {
        let m = self.set(s);
        let h = s.line_px(m.up + m.down + m.gap.round());
        let up = m.up + ((h - m.up - m.down) / 2.0).floor();
        (up, h - up)
    }
}

/// The letters as `text-transform` wants them.
pub fn cased(t: &str, case: K, start: bool) -> String {
    match case {
        K::Upper => t.to_uppercase(),
        K::Lower => t.to_lowercase(),
        K::Capital => {
            let mut begin = start;
            let mut out = String::with_capacity(t.len());
            for c in t.chars() {
                if begin && c.is_alphanumeric() { out.extend(c.to_uppercase()) } else { out.push(c) }
                begin = !(c.is_alphanumeric() || matches!(c, '\'' | '’' | '_'));
            }
            out
        }
        _ => t.into(),
    }
}
