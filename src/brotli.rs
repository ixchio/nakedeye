// Unpacks brotli (RFC 7932), which web fonts are packed with.

/// How many words brotli's list has of each length from 4 on, as a power of two.
const WORDS: [u8; 21] = [10, 10, 11, 11, 10, 10, 10, 10, 10, 9, 9, 8, 7, 7, 8, 7, 7, 6, 6, 5, 5];

/// What can go around a word of the word list, and the ways to do that: (before, how, after).
const AFFIXES: &[u8] = b"| | the |s | of | and |, | in | to |e |\x22|.|\x22>|\x0a|]| for | a | that |. | with |'| from | by |. The | on | as | is |ing |\x0a\x09|:|ed |(| at |ly |=\x22|.com/| of the |. This |,| not |er |al |='|ful |ive |less |est |ize |\xc2\xa0|ous ";
const CHANGES: &[u8; 363] = b"\x00\x00\x00\x00\x00\x01\x01\x00\x01\x00\x0c\x00\x00\x0a\x01\x00\x00\x02\x01\x00\x00\x03\x00\x01\x00\x00\x04\x00\x0a\x00\x00\x00\x05\x00\x0d\x00\x00\x01\x00\x06\x00\x01\x00\x00\x06\x01\x0a\x01\x00\x00\x07\x00\x00\x08\x09\x00\x01\x00\x00\x0a\x00\x00\x0b\x00\x00\x0c\x00\x00\x0d\x00\x03\x00\x00\x00\x0e\x00\x00\x0f\x00\x0e\x00\x00\x02\x00\x00\x00\x10\x00\x00\x11\x01\x0a\x00\x00\x00\x12\x0b\x00\x00\x01\x00\x06\x00\x0f\x00\x00\x00\x13\x00\x00\x14\x00\x00\x15\x00\x00\x16\x00\x10\x00\x00\x11\x00\x02\x00\x00\x00\x04\x00\x00\x00\x17\x00\x0b\x00\x00\x00\x18\x00\x00\x19\x00\x00\x1a\x00\x07\x00\x00\x01\x1b\x00\x00\x1c\x00\x00\x1d\x01\x00\x12\x00\x00\x1e\x00\x14\x00\x00\x12\x00\x00\x06\x00\x00\x00\x1f\x00\x0a\x06\x00\x08\x00\x00\x00 \x00\x00!\x02\x00\x04\x00\x05\x00\x00\x09\x00\x01\x0a\x06\x00\x0a\x0a\x0b\x00\x1f\x00\x0b\x01\x00\x0a\x0c\x00\x00\x22\x01\x00\x0b#\x00\x00\x02\x00$\x00\x0a\x14\x00\x00%\x00\x00&\x0b\x00\x01\x00\x0a\x1f\x00\x0a\x0b\x00\x00'\x01\x00\x22\x00\x00(\x01\x0b\x01\x00\x00)\x01\x0b\x00\x00\x00*\x00\x0b\x0a\x00\x0a\x12\x01\x00\x1f\x00\x00+\x01\x0a\x12\x00\x00,\x00\x00-\x00\x0b\x14\x00\x00.\x01\x0a\x0b\x00\x0b\x0c\x01\x00*\x00\x0a&\x00\x00/\x00\x0b\x0b0\x00\x00\x01\x00&\x00\x0a\x22\x00\x0b\x22\x00\x001\x00\x0b\x06\x00\x0a*\x01\x0a&\x01\x0b\x22\x01\x0b\x06\x00\x0b&\x00\x0b\x1f\x00\x0b\x12\x01\x0b\x0b\x00\x0b*\x01\x0b\x12\x01\x0a\x22\x01\x0b*\x01\x0a*";

/// A stream of bits, the lowest bit of each byte first. Past its end there are only zeros.
pub struct Bits<'a> {
    pub b: &'a [u8],
    pub at: usize, // in bits
}

/// A prefix code: how many codes there are of each length, and their symbols in order.
#[derive(Clone, Default)]
pub struct Code {
    count: [u16; 16],
    symbols: Vec<u16>,
    /// What the next bits (8 at most) say: a symbol, after how many bits. Or 0 bits: a longer code.
    fast: Vec<(u8, u16)>,
}

