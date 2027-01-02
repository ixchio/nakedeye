// What a page looks like: every shape and letter in the order it is painted, and then the pixels.
use crate::css::{self, Color, Len, Sheet, view_w};
use crate::font::Seg;
use crate::image::{self, Album};
use crate::layout::{Kind, NONE, Pic, Tree, What, numeral};
use crate::page::Doc;
use crate::raster::{self, Area, Canvas, Hole, Mask, Pen, Px, Turn, level, meet, rounded, then, to, undo, void, wider, zoom};
use crate::style::{self, Edge, Image, K, Layer, Move, Shadow, Style};
use crate::xray;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub type Rect = [f32; 4]; // left, top, width, height
type At = (f32, f32);

/// What a shape is filled with.
#[derive(Clone, Debug)]
pub enum Ink {
    Flat(Color),
    Fade(Rc<Fade>, Tile),
    Pic(Rc<str>, Tile),
}

/// Where a picture goes, and how far it is to the next copy of it (0: there is none).
#[derive(Clone, Copy, Debug)]
pub struct Tile {
    pub at: Rect,
    pub step: At,
}

/// Colors that run into each other: along x, or outwards from the middle, or around it.
#[derive(Debug)]
pub struct Fade {
    pub kind: u8,
    pub m: Turn, // from the page to where the colors go from 0 to 1
    pub stops: Vec<(f32, [f32; 4])>,
    pub again: bool,
}

#[derive(Clone, Debug)]
pub enum Filter {
    Blur(f32),
    Mix([[f32; 4]; 3]),
    Alpha(f32),
    Light, // how bright it is says how much it covers
    Drop(Shadow),
    Shine(f32), // bright things light up what is around them
}

pub enum Op {
    Shape { path: Vec<Seg>, odd: bool, ink: Ink },
    /// a shadow of the first shape, outside of the second (or inside of it)
    Shadow { path: Vec<Seg>, near: Vec<Seg>, inside: bool, blur: f32, color: Color },
    Text { run: usize, from: usize, to: usize, wider: f32, at: At, color: Color, blur: f32 },
    /// what comes until the end at this place is painted apart, then laid over the rest
    Begin(usize, f32),
    End { filters: Vec<Filter>, cut: bool }, // cut: only says how much of what is under it stays
}

pub struct Item {
    pub op: Op,
    pub clip: usize,
    pub turn: usize,
    pub area: Area,
}

pub struct Clip {
    pub up: usize,
    pub turn: usize,
    pub path: Vec<Seg>,
}

/// A list of things to paint.
pub struct List {
    pub items: Vec<Item>,
    pub clips: Vec<Clip>, // the first lets everything through
    pub turns: Vec<Turn>,
    open: Vec<usize>,
}

pub const ALL: Area = [-1_000_000, -1_000_000, 1_000_000, 1_000_000];

impl List {
    pub fn new(k: f32) -> List {
        List { items: vec![], clips: vec![Clip { up: 0, turn: 0, path: vec![] }], turns: vec![[k, 0.0, 0.0, k, 0.0, 0.0]], open: vec![] }
    }

    pub fn push(&mut self, op: Op, (clip, turn): (usize, usize)) {
        let m = &self.turns[turn];
        let area = match &op {
            Op::Shape { path, .. } => raster::reach(path, m, ALL),
            Op::Shadow { path, near, inside, blur, .. } => if *inside { raster::reach(near, m, ALL) } else { wider(raster::reach(path, m, ALL), (soft(*blur, m) * 3.0) as i32 + 1) },
            _ => [0; 4],
        };
        self.add(op, (clip, turn), area);
    }

    fn add(&mut self, op: Op, (clip, turn): (usize, usize), area: Area) {
        for &o in &self.open {
            let a = &mut self.items[o].area;
            *a = if void(*a) { area } else if void(area) { *a } else { [a[0].min(area[0]), a[1].min(area[1]), a[2].max(area[2]), a[3].max(area[3])] };
        }
        self.items.push(Item { op, clip, turn, area });
    }

    pub fn flat(&mut self, path: Vec<Seg>, c: Color, at: (usize, usize)) {
        if c.a > 0.0 && !path.is_empty() {
            self.push(Op::Shape { path, odd: false, ink: Ink::Flat(c) }, at);
        }
    }

    /// Adds letters, which take up this much room from where they start.
    pub fn letters(&mut self, op: Op, at: (usize, usize), w: f32, size: f32) {
        let Op::Text { at: (x, y), blur, .. } = op else { return };
        let m = self.turns[at.1];
        let (far, more) = (size * 1.5, (soft(blur, &m) * 3.0) as i32);
        let all = [(x - far, y - far), (x + w + far, y - far), (x + w + far, y + far), (x - far, y + far)].map(|p| to(&m, p)).map(|p| (p.0.clamp(-1e9, 1e9), p.1.clamp(-1e9, 1e9)));
        let area = all.iter().fold([i32::MAX, i32::MAX, i32::MIN, i32::MIN], |a, p| [a[0].min(p.0 as i32 - 1), a[1].min(p.1 as i32 - 1), a[2].max(p.0 as i32 + 2), a[3].max(p.1 as i32 + 2)]);
        self.add(op, at, wider(area, more));
    }

    pub fn begin(&mut self) {
        self.add(Op::Begin(0, 0.0), (0, 0), [0; 4]);
        self.open.push(self.items.len() - 1);
    }

    pub fn end(&mut self, filters: Vec<Filter>, cut: bool, at: (usize, usize)) {
        let Some(o) = self.open.pop() else { return };
        let m = &self.turns[at.1];
        let far = filters.iter().map(|f| match f {
            Filter::Blur(s) | Filter::Shine(s) => soft(*s, m) * 3.0,
            Filter::Drop(s) => soft(s.blur, m) * 1.5 + s.x.abs().max(s.y.abs()) * zoom(m),
            _ => 0.0,
        }).sum::<f32>().min(1600.0);
        let n = self.items.len();
        let area = wider(self.items[o].area, far as i32 + (far > 0.0) as i32);
        (self.items[o].op, self.items[o].area) = (Op::Begin(n, far), area);
        self.add(Op::End { filters, cut }, at, area);
    }

    pub fn clip(&mut self, up: usize, turn: usize, path: Vec<Seg>) -> usize {
        self.clips.push(Clip { up, turn, path });
        self.clips.len() - 1
    }

    pub fn turn(&mut self, up: usize, m: &Turn) -> usize {
        let m = then(&self.turns[up], m);
        self.turns.push(m);
        self.turns.len() - 1
    }
}

// ---------- colors that run into each other ----------

/// A gradient over a box.
fn fade(kind: u8, aim: &str, stops: &[(Color, Option<Len>)], again: bool, r: Rect, s: &Style) -> Fade {
    let [x, y, w, h] = r;
    let u = s.units();
    let len = |v: &str| css::len(v, &u);
    let (shape, at) = aim.split_once("at ").unwrap_or((aim, ""));
    let (cx, cy) = style::place(at, &len).unwrap_or((Len::Fix(0.0, 0.5), Len::Fix(0.0, 0.5)));
    let (cx, cy) = (x + cx.or0(w), y + cy.or0(h));
    let (m, long) = match kind {
        b'r' => {
            let (l, t) = ((cx - x).abs(), (cy - y).abs());
            let (r, d) = ((x + w - cx).abs(), (y + h - cy).abs());
            let near = shape.contains("closest");
            let pick = |a: f32, b: f32| if near { a.min(b) } else { a.max(b) };
            let (mut rx, mut ry) = (pick(l, r), pick(t, d));
            let words = css::words(shape);
            let given: Vec<f32> = words.iter().enumerate().filter_map(|(k, v)| len(v).map(|l| l.or0(if k == 0 { w } else { h }))).collect();
            let round = shape.contains("circle") || given.len() == 1;
            if let Some(a) = given.first() {
                (rx, ry) = (*a, *given.get(1).unwrap_or(a));
            } else if !shape.contains("side") {
                // to the corner
                let to = if round { rx.hypot(ry) } else { std::f32::consts::SQRT_2 };
                (rx, ry) = if round { (to, to) } else { (rx * to, ry * to) };
            } else if round {
                (rx, ry) = (pick(rx, ry), pick(rx, ry));
            }
            let (rx, ry) = (rx.max(0.01), ry.max(0.01));
            ([1.0 / rx, 0.0, 0.0, 1.0 / ry, -cx / rx, -cy / ry], rx)
        }
        b'c' => {
            let (s, c) = shape.trim().strip_prefix("from ").and_then(style::angle).unwrap_or(0.0).to_radians().sin_cos();
            (then(&[c, -s, s, c, 0.0, 0.0], &[1.0, 0.0, 0.0, 1.0, -cx, -cy]), 1.0)
        }
        _ => {
            let side = |a: &str, b: &str| if aim.contains(a) { -1.0 } else if aim.contains(b) { 1.0 } else { 0.0 };
            let (mut dx, mut dy) = (side("left", "right"), side("top", "bottom"));
            if let Some(a) = style::angle(aim) {
                let (s, c) = a.to_radians().sin_cos();
                (dx, dy) = (s, -c);
            } else if dx != 0.0 && dy != 0.0 {
                let l = w.hypot(h).max(0.01);
                (dx, dy) = (dx * h / l, dy * w / l);
            } else if dx == 0.0 && dy == 0.0 {
                dy = 1.0;
            }
            let long = ((w * dx).abs() + (h * dy).abs()).max(0.01);
            let (a, b) = (dx / long, dy / long);
            let (mx, my) = (x + w / 2.0, y + h / 2.0);
            ([a, -b, b, a, 0.5 - a * mx - b * my, b * mx - a * my], long)
        }
    };
    let places: Vec<Option<f32>> = stops.iter().map(|(_, l)| l.as_ref().map(|l| l.or0(long) / long)).collect();
    Fade { kind, m, stops: spaced(stops.iter().map(|s| s.0), places), again }
}

