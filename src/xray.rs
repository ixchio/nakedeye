// What nakedeye draws on a page: the numbers of links and fields, and the X-ray, which shows what
// is hidden in the page where it is hidden.
use crate::css::{Color, view_w};
use crate::layout::{Bx, NONE, Run, What};
use crate::guard;
use crate::page::{Kind, Removed};
use crate::paint::{Ink, Op, Painter, Rect};
use crate::raster::{self, meet, rounded, void};
use crate::shot::TALL;
use crate::style::Style;
use std::rc::Rc;

type At = (f32, f32);

/// The room above the page for what the X-ray says about it.
pub const HEAD: f32 = 72.0;

const FAR: [i32; 4] = [-1_000_000, -1_000_000, 1_000_000, 1_000_000];
const HERE: (usize, usize) = (0, 0);
/// How many notes an X-ray has at most.
const NOTES: usize = 300;

pub const BONE: u32 = 0xd6ebff;
pub const PLATE: u32 = 0x5b9fe0;
pub const FILM: u32 = 0x04080f;
const TRAP: u32 = 0xff2b45;
const NEON: u32 = 0xffc9d0;
const QUIET: u32 = 0xffb02e;

fn ink(c: u32, a: f32) -> Color {
    Color { a, ..Color::hex(c) }
}

fn round(r: Rect, by: f32) -> Vec<crate::font::Seg> {
    let mut p = vec![];
    rounded(r, &[(by, by); 4], &mut p);
    p
}

/// A frame of this width around a box.
fn frame(r: Rect, w: f32, by: f32) -> Vec<crate::font::Seg> {
    let mut p = round(grow(r, w), if by > 0.0 { by + w } else { 0.0 });
    rounded(r, &[(by, by); 4], &mut p);
    p
}

fn join(a: Rect, b: Rect) -> Rect {
    if a[2] <= 0.0 && a[3] <= 0.0 {
        return b;
    }
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
}

fn grow(r: Rect, by: f32) -> Rect {
    [r[0] - by, r[1] - by, r[2] + 2.0 * by, r[3] + 2.0 * by]
}

/// Lines of at most this many letters.
fn wrap(text: &str, most: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    for w in text.split_whitespace() {
        for w in w.chars().collect::<Vec<_>>().chunks(most) {
            if out.last().is_some_and(|l| !l.is_empty() && l.chars().count() + w.len() >= most) {
                out.push(String::new());
            }
            let l = out.last_mut().unwrap();
            l.push_str(if l.is_empty() { "" } else { " " });
            l.extend(w);
        }
    }
    if out.len() > 12 {
        out.truncate(12);
        out[11].push('…');
    }
    out
}

fn hit(a: &Rect, b: &Rect) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn style(family: &str, size: f32, weight: f32) -> Rc<Style> {
    Rc::new(Style { family: family.into(), size, weight, ..Style::root() })
}