impl Code {
    pub fn new(lengths: &[u8]) -> Code {
        let mut c = Code::default();
        for l in 1..16u8 {
            for (s, _) in lengths.iter().enumerate().filter(|(_, x)| **x == l) {
                c.count[l as usize] += 1;
                c.symbols.push(s as u16);
            }
        }
        c.ready()
    }

    fn of(symbols: &[u16], lengths: &[u8]) -> Code {
        let mut c = Code { symbols: symbols.to_vec(), ..Code::default() };
        lengths.iter().for_each(|&l| c.count[l as usize] += 1);
        c.ready()
    }

    fn ready(mut self) -> Code {
        if let [one] = self.symbols[..] {
            // no bits at all
            self.fast = vec![(16, one)];
            return self;
        }
        let long = (1..9).rev().find(|l| self.count[*l] > 0 || *l == 8 && self.count[8..].iter().any(|c| *c > 0)).unwrap_or(0);
        self.fast = vec![(0, 0); 1 << long];
        let (mut code, mut at) = (0u32, 0);
        for l in 1..=long {
            code <<= 1;
            for _ in 0..self.count[l] {
                // codes begin with their highest bit
                let from = (code.reverse_bits() >> (32 - l)) as usize;
                for k in (from..1 << long).step_by(1 << l) {
                    self.fast[k] = (l as u8, self.symbols[at]);
                }
                (code, at) = (code + 1, at + 1);
            }
        }
        self
    }
}

impl Bits<'_> {
    /// The next 57 bits or more.
    fn peek(&self) -> u64 {
        let from = (self.at / 8).min(self.b.len());
        let next = match self.b.get(from..from + 8) {
            Some(b) => b.iter().rev().fold(0, |v, b| v << 8 | *b as u64),
            None => self.b[from..].iter().rev().fold(0, |v, b| v << 8 | *b as u64),
        };
        next >> (self.at % 8)
    }

    pub fn get(&mut self, n: usize) -> usize {
        let v = self.peek() & ((1 << n) - 1);
        self.at += n;
        v as usize
    }

    pub fn read(&mut self, c: &Code) -> Option<usize> {
        let bits = self.peek();
        let (l, s) = *c.fast.get(bits as usize & c.fast.len().wrapping_sub(1))?;
        if l > 0 {
            self.at += l as usize & 15;
            return Some(s as usize);
        }
        let (mut code, mut first, mut index) = (0usize, 0usize, 0usize);
        for l in 1..16 {
            code |= (bits >> (l - 1) & 1) as usize;
            self.at += 1;
            let n = c.count[l] as usize;
            if code < first + n {
                return c.symbols.get(index + code - first).map(|s| *s as usize);
            }
            index += n;
            first = (first + n) << 1;
            code <<= 1;
        }
        None
    }

    /// 0 to 255, small ones in few bits.
    fn small(&mut self) -> usize {
        if self.get(1) == 0 {
            return 0;
        }
        let n = self.get(3);
        (1 << n) + self.get(n)
    }

    fn code(&mut self, alphabet: usize) -> Option<Code> {
        let skip = self.get(2);
        if skip == 1 {
            let n = self.get(2) + 1;
            let bits = (usize::BITS - (alphabet - 1).leading_zeros()) as usize;
            let mut s: Vec<u16> = (0..n).map(|_| self.get(bits) as u16).collect();
            return Some(match n {
                1 => Code::of(&s, &[0]),
                2 => {
                    s.sort();
                    Code::of(&s, &[1, 1])
                }
                3 => {
                    s[1..].sort();
                    Code::of(&s, &[1, 2, 2])
                }
                _ if self.get(1) == 0 => {
                    s.sort();
                    Code::of(&s, &[2; 4])
                }
                _ => {
                    s[2..].sort();
                    Code::of(&s, &[1, 2, 3, 3])
                }
            });
        }
        let mut lengths = [0u8; 18];
        let mut space = 32i32;
        for &k in &[1usize, 2, 3, 4, 0, 5, 17, 6, 16, 7, 8, 9, 10, 11, 12, 13, 14, 15][skip..] {
            let peek = self.get(4);
            let used = [2, 2, 2, 3, 2, 2, 2, 4, 2, 2, 2, 3, 2, 2, 2, 4][peek];
            self.at -= 4 - used;
            let l = [0u8, 4, 3, 2, 0, 4, 3, 1, 0, 4, 3, 2, 0, 4, 3, 5][peek];
            lengths[k] = l;
            if l > 0 {
                space -= 32 >> l;
                if space <= 0 {
                    break;
                }
            }
        }
        let c = Code::new(&lengths);
        let mut all: Vec<u8> = vec![];
        let (mut space, mut last, mut run, mut kind) = (32768i32, 8u8, 0usize, 0);
        while space > 0 && all.len() < alphabet {
            let s = self.read(&c)?;
            if s < 16 {
                run = 0;
                all.push(s as u8);
                if s > 0 {
                    last = s as u8;
                    space -= 32768 >> s;
                }
                continue;
            }
            let (bits, l) = if s == 16 { (2, last) } else { (3, 0) };
            if kind != s {
                (run, kind) = (0, s);
            }
            let was = run;
            if run > 0 {
                run = (run - 2) << bits;
            }
            run += self.get(bits) + 3;
            for _ in was..run.min(was + alphabet) {
                all.push(l);
                if l > 0 {
                    space -= 32768 >> l;
                }
            }
        }
        all.truncate(alphabet);
        Some(Code::new(&all))
    }

    /// Which code to use in which context.
    fn map(&mut self, size: usize) -> Option<(Vec<u8>, usize)> {
        let trees = self.small() + 1;
        if trees == 1 {
            return Some((vec![0; size], 1));
        }
        let runs = if self.get(1) == 1 { self.get(4) + 1 } else { 0 };
        let c = self.code(trees + runs)?;
        let mut m = vec![];
        while m.len() < size {
            let s = self.read(&c)?;
            if s == 0 || s > runs {
                m.push(s.saturating_sub(runs) as u8);
            } else {
                let n = (1 << s) + self.get(s);
                m.extend(std::iter::repeat_n(0, n.min(size)));
            }
        }
        m.truncate(size);
        if self.get(1) == 1 {
            let mut front: Vec<u8> = (0..=255).collect();
            for x in m.iter_mut() {
                let v = front.remove(*x as usize);
                front.insert(0, v);
                *x = v;
            }
        }
        Some((m, trees))
    }
}

