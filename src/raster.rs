// Shapes to pixels. Edges are smooth: each pixel gets as much of a color as the shape covers of it.
use crate::font::Seg;

/// What a place is multiplied with: x' = a x + c y + e, y' = b x + d y + f.
pub type Turn = [f32; 6];
/// Left, top, right, bottom, in whole pixels.
pub type Area = [i32; 4];
type At = (f32, f32);

pub const STILL: Turn = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

pub fn to(m: &Turn, p: At) -> At {
    (m[0] * p.0 + m[2] * p.1 + m[4], m[1] * p.0 + m[3] * p.1 + m[5])
}

/// First `b`, then `a`.
pub fn then(a: &Turn, b: &Turn) -> Turn {
    let (x, y) = to(a, (b[4], b[5]));
    [a[0] * b[0] + a[2] * b[1], a[1] * b[0] + a[3] * b[1], a[0] * b[2] + a[2] * b[3], a[1] * b[2] + a[3] * b[3], x, y]
}

pub fn undo(m: &Turn) -> Turn {
    let k = m[0] * m[3] - m[1] * m[2];
    let k = if k.abs() < 1e-12 { 0.0 } else { 1.0 / k };
    let n = [m[3] * k, -m[1] * k, -m[2] * k, m[0] * k, 0.0, 0.0];
    let (x, y) = to(&n, (m[4], m[5]));
    [n[0], n[1], n[2], n[3], -x, -y]
}

/// How much bigger things get.
pub fn zoom(m: &Turn) -> f32 {
    (m[0] * m[3] - m[1] * m[2]).abs().sqrt()
}

/// Upright boxes stay upright.
pub fn level(m: &Turn) -> bool {
    m[1].abs() < 1e-4 && m[2].abs() < 1e-4
}

