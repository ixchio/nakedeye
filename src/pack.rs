// Makes data smaller (deflate), and pictures into files (PNG).
use crate::raster::Px;

/// Bits, the lowest first.
#[derive(Default)]
struct Out {
    d: Vec<u8>,
    hold: u64,
    n: u32,
}

impl Out {
    fn put(&mut self, v: u32, n: u32) {
        self.hold |= (v as u64) << self.n;
        self.n += n;
        while self.n >= 8 {
            self.d.push(self.hold as u8);
            self.hold >>= 8;
            self.n -= 8;
        }
    }
}

/// How long the code of each symbol is: short for those that come often.
fn lengths(often: &[u32], most: u8) -> Vec<u8> {
    let mut often: Vec<u32> = often.to_vec();
    loop {
        let mut leaves: Vec<(u64, usize)> = often.iter().enumerate().filter(|x| *x.1 > 0).map(|(k, f)| (*f as u64, k)).collect();
        leaves.sort_unstable();
        let mut out = vec![0; often.len()];
        if leaves.len() < 2 {
            // (some readers want two codes even where one would do)
            let one = leaves.first().map_or(0, |l| l.1);
            (out[one], out[(one == 0) as usize]) = (1, 1);
            return out;
        }
        // the two rarest become one, again and again
        let n = leaves.len();
        let mut joined: Vec<(u64, usize, usize)> = vec![];
        let (mut i, mut j) = (0, 0);
        while joined.len() < n - 1 {
            let mut next = || {
                if i < n && (j >= joined.len() || leaves[i].0 <= joined[j].0) {
                    i += 1;
                    (leaves[i - 1].0, i - 1)
                } else {
                    j += 1;
                    (joined[j - 1].0, n + j - 1)
                }
            };
            let (a, b) = (next(), next());
            joined.push((a.0 + b.0, a.1, b.1));
        }
        let mut deep = vec![0u8; 2 * n - 1];
        for k in (0..n - 1).rev() {
            let d = deep[n + k].saturating_add(1);
            (deep[joined[k].1], deep[joined[k].2]) = (d, d);
        }
        if deep.iter().all(|d| *d <= most) {
            leaves.iter().zip(&deep).for_each(|(l, d)| out[l.1] = *d);
            return out;
        }
        often.iter_mut().filter(|f| **f > 0).for_each(|f| *f = *f / 2 + 1);
    }
}

/// The codes that go with these lengths, turned around as they are written.
fn codes(l: &[u8]) -> Vec<(u32, u32)> {
    let (mut code, mut out) = (0u32, vec![(0, 0); l.len()]);
    for len in 1..=15u8 {
        for (k, _) in l.iter().enumerate().filter(|x| *x.1 == len) {
            out[k] = (code.reverse_bits() >> (32 - len as u32), len as u32);
            code += 1;
        }
        code <<= 1;
    }
    out
}

/// The symbol for the length of a repeat (or how far back it is), and what comes after it.
fn split(v: u32, keep: u32) -> (usize, u32, u32) {
    if v < 2 << keep {
        return (v as usize, 0, 0);
    }
    let e = 31 - v.leading_zeros() - keep;
    (((e << keep) + (v >> e)) as usize, v & ((1 << e) - 1), e)
}

fn long(len: u32) -> (usize, u32, u32) {
    if len == 258 { (285, 0, 0) } else { let (s, v, n) = split(len - 3, 2); (257 + s, v, n) }
}

