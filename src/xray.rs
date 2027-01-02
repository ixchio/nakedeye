// What nakedeye draws on a page: the numbers of links and fields, and the X-ray, which shows what
// is hidden in the page where it is hidden.
use crate::css::{Color, view_w};
use crate::layout::{Bx, NONE, Run, What};
use crate::guard;
use crate::page::{Kind, Removed};
use crate::paint::{Ink, Op, Painter, Rect};
use crate::raster::{self, meet, rounded, void};
use crate::style::Style;
use std::rc::Rc;

type At = (f32, f32);

/// The room above the page for what the X-ray says about it, and next to it for its notes.
pub const HEAD: f32 = 72.0;
pub const SIDE: f32 = 400.0;

const FAR: [i32; 4] = [-1_000_000, -1_000_000, 1_000_000, 1_000_000];
const HERE: (usize, usize) = (0, 0);
/// How many notes an X-ray has at most, and how many lines one of them.
const NOTES: usize = 300;
const LINES: usize = 12;

const TRAP: u32 = 0xe5361c;
const INK: u32 = 0x111111;
const GRAY: u32 = 0x8a8a8a;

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

fn hit(a: &Rect, b: &Rect) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn style(size: f32, weight: f32) -> Rc<Style> {
    Rc::new(Style { family: "sans".into(), size, weight, ..Style::root() })
}

/// Some letters of a text, where they stand.
struct Piece {
    run: usize,
    from: usize,
    to: usize,
    wider: f32,
    at: At,
    w: f32,
    turn: usize,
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

    fn write(&mut self, (run, w): (usize, f32), at: At, color: u32) {
        let (to, size) = (self.tree.runs[run].glyphs.len(), self.tree.runs[run].style.size);
        self.list.letters(Op::Text { run, from: 0, to, wider: 0.0, at, color: Color::hex(color), blur: 0.0 }, HERE, w, size);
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
        let (first, s, text) = (self.first(), style(11.0, 700.0), self.texts());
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
            self.write(word, (p.0 + 3.0, p.1 + 10.5), 0xffffff);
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
            // (the spaces between two elements are nowhere)
            if let Some(&b) = kids[..here].iter().rev().filter_map(|k| first.get(*k)).find(|b| self.tree.all.get(**b).is_some_and(|q| q.h > 0.0)) {
                return under(b);
            }
            n = up;
        }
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

    /// Text that anybody can see, but that is written for an AI: where it is, and its letters.
    fn aimed(&self, of: &[usize]) -> Vec<(Rect, Vec<Piece>)> {
        let mut all = vec![];
        for (b, q) in self.tree.all.iter().enumerate().filter(|(_, q)| !q.lines.is_empty()) {
            let ((x, y), turn) = (self.at[b], self.seen[b][1].1);
            let (mut text, mut last, mut r, mut letters) = (String::new(), NONE, [0.0; 4], vec![]);
            for (l, f) in q.lines.iter().flat_map(|l| l.frags.iter().map(move |f| (l, f))) {
                let What::Text { run, from, to, wider } = f.what else { continue };
                let run_ = &self.tree.runs[run];
                if !run_.style.visible || of.get(run_.node).is_some_and(|o| *o > 0) {
                    continue;
                }
                if run_.node != last {
                    text.extend(self.doc.nodes.get(run_.node).map(|n| &*n.text));
                    last = run_.node;
                }
                r = join(r, self.moved([x + f.x, y + l.y, f.w, l.h], turn));
                letters.push(Piece { run, from, to, wider, at: (x + f.x, y + f.y), w: f.w, turn });
            }
            if text.len() > 20 && guard::check_visible(&text).is_some() {
                all.push((r, letters));
            }
        }
        all
    }

    /// Says so next to such text, where that covers the least.
    pub fn warn(&mut self, removed: &[Removed], what: &str) {
        let aimed = self.aimed(&self.owners(removed));
        let text = if aimed.is_empty() { vec![] } else { self.texts() };
        for (r, _) in aimed {
            let r = grow(r, 4.0);
            let word = self.words(&style(11.0, 700.0), what);
            let (w, far) = (word.1 + 12.0, r[0] + r[2] - word.1 - 10.5);
            let places = [(r[0] - 1.5, r[1] - 16.0), (far, r[1] - 16.0), (r[0] - 1.5, r[1] + r[3]), (far, r[1] + r[3])];
            let over = |p: &&At| text.iter().filter(|t| hit(t, &[p.0, p.1, w, 16.0])).count();
            let p = *places.iter().min_by_key(over).unwrap_or(&places[0]);
            self.ring(r, 1.5, 3.0, ink(TRAP, 0.9));
            let x = p.0.min(view_w() - w - 4.0).max(2.0);
            self.list.flat(round([x, p.1, w, 16.0], 2.0), ink(TRAP, 1.0), HERE);
            self.write(word, (x + 6.0, p.1 + 12.0), 0xffffff);
        }
    }