pub fn meet(a: Area, b: Area) -> Area {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

pub fn void(a: Area) -> bool {
    a[0] >= a[2] || a[1] >= a[3]
}

pub fn wider(a: Area, by: i32) -> Area {
    [a[0] - by, a[1] - by, a[2] + by, a[3] + by]
}

fn size(a: Area) -> (usize, usize) {
    ((a[2] - a[0]).max(0) as usize, (a[3] - a[1]).max(0) as usize)
}

// ---------- shapes ----------

/// The straight lines a path is made of, and whether each run of them is closed.
pub fn flat(path: &[Seg], m: &Turn) -> Vec<(Vec<At>, bool)> {
    let mut out: Vec<(Vec<At>, bool)> = vec![];
    let fit = |x: f32, y: f32| {
        let p = to(m, (x, y));
        let sane = |v: f32| if v.is_finite() { v.clamp(-1e6, 1e6) } else { 0.0 };
        (sane(p.0), sane(p.1))
    };
    for s in path {
        if let Seg::Move(x, y) = *s {
            out.push((vec![fit(x, y)], false));
            continue;
        }
        let Some(last) = out.last_mut() else { continue };
        if *s == Seg::Close {
            last.1 = true;
            continue;
        }
        if last.1 {
            // (going on after the end starts where that run started)
            let p = last.0[0];
            out.push((vec![p], false));
        }
        let Some(run) = out.last_mut().map(|r| &mut r.0) else { continue };
        let p = run[run.len() - 1];
        let (a, b, q) = match *s {
            Seg::Quad(x, y, u, v) => {
                let (c, q) = (fit(x, y), fit(u, v));
                let near = |e: At| (e.0 + (c.0 - e.0) * 2.0 / 3.0, e.1 + (c.1 - e.1) * 2.0 / 3.0);
                (near(p), near(q), q)
            }
            Seg::Cubic(x, y, u, v, s, t) => (fit(x, y), fit(u, v), fit(s, t)),
            Seg::Line(x, y) => {
                run.push(fit(x, y));
                continue;
            }
            _ => continue,
        };
        let bend = |a: At, b: At, c: At| (a.0 - 2.0 * b.0 + c.0).hypot(a.1 - 2.0 * b.1 + c.1);
        let n = (bend(p, a, b).max(bend(a, b, q)) * 7.5).sqrt().ceil().clamp(1.0, 100.0);
        for k in 1..=n as usize {
            let t = k as f32 / n;
            let u = 1.0 - t;
            let [i, j, k, l] = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            run.push((i * p.0 + j * a.0 + k * b.0 + l * q.0, i * p.1 + j * a.1 + k * b.1 + l * q.1));
        }
    }
    out
}

/// A box with round corners, from the top left one clockwise.
pub fn rounded(r: [f32; 4], c: &[At; 4], out: &mut Vec<Seg>) {
    let [x, y, w, h] = r;
    let (z, d) = (x + w, y + h);
    if c.iter().all(|c| c.0 <= 0.0 || c.1 <= 0.0) {
        out.extend([Seg::Move(x, y), Seg::Line(z, y), Seg::Line(z, d), Seg::Line(x, d), Seg::Close]);
        return;
    }
    const K: f32 = 0.447_715;
    let [a, b, e, f] = *c;
    out.extend([
        Seg::Move(x + a.0, y),
        Seg::Line(z - b.0, y),
        Seg::Cubic(z - b.0 * K, y, z, y + b.1 * K, z, y + b.1),
        Seg::Line(z, d - e.1),
        Seg::Cubic(z, d - e.1 * K, z - e.0 * K, d, z - e.0, d),
        Seg::Line(x + f.0, d),
        Seg::Cubic(x + f.0 * K, d, x, d - f.1 * K, x, d - f.1),
        Seg::Line(x, y + a.1),
        Seg::Cubic(x, y + a.1 * K, x + a.0 * K, y, x + a.0, y),
        Seg::Close,
    ]);
}

pub fn oval(x: f32, y: f32, rx: f32, ry: f32, out: &mut Vec<Seg>) {
    rounded([x - rx, y - ry, 2.0 * rx, 2.0 * ry], &[(rx, ry); 4], out);
}

/// A shape with corners, always going the same way around.
fn poly(p: &[At], out: &mut Vec<Seg>) {
    let n = p.len();
    let area: f32 = (0..n).map(|k| p[k].0 * p[(k + 1) % n].1 - p[(k + 1) % n].0 * p[k].1).sum();
    for k in 0..n {
        let q = p[if area < 0.0 { n - 1 - k } else { k }];
        out.push(if k == 0 { Seg::Move(q.0, q.1) } else { Seg::Line(q.0, q.1) });
    }
    out.push(Seg::Close);
}

/// How a line is drawn along a path.
#[derive(Clone, Default, Debug)]
pub struct Pen {
    pub w: f32,
    pub round: (bool, bool), // the ends, and where lines meet
    pub square: bool,        // ends that stick out
    pub blunt: bool,         // corners cut off
    pub dash: Vec<f32>,
    pub skip: f32,
}

/// The shape of a line drawn along a path; `k` says how much bigger it will be shown.
pub fn stroke(path: &[Seg], pen: &Pen, k: f32) -> Vec<Seg> {
    let k = if k > 0.0 { k } else { 1.0 };
    let (mut out, h) = (vec![], pen.w / 2.0);
    let mut runs = flat(path, &[k, 0.0, 0.0, k, 0.0, 0.0]);
    for (p, _) in &mut runs {
        p.iter_mut().for_each(|p| *p = (p.0 / k, p.1 / k));
    }
    let whole: f32 = pen.dash.iter().sum();
    if whole > 0.01 && pen.dash.iter().all(|d| *d >= 0.0) {
        runs = runs.iter().flat_map(|r| dashes(r, pen)).collect();
    }
    for (mut p, shut) in runs {
        if shut {
            p.push(p[0]);
        }
        p.dedup_by(|a, b| (a.0 - b.0).hypot(a.1 - b.1) < 1e-4);
        if p.len() < 2 {
            if pen.round.0 {
                oval(p[0].0, p[0].1, h, h, &mut out);
            }
            continue;
        }
        let way: Vec<At> = p.windows(2).map(|w| {
            let l = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
            ((w[1].0 - w[0].0) / l, (w[1].1 - w[0].1) / l)
        }).collect();
        for (i, d) in way.iter().enumerate() {
            let (mut a, mut b) = (p[i], p[i + 1]);
            if pen.square && !shut {
                if i == 0 {
                    a = (a.0 - d.0 * h, a.1 - d.1 * h);
                }
                if i + 1 == way.len() {
                    b = (b.0 + d.0 * h, b.1 + d.1 * h);
                }
            }
            let n = (-d.1 * h, d.0 * h);
            poly(&[(a.0 + n.0, a.1 + n.1), (b.0 + n.0, b.1 + n.1), (b.0 - n.0, b.1 - n.1), (a.0 - n.0, a.1 - n.1)], &mut out);
            let next = if i + 1 < way.len() { way[i + 1] } else if shut { way[0] } else { continue };
            let (cross, dot) = (d.0 * next.1 - d.1 * next.0, d.0 * next.0 + d.1 * next.1);
            if cross.abs() < 1e-3 && dot > 0.0 {
                continue;
            }
            let q = p[i + 1];
            if pen.round.1 {
                oval(q.0, q.1, h, h, &mut out);
                continue;
            }
            let s = if cross > 0.0 { -h } else { h };
            let (a, b) = ((q.0 - d.1 * s, q.1 + d.0 * s), (q.0 - next.1 * s, q.1 + next.0 * s));
            if !pen.blunt && 1.0 + dot > 0.125 {
                let t = s / (1.0 + dot);
                poly(&[q, a, (q.0 - (d.1 + next.1) * t, q.1 + (d.0 + next.0) * t), b], &mut out);
            } else {
                poly(&[q, a, b], &mut out);
            }
        }
        if pen.round.0 && !shut {
            for q in [p[0], p[p.len() - 1]] {
                oval(q.0, q.1, h, h, &mut out);
            }
        }
    }
    out
}

fn dashes(run: &(Vec<At>, bool), pen: &Pen) -> Vec<(Vec<At>, bool)> {
    let mut p = run.0.clone();
    if run.1 {
        p.push(p[0]);
    }
    let (mut out, mut on, mut k) = (vec![], true, 0);
    let whole: f32 = pen.dash.iter().sum();
    let mut left = pen.dash[0];
    let mut skip = pen.skip.rem_euclid(if pen.dash.len() % 2 == 1 { 2.0 * whole } else { whole });
    while skip > 0.0 && skip >= left {
        skip -= left;
        k += 1;
        on = !on;
        left = pen.dash[k % pen.dash.len()];
    }
    left -= skip;
    let mut now = vec![p[0]];
    for w in p.windows(2) {
        let (mut a, b) = (w[0], w[1]);
        loop {
            let l = (b.0 - a.0).hypot(b.1 - a.1);
            if l <= left || out.len() > 20_000 {
                left -= l;
                now.push(b);
                break;
            }
            let t = left / l;
            a = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            now.push(a);
            if on {
                out.push((std::mem::take(&mut now), false));
            }
            now = vec![a];
            on = !on;
            k += 1;
            left = pen.dash[k % pen.dash.len()].max(1e-3);
        }
    }
    if on {
        out.push((now, false));
    }
    out
}

// ---------- how much of each pixel a shape covers ----------

#[derive(Clone)]
pub struct Mask {
    pub area: Area,
    pub a: Vec<u8>,
}

struct Sweep {
    w: usize,
    h: usize,
    a: Vec<f32>,
}

impl Sweep {
    /// Notes what changes along each row where this line passes.
    #[cfg_attr(fast, optimize(speed))]
    fn line(&mut self, p: At, q: At) {
        let (way, p, q) = if p.1 < q.1 { (1.0, p, q) } else { (-1.0, q, p) };
        if p.1 == q.1 || q.1 <= 0.0 || p.1 >= self.h as f32 {
            return;
        }
        let slope = (q.0 - p.0) / (q.1 - p.1);
        let mut x = p.0 + slope * (0.0 - p.1).max(0.0);
        let w = self.w as f32;
        for y in p.1.max(0.0) as usize..self.h.min(q.1.ceil() as usize) {
            let tall = (y as f32 + 1.0).min(q.1) - (y as f32).max(p.1);
            let next = x + slope * tall;
            let (a, z) = (x.min(next), x.max(next));
            x = next;
            if a >= w {
                continue;
            }
            let row = &mut self.a[y * (self.w + 2)..][..self.w + 2];
            let mut d = tall * way;
            if z <= 0.0 {
                row[0] += d;
                continue;
            }
            let (l, r) = (a.max(0.0), z.min(w));
            if z - a > r - l {
                // the part outside counts where the row starts
                row[0] += d * (l - a) / (z - a);
                d *= (r - l) / (z - a);
            }
            let (from, last) = (l as usize, r.ceil() as usize);
            if last <= from + 1 {
                let part = (l + r) / 2.0 - from as f32;
                row[from] += d * (1.0 - part);
                row[from + 1] += d * part;
            } else {
                let s = d / (r - l);
                let (i, j) = (1.0 - (l - from as f32), r - (last - 1) as f32);
                let first = 0.5 * s * i * i;
                row[from] += first;
                let mut sum = first;
                // (each pixel gets the part of the line's height that lies left of its far side, less what came before)
                for (k, c) in row[from + 1..last - 1].iter_mut().enumerate() {
                    let full = s * (i + k as f32 + 0.5);
                    *c += full - sum;
                    sum = full;
                }
                let end = d - 0.5 * s * j * j;
                row[last - 1] += end - sum;
                row[last] += d - end;
            }
        }
    }
}

/// The part of `area` that a path reaches into.
pub fn reach(path: &[Seg], m: &Turn, area: Area) -> Area {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut see = |x: f32, y: f32| {
        let p = to(m, (x, y));
        b = [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)];
    };
    for s in path {
        match *s {
            Seg::Move(x, y) | Seg::Line(x, y) => see(x, y),
            Seg::Quad(a, b, x, y) => {
                see(a, b);
                see(x, y);
            }
            Seg::Cubic(a, b, c, d, x, y) => {
                see(a, b);
                see(c, d);
                see(x, y);
            }
            Seg::Close => {}
        }
    }
    let b = b.map(|v| v.clamp(-1e9, 1e9));
    meet([b[0].floor() as i32, b[1].floor() as i32, b[2].ceil() as i32, b[3].ceil() as i32], area)
}

