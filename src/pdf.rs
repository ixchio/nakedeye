// The page as a PDF file. Letters stay letters, in fonts with just the shapes they need; links work;
// and no line is cut in two where a sheet ends. What nobody can see on the page is not in it.
use crate::css::{Color, view_w};
use crate::font::Seg;
use crate::image;
use crate::layout::{Kind, NONE, What};
use crate::pack::{self, Png};
use crate::paint::{ALL, Brush, Filter, Ink, Op, Painter, Ready, Rect, Tile};
use crate::raster::{self, Area, Px, Turn, meet, then, to, void, zoom};
use crate::style::{K, Style};
use std::rc::Rc;

/// How wide the window is for it: enough for the layout of a big screen, and letters that can be read.
pub const WIDE: u32 = 1024;
/// How much bigger than the page everything is drawn, so that what goes in as a picture is sharp.
pub const FINE: f32 = 2.0;
/// A4, in points.
const SHEET: (f32, f32) = (595.28, 841.89);
/// Room above and below what is on a sheet, in pixels of the page.
const TOP: f32 = 30.0;
const LOW: f32 = 44.0;
const MOST: usize = 500;
/// And how many pixels all together of what goes in as a picture of itself: 25 sheets full of it, or 100 of
/// what has no edges.
const PHOTOS: i64 = 150_000_000;

/// Where a link leads: how far down this page, or to another.
#[derive(Clone, PartialEq)]
enum Goal {
    Here(f32),
    Away(String),
}

/// Letters of one font: the glyphs with what they stand for and how wide they are (of 1000).
struct Used {
    face: u16,
    all: Vec<(u16, char, i32)>,
}

struct Pdf<'a, 'b> {
    p: &'a Painter<'b>,
    out: Vec<u8>,
    at: Vec<usize>, // where each object is
    fonts: Vec<Used>,
    pics: Vec<(Rc<str>, usize, usize)>,
    drawn: Vec<usize>,
    clear: [bool; 256],
    left: i64, // how many pixels may still go in
    ready: Ready,
}

/// A number with no more digits than it takes, and a space.
fn num(out: &mut String, v: f64) {
    let n = (v.abs() * 1e5 + 0.5) as u64;
    if v < 0.0 && n > 0 {
        out.push('-');
    }
    out.push_str(&(n / 100_000).to_string());
    if n % 100_000 > 0 {
        out.push('.');
        out.push_str((n % 100_000 + 100_000).to_string()[1..].trim_end_matches('0'));
    }
    out.push(' ');
}

fn put(out: &mut String, all: &[f32], what: &str) {
    all.iter().for_each(|v| num(out, *v as f64));
    out.push_str(what);
    out.push('\n');
}

/// Adds some text with a number in the place of each `#`.
fn say(out: &mut String, what: &str, with: &[usize]) {
    for (k, part) in what.split('#').enumerate() {
        if let Some(v) = k.checked_sub(1).and_then(|k| with.get(k)) {
            num(out, *v as f64);
        }
        out.push_str(part);
    }
}

fn hex(out: &mut String, n: usize) {
    for k in [12, 8, 4, 0] {
        out.push(b"0123456789ABCDEF"[n >> k & 15] as char);
    }
}

/// Text outside of the pages: for titles and such.
fn words(out: &mut String, t: &str) {
    out.push_str("<FEFF");
    t.encode_utf16().for_each(|c| hex(out, c as usize));
    out.push('>');
}

/// Goes along an outline: moves (0), lines (1) and curves (2) with their points, and where it closes (3).
fn walk(path: &[Seg], go: &mut dyn FnMut(usize, &[(f32, f32)])) {
    let mut last = (0.0, 0.0);
    for s in path {
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 + (b.0 - a.0) * 2.0 / 3.0, a.1 + (b.1 - a.1) * 2.0 / 3.0);
        let (kind, n, p) = match *s {
            Seg::Move(x, y) => (0, 1, [(x, y); 3]),
            Seg::Line(x, y) => (1, 1, [(x, y); 3]),
            Seg::Quad(a, b, x, y) => (2, 3, [near(last, (a, b)), near((x, y), (a, b)), (x, y)]),
            Seg::Cubic(a, b, c, d, x, y) => (2, 3, [(a, b), (c, d), (x, y)]),
            Seg::Close => (3, 0, [last; 3]),
        };
        if kind < 3 {
            last = (p[n - 1].0, p[n - 1].1);
        }
        go(kind, &p[..n]);
    }
}

fn trace(out: &mut String, path: &[Seg], m: &Turn) {
    walk(path, &mut |kind, points| {
        for p in points {
            let p = to(m, *p);
            num(out, (p.0 * 100.0).round() as f64 / 100.0);
            num(out, (p.1 * 100.0).round() as f64 / 100.0);
        }
        out.push_str(["m\n", "l\n", "c\n", "h\n"][kind]);
    });
}

