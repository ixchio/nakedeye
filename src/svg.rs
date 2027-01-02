// Drawings (SVG), in a page or as a file of their own.
use crate::css::{self, Color, Pseudo, Sheet};
use crate::font::Seg;
use crate::image::Album;
use crate::layout::{NONE, Run, Tree};
use crate::page::{self, Doc};
use crate::paint::{Fade, Filter, Ink, List, Op, Rect, Tile, bitmap, spaced};
use crate::raster::{self, Bitmap, Pen, STILL, Turn, rounded, then, to, undo, zoom};
use crate::style::{self, K, Move, Style, is_elem};
use crate::text::Fonts;
use std::rc::Rc;

type At = (usize, usize); // the clip and the turn

pub fn moved(s: &Seg, m: &Turn) -> Seg {
    let p = |x: f32, y: f32| to(m, (x, y));
    match *s {
        Seg::Move(x, y) => Seg::Move(p(x, y).0, p(x, y).1),
        Seg::Line(x, y) => Seg::Line(p(x, y).0, p(x, y).1),
        Seg::Quad(a, b, x, y) => Seg::Quad(p(a, b).0, p(a, b).1, p(x, y).0, p(x, y).1),
        Seg::Cubic(a, b, c, d, x, y) => Seg::Cubic(p(a, b).0, p(a, b).1, p(c, d).0, p(c, d).1, p(x, y).0, p(x, y).1),
        Seg::Close => Seg::Close,
    }
}

/// The next number in a list of them, which may stand without anything in between.
fn number(b: &[u8], i: &mut usize, flag: bool) -> Option<f32> {
    while b.get(*i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
        *i += 1;
    }
    let start = *i;
    if flag {
        *i += 1;
        return b.get(start).filter(|c| matches!(c, b'0' | b'1')).map(|c| (c - b'0') as f32);
    }
    let (mut dot, mut exp) = (false, false);
    while let Some(c) = b.get(*i) {
        match c {
            b'0'..=b'9' => {}
            b'+' | b'-' if *i == start || matches!(b[*i - 1], b'e' | b'E') => {}
            b'.' if !dot && !exp => dot = true,
            b'e' | b'E' if !exp && *i > start && b.get(*i + 1).is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+')) => exp = true,
            _ => break,
        }
        *i += 1;
    }
    css::real(std::str::from_utf8(&b[start..*i]).ok()?)
}

fn numbers(v: &str) -> Vec<f32> {
    let (mut i, mut out) = (0, vec![]);
    while let Some(x) = number(v.as_bytes(), &mut i, false) {
        out.push(x);
        // (units and the like)
        while v.as_bytes().get(i).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'%') {
            i += 1;
        }
    }
    out
}