/// Literals, commands or distances: each has block types that take turns.
struct Turns {
    types: usize,
    now: usize,
    was: usize,
    left: usize,
    codes: Option<(Code, Code)>,
}

fn block_len(b: &mut Bits, c: &Code) -> Option<usize> {
    let s = b.read(c)?;
    let extra = [2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 7, 8, 9, 10, 11, 12, 13, 24];
    let base = 1 + extra.iter().take(s).map(|e| 1usize << e).sum::<usize>();
    Some(base + b.get(*extra.get(s)?))
}

impl Turns {
    fn new(b: &mut Bits) -> Option<Turns> {
        let types = b.small() + 1;
        let mut t = Turns { types, now: 0, was: 1, left: 1 << 28, codes: None };
        if types > 1 {
            let c = (b.code(types + 2)?, b.code(26)?);
            t.left = block_len(b, &c.1)?;
            t.codes = Some(c);
        }
        Some(t)
    }

    fn tick(&mut self, b: &mut Bits) -> Option<()> {
        if self.left == 0 {
            let (kinds, lens) = self.codes.as_ref()?;
            let next = match b.read(kinds)? {
                0 => self.was,
                1 => (self.now + 1) % self.types,
                k => k - 2,
            };
            self.left = block_len(b, lens)?;
            (self.was, self.now) = (self.now, next);
        }
        self.left -= 1;
        Some(())
    }
}