/// Stops without a place share the room between their neighbors, and none comes before the one in front.
pub fn spaced(colors: impl Iterator<Item = Color>, mut at: Vec<Option<f32>>) -> Vec<(f32, [f32; 4])> {
    let n = at.len();
    if n == 0 {
        return vec![];
    }
    at[0] = at[0].or(Some(0.0));
    at[n - 1] = at[n - 1].or(Some(1.0));
    let (mut last, mut k) = (at[0].unwrap_or(0.0), 0);
    let mut out = vec![];
    for c in colors {
        if at[k].is_none() {
            let next = at[k..].iter().position(|a| a.is_some()).unwrap_or(1);
            let z = at.get(k + next).copied().flatten().unwrap_or(1.0).max(last);
            at[k] = Some(last + (z - last) / (next + 1) as f32);
        }
        last = last.max(at[k].unwrap_or(last));
        out.push((last, [c.r * c.a, c.g * c.a, c.b * c.a, c.a * 255.0]));
        k += 1;
    }
    out
}

impl Fade {
    /// How far along the colors this place is,
    #[cfg_attr(fast, optimize(speed))]
    fn at(&self, x: f32, y: f32) -> f32 {
        let p = to(&self.m, (x, y));
        let t = match self.kind {
            b'r' => (p.0 * p.0 + p.1 * p.1).sqrt(),
            b'c' => (p.0.atan2(-p.1) / std::f32::consts::TAU).rem_euclid(1.0),
            _ => p.0,
        };
        match (self.stops.first(), self.stops.last()) {
            (Some(first), Some(last)) if self.again && last.0 > first.0 => first.0 + (t - first.0).rem_euclid(last.0 - first.0),
            _ => t,
        }
    }

    /// and which one is there.
    #[cfg_attr(fast, optimize(speed))]
    fn color(&self, t: f32) -> Px {
        let k = self.stops.iter().position(|s| s.0 > t).unwrap_or(self.stops.len());
        let c = match (k.checked_sub(1).and_then(|k| self.stops.get(k)), self.stops.get(k)) {
            (Some(a), Some(b)) => {
                let t = (t - a.0) / (b.0 - a.0);
                std::array::from_fn(|i| a.1[i] + (b.1[i] - a.1[i]) * t)
            }
            (Some(one), None) | (None, Some(one)) => one.1,
            _ => [0.0; 4],
        };
        c.map(|x| (x + 0.5) as u8)
    }
}

pub fn px(c: Color) -> Px {
    [c.r * c.a, c.g * c.a, c.b * c.a, c.a * 255.0].map(|x| (x + 0.5) as u8)
}

// ---------- from boxes to shapes ----------

pub struct Painter<'a> {
    pub tree: &'a mut Tree,
    pub doc: &'a Doc,
    pub sheet: &'a Sheet,
    pub album: &'a Album,
    pub list: List,
    pub paper: Color,
    pub at: Vec<At>,
    pub seen: Vec<[(usize, usize); 2]>, // clip and turn of each box, and of what is inside
    bare: usize,                    // the box whose background fills the whole page
    pub k: f32,                     // how many pixels a pixel of the page gets
    stencil: bool,                  // only the shapes of the letters count
}

fn grow(r: Rect, by: [f32; 4]) -> Rect {
    [r[0] - by[3], r[1] - by[0], (r[2] + by[1] + by[3]).max(0.0), (r[3] + by[0] + by[2]).max(0.0)]
}

fn minus(a: [f32; 4]) -> [f32; 4] {
    a.map(|x| -x)
}

/// Round corners of a box inside of another.
fn inner(c: &[At; 4], by: [f32; 4]) -> [At; 4] {
    std::array::from_fn(|k| {
        let (x, y) = (if k == 0 || k == 3 { by[3] } else { by[1] }, if k < 2 { by[0] } else { by[2] });
        if c[k].0 <= 0.0 || c[k].1 <= 0.0 { (0.0, 0.0) } else { ((c[k].0 - x).max(0.0), (c[k].1 - y).max(0.0)) }
    })
}

fn boxed(r: Rect, c: &[At; 4]) -> Vec<Seg> {
    let mut p = vec![];
    rounded(r, c, &mut p);
    p
}

const SHARP: [At; 4] = [(0.0, 0.0); 4];

fn turned(s: &Style, x: f32, y: f32, w: f32, h: f32) -> Option<Turn> {
    if s.moves.is_empty() && s.moved.iter().all(|m| m.is_none()) {
        return None;
    }
    let (ox, oy) = (x + s.origin.0.or0(w), y + s.origin.1.or0(h));
    let mut m = [1.0, 0.0, 0.0, 1.0, ox, oy];
    for one in s.moved.iter().flatten().chain(&s.moves) {
        m = then(&m, &match one {
            Move::By(a, b) => [1.0, 0.0, 0.0, 1.0, a.or0(w), b.or0(h)],
            Move::Matrix(m) => *m,
        });
    }
    Some(then(&m, &[1.0, 0.0, 0.0, 1.0, -ox, -oy]))
}