/// What the `d` of a path draws.
pub fn path(d: &str) -> Vec<Seg> {
    let b = d.as_bytes();
    let (mut i, mut out) = (0, vec![]);
    let (mut x, mut y, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let (mut cmd, mut last) = (b'M', b' ');
    let mut c = (0.0, 0.0); // the last point that bends the line
    loop {
        while b.get(i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            i += 1;
        }
        let Some(&now) = b.get(i) else { break };
        if now.is_ascii_alphabetic() {
            cmd = now;
            i += 1;
        } else if matches!(cmd, b'z' | b'Z') {
            break;
        }
        let from = if cmd.is_ascii_lowercase() { (x, y) } else { (0.0, 0.0) };
        let kind = cmd.to_ascii_lowercase();
        let need = match kind {
            b'm' | b'l' | b't' => 2,
            b'h' | b'v' => 1,
            b'c' => 6,
            b's' | b'q' => 4,
            b'a' => 7,
            b'z' => 0,
            _ => break,
        };
        let mut v = [0.0f32; 7];
        for (k, x) in v.iter_mut().enumerate().take(need) {
            match number(b, &mut i, kind == b'a' && (k == 3 || k == 4)) {
                Some(n) => *x = n,
                None => return out,
            }
        }
        if !matches!(kind, b'h' | b'v' | b'a') {
            (0..need).for_each(|k| v[k] += if k % 2 == 0 { from.0 } else { from.1 });
        }
        let before = c;
        match kind {
            b'm' => {
                (x, y, sx, sy) = (v[0], v[1], v[0], v[1]);
                out.push(Seg::Move(x, y));
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'l' | b'h' | b'v' => {
                match kind {
                    b'l' => (x, y) = (v[0], v[1]),
                    b'h' => x = from.0 + v[0],
                    _ => y = from.1 + v[0],
                }
                out.push(Seg::Line(x, y));
            }
            b'c' | b's' => {
                let (a, rest) = if kind == b'c' { ((v[0], v[1]), [v[2], v[3], v[4], v[5]]) } else { (if matches!(last, b'c' | b's') { (2.0 * x - before.0, 2.0 * y - before.1) } else { (x, y) }, [v[0], v[1], v[2], v[3]]) };
                out.push(Seg::Cubic(a.0, a.1, rest[0], rest[1], rest[2], rest[3]));
                c = (rest[0], rest[1]);
                (x, y) = (rest[2], rest[3]);
            }
            b'q' | b't' => {
                let (a, q) = if kind == b'q' { ((v[0], v[1]), (v[2], v[3])) } else { (if matches!(last, b'q' | b't') { (2.0 * x - before.0, 2.0 * y - before.1) } else { (x, y) }, (v[0], v[1])) };
                out.push(Seg::Quad(a.0, a.1, q.0, q.1));
                c = a;
                (x, y) = q;
            }
            b'a' => {
                let q = (from.0 + v[5], from.1 + v[6]);
                arc((x, y), q, (v[0].abs(), v[1].abs()), v[2].to_radians(), v[3] > 0.0, v[4] > 0.0, &mut out);
                (x, y) = q;
            }
            _ => {
                out.push(Seg::Close);
                (x, y) = (sx, sy);
            }
        }
        last = kind;
    }
    out
}

/// A part of an oval from one point to another.
fn arc(p: (f32, f32), q: (f32, f32), r: (f32, f32), tilt: f32, large: bool, sweep: bool, out: &mut Vec<Seg>) {
    let (mut rx, mut ry) = r;
    if rx < 1e-6 || ry < 1e-6 || p == q {
        out.push(Seg::Line(q.0, q.1));
        return;
    }
    let (s, c) = tilt.sin_cos();
    let (dx, dy) = ((p.0 - q.0) / 2.0, (p.1 - q.1) / 2.0);
    let (x, y) = (c * dx + s * dy, c * dy - s * dx);
    let big = (x / rx).powi(2) + (y / ry).powi(2);
    if big > 1.0 {
        (rx, ry) = (rx * big.sqrt(), ry * big.sqrt());
    }
    let under = (rx * y).powi(2) + (ry * x).powi(2);
    let k = (((rx * ry).powi(2) - under) / under).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
    let m = [c * rx, s * rx, -s * ry, c * ry, c * cx - s * cy + (p.0 + q.0) / 2.0, s * cx + c * cy + (p.1 + q.1) / 2.0];
    let a = ((y - cy) / ry).atan2((x - cx) / rx);
    let mut turn = ((-y - cy) / ry).atan2((-x - cx) / rx) - a;
    if sweep && turn < 0.0 {
        turn += std::f32::consts::TAU;
    } else if !sweep && turn > 0.0 {
        turn -= std::f32::consts::TAU;
    }
    let n = (turn.abs() / std::f32::consts::FRAC_PI_2 - 0.001).ceil().max(1.0);
    let step = turn / n;
    let t = 4.0 / 3.0 * (step / 4.0).tan();
    for k in 0..n as usize {
        let (a, b) = (a + step * k as f32, a + step * (k + 1) as f32);
        let ((s, c), (v, u)) = (a.sin_cos(), b.sin_cos());
        out.push(moved(&Seg::Cubic(c - t * s, s + t * c, u + t * v, v - t * u, u, v), &m));
    }
}

/// `translate(1 2) rotate(45, 8, 8)` and so on.
fn turn(v: &str) -> Turn {
    let mut m = STILL;
    for one in v.split(')') {
        let Some((name, args)) = one.split_once('(') else { continue };
        let a = numbers(args);
        let n = |k: usize, d: f32| a.get(k).copied().unwrap_or(d);
        m = then(&m, &match name.trim_matches([' ', ',', '\n', '\t', '\r']) {
            "translate" => [1.0, 0.0, 0.0, 1.0, n(0, 0.0), n(1, 0.0)],
            "scale" => [n(0, 1.0), 0.0, 0.0, n(1, n(0, 1.0)), 0.0, 0.0],
            "rotate" => {
                let (s, c) = n(0, 0.0).to_radians().sin_cos();
                let (x, y) = (n(1, 0.0), n(2, 0.0));
                [c, s, -s, c, x - c * x + s * y, y - s * x - c * y]
            }
            "skewX" => [1.0, 0.0, n(0, 0.0).to_radians().tan(), 1.0, 0.0, 0.0],
            "skewY" => [1.0, n(0, 0.0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            "matrix" if a.len() == 6 => [a[0], a[1], a[2], a[3], a[4], a[5]],
            _ => continue,
        });
    }
    m
}

/// What an attribute says about looks.
pub fn look(k: &str, v: &str) -> Option<(&'static str, Rc<str>)> {
    if !matches!(k, "fill" | "stroke" | "stroke-width" | "stroke-linecap" | "stroke-linejoin" | "stroke-dasharray" | "fill-rule" | "fill-opacity" | "stroke-opacity" | "stop-color" | "stop-opacity" | "text-anchor" | "vector-effect" | "color" | "opacity" | "display" | "visibility" | "font-family" | "font-size" | "font-weight" | "font-style" | "letter-spacing") {
        return None;
    }
    let bare = k == "font-size" && css::num(v).is_some();
    Some((css::known(k)?.0, if bare { format!("{v}px").into() } else { v.trim().into() }))
}

struct Draw<'a> {
    list: &'a mut List,
    tree: &'a mut Tree,
    doc: &'a Doc,
    sheet: &'a Sheet,
    from: usize, // the drawing itself
    view: (f32, f32),
    left: u32,
}

/// A drawing in a page.
pub fn inline(list: &mut List, tree: &mut Tree, doc: &Doc, sheet: &Sheet, node: usize, s: &Style, r: Rect, at: At) {
    let mut d = Draw { list, tree, doc, sheet, from: node, view: (r[2], r[3]), left: 20_000 };
    let at = (at.0, d.list.turn(at.1, &[1.0, 0.0, 0.0, 1.0, r[0], r[1]]));
    d.inside(node, s, at, 0);
}

/// A drawing that came as a file.
pub fn picture(data: &[u8], w: usize, h: usize) -> Bitmap {
    let text = String::from_utf8_lossy(data).replace("<![CDATA[", "").replace("]]>", "");
    let doc = page::parse(&text);
    let Some(root) = doc.nodes.iter().position(|n| n.tag == "svg") else { return Bitmap::default() };
    let mut sheet = Sheet::default();
    sheet.full = true;
    for n in doc.nodes.iter().filter(|n| n.tag == "style") {
        n.children.iter().for_each(|&c| sheet.add_css(&doc.nodes[c].text));
    }
    let own = crate::image::size(data);
    let (ow, oh) = match own {
        [Some(a), Some(b), _] => (a, b),
        [Some(a), _, Some(r)] => (a, a / r),
        [_, Some(b), Some(r)] => (b * r, b),
        _ => (w as f32, h as f32),
    };
    let mut tree = Tree { all: vec![], runs: vec![], fonts: Fonts::new(&[]), hidden: vec![], height: 0.0 };
    let mut list = List::new(1.0);
    let at = list.turn(0, &[w as f32 / ow, 0.0, 0.0, h as f32 / oh, 0.0, 0.0]);
    let mut d = Draw { list: &mut list, tree: &mut tree, doc: &doc, sheet: &sheet, from: root, view: (ow, oh), left: 20_000 };
    let s = d.look(root, &Style::root());
    d.inside(root, &s, (0, at), 0);
    bitmap(&list, &tree, &Album::default(), w, h)
}

impl Draw<'_> {
    fn attr(&self, i: usize, k: &str) -> Option<&str> {
        let n = &self.doc.nodes[i];
        n.attr(k).or_else(|| n.attrs.iter().find(|(a, _)| a.eq_ignore_ascii_case(k)).map(|a| a.1.as_str()))
    }

    /// A length, where shares count from the size of the drawing (0: across, 1: down, 2: both).
    fn num(&self, i: usize, k: &str, way: u8) -> Option<f32> {
        self.size(self.attr(i, k)?, way)
    }

    fn size(&self, v: &str, way: u8) -> Option<f32> {
        let v = v.trim();
        let (w, h) = self.view;
        let of = [w, h, w.hypot(h) / std::f32::consts::SQRT_2][way as usize];
        css::num(v).filter(|_| !v.ends_with('%')).or_else(|| css::len(v, &Style::root().units()).and_then(|l| l.at(Some(of))))
    }

    fn look(&self, i: usize, up: &Style) -> Style {
        let n = &self.doc.nodes[i];
        let rules = style::rules(self.doc, self.sheet, i);
        let (values, vars) = style::declared(self.doc, self.sheet, i, Pseudo::None, &rules, &up.vars);
        let mut s = up.child();
        s.vars = vars;
        for (k, v) in &n.attrs {
            if let Some((p, v)) = look(k, v) {
                s.apply(p, &v, up);
            }
        }
        for (p, v) in values {
            s.apply(p, &v, up);
        }
        s
    }

    fn id(&self, v: &str) -> Option<usize> {
        let v = v.trim();
        let v = v.strip_prefix("url(").and_then(|v| v.split(')').next()).unwrap_or(v);
        let id = v.trim_matches(['"', '\'']).strip_prefix('#')?;
        self.doc.nodes.iter().position(|n| n.attr("id") == Some(id))
    }

    /// Fits what is drawn into the room there is.
    fn fit(&self, i: usize, w: f32, h: f32) -> Option<(Turn, f32, f32)> {
        let b = numbers(self.attr(i, "viewBox")?);
        let [x, y, bw, bh] = b[..] else { return None };
        if bw <= 0.0 || bh <= 0.0 {
            return None;
        }
        let how = self.attr(i, "preserveAspectRatio").unwrap_or("");
        let (kx, ky) = (w / bw, h / bh);
        let (kx, ky) = if how.contains("none") {
            (kx, ky)
        } else {
            let k = if how.contains("slice") { kx.max(ky) } else { kx.min(ky) };
            (k, k)
        };
        let part = |a: &str| if how.contains(&format!("{a}Min")) { 0.0 } else if how.contains(&format!("{a}Max")) { 1.0 } else { 0.5 };
        let (dx, dy) = ((w - bw * kx) * part("x"), (h - bh * ky) * part("Y").max(part("y")).min(if how.contains("YMin") { 0.0 } else { 1.0 }));
        Some(([kx, 0.0, 0.0, ky, dx - x * kx, dy - y * ky], bw, bh))
    }

    fn inside(&mut self, i: usize, s: &Style, mut at: At, depth: u32) {
        let was = self.view;
        if matches!(self.doc.nodes[i].tag.as_str(), "svg" | "symbol") {
            if let Some((m, w, h)) = self.fit(i, was.0, was.1) {
                at.1 = self.list.turn(at.1, &m);
                self.view = (w, h);
            }
        }
        for &c in &self.doc.nodes[i].children {
            self.node(c, s, at, depth + 1);
        }
        self.view = was;
    }

    fn node(&mut self, i: usize, up: &Style, mut at: At, depth: u32) {
        let n = &self.doc.nodes[i];
        if !is_elem(n) || depth > 40 || self.left == 0 {
            return;
        }
        self.left -= 1;
        let tag = n.tag.to_ascii_lowercase();
        if matches!(tag.as_str(), "defs" | "title" | "desc" | "style" | "metadata" | "script" | "lineargradient" | "radialgradient" | "clippath" | "mask" | "filter" | "pattern" | "marker" | "symbol" | "foreignobject") {
            return;
        }
        let s = self.look(i, up);
        if s.display == K::None || s.opacity == 0.0 {
            return;
        }
        let m = if s.moves.is_empty() {
            self.attr(i, "transform").map(turn)
        } else {
            Some(s.moves.iter().fold(STILL, |m, one| then(&m, &match one {
                Move::By(a, b) => [1.0, 0.0, 0.0, 1.0, a.or0(self.view.0), b.or0(self.view.1)],
                Move::Matrix(m) => *m,
            })))
        };
        if let Some(m) = m {
            at.1 = self.list.turn(at.1, &m);
        }
        let css = |k: &str| s.clip.as_deref().filter(|v| k == "clip-path" && v.contains('#')).map(|v| v.to_string());
        if let Some(c) = css("clip-path").or(self.attr(i, "clip-path").map(|v| v.to_string())).and_then(|v| self.id(&v)) {
            let mut all = vec![];
            for &k in &self.doc.nodes[c].children {
                let m = self.attr(k, "transform").map_or(STILL, turn);
                let of = if self.doc.nodes[k].tag == "use" { self.attr(k, "href").or(self.attr(k, "xlink:href")).and_then(|v| self.id(v)).unwrap_or(k) } else { k };
                all.extend(self.shape(of).iter().map(|s| moved(s, &m)));
            }
            let m = self.attr(c, "transform").map(turn);
            if let Some(m) = m {
                all = all.iter().map(|s| moved(s, &m)).collect();
            }
            at.0 = self.list.clip(at.0, at.1, all);
        }
        let mask = self.attr(i, "mask").and_then(|v| self.id(v));
        let apart = mask.is_some() || s.opacity < 1.0;
        if apart {
            self.list.begin();
        }
        match tag.as_str() {
            "use" => {
                if let Some(t) = self.attr(i, "href").or(self.attr(i, "xlink:href")).and_then(|v| self.id(v)) {
                    let (x, y) = (self.num(i, "x", 0).unwrap_or(0.0), self.num(i, "y", 1).unwrap_or(0.0));
                    let at = (at.0, self.list.turn(at.1, &[1.0, 0.0, 0.0, 1.0, x, y]));
                    if matches!(self.doc.nodes[t].tag.as_str(), "symbol" | "svg") {
                        let was = self.view;
                        self.view = (self.num(i, "width", 0).unwrap_or(was.0), self.num(i, "height", 1).unwrap_or(was.1));
                        let s = self.look(t, &s);
                        self.inside(t, &s, at, depth);
                        self.view = was;
                    } else {
                        self.node(t, &s, at, depth + 1);
                    }
                }
            }
            "svg" => {
                let (x, y) = (self.num(i, "x", 0).unwrap_or(0.0), self.num(i, "y", 1).unwrap_or(0.0));
                let was = self.view;
                self.view = (self.num(i, "width", 0).unwrap_or(was.0), self.num(i, "height", 1).unwrap_or(was.1));
                let at = (at.0, self.list.turn(at.1, &[1.0, 0.0, 0.0, 1.0, x, y]));
                self.inside(i, &s, at, depth);
                self.view = was;
            }
            "text" => if s.visible { self.text(i, &s, at) },
            "image" => {
                if let Some(u) = self.attr(i, "href").or(self.attr(i, "xlink:href")) {
                    let r = [self.num(i, "x", 0).unwrap_or(0.0), self.num(i, "y", 1).unwrap_or(0.0), self.num(i, "width", 0).unwrap_or(0.0), self.num(i, "height", 1).unwrap_or(0.0)];
                    let (mut p, u) = (vec![], u.into());
                    rounded(r, &[(0.0, 0.0); 4], &mut p);
                    self.list.push(Op::Shape { path: p, odd: false, ink: Ink::Pic(u, Tile { at: r, step: (0.0, 0.0) }) }, at);
                }
            }
            _ => {
                let p = self.shape(i);
                if p.is_empty() {
                    self.inside(i, &s, at, depth);
                } else if s.visible {
                    self.color(p, &s, at);
                }
            }
        }
        if apart {
            if let Some(m) = mask {
                self.list.begin();
                let s = self.look(m, &Style::root());
                self.inside(m, &s, at, depth);
                self.list.end(vec![Filter::Light], true, at);
            }
            self.list.end(if s.opacity < 1.0 { vec![Filter::Alpha(s.opacity)] } else { vec![] }, false, at);
        }
    }

    /// The outline of a shape.
    fn shape(&self, i: usize) -> Vec<Seg> {
        let n = |k: &str, way: u8| self.num(i, k, way).unwrap_or(0.0);
        let mut p = vec![];
        match self.doc.nodes[i].tag.as_str() {
            "path" => p = path(self.attr(i, "d").unwrap_or("")),
            "rect" => {
                let (w, h) = (n("width", 0), n("height", 1));
                let (rx, ry) = (self.num(i, "rx", 0), self.num(i, "ry", 1));
                let c = (rx.or(ry).unwrap_or(0.0).min(w / 2.0), ry.or(rx).unwrap_or(0.0).min(h / 2.0));
                if w > 0.0 && h > 0.0 {
                    rounded([n("x", 0), n("y", 1), w, h], &[c; 4], &mut p);
                }
            }
            "circle" => raster::oval(n("cx", 0), n("cy", 1), n("r", 2), n("r", 2), &mut p),
            "ellipse" => raster::oval(n("cx", 0), n("cy", 1), n("rx", 0), n("ry", 1), &mut p),
            "line" => p = vec![Seg::Move(n("x1", 0), n("y1", 1)), Seg::Line(n("x2", 0), n("y2", 1))],
            k @ ("polyline" | "polygon") => {
                for (k, c) in numbers(self.attr(i, "points").unwrap_or("")).chunks_exact(2).enumerate() {
                    p.push(if k == 0 { Seg::Move(c[0], c[1]) } else { Seg::Line(c[0], c[1]) });
                }
                if k == "polygon" && !p.is_empty() {
                    p.push(Seg::Close);
                }
            }
            _ => {}
        }
        p
    }

    /// Fills a shape and draws its outline.
    fn color(&mut self, p: Vec<Seg>, s: &Style, at: At) {
        let get = |k: &str| s.svg.iter().find(|x| x.0 == k).map(|x| x.1.clone());
        let share = |k: &str| get(k).and_then(|v| css::num(&v)).unwrap_or(1.0);
        let b = p.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, s| match *s {
            Seg::Move(x, y) | Seg::Line(x, y) | Seg::Quad(.., x, y) | Seg::Cubic(.., x, y) => [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)],
            Seg::Close => b,
        });
        let bounds = [b[0], b[1], b[2] - b[0], b[3] - b[1]];
        let fill = self.ink(&get("fill").unwrap_or("black".into()), s, bounds, share("fill-opacity"));
        if let Some(ink) = fill {
            self.list.push(Op::Shape { path: p.clone(), odd: get("fill-rule").is_some_and(|v| &*v == "evenodd"), ink }, at);
        }
        let Some(ink) = get("stroke").and_then(|v| self.ink(&v, s, bounds, share("stroke-opacity"))) else { return };
        let size = |v: &str| self.size(v, 2);
        let is = |k: &str, v: &str| get(k).is_some_and(|x| &*x == v);
        let pen = Pen {
            w: get("stroke-width").and_then(|v| size(&v)).unwrap_or(1.0),
            round: (is("stroke-linecap", "round"), is("stroke-linejoin", "round")),
            square: is("stroke-linecap", "square"),
            blunt: is("stroke-linejoin", "bevel"),
            dash: get("stroke-dasharray").map(|v| v.split([' ', ',']).filter(|s| !s.is_empty()).filter_map(size).collect()).unwrap_or_default(),
            skip: 0.0,
        };
        if pen.w > 0.0 {
            let m = self.list.turns[at.1];
            if is("vector-effect", "non-scaling-stroke") {
                // (as wide as it says, however much the picture is pulled apart)
                let base = self.list.turns[0];
                let back = self.list.turn(at.1, &undo(&m));
                let p: Vec<Seg> = p.iter().map(|s| moved(s, &m)).collect();
                let path = raster::stroke(&p, &Pen { w: pen.w * zoom(&base), ..pen }, 1.0);
                return self.list.push(Op::Shape { path, odd: false, ink }, (at.0, back));
            }
            let path = raster::stroke(&p, &pen, zoom(&m));
            self.list.push(Op::Shape { path, odd: false, ink }, at);
        }
    }

    fn ink(&self, v: &str, s: &Style, b: Rect, share: f32) -> Option<Ink> {
        let v = v.trim();
        if v == "none" {
            return None;
        }
        if !v.starts_with("url(") {
            return Some(Ink::Flat(css::color(v, s.color).unwrap_or(Color::BLACK).fade(share))).filter(|i| matches!(i, Ink::Flat(c) if c.a > 0.0));
        }
        let Some(i) = self.id(v) else { return v.split_once(')').map(|r| r.1).filter(|r| !r.trim().is_empty()).and_then(|r| self.ink(r, s, b, share)) };
        // (a gradient can take what it doesn't say from another one)
        let mut all = vec![i];
        while let Some(n) = all.last().and_then(|&k| self.attr(k, "href").or(self.attr(k, "xlink:href"))).and_then(|v| self.id(v)).filter(|n| !all.contains(n)) {
            all.push(n);
        }
        let get = |k: &str| all.iter().find_map(|&i| self.attr(i, k));
        let boxed = get("gradientUnits") != Some("userSpaceOnUse");
        let n = |k: &str, way: u8, d: f32| get(k).and_then(|v| if boxed { css::num(v.trim_end_matches('%')).map(|x| if v.contains('%') { x / 100.0 } else { x }) } else { self.size(v, way) }).unwrap_or(if boxed { d } else { self.size(&format!("{}%", (d * 100.0) as i32), way).unwrap_or(0.0) });
        let round = self.doc.nodes[i].tag.eq_ignore_ascii_case("radialgradient");
        let mut m = if round {
            let r = n("r", 2, 0.5);
            [r, 0.0, 0.0, r, n("cx", 0, 0.5), n("cy", 1, 0.5)]
        } else {
            let (x, y) = (n("x1", 0, 0.0), n("y1", 1, 0.0));
            let (dx, dy) = (n("x2", 0, 1.0) - x, n("y2", 1, 0.0) - y);
            [dx, dy, -dy, dx, x, y]
        };
        if let Some(t) = get("gradientTransform") {
            m = then(&turn(t), &m);
        }
        if boxed {
            m = then(&[b[2].max(1e-3), 0.0, 0.0, b[3].max(1e-3), b[0], b[1]], &m);
        }
        let list = all.iter().map(|&i| &self.doc.nodes[i].children).find(|c| c.iter().any(|&c| self.doc.nodes[c].tag == "stop"))?;
        let mut stops = vec![];
        for &c in list.iter().filter(|&&c| self.doc.nodes[c].tag == "stop") {
            let l = self.look(c, s);
            let get = |k: &str| l.svg.iter().find(|x| x.0 == k).map(|x| x.1.clone());
            let color = get("stop-color").and_then(|v| css::color(&v, l.color)).unwrap_or(Color::BLACK);
            let a = get("stop-opacity").and_then(|v| css::num(&v)).unwrap_or(1.0);
            let at = self.attr(c, "offset").and_then(|v| Some(css::num(v.trim().trim_end_matches('%'))? / if v.contains('%') { 100.0 } else { 1.0 })).unwrap_or(0.0);
            stops.push((color.fade(a * share), Some(at.clamp(0.0, 1.0))));
        }
        let fade = Fade { kind: if round { b'r' } else { b'l' }, m: undo(&m), stops: spaced(stops.iter().map(|s| s.0), stops.iter().map(|s| s.1).collect()), again: get("spreadMethod") == Some("repeat") };
        Some(Ink::Fade(Rc::new(fade), Tile { at: [-1e6, -1e6, 2e6, 2e6], step: (0.0, 0.0) }))
    }

    /// Words, each part where it says or after the one before.
    fn text(&mut self, i: usize, s: &Style, at: At) {
        let mut parts = vec![];
        self.words(i, s, &mut parts);
        let (mut x, mut y) = (0.0, 0.0);
        let mut k = 0;
        while k < parts.len() {
            // what goes on from one place is lined up as a whole
            let end = (k + 1..parts.len()).find(|&j| parts[j].1[0].is_some()).unwrap_or(parts.len());
            let mut all: Vec<(Style, Vec<crate::text::Glyph>)> = parts[k..end].iter().map(|p| (p.0.clone(), self.tree.fonts.shape(&p.0, &p.2))).collect();
            let mut w: f32 = all.iter().flat_map(|a| &a.1).map(|g| g.adv).sum();
            if let (Some(long), true) = (self.num(i, "textLength", 0), k == 0 && end == parts.len()) {
                let n = all.iter().map(|a| a.1.len()).sum::<usize>().max(1);
                all.iter_mut().flat_map(|a| &mut a.1).for_each(|g| g.adv += (long - w) / n as f32);
                w = long;
            }
            x = parts[k].1[0].unwrap_or(x);
            let anchor = parts[k].0.svg.iter().find(|x| x.0 == "text-anchor").map(|x| x.1.clone());
            x -= match anchor.as_deref() {
                Some("middle") => w / 2.0,
                Some("end") => w,
                _ => 0.0,
            };
            for (p, (s, glyphs)) in parts[k..end].iter().zip(all) {
                y = p.1[1].unwrap_or(y) + p.1[3].unwrap_or(0.0);
                x += p.1[2].unwrap_or(0.0);
                let fill = s.svg.iter().find(|x| x.0 == "fill").map_or("black".into(), |x| x.1.clone());
                let a = s.svg.iter().find(|x| x.0 == "fill-opacity").and_then(|x| css::num(&x.1)).unwrap_or(1.0);
                let n = glyphs.len();
                let wide: f32 = glyphs.iter().map(|g| g.adv).sum();
                let color = match self.ink(&fill, &s, [x, y, wide, s.size], a) {
                    Some(Ink::Flat(c)) => c,
                    Some(Ink::Fade(f, _)) => f.stops.first().map_or(Color::BLACK, |s| Color { r: s.1[0], g: s.1[1], b: s.1[2], a: 1.0 }),
                    _ => Color::CLEAR,
                };
                let drop = match self.attr(i, "dominant-baseline") {
                    Some("middle" | "central") => 0.35 * s.size,
                    Some("hanging" | "text-before-edge") => 0.8 * s.size,
                    _ => 0.0,
                };
                let run = self.tree.runs.len();
                self.tree.runs.push(Run { style: Rc::new(s), node: NONE, up: NONE, glyphs });
                if color.a > 0.0 {
                    self.list.letters(Op::Text { run, from: 0, to: n, wider: 0.0, at: (x, y + drop), color, blur: 0.0 }, at, wide, self.tree.runs[run].style.size);
                }
                x += wide;
            }
            k = end;
        }
    }

    /// Each stretch of text with its looks and its place (x, y, dx, dy).
    fn words(&self, i: usize, s: &Style, out: &mut Vec<(Style, [Option<f32>; 4], String)>) {
        let first = |k: &str| self.attr(i, k).and_then(|v| v.split([' ', ',']).find(|s| !s.is_empty())).and_then(|v| if v.ends_with("em") { css::num(v.trim_end_matches("em")).map(|x| x * s.size) } else { self.size(v, k.ends_with('y') as u8) });
        let mut at = [first("x"), first("y"), first("dx"), first("dy")];
        for &c in &self.doc.nodes[i].children {
            let n = &self.doc.nodes[c];
            if n.tag.is_empty() {
                let edge = |s: &str, end: bool| (if end { s.chars().next_back() } else { s.chars().next() }).is_some_and(char::is_whitespace);
                let mut t = n.text.split_whitespace().collect::<Vec<_>>().join(" ");
                if t.is_empty() {
                    continue;
                }
                if edge(&n.text, false) && !out.is_empty() && at[0].is_none() {
                    t.insert(0, ' ');
                }
                if edge(&n.text, true) {
                    t.push(' ');
                }
                out.push((s.clone(), std::mem::take(&mut at), t));
            } else if matches!(n.tag.as_str(), "tspan" | "a" | "textpath") {
                let l = self.look(c, s);
                if l.display != K::None {
                    let from = out.len();
                    self.words(c, &l, out);
                    if let Some(p) = out.get_mut(from) {
                        let mine = std::mem::take(&mut at);
                        (0..4).for_each(|k| p.1[k] = p.1[k].or(mine[k]));
                    }
                }
            }
        }
        if let (Some(last), true) = (out.last_mut(), i != self.from && self.doc.nodes[i].tag == "text") {
            last.2 = last.2.trim_end().into();
        }
    }
}