/// What a literal depends on: the two bytes before it, seen in one of four ways.
fn context(mode: usize, a: u8, b: u8) -> usize {
    let signed = |x: u8| match x {
        0 => 0,
        1..=15 => 1,
        16..=63 => 2,
        64..=127 => 3,
        128..=191 => 4,
        192..=239 => 5,
        240..=254 => 6,
        255 => 7,
    };
    match mode {
        0 => a as usize & 63,
        1 => a as usize >> 2,
        2 => {
            const LOW: &[u8; 96] = b"\x08\x0c\x10\x0c\x0c\x14\x0c\x10\x18\x1c\x0c\x0c\x20\x0c\x24\x0c\x2c\x2c\x2c\x2c\x2c\x2c\x2c\x2c\x2c\x2c\x20\x20\x18\x28\x1c\x0c\x0c\x30\x34\x34\x34\x30\x34\x34\x34\x30\x34\x34\x34\x34\x34\x30\x34\x34\x34\x34\x34\x30\x34\x34\x34\x34\x34\x18\x0c\x1c\x0c\x0c\x0c\x38\x3c\x3c\x3c\x38\x3c\x3c\x3c\x38\x3c\x3c\x3c\x3c\x3c\x38\x3c\x3c\x3c\x3c\x3c\x38\x3c\x3c\x3c\x3c\x3c\x18\x0c\x1c\x0c\x00";
            let x = match a {
                9 | 10 | 13 => 4,
                0..=31 => 0,
                32..=127 => LOW[a as usize - 32] as usize,
                128..=191 => a as usize & 1,
                _ => 2 + (a as usize & 1),
            };
            let y = match b {
                b'a'..=b'z' => 3,
                b'0'..=b'9' | b'A'..=b'Z' | 224..=255 => 2,
                33..=126 => 1,
                _ => 0,
            };
            x | y
        }
        _ => signed(a) << 3 | signed(b),
    }
}

/// A word from brotli's list, which counts them by length, changed in one of 121 ways. The whole list would take
/// 43 KB, more than any other thing in here, and fonts need few of its words: `words` has those, in groups (length,
/// first number, how many, words), behind a byte for each word of five letters or more: of which kind its last two
/// letters are. That is enough to read on behind a word we lack, and `gaps` says where it is. See src/fonts/words.py.
fn word(len: usize, id: usize, words: &[u8], out: &mut Vec<u8>, gaps: &mut Vec<(usize, usize)>) -> Option<()> {
    let bits = *WORDS.get(len.checked_sub(4)?)?;
    let which = id & ((1 << bits) - 1);
    let (kinds, mut rest) = words.split_at_checked(WORDS[1..].iter().map(|b| 1 << b).sum())?;
    let mut known = true;
    let mut w = loop {
        let [l, a, b, c, d, own @ ..] = rest else {
            let kind = kinds[WORDS[1..len - 4].iter().map(|b| 1 << b).sum::<usize>() + which];
            let mut w = vec![b'a'; len];
            (w[len - 2], w[len - 1]) = (b"\0\x01 a\x80\xc2\xf0\xff"[kind as usize >> 3], b"\0\x01 a\x80\xc2\xf0\xff"[kind as usize & 7]);
            known = false;
            break w;
        };
        let (l, first, n) = (*l as usize, (*a as usize) << 8 | *b as usize, (*c as usize) << 8 | *d as usize);
        let (own, next) = own.split_at_checked(n * l)?;
        if l == len && (first..first + n).contains(&which) {
            break own.chunks(l).nth(which - first)?.to_vec();
        }
        rest = next;
    };
    let change = CHANGES.chunks(3).nth(id >> bits)?;
    let affix = |k: u8| AFFIXES.split(|c| *c == b'|').nth(k as usize).unwrap_or(b"");
    let how = change[1] as usize;
    match how {
        1..=9 => w.truncate(len.saturating_sub(how)),
        12.. => drop(w.drain(..(how - 11).min(len))),
        10 | 11 => {
            let mut k = 0;
            while k < w.len() {
                let (step, at, flip) = match w[k] {
                    b'a'..=b'z' => (1, 0, 32),
                    0..0xc0 => (1, 0, 0),
                    0xc0..0xe0 => (2, 1, 32),
                    _ => (3, 2, 5),
                };
                if let Some(c) = w.get_mut(k + at) {
                    *c ^= flip;
                }
                k += if how == 10 { len } else { step };
            }
        }
        _ => {}
    }
    out.extend(affix(change[0]));
    if !known {
        gaps.push((out.len(), out.len() + w.len()));
    }
    out.extend(w.iter().chain(affix(change[2])));
    Some(())
}