impl<'a> Painter<'a> {
    pub fn new(tree: &'a mut Tree, doc: &'a Doc, sheet: &'a Sheet, album: &'a Album, k: f32) -> Painter<'a> {
        let n = tree.all.len();
        Painter { tree, doc, sheet, album, list: List::new(k), paper: Color::hex(0xffffff), at: vec![(0.0, 0.0); n], seen: vec![[(0, 0); 2]; n], bare: NONE, k, stencil: false }
    }

    /// The whole page.
    pub fn page(&mut self) {
        self.places();
        // the background of the page is that of its first element, or else of its body
        let html = self.tree.all[0].kids.iter().copied().find(|&b| self.tree.boxy(b));
        let body = html.and_then(|h| self.tree.all[h].kids.iter().copied().find(|&b| self.tree.all[b].node != NONE && self.doc.nodes[self.tree.all[b].node].tag == "body"));
        let plain = |b: &usize| self.tree.all[*b].style.bg.a == 0.0 && self.tree.all[*b].style.layers.is_empty();
        let whole = [0.0, 0.0, view_w(), self.tree.height];
        if let Some(b) = html.filter(|b| !plain(b)).or(body.filter(|b| !plain(b))) {
            let s = self.tree.all[b].style.clone();
            self.paper = css::over(&s.bg, &self.paper);
            let (r, x) = (self.rect(html.unwrap_or(b)), boxed(whole, &SHARP));
            for l in s.layers.iter().rev() {
                self.layer(&s, l, [r, r, r], x.clone(), (0, 0));
            }
            self.bare = b;
        }
        self.paint(0, true);
    }

    fn style(&self, b: usize) -> Rc<Style> {
        self.tree.all[b].style.clone()
    }

    /// The border box, with its edges on whole pixels.
    pub fn rect(&self, b: usize) -> Rect {
        let (q, (x, y)) = (&self.tree.all[b], self.at[b]);
        self.snap([x, y, q.w, q.h])
    }

    fn snap(&self, r: Rect) -> Rect {
        let s = |v: f32| (v * self.k).round() / self.k;
        let (x, y) = (s(r[0]), s(r[1]));
        [x, y, s(r[0] + r[2]) - x, s(r[1] + r[3]) - y]
    }

    fn corners(s: &Style, r: Rect) -> [At; 4] {
        let c: [At; 4] = std::array::from_fn(|k| (s.radius[k].0.or0(r[2]).max(0.0), s.radius[k].1.or0(r[3]).max(0.0)));
        let part = |room: f32, a: f32, b: f32| if a + b > room { room / (a + b) } else { 1.0 };
        let k = part(r[2], c[0].0, c[1].0).min(part(r[3], c[1].1, c[2].1)).min(part(r[2], c[2].0, c[3].0)).min(part(r[3], c[3].1, c[0].1));
        c.map(|c| (c.0 * k, c.1 * k))
    }

    /// Where each box is, what cuts it off, and how it is turned.
    fn places(&mut self) {
        let mut stack = vec![0usize];
        while let Some(b) = stack.pop() {
            let s = self.style(b);
            let q = &self.tree.all[b];
            let (up, boxy, w, h) = (q.up, self.tree.boxy(b), q.w, q.h);
            let (base, mut own) = if up == NONE { ((0.0, 0.0), (0, 0)) } else { (self.at[up], self.seen[up][1]) };
            self.at[b] = if boxy { (base.0 + q.x, base.1 + q.y) } else { base };
            if boxy && s.out_of_flow() {
                let p = self.tree.holder(b);
                own.0 = if p == NONE { 0 } else { self.seen[p][1].0 };
            }
            let (x, y) = self.at[b];
            if let (Some(m), true) = (turned(&s, x, y, w, h), boxy) {
                own.1 = self.list.turn(own.1, &m);
            }
            if let (Some(c), true) = (&s.clip, boxy) {
                if let Some(p) = clip_path(c, self.rect(b), &s) {
                    own.0 = self.list.clip(own.0, own.1, p);
                }
            }
            let mut inside = own;
            // (what the first two elements cut off is up to the window)
            let top = b == 0 || self.tree.all[up].up == NONE || self.tree.all[self.tree.all[up].up].up == NONE;
            if boxy && !top && s.clips() && w < 1e6 {
                let r = self.rect(b);
                let rim = self.tree.all[b].rim;
                let mut pad = grow(r, minus(rim));
                if s.over.0 == K::Visible {
                    (pad[0], pad[2]) = (-1e5, 2e5);
                }
                if s.over.1 == K::Visible {
                    (pad[1], pad[3]) = (-1e5, 3e5);
                }
                // (a field cuts its words off where its padding begins)
                if self.doc.nodes.get(q.node).is_some_and(|n| n.tag == "input") {
                    (pad[0], pad[2]) = (pad[0] + q.pad[3], pad[2] - q.pad[1] - q.pad[3]);
                }
                inside.0 = self.list.clip(own.0, own.1, boxed(pad, &inner(&Self::corners(&s, r), rim)));
            }
            self.seen[b] = [own, inside];
            stack.extend(self.tree.all[b].kids.iter().rev());
        }
    }

    // ---------- what comes first ----------

    fn flexy(&self, b: usize) -> bool {
        b != NONE && matches!(self.tree.all[b].style.display, K::Flex | K::InlineFlex | K::Grid | K::InlineGrid)
    }

    /// Painted as one, with an order of its own inside.
    fn stacks(&self, b: usize) -> bool {
        let q = &self.tree.all[b];
        let s = &q.style;
        self.tree.boxy(b) && (q.up == NONE || (s.z.is_some() && (s.position != K::Static || self.flexy(q.up))) || s.opacity < 1.0 || !s.moves.is_empty() || s.moved.iter().any(|m| m.is_some()) || s.filter.is_some() || s.clip.is_some() || !s.masks.is_empty() || matches!(s.position, K::Fixed | K::Sticky))
    }

    fn lifted(&self, b: usize) -> bool {
        self.tree.boxy(b) && (self.tree.all[b].style.position != K::Static || self.stacks(b))
    }

    /// Stands among the letters, or as a part of a flexible row.
    fn atomic(&self, b: usize) -> bool {
        self.tree.boxy(b) && (self.flexy(self.tree.all[b].up) || !self.tree.blocky(b))
    }

    fn find(&self, b: usize, out: &mut Vec<(i32, usize)>) {
        for &k in &self.tree.all[b].kids {
            let own = self.stacks(k);
            if self.lifted(k) {
                out.push((if own { self.tree.all[k].style.z.unwrap_or(0) } else { 0 }, k));
            }
            if !own {
                self.find(k, out);
            }
        }
    }

    fn paint(&mut self, b: usize, real: bool) {
        let s = self.style(b);
        let see = self.seen[b][0];
        let filters = filters(s.filter.as_deref().unwrap_or(""), &s);
        let apart = real && (s.opacity < 1.0 || !filters.is_empty() || !s.masks.is_empty());
        if apart {
            if s.opacity == 0.0 {
                return;
            }
            self.list.begin();
        }
        let mut over = vec![];
        if real {
            self.find(b, &mut over);
            over.sort_by_key(|o| o.0);
        }
        self.own(b);
        let low = over.iter().filter(|o| o.0 < 0).count();
        for o in &over[..low] {
            self.paint(o.1, true);
        }
        self.blocks(b);
        self.floats(b);
        self.letters(b);
        for o in &over[low..] {
            self.paint(o.1, self.stacks(o.1));
        }
        if apart {
            if !s.masks.is_empty() {
                let r = self.rect(b);
                let q = &self.tree.all[b];
                let pad = grow(r, minus(q.rim));
                let boxes = [r, pad, grow(pad, minus(q.pad))];
                self.list.begin();
                for l in s.masks.iter().rev() {
                    self.layer(&s, l, boxes, boxed(r, &SHARP), see);
                }
                self.list.end(vec![], true, see);
            }
            let mut f = filters;
            if s.opacity < 1.0 {
                f.push(Filter::Alpha(s.opacity));
            }
            self.list.end(f, false, see);
        }
    }

    fn kids(&self, b: usize) -> Vec<usize> {
        let mut k: Vec<usize> = self.tree.all[b].kids.iter().copied().filter(|&k| !self.lifted(k)).collect();
        if self.flexy(b) {
            k.sort_by_key(|&k| self.tree.all[k].style.order);
        }
        k
    }

    /// Backgrounds and borders of the blocks inside.
    fn blocks(&mut self, b: usize) {
        for k in self.kids(b) {
            if self.tree.boxy(k) && self.tree.all[k].style.float == K::None && !self.atomic(k) {
                self.own(k);
                self.blocks(k);
            }
        }
    }

    fn floats(&mut self, b: usize) {
        for k in self.kids(b) {
            if self.tree.boxy(k) && self.tree.all[k].style.float != K::None {
                self.paint(k, false);
            } else if !self.atomic(k) {
                self.floats(k);
            }
        }
    }

    fn letters(&mut self, b: usize) {
        self.mark(b);
        let (x, y) = self.at[b];
        let see = self.seen[b][1];
        let n = self.tree.all[b].lines.len();
        for l in 0..n {
            for f in 0..self.tree.all[b].lines[l].frags.len() {
                let f = self.tree.all[b].lines[l].frags[f];
                match f.what {
                    What::Atom(k) => if !self.lifted(k) { self.paint(k, false) },
                    What::Rim { b, first, last } => {
                        let q = &self.tree.all[b];
                        let (mut rim, mut pad, s) = (q.rim, q.pad, q.style.clone());
                        let mut edge = s.edge;
                        for (k, there) in [(3, first), (1, last)] {
                            if !there {
                                (rim[k], pad[k], edge[k].w) = (0.0, 0.0, 0.0);
                            }
                        }
                        let r = self.snap([x + f.x, y + f.y, f.w, f.h]);
                        let mut c = Self::corners(&s, r);
                        for (k, there) in [first, last, last, first].iter().enumerate() {
                            if !there {
                                c[k] = (0.0, 0.0);
                            }
                        }
                        self.dress(&s, r, c, rim, pad, &edge, see);
                    }
                    What::Text { run, from, to, wider } => self.text(run, from, to, wider, (x + f.x, y + f.y), f.w, see),
                }
            }
        }
        for k in self.kids(b) {
            if self.tree.boxy(k) && self.tree.all[k].style.float == K::None {
                if !self.atomic(k) {
                    self.letters(k);
                } else if n == 0 {
                    self.paint(k, false);
                }
            }
        }
    }

    // ---------- one box ----------

    fn own(&mut self, b: usize) {
        let q = &self.tree.all[b];
        let (mut s, rim, pad, edges) = (q.style.clone(), q.rim, q.pad, q.edges);
        let (r, see) = (self.rect(b), self.seen[b][0]);
        if b == self.bare {
            // (its background is that of the whole page, which is there already)
            s = Rc::new(Style { bg: Color { a: 0.0, ..s.bg }, layers: vec![].into(), ..(*s).clone() });
        }
        if !s.visible || self.stencil || (r[2] <= 0.0 && r[3] <= 0.0) {
            return;
        }
        let c = Self::corners(&s, r);
        let edges = edges.unwrap_or(s.edge);
        // (the looks a form field has of itself)
        let given = matches!(edges[0].kind, K::Inset | K::Outset) && edges[0].w == 2.0 && edges[0].color == Some(Color::hex(0x767676));
        if given {
            let c = [(2.5, 2.5); 4];
            self.list.flat(boxed(r, &c), Color::hex(0x767676), see);
            self.list.flat(boxed(grow(r, [-1.0; 4]), &[(1.5, 1.5); 4]), s.bg, see);
        } else {
            self.dress(&s, r, c, rim, pad, &edges, see);
        }
        if let Kind::Pic(p) = &self.tree.all[b].kind {
            let p = p.clone();
            let by: [f32; 4] = std::array::from_fn(|k| -rim[k] - pad[k]);
            self.pic(b, &p, &s, grow(r, by), &inner(&c, by.map(|x| -x)));
        }
    }

    /// Shadows, background and borders.
    fn dress(&mut self, s: &Style, r: Rect, c: [At; 4], rim: [f32; 4], pad: [f32; 4], edges: &[Edge; 4], see: (usize, usize)) {
        if !s.visible || self.stencil {
            return;
        }
        let whole = boxed(r, &c);
        let inside = grow(r, minus(rim));
        for h in s.shadows.iter().rev().filter(|h| !h.inset && h.color.a > 0.0) {
            let by = [h.spread; 4];
            let q = grow([r[0] + h.x, r[1] + h.y, r[2], r[3]], by);
            let c = c.map(|c| if c.0 > 0.0 && c.1 > 0.0 { ((c.0 + h.spread).max(0.0), (c.1 + h.spread).max(0.0)) } else { c });
            self.list.push(Op::Shadow { path: boxed(q, &c), near: whole.clone(), inside: false, blur: h.blur / 2.0, color: h.color }, see);
        }
        let boxes = [r, inside, grow(inside, minus(pad))];
        let shape = |k: K| match k {
            K::PaddingBox => boxed(inside, &inner(&c, rim)),
            K::ContentBox => boxed(boxes[2], &inner(&inner(&c, rim), pad)),
            _ => whole.clone(),
        };
        let fills = s.layers.last().map_or(K::BorderBox, |l| l.clip);
        if fills != K::Text {
            self.list.flat(shape(fills), s.bg, see);
        }
        for l in s.layers.iter().rev() {
            self.layer(s, l, boxes, shape(l.clip), see);
        }
        for h in s.shadows.iter().rev().filter(|h| h.inset && h.color.a > 0.0) {
            let q = grow([inside[0] + h.x, inside[1] + h.y, inside[2], inside[3]], [-h.spread; 4]);
            self.list.push(Op::Shadow { path: boxed(q, &inner(&inner(&c, rim), [h.spread; 4])), near: boxed(inside, &inner(&c, rim)), inside: true, blur: h.blur / 2.0, color: h.color }, see);
        }
        self.border(r, &c, edges, s.color, see);
        if s.outline.w > 0.0 {
            let by = s.outline.w + s.outline_gap;
            let c = c.map(|c| if c.0 > 0.0 { (c.0 + by, c.1 + by) } else { c });
            self.border(grow(r, [by; 4]), &c, &[s.outline; 4], s.color, see);
        }
    }

    fn border(&mut self, r: Rect, c: &[At; 4], edges: &[Edge; 4], now: Color, see: (usize, usize)) {
        let w = [0, 1, 2, 3].map(|k| edges[k].w.min(r[2 + (k % 2 == 0) as usize]));
        let color = |k: usize| edges[k].color.unwrap_or(now);
        let on: Vec<usize> = (0..4).filter(|&k| w[k] > 0.0 && color(k).a > 0.0).collect();
        let Some(&one) = on.first() else { return };
        let ring = |a: f32, z: f32| {
            let (a, z) = (w.map(|w| w * a), w.map(|w| w * z));
            let mut p = boxed(grow(r, minus(a)), &inner(c, a));
            rounded(grow(r, minus(z)), &inner(c, z), &mut p);
            p
        };
        let same = (0..4).all(|k| w[k] == 0.0 || (edges[k].kind == K::Solid && color(k) == color(one)));
        let sharp = c.iter().all(|c| c.0 == 0.0);
        let [x, y, z, d] = [r[0], r[1], r[0] + r[2], r[1] + r[3]];
        if same {
            // (in a PDF file, a side without a width would show as a hairline if it was part of the ring)
            let (top, low) = (y + w[0], (r[3] - w[0] - w[2]).max(0.0));
            if on.len() < 4 && sharp {
                for k in on {
                    let side = [[x, y, r[2], w[0]], [z - w[1], top, w[1], low], [x, d - w[2], r[2], w[2]], [x, top, w[3], low]][k];
                    self.list.flat(boxed(side, &SHARP), color(one), see);
                }
                return;
            }
            if on.len() < 4 {
                let none = w.map(|w| (w == 0.0) as u8 as f32);
                let mut path = boxed(grow(r, [1.0; 4]), &SHARP);
                rounded(grow(grow(r, minus(w)), none), &inner(c, w), &mut path);
                let cut = (self.list.clip(see.0, see.1, boxed(r, c)), see.1);
                return self.list.push(Op::Shape { path, odd: true, ink: Ink::Flat(color(one)) }, cut);
            }
            return self.list.push(Op::Shape { path: ring(0.0, 1.0), odd: true, ink: Ink::Flat(color(one)) }, see);
        }
        let outer = [(x, y), (z, y), (z, d), (x, d)];
        let deep = [(x + w[3], y + w[0]), (z - w[1], y + w[0]), (z - w[1], d - w[2]), (x + w[3], d - w[2])];
        for k in on {
            let j = (k + 1) % 4;
            let (a, b, e, f) = (outer[k], outer[j], deep[j], deep[k]);
            let side = vec![Seg::Move(a.0, a.1), Seg::Line(b.0, b.1), Seg::Line(e.0, e.1), Seg::Line(f.0, f.1), Seg::Close];
            let (kind, c, t) = (edges[k].kind, color(k), w[k]);
            let shade = |dark: bool| if dark { Color { r: c.r * 0.6, g: c.g * 0.6, b: c.b * 0.6, a: c.a } } else { c };
            if sharp && matches!(kind, K::Solid | K::Inset | K::Outset) {
                let dark = match kind {
                    K::Inset => k == 0 || k == 3,
                    K::Outset => k == 1 || k == 2,
                    _ => false,
                };
                self.list.flat(side, shade(dark), see);
                continue;
            }
            let cut = (self.list.clip(see.0, see.1, side), see.1);
            let parts: &[(f32, f32, bool)] = match kind {
                K::Double if t >= 3.0 => &[(0.0, 0.34, false), (0.67, 1.0, false)],
                K::Groove | K::Ridge => if (kind == K::Groove) == (k == 0 || k == 3) { &[(0.0, 0.5, true), (0.5, 1.0, false)] } else { &[(0.0, 0.5, false), (0.5, 1.0, true)] },
                K::Dashed | K::Dotted => {
                    // along the middle of the side, so that it ends with a dash
                    let p = |a: At, b: At| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                    let (a, b) = (p(a, f), p(b, e));
                    let long = (b.0 - a.0).hypot(b.1 - a.1) + t;
                    let dot = if kind == K::Dotted { t } else if t < 3.0 { 3.0 * t } else { 2.0 * t };
                    let n = ((long / dot - 1.0) / 2.0).round().max(1.0);
                    let gap = ((long - dot) / n - dot).max(0.0);
                    let round = kind == K::Dotted && t > 1.5;
                    let pen = Pen { w: t, round: (round, false), dash: if round { vec![0.0, dot + gap] } else { vec![dot, gap] }, ..Pen::default() };
                    let d = ((b.0 - a.0) / (long - t).max(0.01), (b.1 - a.1) / (long - t).max(0.01));
                    let out = if round { 0.0 } else { t / 2.0 };
                    let line = [Seg::Move(a.0 - d.0 * out, a.1 - d.1 * out), Seg::Line(b.0 + d.0 * out, b.1 + d.1 * out)];
                    self.list.flat(raster::stroke(&line, &pen, self.k), c, cut);
                    continue;
                }
                _ => &[(0.0, 1.0, false)],
            };
            for (a, z, dark) in parts {
                self.list.push(Op::Shape { path: ring(*a, *z), odd: true, ink: Ink::Flat(shade(*dark)) }, cut);
            }
        }
    }

    /// A picture or a gradient behind a box (the border box, and what is inside of its border and its padding).
    fn layer(&mut self, s: &Style, l: &Layer, boxes: [Rect; 3], path: Vec<Seg>, see: (usize, usize)) {
        let Some(image) = &l.image else { return };
        let o = boxes[match l.origin {
            K::BorderBox => 0,
            K::ContentBox => 2,
            _ => 1,
        }];
        let own = if let Image::Url(u) = image { self.album.size(u) } else { [None; 3] };
        if let (Image::Url(_), [None, None, None]) = (image, own) {
            return;
        }
        let (mut w, mut h) = match &l.size {
            Err(k) => {
                let shape = own[2].unwrap_or(o[2] / o[3].max(0.01));
                let wide = o[2] / o[3].max(0.01) > shape;
                if wide == (*k == K::Cover) { (o[2], o[2] / shape) } else { (o[3] * shape, o[3]) }
            }
            Ok((a, b)) => match (a.at(Some(o[2])), b.at(Some(o[3]))) {
                (Some(a), Some(b)) => (a, b),
                (Some(a), None) => (a, own[2].map_or(own[1].unwrap_or(o[3]), |r| a / r)),
                (None, Some(b)) => (own[2].map_or(own[0].unwrap_or(o[2]), |r| b * r), b),
                _ => {
                    let w = own[0].or(own[1].zip(own[2]).map(|(h, r)| h * r));
                    let h = own[1].or(w.zip(own[2]).map(|(w, r)| w / r));
                    match own[2] {
                        Some(r) if w.is_none() => if o[2] / o[3].max(0.01) < r { (o[2], o[2] / r) } else { (o[3] * r, o[3]) },
                        _ => (w.unwrap_or(o[2]), h.unwrap_or(o[3])),
                    }
                }
            },
        };
        if w * self.k < 0.5 || h * self.k < 0.5 || w.is_nan() || h.is_nan() {
            return;
        }
        let mut step = (w, h);
        for (k, rep) in [l.repeat.0, l.repeat.1].into_iter().enumerate() {
            let (room, size, step) = if k == 0 { (o[2], &mut w, &mut step.0) } else { (o[3], &mut h, &mut step.1) };
            match rep {
                K::NoRepeat => *step = 0.0,
                K::Round => {
                    *size = room / (room / *size).round().max(1.0);
                    *step = *size;
                }
                K::Space => {
                    let n = (room / *size).floor();
                    *step = if n > 1.0 { *size + (room - n * *size) / (n - 1.0) } else { 0.0 };
                }
                _ => {}
            }
        }
        let spaced = |k: K, room: f32, at: &Len, size: f32| if k == K::Space { 0.0 } else { at.or0(room - size) };
        let at = [o[0] + spaced(l.repeat.0, o[2], &l.at.0, w), o[1] + spaced(l.repeat.1, o[3], &l.at.1, h), w, h];
        let tile = Tile { at: if matches!(image, Image::Url(_)) { self.snap(at) } else { at }, step };
        let ink = match image {
            Image::Url(u) => Ink::Pic(u.clone(), tile),
            Image::Gradient(kind, aim, stops, again) => Ink::Fade(Rc::new(fade(*kind, aim, stops, *again, tile.at, s)), tile),
        };
        if l.clip == K::Text {
            self.list.begin();
            self.list.push(Op::Shape { path, odd: false, ink }, see);
            self.list.begin();
            let b = (0..self.at.len()).find(|&b| std::ptr::eq(&*self.tree.all[b].style, s));
            if let Some(b) = b {
                let b = if matches!(self.tree.all[b].kind, Kind::Inline) { self.tree.base(b) } else { b };
                let was = std::mem::replace(&mut self.stencil, true);
                self.letters(b);
                self.stencil = was;
            }
            self.list.end(vec![], true, see);
            return self.list.end(vec![], false, see);
        }
        self.list.push(Op::Shape { path, odd: false, ink }, see);
    }

    fn pic(&mut self, b: usize, p: &Pic, s: &Style, r: Rect, c: &[At; 4]) {
        let see = self.seen[b][0];
        if r[2] <= 0.0 || r[3] <= 0.0 {
            return;
        }
        let gray = Color::hex(0x767676);
        let blue = Color::hex(0x0075ff);
        let [x, y, w, h] = r;
        match p {
            Pic::Url(u) => {
                let own = self.tree.all[b].natural;
                let (nw, nh) = (own[0].unwrap_or(w), own[1].unwrap_or(h));
                let (a, z) = ((w / nw).min(h / nh), (w / nw).max(h / nh));
                let k = match s.fit {
                    K::Contain => a,
                    K::Cover => z,
                    K::None => 1.0,
                    K::ScaleDown => a.min(1.0),
                    _ => 0.0,
                };
                let (iw, ih) = if k == 0.0 { (w, h) } else { (nw * k, nh * k) };
                let at = self.snap([x + s.fit_at.0.or0(w - iw), y + s.fit_at.1.or0(h - ih), iw, ih]);
                self.list.push(Op::Shape { path: boxed(r, c), odd: false, ink: Ink::Pic(u.clone(), Tile { at, step: (0.0, 0.0) }) }, see);
            }
            Pic::Svg => {
                let see = if s.clips() { (self.list.clip(see.0, see.1, boxed(r, c)), see.1) } else { see };
                let node = self.tree.all[b].node;
                crate::svg::inline(&mut self.list, self.tree, self.doc, self.sheet, node, s, r, see);
            }
            Pic::Check(round, on) => {
                let edge = if *round { [(w / 2.0, h / 2.0); 4] } else { [(2.5, 2.5); 4] };
                let smaller = |c: [At; 4], k: f32| c.map(|c| (c.0 - k, c.1 - k));
                self.list.flat(boxed(r, &edge), if *on { blue } else { gray }, see);
                if !on || *round {
                    self.list.flat(boxed(grow(r, [-1.0; 4]), &smaller(edge, 1.0)), Color::hex(0xffffff), see);
                }
                if *on && *round {
                    self.list.flat(boxed(grow(r, [-3.0; 4]), &smaller(edge, 3.0)), blue, see);
                } else if *on {
                    let at = |a: f32, b: f32| (x + w * a, y + h * b);
                    let (a, b, c) = (at(0.2, 0.52), at(0.42, 0.74), at(0.8, 0.28));
                    let path = [Seg::Move(a.0, a.1), Seg::Line(b.0, b.1), Seg::Line(c.0, c.1)];
                    self.list.flat(raster::stroke(&path, &Pen { w: w * 0.15, ..Pen::default() }, self.k), Color::hex(0xffffff), see);
                }
            }
            Pic::Bar(full, knob) => {
                let t = if *knob { 6.0 } else { h.min(8.0) };
                let bar = [x, y + (h - t) / 2.0, w, t];
                let ends = [(t / 2.0, t / 2.0); 4];
                self.list.flat(boxed(bar, &ends), Color::hex(0xb2b2b2), see);
                self.list.flat(boxed(grow(bar, [-1.0; 4]), &[(t / 2.0 - 1.0, t / 2.0 - 1.0); 4]), Color::hex(0xefefef), see);
                let along = if *knob { 8.0 + (w - 16.0) * full } else { w * full };
                self.list.flat(boxed([bar[0], bar[1], along, t], &ends), blue, see);
                if *knob {
                    self.list.flat(boxed([x + along - 8.0, y + h / 2.0 - 8.0, 16.0, 16.0], &[(8.0, 8.0); 4]), blue, see);
                }
            }
            Pic::Lost => {
                // a sheet of paper with a landscape on it
                let r = [x + 1.0, y + 2.0, 14.0, 12.0];
                let light = Color::hex(0xb7bec7);
                self.list.push(Op::Shape { path: [boxed(r, &SHARP), boxed(grow(r, [-1.0; 4]), &SHARP)].concat(), odd: true, ink: Ink::Flat(light) }, see);
                let p = |a: f32, b: f32| (r[0] + a, r[1] + b);
                let hill = [p(2.0, 10.0), p(6.0, 4.0), p(9.0, 8.0), p(10.5, 6.5), p(12.0, 10.0)];
                self.list.flat(hill.iter().enumerate().map(|(k, p)| if k == 0 { Seg::Move(p.0, p.1) } else { Seg::Line(p.0, p.1) }).collect(), Color::hex(0x70a45a), see);
            }
            Pic::Empty => {}
        }
    }

    // ---------- text ----------

    fn text(&mut self, run: usize, from: usize, end: usize, wider: f32, at: At, w: f32, see: (usize, usize)) {
        let s = self.tree.runs[run].style.clone();
        if !s.visible {
            return;
        }
        // (an inline element can be see-through without being a box)
        let (mut fade, mut up) = (1.0, self.tree.runs[run].up);
        while up != NONE && matches!(self.tree.all[up].kind, Kind::Inline) {
            fade *= self.tree.all[up].style.opacity;
            up = self.tree.all[up].up;
        }
        if self.stencil {
            return self.list.letters(Op::Text { run, from, to: end, wider, at, color: Color::BLACK, blur: 0.0 }, see, w, s.size);
        }
        let set = self.tree.fonts.set(&s);
        for r in s.ruled.iter() {
            let t = r.w.unwrap_or((s.size / 10.0).max(1.0)).round().max(1.0 / self.k);
            for (bit, y) in [(1, (t / 2.0).ceil().max(1.0) + r.gap), (4, -set.up)] {
                if r.lines & bit != 0 {
                    self.rule(r, [at.0, at.1.round() + y, w, t], (run, from, end, at, wider), fade, see);
                }
            }
        }
        for g in s.glow.iter().rev().filter(|g| g.color.a > 0.0) {
            self.list.letters(Op::Text { run, from, to: end, wider, at: (at.0 + g.x, at.1 + g.y), color: g.color.fade(fade), blur: g.blur / 2.0 }, see, w, s.size);
        }
        if s.color.a > 0.0 {
            self.list.letters(Op::Text { run, from, to: end, wider, at, color: s.color.fade(fade), blur: 0.0 }, see, w, s.size);
        }
        for r in s.ruled.iter().filter(|r| r.lines & 2 != 0) {
            let t = r.w.unwrap_or((s.size / 10.0).max(1.0)).round().max(1.0 / self.k);
            self.rule(r, [at.0, (at.1 - set.up / 3.0 - t / 2.0).round(), w, t], (run, 0, 0, at, 0.0), fade, see);
        }
    }

    /// A line under, over or through text, which makes room for letters that reach down to it.
    fn rule(&mut self, r: &style::Ruling, line: Rect, (run, from, end, at, wider): (usize, usize, usize, At, f32), fade: f32, see: (usize, usize)) {
        let [x, y, w, t] = line;
        let mut parts = vec![];
        let mut start = x;
        let (fonts, one) = (&self.tree.fonts, &self.tree.runs[run]);
        let mut gx = at.0;
        for g in &one.glyphs[from..end] {
            if let Some(f) = fonts.types.get(g.face as usize) {
                let m = [one.style.size, 0.0, 0.0, one.style.size, gx, at.1];
                // where the letter crosses the line, and a little room around that
                let (mut a, mut z) = (f32::MAX, f32::MIN);
                for (p, _) in raster::flat(&f.font.outline(g.id as usize), &m) {
                    for k in 0..p.len() {
                        let (p, q) = (p[k], p[(k + 1) % p.len()]);
                        let (top, low) = (y - 0.5, y + t + 0.5);
                        if p.1.max(q.1) > top && p.1.min(q.1) < low {
                            let on = |v: f32| if p.1 == q.1 { p.0 } else { p.0 + (q.0 - p.0) * ((v - p.1) / (q.1 - p.1)).clamp(0.0, 1.0) };
                            for v in if p.1 == q.1 { [p.0, q.0] } else { [on(top), on(low)] } {
                                (a, z) = (a.min(v), z.max(v));
                            }
                        }
                    }
                }
                if a < z {
                    let (a, z) = (a - t.max(1.0), z + t.max(1.0));
                    if a > start + 0.1 {
                        parts.push((start, a));
                    }
                    start = start.max(z);
                }
            }
            gx += g.adv + if matches!(g.c, ' ' | '\u{a0}') { wider } else { 0.0 };
        }
        if x + w > start {
            parts.push((start, x + w));
        }
        let c = r.color.fade(fade);
        for (a, z) in parts {
            let line = |y: f32| [Seg::Move(a, y), Seg::Line(z, y)];
            let pen = |dash: Vec<f32>, round: bool| Pen { w: t, round: (round, round), dash, ..Pen::default() };
            let path = match r.kind {
                K::Dashed => raster::stroke(&line(y + t / 2.0), &pen(vec![t * 3.0, t * 2.0], false), self.k),
                K::Dotted if t > 1.5 => raster::stroke(&line(y + t / 2.0), &pen(vec![0.0, t * 2.0], true), self.k),
                K::Dotted => raster::stroke(&line(y + t / 2.0), &pen(vec![t, t], false), self.k),
                K::Wavy => {
                    let (mut p, mut x, step) = (vec![Seg::Move(a, y + t)], a, 2.0 * t + 2.0);
                    while x < z {
                        p.push(Seg::Cubic(x + step, y + t - step, x + step, y + t + step, x + 2.0 * step, y + t));
                        x += 2.0 * step;
                    }
                    raster::stroke(&p, &pen(vec![], false), self.k)
                }
                K::Double => [boxed([a, y, z - a, t], &SHARP), boxed([a, y + 2.0 * t, z - a, t], &SHARP)].concat(),
                _ => boxed([a, y, z - a, t], &SHARP),
            };
            self.list.flat(path, c, see);
        }
    }

    /// What stands before an item of a list, and the arrow of a menu.
    fn mark(&mut self, b: usize) {
        let Some((kind, n)) = self.tree.all[b].mark else { return };
        let (s, see, (x, y)) = (self.style(b), self.seen[b][0], self.at[b]);
        if !s.visible {
            return;
        }
        if kind == K::Down {
            let (w, h) = (self.tree.all[b].w, self.tree.all[b].h);
            let (cx, cy) = (x + w - 10.0, y + h / 2.0);
            let p = [Seg::Move(cx - 4.0, cy - 2.0), Seg::Line(cx, cy + 2.0), Seg::Line(cx + 4.0, cy - 2.0)];
            return self.list.flat(raster::stroke(&p, &Pen { w: 1.6, ..Pen::default() }, self.k), s.color, see);
        }
        let Some(line) = self.first_line(b) else { return };
        let q = &self.tree.all[b];
        let s = q.look.clone().unwrap_or(s);
        let (left, base) = (x + q.rim[3] + q.pad[3], line);
        let up = self.tree.fonts.set(&s).up;
        let dot = ((up * 2.0 / 3.0 + 1.0) / 2.0).floor();
        let at = [left - (up * 2.0 / 3.0).floor() - 6.0, base - up + (3.0 * (up - (up * 2.0 / 3.0).floor()) / 2.0).floor(), dot, dot];
        let round = [(dot / 2.0, dot / 2.0); 4];
        match if s.content.is_some() { K::Decimal } else { kind } {
            K::Disc => self.list.flat(boxed(at, &round), s.color, see),
            K::Square => self.list.flat(boxed(at, &SHARP), s.color, see),
            K::Circle => {
                let mut ring = vec![];
                rounded(grow(at, [-0.5; 4]), &[(dot / 2.0 - 0.5, dot / 2.0 - 0.5); 4], &mut ring);
                self.list.flat(raster::stroke(&ring, &Pen { w: 1.0, ..Pen::default() }, self.k), s.color, see);
            }
            _ => {
                let t = s.content.as_ref().map_or_else(|| numeral(kind, n) + " ", |c| css::words(c).into_iter().filter(|w| w.starts_with(['"', '\''])).map(css::unquote).collect());
                let glyphs = self.tree.fonts.shape(&s, &t);
                let w: f32 = glyphs.iter().map(|g| g.adv).sum();
                let (run, n) = (self.tree.runs.len(), glyphs.len());
                let mut plain = (*s).clone();
                (plain.ruled, plain.glow) = (Rc::default(), Rc::default());
                self.tree.runs.push(crate::layout::Run { style: Rc::new(plain), node: NONE, up: NONE, glyphs });
                self.text(run, 0, n, 0.0, (left - w, base), w, see);
            }
        }
    }

    /// Where the letters of the first line in a box stand.
    fn first_line(&self, b: usize) -> Option<f32> {
        if let Some(l) = self.tree.all[b].lines.first() {
            return Some(self.at[b].1 + l.base);
        }
        self.tree.all[b].kids.iter().find_map(|&k| if self.tree.boxy(k) { self.first_line(k) } else { None }).or_else(|| {
            let q = &self.tree.all[b];
            let set = self.tree.all[b].style.size;
            (q.h > 0.0 || q.kids.is_empty()).then(|| self.at[b].1 + q.pad[0] + q.rim[0] + set)
        })
    }
}