fn block(o: &mut Out, tokens: &[u32], last: bool) {
    let (mut a, mut b) = (vec![0u32; 286], vec![0u32; 30]);
    a[256] = 1;
    for t in tokens {
        if t >> 16 == 0 {
            a[*t as usize] += 1;
        } else {
            a[long(t >> 16).0] += 1;
            b[split((t & 0xffff) - 1, 1).0] += 1;
        }
    }
    let (a, b) = (lengths(&a, 15), lengths(&b, 15));
    let used = |l: &[u8], least: usize| l.iter().rposition(|x| *x > 0).map_or(0, |k| k + 1).max(least);
    let (na, nb) = (used(&a, 257), used(&b, 1));
    // the lengths themselves, with runs of the same cut short
    let all = [&a[..na], &b[..nb]].concat();
    let (mut runs, mut k): (Vec<(usize, u32, u32)>, usize) = (vec![], 0);
    while k < all.len() {
        let same = all[k..].iter().take_while(|x| **x == all[k]).count();
        if all[k] == 0 && same >= 3 {
            let n = same.min(138);
            runs.push(if n < 11 { (17, n as u32 - 3, 3) } else { (18, n as u32 - 11, 7) });
            k += n;
        } else {
            runs.push((all[k] as usize, 0, 0));
            k += 1;
            let mut left = same - 1;
            while all[k - 1] != 0 && left >= 3 {
                let n = left.min(6);
                runs.push((16, n as u32 - 3, 2));
                (k, left) = (k + n, left - n);
            }
        }
    }
    let mut c = vec![0u32; 19];
    runs.iter().for_each(|r| c[r.0] += 1);
    let c = lengths(&c, 7);
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let nc = ORDER.iter().rposition(|k| c[*k] > 0).map_or(4, |k| k + 1).max(4);
    o.put(last as u32 | 4, 3);
    o.put(na as u32 - 257, 5);
    o.put(nb as u32 - 1, 5);
    o.put(nc as u32 - 4, 4);
    ORDER[..nc].iter().for_each(|k| o.put(c[*k] as u32, 3));
    let (c, a, b) = (codes(&c), codes(&a), codes(&b));
    for (s, v, n) in runs {
        o.put(c[s].0, c[s].1);
        o.put(v, n);
    }
    for t in tokens {
        if t >> 16 == 0 {
            let c = a[*t as usize];
            o.put(c.0, c.1);
        } else {
            let (s, v, n) = long(t >> 16);
            o.put(a[s].0, a[s].1);
            o.put(v, n);
            let (s, v, n) = split((t & 0xffff) - 1, 1);
            o.put(b[s].0, b[s].1);
            o.put(v, n);
        }
    }
    o.put(a[256].0, a[256].1);
}

/// How many bytes are the same in both, from the start.
#[cfg_attr(fast, optimize(speed))]
fn same(a: &[u8], b: &[u8]) -> usize {
    let mut n = 0;
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        let (x, y) = (x.try_into().map_or(0, u64::from_le_bytes), y.try_into().map_or(1, u64::from_le_bytes));
        if x != y {
            return n + ((x ^ y).trailing_zeros() / 8) as usize;
        }
        n += 8;
    }
    n + a[n..].iter().zip(&b[n..]).take_while(|(x, y)| x == y).count()
}

/// Packs a stretch of data so that another one can follow.
#[cfg_attr(fast, optimize(speed))]
pub fn deflate(d: &[u8], last: bool) -> Vec<u8> {
    let mut o = Out::default();
    let (mut heads, mut before) = (vec![u32::MAX; 1 << 15], vec![u32::MAX; 1 << 15]);
    let mut tokens = Vec::with_capacity(1 << 16);
    let mut i = 0;
    let word = |i: usize| d[i..i + 4].try_into().map_or(0, u32::from_le_bytes);
    while i < d.len() {
        let (mut best, mut far) = (0, 0);
        if i + 4 <= d.len() {
            let most = (d.len() - i).min(258);
            let now = word(i);
            let h = (now.wrapping_mul(0x9e37_79b1) >> 17) as usize;
            let mut at = heads[h];
            (before[i & 0x7fff], heads[h]) = (at, i as u32);
            for _ in 0..12 {
                let p = at as usize;
                if at == u32::MAX || i - p > 0x7f00 {
                    break;
                }
                if word(p) == now && (best == 0 || d[p + best.min(most - 1)] == d[i + best.min(most - 1)]) {
                    let n = same(&d[i..i + most], &d[p..p + most]);
                    if n > best {
                        (best, far) = (n, i - p);
                        if n >= 64 {
                            break;
                        }
                    }
                }
                at = before[p & 0x7fff];
            }
        }
        if best > 0 {
            tokens.push((best as u32) << 16 | far as u32);
            // (of a long run, only the start can be found again)
            for k in i + 1..(i + best.min(32)).min(d.len().saturating_sub(3)) {
                let h = (word(k).wrapping_mul(0x9e37_79b1) >> 17) as usize;
                (before[k & 0x7fff], heads[h]) = (heads[h], k as u32);
            }
            i += best;
        } else {
            tokens.push(d[i] as u32);
            i += 1;
        }
        if tokens.len() == 1 << 16 {
            block(&mut o, &tokens, last && i == d.len());
            tokens.clear();
            if last && i == d.len() {
                break;
            }
        }
    }
    if !tokens.is_empty() {
        block(&mut o, &tokens, last);
    }
    let empty = !last || d.is_empty();
    if empty {
        o.put(last as u32, 3);
    }
    o.put(0, (8 - o.n % 8) % 8);
    if empty {
        // an empty part ends on a whole byte
        o.d.extend([0, 0, 255, 255]);
    }
    o.d
}