/// Half as wide and half as high.
fn half(px: &[Px], w: usize) -> Vec<Px> {
    let at = |i: usize, k: usize| px.get(i).map_or(0, |p| p[k] as u32);
    (0..px.len() / 4).map(|n| {
        let i = n / (w / 2) * w * 2 + n % (w / 2) * 2;
        [0, 1, 2, 3].map(|k| ((at(i, k) + at(i + 1, k) + at(i + w, k) + at(i + w + 1, k)) / 4) as u8)
    }).collect()
}

impl Pdf<'_, '_> {
    /// Keeps a number for an object.
    fn id(&mut self) -> usize {
        self.at.push(0);
        self.at.len()
    }

    fn object(&mut self, id: usize, body: &str, data: Option<&[u8]>) {
        self.at[id - 1] = self.out.len();
        let mut head = String::new();
        say(&mut head, "#0 obj\n<<", &[id]);
        head.push_str(body);
        if let Some(d) = data {
            say(&mut head, "/Length #", &[d.len()]);
        }
        head.push_str(">>");
        self.out.extend(head.bytes());
        if let Some(d) = data {
            self.out.extend(b"stream\n");
            self.out.extend(d);
            self.out.extend(b"\nendstream");
        }
        self.out.extend(b"\nendobj\n");
    }

    fn stream(&mut self, head: &str, data: &[u8]) -> usize {
        let id = self.id();
        self.object(id, head, Some(data));
        id
    }

    fn packed(&mut self, head: &str, data: &[u8]) -> usize {
        self.stream(&[head, "/Filter/FlateDecode"].concat(), &pack::zlib(data))
    }

    // ---------- pictures ----------

    /// Pixels, with how much each of them covers.
    fn pixels(&mut self, w: usize, h: usize, px: &[Px]) -> usize {
        let mut head = String::new();
        if px.iter().any(|p| p[3] < 255) {
            let a: Vec<u8> = px.iter().map(|p| p[3]).collect();
            let mut size = String::new();
            say(&mut size, "/Subtype/Image/BitsPerComponent 8/ColorSpace/DeviceGray/Width #/Height #", &[w, h]);
            let mask = self.packed(&size, &a);
            say(&mut head, "/SMask #0 R", &[mask]);
        }
        let full: Vec<Px> = px.iter().map(|p| [0, 1, 2, 3].map(|k| (p[k] as u32 * 255).checked_div(p[3] as u32).unwrap_or(0).min(255) as u8)).collect();
        // one color takes one pixel
        let strong = px.iter().zip(&full).max_by_key(|p| p.0[3]).map_or([0; 4], |p| *p.1);
        let flat = full.iter().zip(px).all(|(c, p)| (0..3).all(|k| c[k].abs_diff(strong[k]) as u32 * p[3] as u32 <= 765));
        let (w, h, full) = if flat { (1, 1, vec![strong]) } else { (w, h, full) };
        // (a PNG file holds the pixels the way a PDF takes them)
        let mut png = Png::new(w, h);
        full.chunks(w * 64).for_each(|rows| png.rows(rows.to_vec()));
        let (png, mut i, mut data) = (png.end(), 8, vec![]);
        while let Some(n) = png.get(i..i + 4).map(|n| n.iter().fold(0, |a, b| a << 8 | *b as usize)) {
            if png.get(i + 4) == Some(&b'I') && png.get(i + 5) == Some(&b'D') {
                data.extend(png.get(i + 8..i + 8 + n).unwrap_or(&[]));
            }
            i += n + 12;
        }
        say(&mut head, "/Subtype/Image/BitsPerComponent 8/ColorSpace/DeviceRGB/Filter/FlateDecode/DecodeParms<</Predictor 15/Colors 3/Columns #>>/Width #/Height #", &[w, w, h]);
        let id = self.stream(&head, &data);
        self.drawn.push(id);
        id
    }

    /// A picture of the page, which is this big in it.
    fn pic(&mut self, url: &Rc<str>, w: f32, h: f32) -> Option<usize> {
        let data = self.p.album.data(url)?;
        let size = image::size(&data);
        let (real, tall) = (size[0].unwrap_or(w * 3.0), size[1].unwrap_or(h * 3.0));
        // (a photo that isn't far too big goes in as it is)
        let kinds = if data.starts_with(b"\xff\xd8") && real < w * 4.0 + 400.0 { image::parts(&data) } else { 0 };
        let jpeg = kinds == 1 || kinds == 3;
        let fit = |real: f32, w: f32| if jpeg { real } else { real.min((w * 2.0).ceil()).max(1.0) } as usize;
        let (w, h) = (fit(real, w), fit(tall, h));
        if let Some(got) = self.pics.iter().find(|p| p.0 == *url && p.1 == w) {
            return Some(got.2);
        }
        let id = if jpeg {
            let mut head = String::new();
            say(&mut head, "/Subtype/Image/BitsPerComponent 8/Filter/DCTDecode/Width #/Height #/ColorSpace/Device", &[w, h]);
            let id = self.stream(&[&*head, if kinds == 1 { "Gray" } else { "RGB" }].concat(), &data);
            self.drawn.push(id);
            id
        } else {
            let b = self.p.album.at(url, w, h)?;
            self.pixels(b.w, b.h, &b.px)
        };
        self.pics.push((url.clone(), w, id));
        Some(id)
    }