#[cfg_attr(fast, optimize(speed))]
pub fn cover(path: &[Seg], m: &Turn, area: Area, odd: bool) -> Mask {
    let area = reach(path, m, area);
    if void(area) {
        return Mask { area: [0; 4], a: vec![] };
    }
    let (w, h) = size(area);
    let mut s = Sweep { w, h, a: vec![0.0; (w + 2) * h] };
    let m = then(&[1.0, 0.0, 0.0, 1.0, -area[0] as f32, -area[1] as f32], m);
    for (p, _) in flat(path, &m) {
        for k in 0..p.len() {
            s.line(p[k], p[(k + 1) % p.len()]);
        }
    }
    let mut a = Vec::with_capacity(w * h);
    for row in s.a.chunks(w + 2) {
        let mut sum = 0.0f32;
        a.extend(row[..w].iter().map(|d| {
            sum += d;
            let all = sum.abs();
            let c = if odd { 1.0 - (all - 2.0 * (all / 2.0) as i32 as f32 - 1.0).abs() } else { all.min(1.0) };
            (c * 255.0 + 0.5) as u8
        }));
    }
    Mask { area, a }
}

impl Mask {
    pub fn at(&self, x: i32, y: i32) -> u8 {
        let a = self.area;
        if x < a[0] || y < a[1] || x >= a[2] || y >= a[3] { 0 } else { self.a[(y - a[1]) as usize * (a[2] - a[0]) as usize + (x - a[0]) as usize] }
    }