impl Painter<'_> {
    fn ring(&mut self, r: Rect, w: f32, by: f32, c: Color) {
        self.list.push(Op::Shape { path: frame(r, w, by), odd: true, ink: Ink::Flat(c) }, HERE);
    }

    /// Letters of our own, to write later; how wide they are.
    pub fn words(&mut self, s: &Rc<Style>, text: &str) -> (usize, f32) {
        let glyphs = self.tree.fonts.shape(s, text);
        let w = glyphs.iter().map(|g| g.adv).sum();
        self.tree.runs.push(Run { style: s.clone(), node: NONE, up: NONE, glyphs });
        (self.tree.runs.len() - 1, w)
    }

    fn write(&mut self, (run, w): (usize, f32), at: At, color: Color, glow: f32) {
        let (to, size) = (self.tree.runs[run].glyphs.len(), self.tree.runs[run].style.size);
        for (blur, a) in [(glow * 3.0, 0.7), (glow, 0.8), (0.0, 1.0)] {
            if blur > 0.0 || a == 1.0 {
                self.list.letters(Op::Text { run, from: 0, to, wider: 0.0, at, color: Color { a: color.a * a, ..color }, blur }, HERE, w, size);
            }
        }
    }

    /// Where there is text to read.
    fn texts(&self) -> Vec<Rect> {
        let mut all = vec![];
        for (b, q) in self.tree.all.iter().enumerate() {
            let ((x, y), turn) = (self.at[b], self.seen[b][1].1);
            for f in q.lines.iter().flat_map(|l| &l.frags) {
                let What::Text { run, .. } = f.what else { continue };
                let s = &self.tree.runs[run].style;
                if s.visible && f.w > 1.0 {
                    all.push(self.moved([x + f.x, y + f.y - s.size * 0.75, f.w, s.size], turn));
                }
            }
        }
        all
    }

    /// The first box of each element.
    pub fn first(&self) -> Vec<usize> {
        let mut all = vec![NONE; self.doc.nodes.len()];
        for (b, q) in self.tree.all.iter().enumerate().rev() {
            if let Some(f) = all.get_mut(q.node) {
                *f = b;
            }
        }
        all
    }

    /// Where a box shows in the picture, in pixels of the page: nowhere if something cuts it off.
    fn shows(&self, b: usize) -> Option<Rect> {
        let q: &Bx = &self.tree.all[b];
        let (x, y) = self.tree.at(b);
        let (clip, turn) = self.seen[b][0];
        let mut a = raster::reach(&round([x, y, q.w, q.h], 0.0), &self.list.turns[turn], FAR);
        let mut c = clip;
        while c != 0 {
            let up = &self.list.clips[c];
            a = meet(a, raster::reach(&up.path, &self.list.turns[up.turn], FAR));
            c = up.up;
        }
        (!void(a)).then(|| self.flat(a))
    }

    /// A place in the picture, in pixels of the page.
    fn flat(&self, a: raster::Area) -> Rect {
        let m = self.list.turns[0];
        [(a[0] as f32 - m[4]) / m[0], (a[1] as f32 - m[5]) / m[3], (a[2] - a[0]) as f32 / m[0], (a[3] - a[1]) as f32 / m[3]]
    }

    /// Puts its number next to each thing that can be clicked or filled.
    pub fn marks(&mut self, items: &[Kind], at: &[usize]) {
        let (first, s, text) = (self.first(), style("sans", 11.0, 700.0), self.texts());
        let mut all: Vec<(usize, Rect, u32)> = vec![];
        for (k, (item, &node)) in items.iter().zip(at).enumerate() {
            // (an element without a box of its own is where the first thing in it is)
            let mut look = vec![node];
            while let Some(i) = look.pop() {
                let Some(n) = self.doc.nodes.get(i) else { continue };
                let spot = first.get(i).filter(|b| **b != NONE).and_then(|b| self.shows(*b)).filter(|r| r[2] >= 2.0 && r[3] >= 2.0);
                if let Some(r) = spot {
                    let color = match item {
                        Kind::Link { .. } => 0x1a5fd0,
                        Kind::Button { .. } => 0xc2185b,
                        Kind::Field { .. } => 0x0b7a4b,
                    };
                    all.push((k + 1, r, color));
                    break;
                }
                look.extend(n.children.iter().rev());
            }
        }
        let mut tags: Vec<Rect> = vec![];
        for &(n, r, color) in &all {
            self.ring(r, 1.0, 2.0, ink(color, 0.75));
            let word = self.words(&s, &n.to_string());
            let (w, h) = (word.1 + 6.0, 13.0);
            let [x, y, rw, rh] = r;
            // the place where it covers least: what was marked before, and what is inside
            let places = [(x - 1.0, y - h), (x - w, y - 1.0), (x + rw - w + 1.0, y - h), (x + rw, y - 1.0), (x - 1.0, y + rh), (x - 1.0, y - 1.0)];
            let cost = |p: &At| {
                let t = [p.0, p.1, w, h];
                let over = tags.iter().filter(|o| hit(o, &t)).count() * 8 + text.iter().filter(|o| hit(o, &t)).count() * 3 + all.iter().filter(|o| hit(&o.1, &t) && !(o.1[2] > rw && o.1[3] > rh && hit(&o.1, &r))).count() * 2;
                over + if p.0 < 0.0 || p.1 < 0.0 || p.0 + w > view_w() { 50 } else { 0 }
            };
            let p = *places.iter().min_by_key(|p| cost(p)).unwrap_or(&places[0]);
            tags.push([p.0, p.1, w, h]);
            self.ring([p.0, p.1, w, h], 1.0, 2.5, ink(0xffffff, 0.8));
            self.list.flat(round([p.0, p.1, w, h], 2.5), ink(color, 1.0), HERE);
            self.write(word, (p.0 + 3.0, p.1 + 10.5), Color::hex(0xffffff), 0.0);
        }
    }
}

// ---------- the X-ray ----------