    /// What is too much for a PDF goes in as a picture of it, where it is on the sheet.
    fn photo(&mut self, from: usize, end: usize, area: Area, soft: bool, out: &mut String) {
        let area = [area[0] & !1, area[1] & !1, (area[2] + 1) & !1, (area[3] + 1) & !1];
        if void(area) {
            return;
        }
        let p = self.p;
        let brush = Brush { list: &p.list, tree: p.tree, album: p.album, film: 0 };
        let w = (area[2] - area[0]) as usize;
        self.left -= w as i64 * (area[3] - area[1]) as i64 / if soft { 4 } else { 1 };
        if self.left < 0 {
            return;
        }
        // (what has no edges is as good with fewer pixels)
        if let (Some(Op::Shape { ink, .. }), true) = (p.list.items.get(from).map(|i| &i.op), soft) {
            let c = brush.flood(area.map(|v| v / 2), ink, &then(&[0.5, 0.0, 0.0, 0.5, 0.0, 0.0], &p.list.turns[p.list.items[from].turn]));
            return self.place(area, w / 2, &c.px, out);
        }
        let c = brush.part(from, end, area, [0; 4], self.ready.again());
        if soft { self.place(area, w / 2, &half(&c.px, w), out) } else { self.place(area, w, &c.px, out) }
    }

    fn place(&mut self, area: Area, w: usize, px: &[Px], out: &mut String) {
        let id = self.pixels(w, px.len() / w, px);
        out.push_str("q ");
        put(out, &[(area[2] - area[0]) as f32, 0.0, 0.0, (area[1] - area[3]) as f32, area[0] as f32, area[3] as f32], "cm");
        say(out, "/X#Do Q\n", &[id]);
    }

    // ---------- letters ----------

    fn glyph(&mut self, face: u16, id: u16, c: char, w: f32) -> (usize, usize, i32) {
        let f = self.fonts.iter().position(|f| f.face == face).unwrap_or_else(|| {
            self.fonts.push(Used { face, all: vec![(0, '\u{fffd}', 1000)] });
            self.fonts.len() - 1
        });
        let all = &mut self.fonts[f].all;
        // (one shape can stand for several letters)
        let n = all.iter().position(|g| g.0 == id && g.1 == c).unwrap_or_else(|| {
            all.push((id, c, (w * 1000.0).round() as i32));
            all.len() - 1
        });
        (f, n, all[n].2)
    }

    /// `seen`: whether they show, or are only there to be found.
    /// Writes letters, and tells where those that are little pictures go.
    fn letters(&mut self, run: usize, span: (usize, usize), wider: f32, at: (f32, f32), m: &Turn, seen: bool, out: &mut String) -> Vec<Area> {
        let mut pics = vec![];
        let r = &self.p.tree.runs[run];
        let (size, mut x) = (r.style.size.max(0.01), at.0);
        let all = r.glyphs.get(span.0..span.1).unwrap_or(&[]);
        for part in all.chunk_by(|a, b| a.face == b.face) {
            let t = self.p.tree.fonts.types.get(part[0].face as usize);
            let drawn = seen && t.is_some_and(|t| t.font.colorful);
            let seen = seen && !drawn;
            let (bold, slant) = t.map_or((false, false), |t| (t.bold && seen, t.slant));
            let (from, mut pen, mut line, mut font) = (x, x, String::from("<"), None);
            for g in part {
                let here = x;
                x += g.adv + if matches!(g.c, ' ' | '\u{a0}') { wider } else { 0.0 };
                if g.c.is_control() || (t.is_none() && g.adv == 0.0) {
                    continue;
                }
                let c = if g.c.is_whitespace() { ' ' } else { g.c };
                let own = t.map_or((g.adv - r.style.letter) / size, |t| t.font.advance(g.id as usize));
                let (f, n, w) = self.glyph(g.face, g.id, c, own);
                // where the letters would drift away from their places, they are moved back
                let off = (pen - here) / size * 1000.0;
                if off.abs() >= 3.0 {
                    line.push('>');
                    num(&mut line, off.round() as f64);
                    line.push('<');
                    pen = here;
                }
                font = Some(f);
                hex(&mut line, n);
                pen += w as f32 * size / 1000.0 + r.style.letter;
            }
            let Some(f) = font else { continue };
            if drawn {
                let [top, low] = [at.1 - size * 1.2, at.1 + size * 0.4];
                pics.push(raster::reach(&[Seg::Move(from, top), Seg::Line(x, top), Seg::Line(x, low), Seg::Line(from, low)], m, ALL));
            }
            if bold {
                put(out, &[size * zoom(m) / 28.0], "w 2 Tr");
            } else if !seen {
                out.push_str("3 Tr\n");
            }
            put(out, &[r.style.letter / size], "Tc");
            say(out, "BT /F#1 Tf ", &[f]);
            put(out, &then(m, &[size, 0.0, if slant { size / 4.0 } else { 0.0 }, -size, from, at.1]), "Tm [");
            out.push_str(&line);
            out.push_str(if bold || !seen { ">]TJ ET 0 Tr\n" } else { ">]TJ ET\n" });
        }
        pics
    }