/// What is packed in `src`, and where in it letters are missing (from a word we lack, or copied from there).
pub fn unpack(src: &[u8], most: usize, words: &[u8]) -> Option<(Vec<u8>, Vec<(usize, usize)>)> {
    let (mut b, mut out, mut gaps) = (Bits { b: src, at: 0 }, vec![], vec![]);
    let done = read(&mut b, most, words, &mut out, &mut gaps);
    // (behind a gap it may take a wrong turn, and then it ends somewhere else: what comes before the gap is right)
    if let Some(&(first, _)) = gaps.first().filter(|_| done.is_none() || b.at.div_ceil(8) != src.len()) {
        out.truncate(first);
        return Some((out, vec![]));
    }
    done.map(|_| (out, gaps))
}

fn read(b: &mut Bits, most: usize, words: &[u8], out: &mut Vec<u8>, gaps: &mut Vec<(usize, usize)>) -> Option<()> {
    let window = if b.get(1) == 0 {
        16
    } else {
        match (b.get(3), 0) {
            (0, _) => match b.get(3) {
                0 => 17,
                n => 8 + n,
            },
            (n, _) => 17 + n,
        }
    };
    let window = (1usize << window) - 16;
    let mut ring = [16usize, 15, 11, 4]; // the last distances, the oldest first
    let mut left = 1 << 20; // how many words it may still take from the list
    loop {
        if b.at / 8 > b.b.len() {
            return None;
        }
        let last = b.get(1) == 1;
        if last && b.get(1) == 1 {
            return Some(());
        }
        let nibbles = b.get(2) + 4;
        if nibbles == 7 {
            b.get(1);
            let n = b.get(2);
            let skip = if n == 0 { 0 } else { b.get(8 * n) + 1 };
            b.at = (b.at.div_ceil(8) + skip) * 8;
            continue;
        }
        let end = out.len() + b.get(4 * nibbles) + 1;
        if end > most {
            return None;
        }
        if !last && b.get(1) == 1 {
            let from = b.at.div_ceil(8);
            let n = end - out.len();
            out.extend_from_slice(b.b.get(from..from + n)?);
            b.at = (from + n) * 8;
            continue;
        }
        let (mut lit, mut com, mut dis) = (Turns::new(b)?, Turns::new(b)?, Turns::new(b)?);
        let post = b.get(2);
        let direct = b.get(4) << post;
        let modes: Vec<usize> = (0..lit.types).map(|_| b.get(2)).collect();
        let (lit_map, n) = b.map(64 * lit.types)?;
        let (dis_map, m) = b.map(4 * dis.types)?;
        let lits: Vec<Code> = (0..n).map(|_| b.code(256)).collect::<Option<_>>()?;
        let coms: Vec<Code> = (0..com.types).map(|_| b.code(704)).collect::<Option<_>>()?;
        let diss: Vec<Code> = (0..m).map(|_| b.code(16 + direct + (48 << post))).collect::<Option<_>>()?;
        while out.len() < end {
            com.tick(b)?;
            let c = b.read(coms.get(com.now)?)?;
            let (i, k) = [(0, 0), (0, 8), (0, 0), (0, 8), (8, 0), (8, 8), (0, 16), (16, 0), (8, 16), (16, 8), (16, 16)][(c >> 6).min(10)];
            let (i, k) = (i + (c >> 3 & 7), k + (c & 7));
            let ins = [0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 12, 14, 24];
            let cop = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 24];
            let base = |t: &[usize; 24], k: usize| t[..k].iter().map(|e| 1usize << e).sum::<usize>();
            let put = base(&ins, i) + b.get(ins[i]);
            let copy = 2 + base(&cop, k) + b.get(cop[k]);
            for _ in 0..put {
                lit.tick(b)?;
                let n = out.len();
                let (p, q) = (if n > 0 { out[n - 1] } else { 0 }, if n > 1 { out[n - 2] } else { 0 });
                let t = *lit_map.get(64 * lit.now + context(*modes.get(lit.now)?, p, q))?;
                out.push(b.read(lits.get(t as usize)?)? as u8);
                if out.len() > end {
                    return None;
                }
            }
            if out.len() >= end {
                break;
            }
            let mut d = 0;
            if c >= 128 {
                dis.tick(b)?;
                let t = *dis_map.get(4 * dis.now + (copy - 2).min(3))?;
                d = b.read(diss.get(t as usize)?)?;
            }
            let dist = match d {
                0 => ring[3],
                1..=3 => ring[3 - d],
                4..=15 => {
                    let near = [0, 1, 1, 2, 2, 3, 3][(d - 4) % 6 + 1];
                    let r = ring[if d < 10 { 3 } else { 2 }];
                    if d % 2 == 0 { r.checked_sub(near)? } else { r + near }
                }
                _ if d < 16 + direct => d - 15,
                _ => {
                    let x = d - direct - 16;
                    let bits = 1 + (x >> (post + 1));
                    let high = ((2 + (x >> post & 1)) << bits) - 4;
                    ((high + b.get(bits)) << post) + (x & ((1 << post) - 1)) + direct + 1
                }
            };
            if dist == 0 {
                return None;
            }
            let reach = window.min(out.len());
            if dist > reach {
                let n = out.len();
                word(copy, dist - reach - 1, words, out, gaps)?;
                left -= 1;
                if left == 0 || out.len() == n {
                    return None; // (a broken file could go on for ever here)
                }
                continue;
            }
            if d != 0 {
                ring.rotate_left(1);
                ring[3] = dist;
            }
            let (from, copy) = (out.len() - dist, copy.min(end - out.len()));
            let mut k = gaps.partition_point(|g| g.1 <= from);
            while let Some(&(a, z)) = gaps.get(k).filter(|g| g.0 < from + copy) {
                gaps.push((a.max(from) + dist, z.min(from + copy) + dist));
                k += 1;
                if k > 1 << 20 {
                    return None;
                }
            }
            for _ in 0..copy {
                out.push(out[out.len() - dist]);
            }
        }
        if last {
            return Some(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_we_lack_leaves_a_gap_of_its_size() {
        let text: &[u8] = b"The international government of the United States, including political organizations and professional services. The world is time and life. International government again: including professional";
        // (packed by Google's own brotli, which takes most of these words from its list)
        #[rustfmt::skip]
        let packed = [
            0x1b, 0xc1, 0x00, 0xe0, 0xa5, 0x41, 0x5c, 0x74, 0x92, 0x40, 0x4b, 0x0e, 0xd8, 0x6b, 0x4b, 0xb9, 0x8b, 0x5e, 0xe0, 0xc1,
            0x39, 0xd6, 0x82, 0x65, 0x1c, 0x9f, 0xc4, 0xe0, 0xfe, 0xb6, 0x6a, 0x06, 0x6c, 0x7d, 0x46, 0xa9, 0xe5, 0x1f, 0x83, 0x44,
            0xd2, 0xb3, 0x36, 0xd6, 0x63, 0xe3, 0x55, 0x39, 0x14, 0xfd, 0x25, 0xc3, 0x7d, 0xd1, 0x8d, 0x06, 0x5b, 0x00,
        ];
        let (out, gaps) = unpack(&packed, 1 << 16, crate::goods::font(5)).unwrap();
        assert_eq!(out.len(), text.len());
        let lost = |i: usize| gaps.iter().any(|g| (g.0..g.1).contains(&i));
        for (i, (got, want)) in out.iter().zip(text).enumerate() {
            assert!(got == want || lost(i), "letter {i} is wrong: {}", String::from_utf8_lossy(&out));
        }
        assert!(!gaps.is_empty() && String::from_utf8_lossy(&out).contains(" is time and life. "), "{gaps:?}");
        // what is cut off or broken is no reason to fall over
        for n in 0..packed.len() {
            unpack(&packed[..n], 1 << 16, crate::goods::font(5));
            let mut odd = packed;
            odd[n] ^= 0x55;
            unpack(&odd, 1 << 16, crate::goods::font(5));
        }
    }
}