/// The shape `clip-path` (or the old `clip`) lets through.
fn clip_path(v: &str, r: Rect, s: &Style) -> Option<Vec<Seg>> {
    let u = s.units();
    let len = |v: &str| css::len(v, &u);
    let (name, rest) = v.split_once('(')?;
    let inside = &rest[..rest.rfind(')')?];
    let [x, y, w, h] = r;
    let mut p = vec![];
    match name.trim() {
        "rect" => {
            let all: Vec<&str> = inside.split([',', ' ']).filter(|s| !s.is_empty()).collect();
            let side = |k: usize, auto: f32| all.get(k).and_then(|v| len(v)).and_then(|l| l.at(None)).unwrap_or(auto);
            let (t, r, b, l) = (side(0, 0.0), side(1, w), side(2, h), side(3, 0.0));
            rounded([x + l, y + t, (r - l).max(0.0), (b - t).max(0.0)], &SHARP, &mut p);
        }
        "inset" => {
            let (by, round) = inside.split_once("round").unwrap_or((inside, ""));
            let w4: Vec<&str> = css::words(by);
            let side = |k: usize| {
                let pick = [[0, 0, 0, 0], [0, 0, 0, 0], [0, 1, 0, 1], [0, 1, 2, 1], [0, 1, 2, 3]][w4.len().min(4)][k];
                w4.get(pick).and_then(|v| len(v)).map_or(0.0, |l| l.or0(if k % 2 == 0 { h } else { w }))
            };
            let q = grow(r, [0, 1, 2, 3].map(|k| -side(k)));
            let c = css::words(round).first().and_then(|v| len(v)).map_or(0.0, |l| l.or0(q[2].min(q[3]))).min(q[2].min(q[3]) / 2.0);
            rounded(q, &[(c, c); 4], &mut p);
        }
        k @ ("circle" | "ellipse") => {
            let (size, at) = inside.split_once("at ").unwrap_or((inside, ""));
            let at = style::place(at, &len).unwrap_or((Len::Fix(0.0, 0.5), Len::Fix(0.0, 0.5)));
            let (cx, cy) = (at.0.or0(w), at.1.or0(h));
            let size: Vec<&str> = css::words(size);
            let round = k == "circle";
            let base = |k: usize| if round { w.hypot(h) / std::f32::consts::SQRT_2 } else if k == 0 { w } else { h };
            let near = |k: usize| if round { cx.min(cy).min(w - cx).min(h - cy) } else if k == 0 { cx.min(w - cx) } else { cy.min(h - cy) };
            let side = |k: usize| size.get(if round { 0 } else { k }).and_then(|v| len(v)).map_or(near(k), |l| l.or0(base(k)));
            raster::oval(x + cx, y + cy, side(0), side(1), &mut p);
        }
        "polygon" => {
            for one in css::split(inside, b',') {
                let at = css::words(one);
                if let (Some(a), Some(b)) = (at.first().and_then(|v| len(v)), at.get(1).and_then(|v| len(v))) {
                    let (a, b) = (x + a.or0(w), y + b.or0(h));
                    p.push(if p.is_empty() { Seg::Move(a, b) } else { Seg::Line(a, b) });
                }
            }
        }
        "path" => p = crate::svg::path(&css::unquote(inside.trim())).iter().map(|s| crate::svg::moved(s, &[1.0, 0.0, 0.0, 1.0, x, y])).collect(),
        _ => return None,
    }
    Some(p)
}