impl Painter<'_> {
    /// Where a place on the page ends up, in pixels of the page.
    pub fn moved(&self, r: Rect, turn: usize) -> Rect {
        self.flat(raster::reach(&round(r, 0.0), &self.list.turns[turn], FAR))
    }

    /// Where something would be that has no box: next to what comes before it, or in what it is in.
    fn place(&self, node: usize, first: &[usize]) -> At {
        let under = |b: usize| (self.tree.at(b).0, self.tree.at(b).1 + self.tree.all[b].h);
        let mut n = node;
        loop {
            if let Some(&b) = first.get(n).filter(|b| **b != NONE) {
                return self.tree.at(b);
            }
            if let Some(&(_, b, before)) = self.tree.hidden.iter().find(|h| h.0 == n) {
                let q = &self.tree.all[b];
                let kid = before.checked_sub(1).and_then(|k| q.kids.get(k));
                let (x, y) = self.tree.at(b);
                return kid.map_or((x + q.rim[3] + q.pad[3], y + q.rim[0] + q.pad[0]), |k| under(*k));
            }
            let Some(up) = self.doc.nodes.get(n).and_then(|n| n.parent) else { return (0.0, 0.0) };
            let kids = &self.doc.nodes[up].children;
            let here = kids.iter().position(|k| *k == n).unwrap_or(0);
            if let Some(&b) = kids[..here].iter().rev().filter_map(|k| first.get(*k)).find(|b| **b != NONE) {
                return under(b);
            }
            n = up;
        }
    }

    /// A line in a colored box.
    fn tag(&mut self, text: &str, at: At, c: u32) {
        let word = self.words(&style("sans", 11.0, 700.0), text);
        self.tagged(word, at, c);
    }

    fn tagged(&mut self, word: (usize, f32), at: At, c: u32) {
        let r = [at.0.min(view_w() - word.1 - 16.0).max(2.0), at.1, word.1 + 12.0, 16.0];
        self.list.flat(round(r, 2.0), ink(c, 1.0), HERE);
        self.write(word, (r[0] + 6.0, r[1] + 12.0), Color::hex(0xffffff), 0.0);
    }

    fn line(&mut self, from: At, to: At, c: Color) {
        let (x, y) = (from.0.min(to.0), from.1.min(to.1));
        self.list.flat(round([x - 0.75, y - 0.75, (from.0 - to.0).abs() + 1.5, (from.1 - to.1).abs() + 1.5], 0.0), c, HERE);
    }

    /// Which hidden piece each node belongs to, counted from 1.
    fn owners(&self, removed: &[Removed]) -> Vec<usize> {
        let mut of = vec![0; self.doc.nodes.len()];
        for (k, r) in removed.iter().enumerate().filter(|(_, r)| r.whole) {
            let mut all = vec![r.at];
            while let Some(i) = all.pop() {
                if let (Some(o), Some(n)) = (of.get_mut(i), self.doc.nodes.get(i)) {
                    *o = k + 1;
                    all.extend(&n.children);
                }
            }
        }
        of
    }

    /// Text that anybody can see, but that is written for an AI, and where it is.
    pub fn aimed(&self, removed: &[Removed]) -> Vec<Rect> {
        let (mut all, of) = (vec![], self.owners(removed));
        for (b, q) in self.tree.all.iter().enumerate().filter(|(_, q)| !q.lines.is_empty()) {
            let ((x, y), turn) = (self.at[b], self.seen[b][1].1);
            let (mut text, mut last, mut r) = (String::new(), NONE, [0.0; 4]);
            for (l, f) in q.lines.iter().flat_map(|l| l.frags.iter().map(move |f| (l, f))) {
                let What::Text { run, .. } = f.what else { continue };
                let run = &self.tree.runs[run];
                if !run.style.visible || of.get(run.node).is_some_and(|o| *o > 0) {
                    continue;
                }
                if run.node != last {
                    text.extend(self.doc.nodes.get(run.node).map(|n| &*n.text));
                    last = run.node;
                }
                r = join(r, self.moved([x + f.x, y + l.y, f.w, l.h], turn));
            }
            if text.len() > 20 && guard::check_visible(&text).is_some() {
                all.push(r);
            }
        }
        all
    }

    /// Says so next to it, where that covers the least.
    pub fn warn(&mut self, aimed: &[Rect], what: &str) {
        let text = if aimed.is_empty() { vec![] } else { self.texts() };
        for r in aimed {
            let r = grow(*r, 4.0);
            let word = self.words(&style("sans", 11.0, 700.0), what);
            let far = r[0] + r[2] - word.1 - 10.5;
            let places = [(r[0] - 1.5, r[1] - 16.0), (far, r[1] - 16.0), (r[0] - 1.5, r[1] + r[3]), (far, r[1] + r[3])];
            let over = |p: &&At| text.iter().filter(|t| hit(t, &[p.0, p.1, word.1 + 12.0, 16.0])).count();
            let p = *places.iter().min_by_key(over).unwrap_or(&places[0]);
            self.ring(r, 1.5, 3.0, ink(TRAP, 0.9));
            self.tagged(word, p, TRAP);
        }
    }

    /// A place for a note of one of these sizes, where it covers the least, near what it is about.
    fn room(&self, sizes: &[(f32, f32)], from: At, left: f32, text: &[Rect], taken: &[Rect]) -> (usize, Rect) {
        // (if everything is taken, it covers something)
        let mut best = (f32::MAX, 0, [left + 14.0, from.1.max(6.0), sizes[0].0, sizes[0].1]);
        for (k, &(w, h)) in sizes.iter().enumerate() {
            let near: Vec<&Rect> = text.iter().filter(|t| t[1] < from.1 + 260.0 + h && t[1] + t[3] > from.1 - h - 260.0).collect();
            let (cols, rows) = (((view_w() - w - 26.0 - left) / 24.0).max(0.0) as usize + 1, ((h + 400.0) / 14.0) as usize);
            for i in 0..cols * rows {
                let p = [left + 14.0 + (i % cols) as f32 * 24.0, (from.1 - h - 190.0 + (i / cols) as f32 * 14.0).max(6.0), w, h];
                let gap = |at: f32, a: f32, b: f32| (a - at).max(at - b).max(0.0);
                let (dx, dy) = (gap(from.0, p[0], p[0] + w), gap(from.1, p[1], p[1] + h));
                let mut cost = k as f32 * 60.0 + dx + dy * 1.3 + if dx + dy < 10.0 { 300.0 } else { 0.0 };
                for t in near.iter().filter(|t| hit(t, &p)) {
                    // (half covered looks worse than covered)
                    cost += 150.0 + ((t[0] + t[2]).min(p[0] + w) - t[0].max(p[0])) * ((t[1] + t[3]).min(p[1] + h) - t[1].max(p[1])) / 9.0;
                }
                if cost < best.0 && !taken.iter().any(|t| hit(t, &p)) {
                    best = (cost, k, p);
                }
            }
        }
        (best.1, best.2)
    }

    /// Everything that is hidden in the page, where it is hidden. Only a person may read it
    /// (`told`): an agent sees how long it is. Notes stay to the right of `left`. Returns how far
    /// down the last one reaches.
    pub fn xray(&mut self, removed: &[Removed], aimed: &[Rect], told: bool, left: f32) -> f32 {
        let (first, text, n) = (self.first(), self.texts(), self.tree.all.len());
        // thin lines around everything, which is how the page is built
        for b in 1..n {
            let q = &self.tree.all[b];
            let p = &self.tree.all[q.up.min(n - 1)];
            if !self.tree.boxy(b) || q.w < 14.0 || q.h < 14.0 || ((q.w - p.w).abs() < 1.0 && (q.h - p.h).abs() < 1.0) {
                continue;
            }
            let ([x, y, w, h], d) = (self.rect(b), 1.0 / self.k);
            for side in [[x, y, w, d], [x, y + h - d, w, d], [x, y, d, h], [x + w - d, y, d, h]] {
                self.list.flat(round(side, 0.0), ink(PLATE, 0.16), self.seen[b][0]);
            }
        }
        for y in (0..self.tree.height.min(TALL as f32) as usize).step_by(20) {
            self.list.flat(round([0.0, y as f32, if y % 100 == 0 { 12.0 } else { 5.0 }, 1.0], 0.0), ink(BONE, 0.45), HERE);
        }
        let of = self.owners(removed);
        // letters that have a place on the page and a size that can be read, though nobody sees them
        let mut lines: Vec<Vec<(Op, f32, usize)>> = removed.iter().map(|_| vec![]).collect();
        let mut spots = vec![[0.0f32; 4]; removed.len()];
        for (b, q) in self.tree.all.iter().enumerate().filter(|(_, q)| q.w > 30.0) {
            let ((x, y), turn) = (self.at[b], self.seen[b][1].1);
            for f in q.lines.iter().flat_map(|l| &l.frags) {
                let What::Text { run, from, to, wider } = f.what else { continue };
                let Some(k) = of.get(self.tree.runs[run].node).and_then(|k| k.checked_sub(1)) else { continue };
                let (at, size) = ((x + f.x, y + f.y), self.tree.runs[run].style.size);
                let r = self.moved([at.0, at.1 - size * 0.8, f.w, size], turn);
                if r[3] >= 8.0 && r[0] > -4.0 && r[0] + r[2] < view_w() + 4.0 && r[1] > -4.0 && r[1] < self.tree.height {
                    spots[k] = join(spots[k], r);
                    lines[k].push((Op::Text { run, from, to, wider, at, color: ink(TRAP, 1.0), blur: 0.0 }, f.w, turn));
                }
            }
        }
        let mut notes: Vec<Rect> = aimed.to_vec();
        notes.extend(spots.iter().zip(removed).filter(|(s, r)| s[2] > 0.0 && r.suspicious.is_some()).map(|s| *s.0));
        notes.iter_mut().for_each(|s| *s = [s[0] - 6.0, s[1] - 22.0, s[2] + 12.0, s[3] + 30.0]);
        let mut low = 0.0f32;
        self.warn(aimed, "IN PLAIN SIGHT, BUT WRITTEN FOR AN AI");
        for (k, r) in removed.iter().enumerate().filter(|(_, r)| r.suspicious.is_none()) {
            // nothing to worry about: a mark is enough
            let (spot, from) = (spots[k], self.place(r.at, &first));
            let spot = if spot[2] > 0.0 { spot } else { [from.0.clamp(2.0, view_w() - 8.0), from.1.max(2.0), 5.0, 5.0] };
            self.ring(spot, 1.0, 2.0, ink(QUIET, 0.5));
        }
        for (k, r) in removed.iter().enumerate().filter(|(_, r)| r.suspicious.is_some()).take(NOTES) {
            let name = r.reason.split(" (").next().unwrap_or("").to_uppercase();
            let spot = spots[k];
            if spot[2] > 0.0 {
                for (op, w, turn) in std::mem::take(&mut lines[k]) {
                    let Op::Text { run, from, to, wider, at, .. } = op else { continue };
                    let size = self.tree.runs[run].style.size;
                    if told {
                        for (blur, color) in [(10.0, ink(TRAP, 0.9)), (3.0, ink(TRAP, 1.0)), (0.0, ink(NEON, 1.0))] {
                            self.list.letters(Op::Text { run, from, to, wider, at, color, blur }, (0, turn), w, size);
                        }
                    } else {
                        self.bars(&self.tree.runs[run].glyphs[from..to].iter().map(|g| (g.c, g.adv)).collect::<Vec<_>>(), at, size, turn);
                    }
                }
                let [x, y, w, h] = [spot[0] - 5.0, spot[1] - 3.0, spot[2] + 10.0, spot[3] + 8.0];
                self.ring([x, y, w, h], 1.0, 3.0, ink(TRAP, 0.8));
                self.tag(&name, (x - 1.0, y - 17.0), TRAP);
                continue;
            }
            // it has no place where it could be read: a note says what it is
            let mut from = self.place(r.at, &first);
            if let Some(&b) = first.get(r.at).filter(|b| **b != NONE && !r.whole) {
                if let Some(s) = self.shows(b).filter(|s| s[2] < 1000.0 || s[3] < 400.0) {
                    self.ring(s, 1.5, 3.0, ink(TRAP, 0.9));
                    from = (s[0], s[1] + s[3]);
                }
            }
            let off = from.0 < -20.0 || from.0 > view_w() || from.1 < -20.0;
            let name = if off { format!("{name}, {} px", (-from.0).max(from.0 - view_w()).max(-from.1) as i32) } else { name };
            let (ax, ay) = (from.0.clamp(6.0, view_w() - 6.0), from.1.clamp(6.0, self.tree.height.max(6.0)));
            let looks: Vec<Vec<String>> = [49, 27].iter().map(|n| wrap(&r.text, *n)).collect();
            let sizes: Vec<At> = looks.iter().zip([400.0, 240.0]).map(|(l, w)| (w, l.len() as f32 * 17.0 + 34.0)).collect();
            let (look, p) = self.room(&sizes, (ax, ay), left, &text, &notes);
            notes.push(grow(p, 6.0));
            low = low.max(p[1] + p[3] + 12.0);
            // from where it is to the note: down or up first, then to its side
            let c = ink(TRAP, 0.9);
            let (tx, ty) = (ax.clamp(p[0], p[0] + p[2]), ay.clamp(p[1] + 14.0, p[1] + p[3] - 14.0));
            let end = if tx != ax || ty == ay { ty } else if ay < p[1] { p[1] } else { p[1] + p[3] };
            self.line((ax, ay + (end - ay).clamp(-4.0, 4.0)), (ax, end), c);
            if tx != ax {
                self.line((ax + if end == ay { (tx - ax).clamp(-4.0, 4.0) } else { 0.0 }, end), (tx, end), c);
            }
            self.ring([ax - 3.5, ay - 3.5, 7.0, 7.0], 1.5, 3.5, ink(TRAP, 1.0));
            let path = round(p, 4.0);
            self.list.push(Op::Shadow { path: path.clone(), near: path.clone(), inside: false, blur: 9.0, color: ink(TRAP, 0.75) }, HERE);
            self.list.flat(path, ink(0x24040a, 0.94), HERE);
            self.ring(p, 1.0, 4.0, c);
            self.tag(&name, (p[0] + 9.0, p[1] + 8.0), TRAP);
            let s = style("mono", 12.5, 400.0);
            for (i, l) in looks[look].iter().enumerate() {
                let at = (p[0] + 10.0, p[1] + 41.0 + i as f32 * 17.0);
                if told {
                    let word = self.words(&s, l);
                    self.write(word, at, ink(NEON, 1.0), 2.0);
                } else {
                    self.bars(&l.chars().map(|c| (c, 7.5)).collect::<Vec<_>>(), at, 12.5, 0);
                }
            }
        }
        low
    }

    /// Words that are not to be read: how long each is.
    fn bars(&mut self, text: &[(char, f32)], at: At, size: f32, turn: usize) {
        let mut x = at.0;
        for word in text.chunk_by(|a, b| a.0 != ' ' && b.0 != ' ') {
            let w: f32 = word.iter().map(|g| g.1).sum();
            if word[0].0 != ' ' {
                self.list.flat(round([x, at.1 - size * 0.66, w, size * 0.72], 1.5), ink(TRAP, 0.85), (0, turn));
            }
            x += w;
        }
    }

    /// The strip above the page: whose picture this is, and what was found.
    pub fn head(&mut self, url: &str, when: &str, removed: &[Removed], plain: usize) {
        let bad = removed.iter().filter(|r| r.suspicious.is_some()).count() + plain;
        let (big, small) = (Rc::new(Style { letter: 1.5, ..(*style("sans", 22.0, 700.0)).clone() }), style("mono", 12.5, 400.0));
        let y = -HEAD;
        self.list.flat(round([0.0, y, view_w(), HEAD], 0.0), ink(0x0a1626, 1.0), HERE);
        self.list.flat(round([0.0, -1.0, view_w(), 1.0], 0.0), ink(BONE, 0.5), HERE);
        // an eye
        use crate::font::Seg::*;
        let eye = |by: f32| vec![Move(22.0 + by, y + 36.0), Quad(46.0, y + 10.0 + by, 70.0 - by, y + 36.0), Quad(46.0, y + 62.0 - by, 22.0 + by, y + 36.0), Close];
        self.list.push(Op::Shape { path: [eye(0.0), eye(2.5)].concat(), odd: true, ink: Ink::Flat(ink(BONE, 1.0)) }, HERE);
        self.list.flat(round([40.0, y + 30.0, 12.0, 12.0], 6.0), ink(if bad > 0 { TRAP } else { BONE }, 1.0), HERE);
        let name = self.words(&big, "NAKEDEYE X-RAY");
        self.write(name, (88.0, y + 33.0), ink(BONE, 1.0), 2.5);
        let mut url = url.to_string();
        if url.chars().count() > 88 {
            url = url.chars().take(87).chain(['…']).collect();
        }
        let url = self.words(&small, &url);
        self.write(url, (89.0, y + 54.0), ink(BONE, 0.75), 0.0);
        let found = if bad == 0 { "NO TRAPS".into() } else { format!("{bad} TRAP{}", if bad == 1 { "" } else { "S" }) };
        let found = self.words(&big, &found);
        self.write(found, (view_w() - 24.0 - found.1, y + 33.0), ink(if bad > 0 { TRAP } else { BONE }, 1.0), 2.5);
        let plain = if plain > 0 { format!(", {plain} in plain sight") } else { String::new() };
        let more = self.words(&small, &format!("{} hidden piece{}{plain} · {when}", removed.len(), if removed.len() == 1 { "" } else { "s" }));
        self.write(more, (view_w() - 24.0 - more.1, y + 54.0), ink(BONE, 0.75), 0.0);
    }
}