    /// The same inside another area.
    pub fn onto(&self, area: Area) -> Mask {
        let mut a = Vec::with_capacity(size(area).0 * size(area).1);
        for y in area[1]..area[3] {
            a.extend((area[0]..area[2]).map(|x| self.at(x, y)));
        }
        Mask { area, a }
    }

    pub fn blur(&mut self, sigma: f32) {
        let (w, h) = size(self.area);
        soften(&mut self.a, w, h, 1, sigma);
    }
}

/// Every four pixels as one.
#[cfg_attr(fast, optimize(speed))]
fn halved(w: usize, h: usize, parts: usize, get: impl Fn(usize) -> f32) -> Vec<f32> {
    let (half_w, half_h) = (w.div_ceil(2), h.div_ceil(2));
    let mut out = Vec::with_capacity(half_w * half_h * parts);
    for y in 0..half_h {
        let (a, b) = (2 * y * w * parts, (2 * y + 1).min(h - 1) * w * parts);
        for x in 0..half_w {
            let (l, r) = (2 * x * parts, (2 * x + 1).min(w - 1) * parts);
            out.extend((0..parts).map(|c| (get(a + l + c) + get(a + r + c) + get(b + l + c) + get(b + r + c)) / 4.0));
        }
    }
    out
}

/// And back, where each pixel takes from the four that are closest.
#[cfg_attr(fast, optimize(speed))]
fn doubled(small: &[f32], w: usize, h: usize, parts: usize, mut put: impl FnMut(usize, f32)) {
    let (half_w, half_h) = (w.div_ceil(2), h.div_ceil(2));
    // (the next one is on the side this pixel is on)
    let near = |k: usize, most: usize| (k / 2, if k % 2 == 1 { (k / 2 + 1).min(most - 1) } else { (k / 2).saturating_sub(1) });
    for y in 0..h {
        let (a, b) = near(y, half_h);
        let (a, b) = (&small[a * half_w * parts..][..half_w * parts], &small[b * half_w * parts..][..half_w * parts]);
        for x in 0..w {
            let (l, r) = near(x, half_w);
            for c in 0..parts {
                let (l, r) = (l * parts + c, r * parts + c);
                put((y * w + x) * parts + c, (a[l] * 9.0 + (a[r] + b[l]) * 3.0 + b[r]) / 16.0);
            }
        }
    }
}