fn filters(v: &str, s: &Style) -> Vec<Filter> {
    let u = s.units();
    css::words(v).iter().filter_map(|one| {
        let (name, rest) = one.split_once('(')?;
        let arg = rest.strip_suffix(')').unwrap_or(rest);
        let n = css::num(arg);
        // (colors mixed with their gray)
        let gray = |k: f32| {
            let (a, b, c) = (0.2126, 0.7152, 0.0722);
            let m = [[a, b, c], [a, b, c], [a, b, c]];
            Filter::Mix(std::array::from_fn(|i| std::array::from_fn(|j| if j == 3 { 0.0 } else { m[i][j] * (1.0 - k) + if i == j { k } else { 0.0 } })))
        };
        let even = |k: f32, more: f32| Filter::Mix(std::array::from_fn(|i| std::array::from_fn(|j| if j == 3 { more } else if i == j { k } else { 0.0 })));
        Some(match name {
            "blur" => Filter::Blur(css::len(arg, &u)?.at(None)?),
            "brightness" => even(n.unwrap_or(1.0), 0.0),
            "contrast" => even(n.unwrap_or(1.0), 127.5 - 127.5 * n.unwrap_or(1.0)),
            "invert" => even(1.0 - 2.0 * n.unwrap_or(1.0), 255.0 * n.unwrap_or(1.0)),
            "opacity" => Filter::Alpha(n.unwrap_or(1.0).clamp(0.0, 1.0)),
            "grayscale" => gray(1.0 - n.unwrap_or(1.0).min(1.0)),
            "saturate" => gray(n.unwrap_or(1.0)),
            "sepia" => {
                let k = n.unwrap_or(1.0).min(1.0);
                let m = [[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]];
                Filter::Mix(std::array::from_fn(|i| std::array::from_fn(|j| if j == 3 { 0.0 } else { m[i][j] * k + if i == j { 1.0 - k } else { 0.0 } })))
            }
            "hue-rotate" => {
                let (s, c) = style::angle(arg).unwrap_or(0.0).to_radians().sin_cos();
                let g = [0.213, 0.715, 0.072];
                let t = [[-0.213, -0.715, 0.928], [0.143, 0.140, -0.283], [-0.787, 0.715, 0.072]];
                Filter::Mix(std::array::from_fn(|i| std::array::from_fn(|j| if j == 3 { 0.0 } else { g[j] + c * (if i == j { 1.0 } else { 0.0 } - g[j]) + s * t[i][j] })))
            }
            "drop-shadow" => {
                let mut h = Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, color: s.color, inset: false };
                let mut n = vec![];
                for w in css::words(arg) {
                    match css::len(w, &u).and_then(|l| l.at(None)) {
                        Some(x) => n.push(x),
                        None => h.color = css::color(w, s.color)?,
                    }
                }
                (h.x, h.y, h.blur) = (*n.first()?, *n.get(1)?, n.get(2).copied().unwrap_or(0.0));
                Filter::Drop(h)
            }
            _ => return None,
        })
    }).collect()
}