#[cfg_attr(fast, optimize(speed))]
fn sum(before: u32, d: &[u8]) -> u32 {
    let (mut a, mut b) = (before & 0xffff, before >> 16);
    for c in d.chunks(5000) {
        let four = c.chunks_exact(4);
        let rest = four.remainder();
        for x in four {
            let x = [x[0] as u32, x[1] as u32, x[2] as u32, x[3] as u32];
            b += 4 * (a + x[0]) + 3 * x[1] + 2 * x[2] + x[3];
            a += x[0] + x[1] + x[2] + x[3];
        }
        for x in rest {
            a += *x as u32;
            b += a;
        }
        (a, b) = (a % 65521, b % 65521);
    }
    b << 16 | a
}

pub fn adler(d: &[u8]) -> u32 {
    sum(1, d)
}

/// The check of two stretches from that of each.
pub fn joined(a: u32, b: u32, len: usize) -> u32 {
    let m = 65521u64;
    let (a1, a2, b1, b2, n) = ((a & 0xffff) as u64, (a >> 16) as u64, (b & 0xffff) as u64, (b >> 16) as u64, len as u64 % m);
    let low = (a1 + b1 + m - 1) % m;
    let high = (a2 + b2 + n * a1 + m - n) % m;
    (high << 16 | low) as u32
}

/// The same data as a file of its own would have it.
pub fn zlib(d: &[u8]) -> Vec<u8> {
    [&[0x78, 0x01][..], &deflate(d, true), &adler(d).to_be_bytes()].concat()
}

// ---------- PNG ----------

#[cfg_attr(fast, optimize(speed))]
fn chunk(out: &mut Vec<u8>, name: &[u8], d: &[u8]) {
    let table: [u32; 256] = std::array::from_fn(|k| (0..8).fold(k as u32, |c, _| c >> 1 ^ if c & 1 == 1 { 0xedb8_8320 } else { 0 }));
    let mut c = !0u32;
    for b in name.iter().chain(d) {
        c = c >> 8 ^ table[(c as u8 ^ b) as usize];
    }
    out.extend((d.len() as u32).to_be_bytes());
    out.extend(name);
    out.extend(d);
    out.extend((!c).to_be_bytes());
}

/// Each of the four parts less that of the other.
fn less(a: u32, b: u32) -> u32 {
    (a | 0x8080_8080).wrapping_sub(b & 0x7f7f_7f7f) ^ (a ^ !b) & 0x8080_8080
}

/// Rows as what is different from the pixels before and above, whichever says least; and their check.
#[cfg_attr(fast, optimize(speed))]
fn filtered(rows: &[Px], above: &[Px], w: usize) -> (Vec<u8>, u32) {
    let mut out = Vec::with_capacity(rows.len() * 3 + rows.len() / w);
    let (mut up, mut check) = (above, 1);
    let mut tries = [vec![0u32; w], vec![0u32; w], vec![0u32; w]];
    // (on most pages, most rows are like the one above)
    let none = [&[2][..], &vec![0; w * 3]].concat();
    for row in rows.chunks(w) {
        if same(row.as_flattened(), up.as_flattened()) == w * 4 {
            out.extend_from_slice(&none);
            let a = (check & 0xffff) + 2;
            check = (((check >> 16) as u64 + a as u64 * none.len() as u64) % 65521) as u32 * 65536 + a % 65521;
            continue;
        }
        let start = out.len();
        let (mut a, mut c, mut new) = (0u32, 0u32, [0usize; 2]);
        let [left, over, mixed] = &mut tries;
        for (((p, q), l), o) in row.iter().zip(up).zip(&mut *left).zip(&mut *over) {
            let (x, b) = (u32::from_le_bytes(*p), u32::from_le_bytes(*q));
            (*l, *o) = (less(x, a) & 0xff_ffff, less(x, b) & 0xff_ffff);
            new[0] += (*l != 0) as usize;
            new[1] += (*o != 0) as usize;
            a = x;
        }
        let mut best = (new[1] < new[0]) as usize;
        // in a photo nothing is quite the same, and a guess from all neighbors gets closest
        if new[best] * 2 > w {
            a = 0;
            for ((p, q), m) in row.iter().zip(up).zip(&mut *mixed) {
                let (x, b) = (u32::from_le_bytes(*p), u32::from_le_bytes(*q));
                let mut guess = 0;
                for k in [0, 8, 16] {
                    let (l, t, lt) = ((a >> k & 255) as i32, (b >> k & 255) as i32, (c >> k & 255) as i32);
                    let (pa, pb) = (t - lt, l - lt);
                    let (pa, pb, pc) = (pa.abs(), pb.abs(), (pa + pb).abs());
                    guess |= (if pa <= pb && pa <= pc { l } else if pb <= pc { t } else { lt } as u32) << k;
                }
                *m = less(x, guess) & 0xff_ffff;
                (a, c) = (x, b);
            }
            let cost = |t: &[u32]| t.iter().map(|x| (0..3).map(|k| ((x >> (8 * k)) as i8).unsigned_abs() as u32).sum::<u32>()).sum::<u32>();
            best = (0..3).min_by_key(|k| cost(&tries[*k])).unwrap_or(0);
        }
        out.push([1, 2, 4][best]);
        for p in &tries[best] {
            let p = p.to_le_bytes();
            out.extend([p[0], p[1], p[2]]);
        }
        check = sum(check, &out[start..]);
        up = row;
    }
    (out, check)
}