    // ---------- what is on a sheet ----------

    fn items(&mut self, mut i: usize, end: usize, sheet: Area, clips: &[Area], out: &mut String) {
        let p = self.p;
        let list = &p.list;
        let (mut now, mut ink, mut alpha) = (None, None, 255);
        while i < end {
            let (it, here) = (&list.items[i], i);
            i += 1;
            let seen = meet(meet(it.area, sheet), clips[it.clip]);
            let m = list.turns[it.turn];
            // whatever reaches over the end of a sheet is cut there, except for letters
            let mut cut = (it.clip, it.area[1] < sheet[1] || it.area[3] > sheet[3]);
            let (mut last, mut plain) = (i, true);
            match &it.op {
                Op::Begin(end, _) => {
                    last = *end;
                    let Some(Op::End { filters, .. }) = list.items.get(last).map(|i| &i.op) else { continue };
                    if void(meet(it.area, sheet)) {
                        i = last + 1;
                        continue;
                    }
                    plain = filters.iter().all(|f| matches!(f, Filter::Alpha(_))) && !list.items[i..last].iter().any(|i| matches!(i.op, Op::End { cut: true, .. }));
                    if plain && filters.is_empty() {
                        continue;
                    }
                    cut = (list.items[last].clip, true);
                }
                Op::End { .. } => continue,
                Op::Text { run, from, to: upto, wider: gap, at, .. } => {
                    let r = &p.tree.runs[*run];
                    let size = r.style.size;
                    let w: f32 = r.glyphs.get(*from..*upto).unwrap_or(&[]).iter().map(|g| g.adv + if g.c == ' ' { *gap } else { 0.0 }).sum();
                    let [x, y] = [at.0, at.1 - size * 0.8];
                    let tight = raster::reach(&[Seg::Move(x, y), Seg::Line(x + w, y), Seg::Line(x + w, y + size), Seg::Line(x, y + size)], &m, ALL);
                    let middle = (tight[1] + tight[3]) / 2;
                    if middle < sheet[1] || middle >= sheet[3] || void(meet(tight, clips[it.clip])) || tight[2] < 0 || tight[0] > sheet[2] {
                        continue;
                    }
                    cut.1 = false;
                }
                _ => if void(seen) {
                    continue;
                }
            }
            if now != Some(cut) {
                out.push_str(if now.is_some() { "Q q\n" } else { "q\n" });
                if cut.1 {
                    put(out, &[0.0, sheet[1] as f32, sheet[2] as f32, (sheet[3] - sheet[1]) as f32], "re W n");
                }
                let mut c = cut.0;
                while c != 0 {
                    trace(out, &list.clips[c].path, &list.turns[list.clips[c].turn]);
                    out.push_str("W n\n");
                    c = list.clips[c].up;
                }
                (now, ink, alpha) = (Some(cut), None, 255);
            }
            // the color, and how much of what is below still shows
            let mut with = match &it.op {
                Op::Shape { ink: Ink::Flat(c), .. } => *c,
                Op::Text { color, .. } => *color,
                _ => Color::hex(0),
            };
            if let (Op::End { filters, .. }, true) = (&list.items[last.min(list.items.len() - 1)].op, last > i && plain) {
                with.a = filters.iter().map(|f| if let Filter::Alpha(a) = f { *a } else { 1.0 }).product();
            }
            let a = (with.a * 255.0).round() as usize;
            // (the shadow of letters is the same letters once more, just before them)
            let photo = match &it.op {
                Op::Text { run, from, blur, .. } => *blur > 0.0 || list.items[i..].iter().take(6).any(|n| matches!(&n.op, Op::Text { run: r, from: f, .. } if (r, f) == (run, from))),
                Op::Shape { ink: Ink::Flat(_), .. } => false,
                _ => !plain || matches!(it.op, Op::Shadow { .. } | Op::Shape { .. }),
            };
            let (a, rgb) = if photo { (255, [0; 3]) } else { (a.min(255), [with.r, with.g, with.b].map(|v| v as i32)) };
            if a != alpha {
                self.clear[a] = true;
                say(out, "/G#gs\n", &[a]);
                alpha = a;
            }
            if ink != Some(rgb) {
                let v = rgb.map(|v| (v as f32 / 255.0 * 1000.0).round() / 1000.0);
                put(out, &v, "rg");
                put(out, &v, "RG");
                ink = Some(rgb);
            }
            match &it.op {
                Op::Begin(..) => {
                    if plain {
                        let mut inner = String::new();
                        self.items(i, last, sheet, clips, &mut inner);
                        let mut head = String::new();
                        say(&mut head, "/Subtype/Form/BBox[0 ###]/Group<</S/Transparency>>/Resources 3 0 R", &[sheet[1] as usize, sheet[2] as usize, sheet[3] as usize]);
                        let id = self.packed(&head, inner.as_bytes());
                        self.drawn.push(id);
                        say(out, "/X#Do\n", &[id]);
                    } else {
                        self.photo(here, last + 1, meet(it.area, sheet), false, out);
                        // (its letters can still be found and copied)
                        for it in &list.items[i..last] {
                            if let Op::Text { run, from, to, wider, at, blur: 0.0, .. } = &it.op {
                                if it.area[1] >= sheet[1] && it.area[3] <= sheet[3] {
                                    self.letters(*run, (*from, *to), *wider, *at, &list.turns[it.turn], false, out);
                                }
                            }
                        }
                    }
                    i = last + 1;
                }
                Op::Shape { path, odd, ink } => {
                    if !photo {
                        trace(out, path, &m);
                        out.push_str(if *odd { "f*\n" } else { "f\n" });
                        continue;
                    }
                    out.push_str("q\n");
                    trace(out, path, &m);
                    out.push_str("W n\n");
                    // (a small one is laid out as often as it shows)
                    let b = raster::reach(path, &raster::STILL, ALL).map(|v| v as f32);
                    let along = |t: &Tile, k: usize| {
                        let (at, size, step) = (t.at[k], t.at[k + 2], [t.step.0, t.step.1][k]);
                        let first = if step > 0.0 { ((b[k] - at - size) / step).floor() as i32 } else { 0 };
                        let all = if step > 0.0 { first..first + 200 } else { 0..1 };
                        all.map(|n| at + n as f32 * step.max(0.0)).filter(|v| v + size > b[k] && *v < b[k + 2]).collect::<Vec<_>>()
                    };
                    match ink {
                        Ink::Pic(url, t) if t.at[2] >= 1.0 && t.at[3] >= 1.0 && along(t, 0).len() * along(t, 1).len() < 200 => {
                            if let Some(id) = self.pic(url, t.at[2], t.at[3]) {
                                for y in along(t, 1) {
                                    for x in along(t, 0) {
                                        out.push_str("q ");
                                        put(out, &then(&m, &[t.at[2], 0.0, 0.0, -t.at[3], x, y + t.at[3]]), "cm");
                                        say(out, "/X#Do Q\n", &[id]);
                                    }
                                }
                            }
                        }
                        _ => self.photo(here, i, seen, true, out),
                    }
                    out.push_str("Q\n");
                }
                Op::Shadow { .. } => self.photo(here, i, seen, true, out),
                Op::Text { run, from, to, wider, at, .. } => {
                    if photo {
                        self.photo(here, i, seen, false, out);
                    } else if a > 0 {
                        for area in self.letters(*run, (*from, *to), *wider, *at, &m, true, out) {
                            self.photo(here, i, area, false, out);
                        }
                    }
                }
                _ => {}
            }
        }
        if now.is_some() {
            out.push_str("Q\n");
        }
    }