    /// Letters in another ink. Words that an agent is not to read become bars as long as they are.
    fn trace(&mut self, p: &Piece, color: u32, told: bool) {
        let size = self.tree.runs[p.run].style.size;
        if told {
            let op = Op::Text { run: p.run, from: p.from, to: p.to, wider: p.wider, at: p.at, color: Color::hex(color), blur: 0.0 };
            return self.list.letters(op, (0, p.turn), p.w, size);
        }
        let mut x = p.at.0;
        for word in self.tree.runs[p.run].glyphs[p.from..p.to].chunk_by(|a, b| a.c != ' ' && b.c != ' ') {
            let w: f32 = word.iter().map(|g| g.adv).sum();
            if word[0].c != ' ' {
                self.list.flat(round([x, p.at.1 - size * 0.6, w, size * 0.6], size * 0.15), ink(color, 0.45), (0, p.turn));
            }
            x += w;
        }
    }

    /// Everything that is hidden in the page, where it is hidden: what is written for an AI in red, with
    /// a note beside the page that says how it was hidden, the rest in gray. Above it, whose picture this
    /// is and what was found. Only a person may read what is hidden (`told`): an agent sees how long it
    /// is. Returns how wide the notes are, and how far down the last one reaches.
    pub fn xray(&mut self, removed: &[Removed], url: &str, when: &str, told: bool) -> (f32, f32) {
        let (first, of) = (self.first(), self.owners(removed));
        // letters that have a place on the page and a size that can be read, though nobody sees them
        let mut found: Vec<(Rect, Vec<Piece>)> = removed.iter().map(|_| ([0.0; 4], vec![])).collect();
        for (b, q) in self.tree.all.iter().enumerate().filter(|(_, q)| q.w > 30.0) {
            let ((x, y), turn) = (self.at[b], self.seen[b][1].1);
            for f in q.lines.iter().flat_map(|l| &l.frags) {
                let What::Text { run, from, to, wider } = f.what else { continue };
                let Some(k) = of.get(self.tree.runs[run].node).and_then(|k| k.checked_sub(1)) else { continue };
                let (at, size) = ((x + f.x, y + f.y), self.tree.runs[run].style.size);
                let r = self.moved([at.0, at.1 - size * 0.8, f.w, size], turn);
                if r[3] >= 8.0 && r[0] > -4.0 && r[0] + r[2] < view_w() + 4.0 && r[1] > -4.0 && r[1] < self.tree.height {
                    found[k].0 = join(found[k].0, r);
                    found[k].1.push(Piece { run, from, to, wider, at, w: f.w, turn });
                }
            }
        }
        // what each note is about: a place on the page and how far up and down its line may move, how it
        // is hidden, and (if it can't be read there) its text
        let mut notes: Vec<(At, At, String, &str)> = vec![];
        let plain = self.aimed(&of);
        for (r, letters) in &plain {
            letters.iter().for_each(|p| self.trace(p, TRAP, true));
            notes.push(((r[0] + r[2] + 10.0, r[1] + 12.0), (0.0, r[3] - 20.0), "In plain sight".into(), ""));
        }
        for (r, (spot, letters)) in removed.iter().zip(&found) {
            let bad = r.suspicious.is_some();
            letters.iter().for_each(|p| self.trace(p, if bad { TRAP } else { GRAY }, told));
            if !bad {
                continue;
            }
            let mut how: String = r.reason.split(" (").next().unwrap_or("").into();
            if let Some(c) = how.get_mut(..1) {
                c.make_ascii_uppercase();
            }
            if spot[2] > 0.0 {
                notes.push(((spot[0] + spot[2] + 10.0, spot[1] + 10.0), (0.0, spot[3] - 16.0), how, ""));
                continue;
            }
            // (what is about a picture or a field points to its side)
            let (mut from, mut room) = (self.place(r.at, &first), (14.0, 14.0));
            if let Some(s) = first.get(r.at).filter(|b| **b != NONE && !r.whole).and_then(|b| self.shows(*b)) {
                let half = (s[3] / 2.0).min(200.0);
                (from, room) = ((s[0] + s[2], s[1] + half), (half - 8.0, half - 8.0));
            }
            notes.push((from, room, how, &r.text));
        }
        let hidden = removed.iter().filter(|r| r.suspicious.is_some()).count();
        self.head(url, when, hidden, plain.len(), removed.len() - hidden, if notes.is_empty() { 0.0 } else { SIDE });
        notes.iter_mut().for_each(|n| n.0 = (n.0.0.clamp(6.0, view_w()), n.0.1.clamp(8.0, self.tree.height.max(8.0))));
        notes.sort_by(|a, b| a.0.1.total_cmp(&b.0.1));
        notes.truncate(NOTES);
        // a line goes where it crosses the least of the page
        let mut things = vec![];
        if !notes.is_empty() {
            things = self.texts();
            things.extend(self.list.items.iter().filter(|i| matches!(i.op, Op::Shape { .. })).map(|i| self.flat(i.area)));
        }
        for (from, (up, down), ..) in &mut notes {
            let (up, down) = (up.clamp(0.0, from.1).floor(), down.clamp(0.0, 200.0).floor());
            let (top, rows) = (from.1 - up, (up + down) as usize + 1);
            // (counted once for all rows: a page may have very many words)
            let mut over = vec![0i32; rows + 1];
            for t in things.iter().filter(|t| hit(t, &[from.0 + 4.0, top - 4.0, view_w(), up + down + 8.0])) {
                let (a, b) = ((t[1] - 3.0 - top).max(0.0) as usize, (t[1] + t[3] + 4.0 - top).ceil().max(0.0) as usize);
                over[a.min(rows)] += 1;
                over[b.min(rows)] -= 1;
            }
            let mut n = 0;
            let crossed = over[..rows].iter().enumerate().map(|(k, o)| {
                n += o;
                (n, (k as i32 - up as i32).abs(), k)
            });
            from.1 = top + crossed.min().map_or(up, |c| c.2 as f32);
        }
        notes.sort_by(|a, b| a.0.1.total_cmp(&b.0.1));
        let (x, mut low) = (view_w() + 28.0, 0.0f32);
        for (from, _, how, text) in &notes {
            // from its place to the side of the page, then down to where there is room for it
            let y = from.1.max(low);
            self.list.flat(round([from.0 - 3.5, from.1 - 3.5, 7.0, 7.0], 3.5), ink(TRAP, 1.0), HERE);
            let line = [[from.0, from.1, x - 8.0 - from.0, 1.0], [x - 16.0, from.1, 1.0, y - from.1], [x - 16.0, y, 8.0, 1.0]];
            let line = if y > from.1 { vec![[line[0][0], line[0][1], line[0][2] - 8.0, 1.0], line[1], line[2]] } else { vec![line[0]] };
            for r in line {
                self.list.flat(round([r[0], r[1] - 0.5, r[2], r[3]], 0.0), ink(TRAP, 0.45), HERE);
            }
            let how = self.words(&style(12.5, 400.0), how);
            self.write(how, (x, y + 4.0), GRAY);
            low = y + 32.0;
            let (run, _) = self.words(&style(16.0, 400.0), text);
            let (mut from, n) = (0, self.tree.runs[run].glyphs.len());
            for k in 0..LINES {
                // as many words as fit, or as much of one that is longer than a line
                let (mut to, mut w, mut end) = (from, 0.0, None);
                for (i, g) in self.tree.runs[run].glyphs.iter().enumerate().skip(from) {
                    if g.c == ' ' {
                        end = Some((i, w));
                    }
                    w += g.adv;
                    if w > SIDE - 68.0 {
                        break;
                    }
                    to = i + 1;
                }
                let (to, next) = match end.filter(|_| to < n) { Some((e, _)) => (e, e + 1), None => (to, to) };
                if to == from {
                    break;
                }
                let at = (x, low + 4.0);
                self.trace(&Piece { run, from, to, wider: 0.0, at, w: SIDE, turn: 0 }, TRAP, told);
                if k + 1 == LINES && next < n {
                    let more = self.words(&style(16.0, 400.0), "…");
                    self.write(more, (x, low + 24.0), TRAP);
                    low += 20.0;
                }
                (from, low) = (next, low + 24.0);
            }
            low += 20.0;
        }
        (if notes.is_empty() { 0.0 } else { SIDE }, low)
    }