/// Writes a picture band by band, each packed on a thread of its own.
pub struct Png {
    w: usize,
    out: Vec<u8>,
    above: Vec<Px>,
    sum: u32,
    busy: std::collections::VecDeque<std::thread::JoinHandle<(Vec<u8>, u32, usize)>>,
}

impl Png {
    pub fn new(w: usize, h: usize) -> Png {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut head = [(w as u32).to_be_bytes(), (h as u32).to_be_bytes()].concat();
        head.extend([8, 2, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &head);
        chunk(&mut out, b"IDAT", &[0x78, 0x01]);
        Png { w, out, above: vec![[0; 4]; w], sum: 1, busy: Default::default() }
    }

    pub fn rows(&mut self, rows: Vec<Px>) {
        let w = self.w;
        let above = std::mem::replace(&mut self.above, rows[rows.len() - w..].to_vec());
        let work = move || {
            let (d, check) = filtered(&rows, &above, w);
            (deflate(&d, false), check, d.len())
        };
        // (a web page has no threads)
        if cfg!(target_arch = "wasm32") {
            return self.add(work());
        }
        while self.busy.len() >= std::thread::available_parallelism().map_or(2, |n| n.get()) {
            self.wait();
        }
        self.busy.push_back(std::thread::spawn(work));
    }

    fn wait(&mut self) {
        if let Some(d) = self.busy.pop_front().and_then(|j| j.join().ok()) {
            self.add(d);
        }
    }

    fn add(&mut self, (d, sum, n): (Vec<u8>, u32, usize)) {
        chunk(&mut self.out, b"IDAT", &d);
        self.sum = joined(self.sum, sum, n);
    }

    pub fn end(mut self) -> Vec<u8> {
        while !self.busy.is_empty() {
            self.wait();
        }
        let end = [&deflate(&[], true)[..], &self.sum.to_be_bytes()].concat();
        chunk(&mut self.out, b"IDAT", &end);
        chunk(&mut self.out, b"IEND", &[]);
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_packed_comes_back() {
        let mut x = 7u32;
        let mut noise = move |n: u32| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            x >> 16 & (n - 1)
        };
        let mut all: Vec<Vec<u8>> = vec![vec![], vec![5], vec![0; 100_000], (0..300_000).map(|_| noise(256) as u8).collect(), (0..300_000).map(|_| noise(4) as u8).collect()];
        all.push((0..200_000u32).map(|k| (k.wrapping_mul(k) >> 7) as u8).collect());
        let text = include_str!("pack.rs").as_bytes().repeat(5);
        all.push(text);
        for d in all {
            let z = zlib(&d);
            assert_eq!(miniz_oxide::inflate::decompress_to_vec_zlib(&z).unwrap(), d);
            let (a, b) = d.split_at(d.len() / 3);
            let two = [&[0x78, 1][..], &deflate(a, false), &deflate(b, true), &joined(adler(a), adler(b), b.len()).to_be_bytes()].concat();
            assert_eq!(miniz_oxide::inflate::decompress_to_vec_zlib(&two).unwrap(), d);
        }
    }
}