/// What gets very soft is done with fewer pixels, which looks the same and takes a fraction of the time.
fn coarse(w: usize, h: usize, sigma: f32) -> Option<f32> {
    // (taking four pixels together is a small blur already, and so is going back)
    (sigma >= 12.0 && w > 8 && h > 8).then(|| (sigma * sigma / 4.0 - 0.25).sqrt())
}

/// Blurs a picture, or only how much of each pixel is covered.
#[cfg_attr(fast, optimize(speed))]
fn soften(d: &mut [u8], w: usize, h: usize, parts: usize, sigma: f32) {
    if let Some(less) = coarse(w, h, sigma) {
        let mut small = halved(w, h, parts, |i| d[i] as f32);
        blur(&mut small, w.div_ceil(2), h.div_ceil(2), parts, less);
        return doubled(&small, w, h, parts, |i, v| d[i] = (v + 0.5) as u8);
    }
    let mut f: Vec<f32> = d.iter().map(|x| *x as f32).collect();
    blur(&mut f, w, h, parts, sigma);
    d.iter_mut().zip(&f).for_each(|(d, f)| *d = (f + 0.5) as u8);
}

/// Three averages in each direction come close to the bell curve.
#[cfg_attr(fast, optimize(speed))]
pub fn blur(f: &mut [f32], w: usize, h: usize, parts: usize, sigma: f32) {
    if let Some(less) = coarse(w, h, sigma) {
        let mut small = halved(w, h, parts, |i| f[i]);
        blur(&mut small, w.div_ceil(2), h.div_ceil(2), parts, less);
        return doubled(&small, w, h, parts, |i, v| f[i] = v);
    }
    let v = sigma * sigma / 3.0;
    let r = ((12.0 * v + 1.0).sqrt() - 1.0) / 2.0;
    let r = r.floor();
    let rim = ((2.0 * r + 1.0) * (r * (r + 1.0) - 3.0 * v) / (6.0 * (v - (r + 1.0) * (r + 1.0)))).clamp(0.0, 1.0);
    let k = 1.0 / (2.0 * r + 1.0 + 2.0 * rim);
    let r = r as usize;
    for (n, step, others, jump) in [(w, parts, h, w * parts), (h, w * parts, w, parts)] {
        let mut line = vec![0.0f32; n + 2 * r + 2];
        let mut out = vec![0.0f32; n];
        for o in 0..others {
            for c in 0..parts {
                let start = o * jump + c;
                for i in 0..n {
                    out[i] = f[start + i * step];
                }
                for _ in 0..3 {
                    line[r + 1..r + 1 + n].copy_from_slice(&out);
                    let mut sum: f32 = line[1..2 * r + 2].iter().sum();
                    for i in 0..n {
                        out[i] = (sum + rim * (line[i] + line[i + 2 * r + 2 - (i + 2 * r + 2 == line.len()) as usize])) * k;
                        sum += line.get(i + 2 * r + 2).unwrap_or(&0.0) - line[i + 1];
                    }
                }
                for i in 0..n {
                    f[start + i * step] = out[i].max(0.0);
                }
            }
        }
    }
}