    // ---------- fonts ----------

    fn faces(&mut self, names: &mut String) {
        for (k, f) in std::mem::take(&mut self.fonts).iter().enumerate() {
            let t = self.p.tree.fonts.types.get(f.face as usize);
            let mut shapes = vec![];
            let mut map = String::from("/CIDInit/ProcSet findresource begin 12 dict begin begincmap/CMapName/U def/CMapType 2 def 1 begincodespacerange<0000><FFFF>endcodespacerange\n");
            let mut widths = String::new();
            for (n, (id, c, w)) in f.all.iter().enumerate() {
                let path = match t {
                    _ if *c == ' ' => vec![],
                    Some(t) if n > 0 && !t.font.colorful => t.font.outline(*id as usize),
                    // no font has this letter, or it's under a picture: an empty box
                    _ => {
                        let w = *w as f32 / 1000.0;
                        let corner = |d: f32| [(0.08 + d, -0.7 + d), (w - 0.08 - d, -0.7 + d), (w - 0.08 - d, -d), (0.08 + d, -d)];
                        let mut inside = corner(0.05);
                        inside.reverse();
                        [corner(0.0), inside].iter().flat_map(|c| [Seg::Move(c[0].0, c[0].1), Seg::Line(c[1].0, c[1].1), Seg::Line(c[2].0, c[2].1), Seg::Line(c[3].0, c[3].1)]).collect()
                    }
                };
                shapes.push(shape(&path, *w));
                if n % 100 == 0 {
                    say(&mut map, if n > 0 { "endbfchar\n#beginbfchar\n" } else { "#beginbfchar\n" }, &[(f.all.len() - n).min(100)]);
                }
                map.push('<');
                hex(&mut map, n);
                map.push_str("><");
                c.encode_utf16(&mut [0; 2]).iter().for_each(|c| hex(&mut map, *c as usize));
                map.push_str(">\n");
                num(&mut widths, *w as f64);
            }
            map.push_str("endbfchar\nendcmap CMapName currentdict/CMap defineresource pop end end");
            let file = self.packed("/Subtype/CIDFontType0C", &cff(&shapes));
            let map = self.packed("", map.as_bytes());
            let (about, kid, font) = (self.id(), self.id(), self.id());
            let mut add = |id: usize, what: &str, with: &[usize], more: &str| {
                let mut body = String::new();
                say(&mut body, what, with);
                body.push_str(more);
                self.object(id, &body, None);
            };
            add(about, "/Type/FontDescriptor/Flags 4/FontBBox[-500 -400 1500 1200]/ItalicAngle 0/Ascent 900/Descent -250/CapHeight 700/StemV 80/FontFile3 #0 R/FontName/NKDEYE+F#", &[file, k], "");
            add(kid, "/Type/Font/Subtype/CIDFontType0/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>/FontDescriptor #0 R/BaseFont/NKDEYE+F#/W[0[", &[about, k], &[&*widths, "]]"].concat());
            add(font, "/Type/Font/Subtype/Type0/Encoding/Identity-H/DescendantFonts[#0 R]/ToUnicode #0 R/BaseFont/NKDEYE+F#", &[kid, map, k], "");
            say(names, "/F##0 R", &[k, font]);
        }
    }
}