// ---------- from shapes to pixels ----------

/// How far something is blurred, in pixels of the picture. (Other browsers stop here too.)
fn soft(blur: f32, m: &Turn) -> f32 {
    (blur * zoom(m)).min(532.0)
}

/// How many pixels may be held while drawing.
const ROOM: usize = 100_000_000;

/// What many parts of a picture need, and what is left to draw it with.
#[derive(Default)]
pub struct Ready {
    letters: HashMap<(u16, u16, u32, u8), Mask>, // each drawn once at each of four places within a pixel
    blurs: HashMap<usize, Canvas>,               // wide ones, which many parts of the picture show some of
    firm: HashMap<u32, [u8; 256]>,
    until: Option<Instant>,
    room: usize, // how many pixels may still be held
}

impl Ready {
    /// A page can be made to take forever, or all memory there is: then the picture stays unfinished.
    pub fn within(seconds: u64) -> Ready {
        // (there is no clock in a web page)
        let until = if cfg!(target_arch = "wasm32") { None } else { Some(Instant::now() + Duration::from_secs(seconds)) };
        Ready { until, room: ROOM, ..Ready::default() }
    }

    /// The same for another picture of the page.
    pub fn again(&mut self) -> &mut Ready {
        self.blurs.clear();
        self.room = ROOM;
        self
    }
}

/// The upright box a path is, if it is one.
fn upright(p: &[Seg], m: &Turn) -> Option<Area> {
    let [Seg::Move(x, y), Seg::Line(z, a), Seg::Line(b, d), Seg::Line(c, e), Seg::Close] = *p else { return None };
    if !level(m) || x != c || y != a || z != b || d != e {
        return None;
    }
    let (p, q) = (to(m, (x, y)), to(m, (z, d)));
    let (a, b) = ([p.0.min(q.0), p.1.min(q.1)], [p.0.max(q.0), p.1.max(q.1)]);
    Some([a[0].round() as i32, a[1].round() as i32, b[0].round() as i32, b[1].round() as i32])
}

/// How much of its color each part of a letter gets: thin dark letters on paper need a little
/// more, light ones on dark less (this is the sum Skia does, which Chrome draws with).
fn firm(lum: u32) -> [u8; 256] {
    let ink = (lum | lum >> 3 | lum >> 6) as f32 / 255.0;
    let paper = 1.0 - ink;
    let (a, b) = (ink.powf(1.2), paper.powf(1.2));
    std::array::from_fn(|i| {
        let v = i as f32 / 255.0;
        let v = v + (1.0 - v) * v * 0.2 * b;
        (((a * v + b * (1.0 - v)).powf(1.0 / 1.2) - paper) / (ink - paper) * 255.0 + 0.5) as u8
    })
}