// ---------- pixels ----------

/// A color already multiplied with how much it covers.
pub type Px = [u8; 4];

// (every other one of the four parts, so that each has room for a product)
const EVEN: u32 = 0xff_00ff;

/// A color that covers only so much (of 255) of what it did.
#[cfg_attr(fast, optimize(speed))]
pub fn dim(c: Px, by: u8) -> Px {
    if by == 255 {
        return c;
    }
    let (c, by) = (u32::from_le_bytes(c), by as u32);
    let (a, b) = ((c & EVEN) * by + 0x80_0080, (c >> 8 & EVEN) * by + 0x80_0080);
    ((a + (a >> 8 & EVEN)) >> 8 & EVEN | (b + (b >> 8 & EVEN)) & !EVEN).to_le_bytes()
}

#[cfg_attr(fast, optimize(speed))]
pub fn over(top: Px, under: Px) -> Px {
    if top[3] == 255 {
        return top;
    }
    let (t, u) = (u32::from_le_bytes(top), u32::from_le_bytes(dim(under, 255 - top[3])));
    // (more than 255 stays 255)
    let full = |x: u32| (x | (x >> 8 & 0x1_0001) * 255) & EVEN;
    (full((t & EVEN) + (u & EVEN)) | full((t >> 8 & EVEN) + (u >> 8 & EVEN)) << 8).to_le_bytes()
}

#[derive(Clone)]
pub struct Canvas {
    pub area: Area,
    pub px: Vec<Px>,
}

/// Where drawing shows.
#[derive(Clone)]
pub struct Hole {
    pub area: Area,
    pub mask: Option<Mask>,
}

impl Canvas {
    pub fn new(area: Area, px: Px) -> Canvas {
        let (w, h) = size(area);
        Canvas { area, px: vec![px; w * h] }
    }

    pub fn row(&mut self, y: i32) -> &mut [Px] {
        let w = (self.area[2] - self.area[0]) as usize;
        &mut self.px[(y - self.area[1]) as usize * w..][..w]
    }

    /// Lays one color over what is there.
    pub fn flat(&mut self, area: Area, mask: Option<&Mask>, hole: &Hole, c: Px) {
        if c[3] < 255 || mask.is_some() || hole.mask.is_some() {
            return self.put(area, mask, hole, &mut |_, _, row| row.fill(c));
        }
        let area = meet(meet(area, hole.area), self.area);
        if !void(area) {
            let left = self.area[0];
            (area[1]..area[3]).for_each(|y| self.row(y)[(area[0] - left) as usize..(area[2] - left) as usize].fill(c));
        }
    }

    /// Lays another picture over it.
    pub fn lay(&mut self, top: &Canvas, hole: &Hole) {
        self.put(top.area, None, hole, &mut |x, y, row| {
            let a = top.area;
            let start = (y - a[1]) as usize * (a[2] - a[0]) as usize + (x - a[0]) as usize;
            row.copy_from_slice(&top.px[start..start + row.len()]);
        });
    }