/// A letter for a font in PostScript's compact format.
fn shape(path: &[Seg], w: i32) -> Vec<u8> {
    let (mut out, mut at) = (vec![], [0; 2]);
    let number = |out: &mut Vec<u8>, v: i32| if (-107..=107).contains(&v) {
        out.push((v + 139) as u8);
    } else {
        out.push(28);
        out.extend((v.clamp(-32000, 32000) as i16).to_be_bytes());
    };
    number(&mut out, w);
    walk(path, &mut |kind, points| {
        for p in points {
            for (v, at) in [p.0, -p.1].into_iter().zip(&mut at) {
                let v = (v * 1000.0).round() as i32;
                number(&mut out, v - *at);
                *at = v;
            }
        }
        out.extend([21, 5, 8].get(kind));
    });
    out.push(14);
    out
}

/// A font of just these letters.
fn cff(shapes: &[Vec<u8>]) -> Vec<u8> {
    // what is always the same, but for the number of letters: a name; what is where; the character set,
    // the one font in it, and that its numbers mean nothing special
    let mut out = b"\x01\0\x04\x04\0\x01\x01\x01\x07NKDEYE\0\x01\x01\x01\x17\xf8\x1b\xf8\x1c\x8b\x0c\x1e\x1c__\x0c\x22\xca\x0f\xcf\x0c\x25\xe3\x11\xd7\x0c\x24\
        \0\x02\x01\x01\x06\x0eAdobeIdentity\0\0\x02\0\x01__\x03\0\x01\0\0\0__\0\x01\x01\x01\x04\x8f\xdf\x12\x8b\x14\x8b\x15".to_vec();
    let n = shapes.len() as u16;
    for (at, v) in [(28, n), (66, n.saturating_sub(2)), (74, n)] {
        out[at..at + 2].copy_from_slice(&v.to_be_bytes());
    }
    out.extend(n.to_be_bytes());
    out.push(4);
    let mut at = 1u32;
    out.extend(at.to_be_bytes());
    for s in shapes {
        at += s.len() as u32;
        out.extend(at.to_be_bytes());
    }
    shapes.iter().for_each(|s| out.extend(s));
    out
}