pub struct Brush<'a> {
    pub list: &'a List,
    pub tree: &'a Tree,
    pub album: &'a Album,
    pub film: usize, // what comes before this is shown the way an X-ray shows it
}

/// On an X-ray, thin things are bright and wide ones faint, whatever their color.
fn plate(area: Area, m: &Turn, line: bool) -> Ink {
    let thin = (area[2] - area[0]).min(area[3] - area[1]) as f32 / zoom(m);
    let a = if line { 0.5 } else { (11.0 / thin.max(1.0)).clamp(0.05, if thin < 8.0 { 0.8 } else { 0.42 }) };
    Ink::Flat(Color { a, ..Color::hex(xray::PLATE) })
}

/// A pixel of a picture on an X-ray: as on a negative, but all of a figure cut out of it is bright.
fn negative(p: Px, figure: bool) -> Px {
    let a = p[3] as u32;
    let l = (p[0] as u32 * 54 + p[1] as u32 * 183 + p[2] as u32 * 19) >> 8;
    let v = if figure { l.max(a.saturating_sub(l)) } else { a.saturating_sub(l) * 3 / 4 + a / 12 };
    [v * 6 / 10, v * 8 / 10, v * 95 / 100, a].map(|x| x.min(a) as u8)
}

impl Brush<'_> {
    fn hole(&self, clip: usize, area: Area, known: &mut HashMap<usize, Hole>) -> Hole {
        if clip == 0 {
            return Hole { area, mask: None };
        }
        if let Some(h) = known.get(&clip) {
            return h.clone();
        }
        let c = &self.list.clips[clip];
        let mut h = self.hole(c.up, area, known);
        let m = &self.list.turns[c.turn];
        if let Some(r) = upright(&c.path, m) {
            h.area = meet(h.area, r);
        } else {
            let mut mask = raster::cover(&c.path, m, h.area, false);
            if let Some(up) = &h.mask {
                let a = mask.area;
                let w = (a[2] - a[0]).max(1) as usize;
                for (k, p) in mask.a.iter_mut().enumerate() {
                    *p = (*p as u32 * up.at(a[0] + (k % w) as i32, a[1] + (k / w) as i32) as u32 / 255) as u8;
                }
            }
            h = Hole { area: mask.area, mask: Some(mask) };
        }
        known.insert(clip, h.clone());
        h
    }

    /// Paints what shows in one part of the picture.
    pub fn draw(&self, area: Area, paper: Px, ready: &mut Ready) -> Canvas {
        self.part(0, self.list.items.len(), area, paper, ready)
    }

    pub fn part(&self, mut i: usize, end: usize, area: Area, paper: Px, ready: &mut Ready) -> Canvas {
        let mut all = vec![(Canvas::new(area, paper), HashMap::new())];
        while let (Some(it), Some((cv, holes))) = (self.list.items[..end].get(i), all.last_mut()) {
            if ready.until.is_some_and(|t| Instant::now() > t) {
                break;
            }
            let film = i < self.film;
            i += 1;
            let m = &self.list.turns[it.turn];
            match &it.op {
                Op::Begin(end, far) => {
                    let a = meet(it.area, wider(cv.area, *far as i32 + (*far > 0.0) as i32));
                    let pixels = if void(a) { 0 } else { (a[2] - a[0]) as usize * (a[3] - a[1]) as usize };
                    if pixels == 0 || pixels > ready.room {
                        i = end + 1;
                        if let Some(Item { op: Op::End { cut: true, .. }, .. }) = self.list.items.get(*end) {
                            cv.px.fill([0; 4]);
                        }
                        continue;
                    }
                    let f = *far as i32 + 1;
                    let whole = meet(it.area, [cv.area[0] - f, i32::MIN / 2, cv.area[2] + f, i32::MAX / 2]);
                    let size = (whole[2] - whole[0]).max(0) as usize * (whole[3] - whole[1]).max(0) as usize;
                    let held = ready.blurs.contains_key(&i) || size < 6_000_000 && size * 3 < ready.room;
                    if let (true, Some(Item { op: Op::End { filters, cut: false }, clip, turn, .. })) = (*far > 64.0 && held && !film, self.list.items.get(*end)) {
                        if !ready.blurs.contains_key(&i) {
                            ready.room -= size;
                            let mut c = self.part(i, *end, whole, [0; 4], ready);
                            filters.iter().for_each(|f| filtered(&mut c, f, &self.list.turns[*turn]));
                            ready.blurs.insert(i, c);
                        }
                        let h = self.hole(*clip, cv.area, holes);
                        if let Some(c) = ready.blurs.get(&i) {
                            cv.lay(c, &h);
                        }
                        i = end + 1;
                    } else {
                        ready.room -= pixels;
                        all.push((Canvas::new(a, [0; 4]), HashMap::new()));
                    }
                    continue;
                }
                Op::End { filters, cut } => {
                    let Some((mut top, _)) = all.pop() else { break };
                    ready.room += top.px.len();
                    let Some((cv, holes)) = all.last_mut() else { break };
                    for f in filters.iter().filter(|_| !film) {
                        filtered(&mut top, f, m);
                    }
                    if *cut {
                        for y in cv.area[1]..cv.area[3] {
                            let x0 = cv.area[0];
                            for (k, p) in cv.row(y).iter_mut().enumerate() {
                                *p = raster::dim(*p, top.at(x0 + k as i32, y)[3]);
                            }
                        }
                    } else {
                        let h = self.hole(it.clip, cv.area, holes);
                        cv.lay(&top, &h);
                    }
                    continue;
                }
                _ => {}
            }
            if void(meet(it.area, cv.area)) || (film && matches!(it.op, Op::Shadow { .. })) {
                continue;
            }
            let hole = self.hole(it.clip, cv.area, holes);
            if void(meet(it.area, hole.area)) {
                continue;
            }
            match &it.op {
                Op::Shape { path, odd, ink } => {
                    let flat = if *odd { None } else { upright(path, m) };
                    let mask = if flat.is_none() { Some(raster::cover(path, m, hole.area, *odd)) } else { None };
                    let area = flat.or(mask.as_ref().map(|m| m.area)).unwrap_or([0; 4]);
                    let ink = if film && !matches!(ink, Ink::Pic(..)) { &plate(it.area, m, *odd) } else { ink };
                    self.fill(cv, area, mask.as_ref(), &hole, ink, m, film);
                }
                Op::Shadow { path, near, inside, blur, color } => {
                    let sigma = soft(*blur, m);
                    let far = (sigma * 3.0).ceil() as i32;
                    let see = meet(hole.area, it.area);
                    let mut shade = if *inside {
                        let mut s = raster::cover(path, m, wider(see, far), false).onto(wider(see, far));
                        s.a.iter_mut().for_each(|a| *a = 255 - *a);
                        s
                    } else {
                        raster::cover(path, m, wider(see, far), false).onto(meet(it.area, wider(see, far)))
                    };
                    if sigma > 0.1 {
                        shade.blur(sigma);
                    }
                    let edge = raster::cover(near, m, see, false);
                    let a = shade.area;
                    let w = (a[2] - a[0]).max(1) as usize;
                    for (k, p) in shade.a.iter_mut().enumerate() {
                        let e = edge.at(a[0] + (k % w) as i32, a[1] + (k / w) as i32);
                        *p = (*p as u32 * if *inside { e } else { 255 - e } as u32 / 255) as u8;
                    }
                    let c = px(*color);
                    cv.flat(a, Some(&shade), &hole, c);
                }
                Op::Text { run, from, to: end, wider: gap, at, color, blur } => {
                    let run = &self.tree.runs[*run];
                    let color = if film { &Color::hex(xray::BONE) } else { color };
                    if *blur > 0.0 && film {
                        continue;
                    }
                    if *blur > 0.0 {
                        let sigma = soft(*blur, m);
                        let see = meet(it.area, wider(cv.area, (sigma * 3.0) as i32 + 1));
                        let mut top = Canvas::new(see, [0; 4]);
                        self.text(&mut top, &Hole { area: see, mask: None }, m, run, *from, *end, *at, *gap, *color, ready);
                        top.blur(sigma);
                        cv.lay(&top, &hole);
                    } else {
                        self.text(cv, &hole, m, run, *from, *end, *at, *gap, *color, ready);
                    }
                }
                _ => {}
            }
        }
        ready.room += all[1..].iter().map(|c| c.0.px.len()).sum::<usize>();
        all.swap_remove(0).0
    }

    /// What a shape is filled with, without its edge.
    pub fn flood(&self, area: Area, ink: &Ink, m: &Turn) -> Canvas {
        let mut cv = Canvas::new(area, [0; 4]);
        self.fill(&mut cv, area, None, &Hole { area, mask: None }, ink, m, false);
        cv
    }

    #[cfg_attr(fast, optimize(speed))]
    fn fill(&self, cv: &mut Canvas, area: Area, mask: Option<&Mask>, hole: &Hole, ink: &Ink, m: &Turn, film: bool) {
        match ink {
            Ink::Flat(c) => cv.flat(area, mask, hole, px(*c)),
            Ink::Fade(f, tile) => {
                let back = undo(m);
                cv.put(area, mask, hole, &mut |x, y, row| {
                    let mut last = (f32::NAN, [0; 4]);
                    for (k, c) in row.iter_mut().enumerate() {
                        *c = match tile.find(to(&back, ((x + k as i32) as f32 + 0.5, y as f32 + 0.5))) {
                            Some((u, v)) => {
                                // (along a row, the color often stays the same)
                                let t = f.at(tile.at[0] + u, tile.at[1] + v);
                                if t != last.0 {
                                    last = (t, f.color(t));
                                }
                                last.1
                            }
                            None => [0; 4],
                        };
                    }
                });
            }
            Ink::Pic(u, tile) => {
                let (kx, ky) = (m[0].hypot(m[1]), m[2].hypot(m[3]));
                let (w, h) = ((tile.at[2] * kx).round().max(1.0), (tile.at[3] * ky).round().max(1.0));
                let Some(pic) = self.album.at(u, w as usize, h as usize) else { return };
                let (kx, ky) = (pic.w as f32 / tile.at[2], pic.h as f32 / tile.at[3]);
                let back = undo(m);
                let figure = pic.px.first().is_some_and(|p| p[3] < 128);
                cv.put(area, mask, hole, &mut |x, y, row| {
                    for (k, c) in row.iter_mut().enumerate() {
                        *c = match tile.find(to(&back, ((x + k as i32) as f32 + 0.5, y as f32 + 0.5))) {
                            Some((u, v)) => {
                                let p = pic.px.get((v * ky) as usize * pic.w + ((u * kx) as usize).min(pic.w - 1)).copied().unwrap_or([0; 4]);
                                if film { negative(p, figure) } else { p }
                            }
                            None => [0; 4],
                        };
                    }
                });
            }
        }
    }

    fn text(&self, cv: &mut Canvas, hole: &Hole, m: &Turn, run: &crate::layout::Run, from: usize, end: usize, at: At, gap: f32, color: Color, ready: &mut Ready) {
        let size = run.style.size;
        let (mut x, c) = (at.0, px(color));
        let lum = (color.r * 54.0 + color.g * 183.0 + color.b * 19.0) as u32 >> 8 & 0xe0;
        let firm = *ready.firm.entry(lum).or_insert_with(|| firm(lum));
        let upright = level(m) && m[0] > 0.0 && m[3] > 0.0 && m[0] * size < 400.0;
        for g in run.glyphs.get(from..end).unwrap_or(&[]) {
            let here = x;
            x += g.adv + if matches!(g.c, ' ' | '\u{a0}') { gap } else { 0.0 };
            let Some(t) = self.tree.fonts.types.get(g.face as usize) else { continue };
            if matches!(g.c, ' ' | '\u{a0}' | '\t' | '\n') {
                continue;
            }
            let p = to(m, (here, at.1));
            if let Some(d) = t.font.picture(g.id as usize) {
                // (as wide as the letter, whatever size it is kept in)
                let [Some(w), Some(h), _] = image::size(d) else { continue };
                let wide = t.font.advance(g.id as usize) * size;
                let b = [here, at.1 + 0.245 * size - wide * h / w, wide, wide * h / w];
                let (kx, ky) = (m[0].hypot(m[1]), m[2].hypot(m[3]));
                let name: Rc<str> = format!("{}-{}", g.face, g.id).into();
                self.album.made(&name, (b[2] * kx).round().max(1.0) as usize, (b[3] * ky).round().max(1.0) as usize, Some(d.into()));
                self.fill(cv, raster::reach(&boxed(b, &SHARP), m, hole.area), None, hole, &Ink::Pic(name, Tile { at: b, step: (0.0, 0.0) }), m, false);
                continue;
            }
            let layers = if t.font.colorful { t.font.layers(g.id as usize) } else { vec![] };
            let all = if layers.is_empty() { vec![(g.id, c)] } else { layers.iter().map(|l| (l.0 as u16, l.1.map_or(c, |[r, g, b, a]| raster::dim([r, g, b, 255], a)))).collect() };
            for (id, c) in all {
                let draw = |m: Turn, area: Area| {
                    let m = then(&m, &[size, 0.0, if t.slant { -0.25 * size } else { 0.0 }, size, 0.0, 0.0]);
                    let path = t.font.outline(id as usize);
                    let mut mask = raster::cover(&path, &m, area, false);
                    if t.bold {
                        // (a font without a bold kind gets an outline around its letters)
                        let by = 1.0 / 24.0 - ((size * zoom(&m) / size - 9.0) / 27.0).clamp(0.0, 1.0) / 96.0;
                        let line = raster::cover(&raster::stroke(&path, &Pen { w: by, ..Pen::default() }, zoom(&m)), &m, area, false);
                        let (a, b) = (mask.area, line.area);
                        let whole = [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])];
                        mask = mask.onto(whole);
                        for (x, y) in mask.a.iter_mut().zip(line.onto(whole).a) {
                            *x = 255 - ((255 - *x as u32) * (255 - y as u32) / 255) as u8;
                        }
                    }
                    mask
                };
                if !upright {
                    let mut mask = draw([m[0], m[1], m[2], m[3], p.0, p.1], wider(hole.area, 2));
                    mask.a.iter_mut().for_each(|a| *a = firm[*a as usize]);
                    cv.flat(mask.area, Some(&mask), hole, c);
                    continue;
                }
                let q = (p.0 * 4.0).round() as i32;
                let (ix, iy, part) = (q.div_euclid(4), p.1.round() as i32, q.rem_euclid(4));
                let mask = ready.letters.entry((g.face, id, (size * m[0] * 64.0) as u32, part as u8)).or_insert_with(|| draw([m[0], 0.0, 0.0, m[3], part as f32 / 4.0, 0.0], [-2000, -2000, 2000, 2000]));
                stamp(cv, hole, mask, ix, iy, c, &firm);
            }
        }
    }
}