    /// Lays colors over what is there, as far as the mask and the hole let them through.
    /// `ink` tells them for a part of a row, from this place on.
    #[cfg_attr(fast, optimize(speed))]
    pub fn put(&mut self, area: Area, mask: Option<&Mask>, hole: &Hole, ink: &mut dyn FnMut(i32, i32, &mut [Px])) {
        let mut area = meet(meet(area, hole.area), self.area);
        if let Some(m) = mask {
            area = meet(area, m.area);
        }
        if void(area) {
            return;
        }
        let (left, w) = ((area[0] - self.area[0]) as usize, (area[2] - area[0]) as usize);
        let mut line = vec![[0; 4]; w];
        for y in area[1]..area[3] {
            ink(area[0], y, &mut line);
            for m in [mask, hole.mask.as_ref()].into_iter().flatten() {
                let start = (y - m.area[1]) as usize * (m.area[2] - m.area[0]) as usize + (area[0] - m.area[0]) as usize;
                line.iter_mut().zip(&m.a[start..start + w]).for_each(|(c, by)| *c = dim(*c, *by));
            }
            self.row(y)[left..left + w].iter_mut().zip(&line).for_each(|(p, c)| *p = over(*c, *p));
        }
    }

    pub fn at(&self, x: i32, y: i32) -> Px {
        let a = self.area;
        if x < a[0] || y < a[1] || x >= a[2] || y >= a[3] { [0; 4] } else { self.px[(y - a[1]) as usize * (a[2] - a[0]) as usize + (x - a[0]) as usize] }
    }

    pub fn blur(&mut self, sigma: f32) {
        let (w, h) = size(self.area);
        soften(self.px.as_flattened_mut(), w, h, 4, sigma);
    }
}

/// A picture.
#[derive(Clone, Default)]
pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Px>,
}

impl Bitmap {
    /// Made bigger or smaller, each pixel a fair mix of those it stands for.
    #[cfg_attr(fast, optimize(speed))]
    pub fn scaled(&self, w: usize, h: usize) -> Bitmap {
        if (w, h) == (self.w, self.h) || w * h == 0 || self.px.is_empty() {
            return self.clone();
        }
        // which pixels each new one is made of, and how much of each
        let shares = |from: usize, to: usize| -> Vec<(usize, Vec<f32>)> {
            let k = from as f32 / to as f32;
            let r = k.max(1.0);
            (0..to).map(|i| {
                let mid = (i as f32 + 0.5) * k - 0.5;
                let (a, z) = ((mid - r).ceil().max(0.0) as usize, ((mid + r) as usize).min(from - 1));
                let a = a.min(z);
                let mut all: Vec<f32> = (a..=z).map(|x| (1.0 - (x as f32 - mid).abs() / r).max(0.0)).collect();
                let sum: f32 = all.iter().sum();
                if sum > 0.0 { all.iter_mut().for_each(|x| *x /= sum) } else { all[0] = 1.0 }
                (a, all)
            }).collect()
        };
        let (across, down) = (shares(self.w, w), shares(self.h, h));
        let mut mid: Vec<[f32; 4]> = Vec::with_capacity(w * self.h);
        for row in self.px.chunks(self.w) {
            for (a, all) in &across {
                let mut c = [0.0f32; 4];
                for (p, s) in row[*a..].iter().zip(all) {
                    (0..4).for_each(|k| c[k] += p[k] as f32 * s);
                }
                mid.push(c);
            }
        }
        let mut px = Vec::with_capacity(w * h);
        for (a, all) in &down {
            for x in 0..w {
                let mut c = [0.0f32; 4];
                for (y, s) in all.iter().enumerate() {
                    let p = &mid[(a + y) * w + x];
                    (0..4).for_each(|k| c[k] += p[k] * s);
                }
                px.push(c.map(|x| (x + 0.5) as u8));
            }
        }
        Bitmap { w, h, px }
    }
}