impl Painter<'_> {
    /// Where sheets may end: each ends above whatever would be cut in two.
    fn sheets(&self, high: f32) -> Vec<f32> {
        let (mut lines, mut whole) = (vec![], vec![]);
        for (b, q) in self.tree.all.iter().enumerate() {
            let y = self.at[b].1;
            for f in q.lines.iter().flat_map(|l| &l.frags) {
                if let What::Text { run, .. } = f.what {
                    let size = self.tree.runs[run].style.size;
                    lines.push((y + f.y - size * 0.9, y + f.y + size * 0.3));
                }
            }
            let s = &q.style;
            let boxed = s.bg.a > 0.0 || s.edge.iter().any(|e| e.w > 0.0) || !s.shadows.is_empty() || s.display == K::Row;
            let title = self.doc.nodes.get(q.node).is_some_and(|n| n.tag.len() == 2 && n.tag.starts_with('h') && n.tag != "hr");
            // (a title stays with what it is about)
            if title || (boxed && q.h < 220.0) || (matches!(q.kind, Kind::Pic(_)) && q.h < high * 0.7) {
                whole.push((y, y + q.h + if title { 70.0 } else { 0.0 }));
            }
        }
        whole.extend(&lines);
        let end = self.tree.height;
        let (mut from, mut cuts) = (0.0, vec![0.0]);
        while from < end - 1.0 && cuts.len() < MOST {
            let low = from + high - if from == 0.0 { 0.0 } else { TOP };
            let mut to = low.min(end);
            for all in [&lines, &whole] {
                let mut y = low;
                while let Some(up) = all.iter().filter(|i| i.0 < y - 0.5 && i.1 > y + 0.5).map(|i| i.0).reduce(f32::min) {
                    y = up;
                }
                if low < end && y > from + high * 0.6 {
                    to = y.floor();
                }
            }
            from = to;
            cuts.push(to);
        }
        cuts
    }

    /// The whole file, and how many sheets it has. `url` makes whole addresses of those in links.
    pub fn pdf(&mut self, title: &str, from: &str, when: &str, url: &dyn Fn(&str) -> Option<String>) -> (Vec<u8>, usize) {
        let s = SHEET.0 / view_w();
        let high = SHEET.1 / s - LOW;
        let cuts = self.sheets(high);
        let count = cuts.len() - 1;
        let small = Rc::new(Style { family: "sans".into(), size: 11.0, ..Style::root() });
        // (the last lines tell where it is from)
        let short: String = from.trim_start_matches("https://").chars().take(110).collect();
        let foot = self.words(&small, &[&*short, "  ·  ", when].concat());
        let pages: Vec<(usize, f32)> = (1..=count).map(|n| self.words(&small, &[n.to_string(), count.to_string()].join(" / "))).collect();
        // where the links are and where the titles
        let first = self.first();
        let (mut links, mut titles): (Vec<(Rect, Goal)>, Vec<(u8, String, f32)>) = (vec![], vec![]);
        let mut last = (NONE, 0.0, 0.0);
        for (b, q) in self.tree.all.iter().enumerate() {
            let ((x, y), turn) = (self.at[b], self.seen[b][1].1);
            let mut add = |r: Rect, of: usize, words: &str| {
                let (mut n, r) = (of, self.moved(r, turn));
                while let Some(node) = self.doc.nodes.get(n) {
                    let tag = node.tag.as_bytes();
                    if let (b"a", Some(h)) = (tag, node.attr("href")) {
                        let here = h.strip_prefix('#').and_then(|h| self.doc.nodes.iter().position(|n| n.attr("id") == Some(h)));
                        let goal = match here.map(|n| first[n]).filter(|b| *b != NONE) {
                            Some(b) => Some(Goal::Here(self.at[b].1)),
                            None => url(h).map(Goal::Away),
                        };
                        match (goal, links.last_mut()) {
                            // (words of one link on one line are one place)
                            (Some(g), Some((l, v))) if *v == g && (l[1] - r[1]).abs() < 3.0 && r[0] >= l[0] && r[0] < l[0] + l[2] + 12.0 => l[2] = (r[0] + r[2] - l[0]).max(l[2]),
                            (Some(g), _) if r[2] > 1.0 => links.push((r, g)),
                            _ => {}
                        }
                    } else if let (&[b'h', level @ b'1'..=b'3'], true) = (tag, titles.len() < 1000) {
                        match titles.last_mut() {
                            Some(t) if last.0 == n => {
                                if r[1] != last.2 || r[0] > last.1 + 1.0 {
                                    t.1.push(' ');
                                }
                                t.1.push_str(words);
                            }
                            _ if words.trim().is_empty() => {}
                            _ => titles.push((level, words.trim_start().to_string(), r[1])),
                        }
                        last = (n, r[0] + r[2], r[1]);
                    }
                    n = node.parent.unwrap_or(NONE);
                }
            };
            for f in q.lines.iter().flat_map(|l| &l.frags) {
                if let What::Text { run, from, to, .. } = f.what {
                    let run = &self.tree.runs[run];
                    if run.style.visible {
                        let words: String = run.glyphs.get(from..to).unwrap_or(&[]).iter().map(|g| g.c).collect();
                        add([x + f.x, y + f.y - run.style.size * 0.9, f.w, run.style.size * 1.2], run.node, &words);
                    }
                }
            }
            if let (Kind::Pic(_), true) = (&q.kind, q.style.visible) {
                add([x, y, q.w, q.h], q.node, "");
            }
        }
        // what each clip lets through
        let mut clips: Vec<Area> = vec![ALL];
        for c in &self.list.clips[1..] {
            clips.push(meet(raster::reach(&c.path, &self.list.turns[c.turn], ALL), clips.get(c.up).copied().unwrap_or(ALL)));
        }
        let (paper, wide) = (self.paper, (view_w() * FINE) as i32);
        let mut f = Pdf { p: self, out: b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec(), at: vec![0; 4], fonts: vec![], pics: vec![], drawn: vec![], clear: [false; 256], left: PHOTOS, ready: Ready::within(20) };
        let m = f.p.list.turns[0];
        let ids: Vec<usize> = (0..count).map(|_| f.id()).collect();
        let place = |y: f32| {
            let n = cuts[1..count.max(1)].iter().take_while(|c| **c <= y).count();
            (n, SHEET.1 - (y - cuts[n] + if n == 0 { 0.0 } else { TOP }) * s)
        };
        let aim = |out: &mut String, y: f32| {
            let (n, y) = place(y);
            say(out, "[#0 R/XYZ 0 #0]", &[ids[n], y as usize + 8]);
        };
        let mut body = String::new();
        for n in 0..count {
            let (top, end) = (cuts[n], cuts[n + 1]);
            let skip = if n == 0 { 0.0 } else { TOP };
            let mut out = String::new();
            put(&mut out, &[paper.r, paper.g, paper.b].map(|v| v / 255.0), "rg");
            put(&mut out, &[0.0, 0.0, SHEET.0, SHEET.1], "re f");
            put(&mut out, &[s / FINE, 0.0, 0.0, -s / FINE, 0.0, SHEET.1 + (top - skip) * s], "cm");
            f.items(0, f.p.list.items.len(), [0, (top * FINE) as i32, wide, (end * FINE).ceil() as i32], &clips, &mut out);
            out.push_str("0.55 g\n");
            for ((run, w), x) in [(foot, 24.0), (pages[n], view_w() - 24.0 - pages[n].1)] {
                if w > 0.0 {
                    f.letters(run, (0, f.p.tree.runs[run].glyphs.len()), 0.0, (x, top - skip + SHEET.1 / s - 16.0), &m, true, &mut out);
                }
            }
            let page = f.packed("", out.as_bytes());
            let mut notes = String::new();
            for (r, goal) in &links {
                let (on, y) = place(r[1]);
                if on == n {
                    body.clear();
                    body.push_str("/Subtype/Link/Border[0 0 0]/Rect[");
                    put(&mut body, &[r[0] * s, y - r[3] * s, (r[0] + r[2]) * s, y], "]/A<</S");
                    match goal {
                        Goal::Away(u) => {
                            body.push_str("/URI/URI(");
                            body.push_str(&u.replace('\\', "%5C").replace('(', "%28").replace(')', "%29"));
                            body.push_str(")>>");
                        }
                        Goal::Here(y) => {
                            body.push_str("/GoTo/D");
                            aim(&mut body, *y);
                            body.push_str(">>");
                        }
                    }
                    let id = f.id();
                    f.object(id, &body, None);
                    say(&mut notes, "#0 R ", &[id]);
                }
            }
            body.clear();
            say(&mut body, "/Type/Page/Parent 2 0 R/MediaBox[0 0 595.28 841.89]/Resources 3 0 R/Contents #0 R/Annots[", &[page]);
            f.object(ids[n], &[&*body, &*notes, "]"].concat(), None);
        }
        // the titles, to jump to: each is in the last one before it that is of a higher rank
        let n = titles.len();
        let own: Vec<usize> = (0..=n).map(|_| f.id()).collect();
        let up: Vec<usize> = (0..n).map(|k| (0..k).rev().find(|j| titles[*j].0 < titles[k].0).unwrap_or(n)).collect();
        for k in 0..=n {
            body.clear();
            let mut near = |name: &str, mut all: &mut dyn Iterator<Item = usize>, of: usize| if let Some(j) = Iterator::find(&mut all, |j| up[*j] == of) {
                body.push_str(name);
                say(&mut body, "#0 R", &[own[j]]);
            };
            near("/First ", &mut (0..n), k);
            near("/Last ", &mut (0..n).rev(), k);
            if let Some((_, text, y)) = titles.get(k) {
                near("/Prev ", &mut (0..k).rev(), up[k]);
                near("/Next ", &mut (k + 1..n), up[k]);
                say(&mut body, "/Parent #0 R/Title", &[own[up[k]]]);
                words(&mut body, text.trim_end());
                body.push_str("/Dest");
                aim(&mut body, *y);
            }
            say(&mut body, if k == n { "/Count #" } else { "/Count -#" }, &[up.iter().filter(|u| **u == k).count()]);
            f.object(own[k], &body, None);
        }
        body.clear();
        say(&mut body, if n > 0 { "/Type/Catalog/Pages 2 0 R/ViewerPreferences<</DisplayDocTitle true>>/Outlines #0 R" } else { "/Type/Catalog/Pages 2 0 R" }, &[own[n]]);
        f.object(1, &body, None);
        body.clear();
        say(&mut body, "/Type/Pages/Count #/Kids[", &[count]);
        ids.iter().for_each(|i| say(&mut body, "#0 R ", &[*i]));
        body.push(']');
        f.object(2, &body, None);
        body.clear();
        body.push_str("/Font<<");
        f.faces(&mut body);
        body.push_str(">>/XObject<<");
        f.drawn.iter().for_each(|i| say(&mut body, "/X##0 R", &[*i, *i]));
        body.push_str(">>/ExtGState<<");
        for a in (0..256).filter(|a| f.clear[*a]) {
            for what in ["/G#<</ca ", "/CA "] {
                say(&mut body, what, &[a]);
                num(&mut body, a as f64 / 255.0);
            }
            body.push_str(">>");
        }
        body.push_str(">>");
        f.object(3, &body, None);
        body.clear();
        for (name, text) in [("/Title", title), ("/Subject", from), ("/Producer", concat!("nakedeye ", env!("CARGO_PKG_VERSION")))] {
            body.push_str(name);
            words(&mut body, text);
        }
        f.object(4, &body, None);
        let all = f.at.len() + 1;
        body.clear();
        say(&mut body, "xref\n0 #\n0000000000 65535 f \n", &[all]);
        for a in &f.at {
            body.push_str(&(10_000_000_000 + *a as u64).to_string()[1..]);
            body.push_str(" 00000 n \n");
        }
        say(&mut body, "trailer\n<</Size #/Root 1 0 R/Info 4 0 R>>\nstartxref\n#\n%%EOF\n", &[all, f.out.len()]);
        f.out.extend(body.bytes());
        (f.out, count)
    }
}