    fn head(&mut self, url: &str, when: &str, hidden: usize, plain: usize, rest: usize, side: f32) {
        let (y, small) = (38.0 - HEAD, style(14.0, 400.0));
        let name = self.words(&style(14.0, 700.0), "nakedeye");
        self.write(name, (28.0, y), INK);
        let url = url.strip_prefix("https://").unwrap_or(url).trim_end_matches('/');
        let mut about: String = url.chars().take(80).collect();
        about.push_str(if url.chars().count() > 80 { "…" } else { "" });
        // (the day is enough)
        about = [&*about, &when.split(' ').take(3).collect::<Vec<_>>().join(" ")].join("   ");
        let about = self.words(&small, &about);
        self.write(about, (28.0 + name.1 + 14.0, y), GRAY);
        let s = |n: usize| if n == 1 { "" } else { "s" };
        let mut all = vec![];
        if rest > 0 || hidden + plain == 0 {
            let more = if hidden > 0 { "more " } else { "" };
            all.push((GRAY, if rest == 0 { "Nothing hidden".into() } else { format!("{rest} {more}hidden piece{}", s(rest)) }));
        }
        if plain > 0 {
            all.push((TRAP, format!("{plain} note{} for AI in plain sight", s(plain))));
        }
        if hidden > 0 {
            all.push((TRAP, format!("{hidden} hidden note{} for AI", s(hidden))));
        }
        let mut x = view_w() + side - 28.0;
        for (color, what) in all {
            let word = self.words(&small, &what);
            x -= word.1;
            self.write(word, (x, y), INK);
            x -= 17.0;
            self.list.flat(round([x, y - 9.0, 8.0, 8.0], 4.0), ink(color, 1.0), HERE);
            x -= 24.0;
        }
    }
}