/// Puts a letter at its place.
#[cfg_attr(fast, optimize(speed))]
fn stamp(cv: &mut Canvas, hole: &Hole, mask: &Mask, ix: i32, iy: i32, c: Px, firm: &[u8; 256]) {
    let a = mask.area;
    let see = meet([a[0] + ix, a[1] + iy, a[2] + ix, a[3] + iy], meet(hole.area, cv.area));
    if void(see) {
        return;
    }
    let (w, left) = ((a[2] - a[0]) as usize, cv.area[0]);
    for y in see[1]..see[3] {
        let start = (y - iy - a[1]) as usize * w + (see[0] - ix - a[0]) as usize;
        let row = &mut cv.row(y)[(see[0] - left) as usize..(see[2] - left) as usize];
        for (k, (p, m)) in row.iter_mut().zip(&mask.a[start..]).enumerate() {
            let mut v = firm[*m as usize];
            if let Some(h) = &hole.mask {
                v = (v as u32 * h.at(see[0] + k as i32, y) as u32 / 255) as u8;
            }
            if v > 0 {
                *p = raster::over(raster::dim(c, v), *p);
            }
        }
    }
}

impl Tile {
    /// The place within a copy of the picture that a place on the page falls on.
    #[cfg_attr(fast, optimize(speed))]
    fn find(&self, p: At) -> Option<At> {
        let one = |v: f32, size: f32, step: f32| {
            let v = if step > 0.0 { v.rem_euclid(step) } else { v };
            (v >= 0.0 && v < size).then_some(v)
        };
        Some((one(p.0 - self.at[0], self.at[2], self.step.0)?, one(p.1 - self.at[1], self.at[3], self.step.1)?))
    }
}

fn filtered(c: &mut Canvas, f: &Filter, m: &Turn) {
    let k = zoom(m);
    match f {
        Filter::Blur(s) => if s * k > 0.1 { c.blur(soft(*s, m)) },
        Filter::Alpha(a) => {
            let a = (a * 255.0 + 0.5) as u8;
            c.px.iter_mut().for_each(|p| *p = raster::dim(*p, a));
        }
        Filter::Light => c.px.iter_mut().for_each(|p| p[3] = (p[0] as f32 * 0.2125 + p[1] as f32 * 0.7154 + p[2] as f32 * 0.0721 + 0.5) as u8),
        Filter::Mix(m) => {
            for p in c.px.iter_mut().filter(|p| p[3] > 0) {
                let a = p[3] as f32 / 255.0;
                let v = [p[0], p[1], p[2]].map(|x| x as f32 / a);
                let n = m.map(|r| ((r[0] * v[0] + r[1] * v[1] + r[2] * v[2] + r[3]).clamp(0.0, 255.0) * a + 0.5) as u8);
                *p = [n[0], n[1], n[2], p[3]];
            }
        }
        Filter::Shine(s) => {
            // (the light is soft: a quarter of the pixels is enough for it)
            let [x, y, z, _] = c.area;
            let w = (z - x).max(1) as usize;
            let (wide, high) = (w / 2 + 1, c.px.len() / w / 2 + 1);
            let at = |i: usize| (((i / w) as i32 + (y & 1)) as usize / 2 * wide + ((i % w) as i32 + (x & 1)) as usize / 2) * 3;
            let mut light = vec![0.0f32; (wide + 1) * (high + 1) * 3];
            for (i, p) in c.px.iter().enumerate() {
                (0..3).for_each(|k| light[at(i) + k] += p[k] as f32 / 4.0);
            }
            raster::blur(&mut light, wide, high, 3, s * k / 2.0);
            for (i, p) in c.px.iter_mut().enumerate() {
                (0..3).for_each(|k| p[k] = p[k].saturating_add((light[at(i) + k] * 0.75) as u8));
            }
        }
        Filter::Drop(s) => {
            let (dx, dy, color) = ((s.x * k).round().clamp(-1e6, 1e6) as i32, (s.y * k).round().clamp(-1e6, 1e6) as i32, px(s.color));
            let mut low = Canvas::new(c.area, [0; 4]);
            let a = c.area;
            for y in a[1]..a[3] {
                for (i, p) in low.row(y).iter_mut().enumerate() {
                    *p = raster::dim(color, c.at(a[0] + i as i32 - dx, y - dy)[3]);
                }
            }
            if s.blur * k > 0.2 {
                low.blur(soft(s.blur, m) / 2.0);
            }
            for (p, q) in c.px.iter_mut().zip(&low.px) {
                *p = raster::over(*p, *q);
            }
        }
    }
}

/// A picture of its own, such as a drawing that came as a file.
pub fn bitmap(list: &List, tree: &Tree, album: &Album, w: usize, h: usize) -> raster::Bitmap {
    let c = Brush { list, tree, album, film: 0 }.draw([0, 0, w as i32, h as i32], [0; 4], &mut Ready::within(5));
    raster::Bitmap { w, h, px: c.px }
}
