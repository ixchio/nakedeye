// Unpacks brotli's word list, which fonts need (see brotli.rs). Every bit is guessed from the letters
// before it in the word, by seven guessers that are trusted as far as they have been right, and only
// what is left to say is stored: 43 KB, where deflate takes 58.

const GUESSERS: usize = 7;
const SLOTS: usize = 1 << 18;

struct Model {
    seen: Vec<u32>, // per guesser and context: how often a 1 came next (22 bits), from how many (10 bits)
    trust: Vec<i32>,
    stretch: Vec<i32>,
    input: [i32; GUESSERS * 2 + 1],
    at: [usize; GUESSERS],
    hash: [u64; GUESSERS],
    set: usize,
    guess: i32,
}

/// From evidence (-2047 to 2047) to a chance out of 4096,
#[cfg_attr(fast, optimize(speed))]
fn squash(d: i32) -> i32 {
    const T: [i32; 33] = [1, 2, 3, 6, 10, 16, 27, 45, 73, 120, 194, 310, 488, 747, 1101, 1546, 2047, 2549, 2994, 3348, 3607, 3785, 3901, 3975, 4024, 4050, 4068, 4079, 4085, 4089, 4092, 4093, 4094];
    let d = d.clamp(-2047, 2047);
    let (i, w) = (((d >> 7) + 16) as usize, d & 127);
    (T[i] * (128 - w) + T[i + 1] * w + 64) >> 7
}

impl Model {
    fn new() -> Model {
        // and back
        let mut stretch = vec![2047; 4096];
        let mut from = 0;
        for d in -2047..2048 {
            let to = squash(d) as usize + 1;
            stretch[from.min(to)..to].fill(d);
            from = from.max(to);
        }
        Model {
            seen: vec![1 << 31; GUESSERS * SLOTS],
            trust: vec![65536 * 5 / 4 / GUESSERS as i32; (GUESSERS * 2 + 1) * 256 * 25],
            stretch,
            input: [0; GUESSERS * 2 + 1],
            at: [0; GUESSERS],
            hash: [0; GUESSERS],
            set: 0,
            guess: 0,
        }
    }

    /// Before each letter: the letters of this word so far, and how long the word is.
    fn word(&mut self, so_far: &[u8], len: usize) {
        let mut last = 0u64;
        let at = so_far.len() as u64;
        for (k, h) in self.hash.iter_mut().enumerate() {
            let c = match k {
                0 => at << 8 | len as u64,
                6 => (so_far.last().map_or(0, |c| *c as u64) | at << 8 | (len as u64) << 16) << 1,
                _ => {
                    // the last one letter, the last two and so on
                    last |= so_far.len().checked_sub(k).map_or(0, |i| (so_far[i] as u64) << (8 * (k - 1)));
                    last
                }
            };
            *h = (c ^ (k as u64) << 56).wrapping_mul(0x9e3779b97f4a7c15).rotate_left(29).wrapping_mul(0xc2b2ae3d27d4eb4f);
        }
    }

    /// How likely (of 4096) the next bit is a 1, when `bits` of this letter are known.
    #[cfg_attr(fast, optimize(speed))]
    fn next(&mut self, bits: usize, at: usize) -> i32 {
        self.set = (at * 256 + bits) * (GUESSERS * 2 + 1);
        let mut sum = 0i64;
        for k in 0..GUESSERS {
            let h = self.hash[k].wrapping_add(bits as u64 * 0x9e3779b1).wrapping_mul(0xff51afd7ed558ccd) >> 46;
            self.at[k] = k * SLOTS + h as usize;
            let e = self.seen[self.at[k]];
            let (p, n) = ((e >> 20) as i32, (e & 1023) as i32);
            self.input[k * 2] = if n == 0 { 0 } else { self.stretch[p as usize] };
            self.input[k * 2 + 1] = if n == 0 { 0 } else { (p - 2048) * (n.min(15) + 1) / 32 };
        }
        self.input[GUESSERS * 2] = 256;
        for (i, x) in self.input.iter().enumerate() {
            sum += *x as i64 * self.trust[self.set + i] as i64;
        }
        self.guess = squash((sum >> 16).clamp(-2047, 2047) as i32).clamp(1, 4095);
        self.guess
    }

    #[cfg_attr(fast, optimize(speed))]
    fn learn(&mut self, bit: bool) {
        let off = ((bit as i32) * 4096 - self.guess) * 14;
        for (i, x) in self.input.iter().enumerate() {
            self.trust[self.set + i] += (x * off + 0x2000) >> 14;
        }
        for &k in &self.at {
            let e = self.seen[k];
            let (p, n) = ((e >> 10) as i64, e & 1023);
            let p = p + ((if bit { (1 << 22) - 1 } else { 0 }) - p) * 2 / (2 * n as i64 + 3);
            self.seen[k] = (p as u32) << 10 | (n + 1).min(255);
        }
    }
}

/// How many words there are of each length from 4 on, as a power of two.
pub const WORDS: [u8; 21] = [10, 10, 11, 11, 10, 10, 10, 10, 10, 9, 9, 8, 7, 7, 8, 7, 7, 6, 6, 5, 5];

/// The word list; `code` turns each guess into the bit that came.
fn run(mut code: impl FnMut(i32) -> bool) -> Vec<u8> {
    let mut m = Model::new();
    let mut out: Vec<u8> = vec![];
    for (len, n) in WORDS.iter().enumerate() {
        for _ in 0..1 << n {
            let from = out.len();
            for at in 0..len + 4 {
                m.word(&out[from..], len + 4);
                let mut bits = 1;
                while bits < 256 {
                    let bit = code(m.next(bits, at));
                    m.learn(bit);
                    bits = bits * 2 + bit as usize;
                }
                out.push(bits as u8);
            }
        }
    }
    out
}

pub fn words(src: &[u8]) -> Vec<u8> {
    let (mut low, mut high, mut x, mut at) = (0u32, u32::MAX, 0u32, 0);
    let mut byte = |x: &mut u32| {
        *x = *x << 8 | src.get(at).copied().unwrap_or(0) as u32;
        at += 1;
    };
    (0..4).for_each(|_| byte(&mut x));
    run(|p| {
        let mid = low + ((high - low) as u64 * p as u64 >> 12) as u32;
        let bit = x <= mid;
        if bit { high = mid } else { low = mid + 1 }
        while (low ^ high) >> 24 == 0 {
            (low, high) = (low << 8, high << 8 | 255);
            byte(&mut x);
        }
        bit
    })
}

#[cfg(test)]
mod tests {
    /// `WORDS=dictionary.bin cargo test --lib pack_words` writes src/words.bin from RFC 7932's word list.
    #[test]
    fn pack_words() {
        let Some(from) = std::env::var_os("WORDS") else { return };
        let list = std::fs::read(from).unwrap();
        let mut bits = list.iter().flat_map(|b| (0..8).rev().map(move |k| b >> k & 1 == 1));
        let (mut low, mut high, mut out) = (0u32, u32::MAX, vec![]);
        super::run(|p| {
            let bit = bits.next().unwrap();
            let mid = low + ((high - low) as u64 * p as u64 >> 12) as u32;
            if bit { high = mid } else { low = mid + 1 }
            while (low ^ high) >> 24 == 0 {
                out.push((high >> 24) as u8);
                (low, high) = (low << 8, high << 8 | 255);
            }
            bit
        });
        out.extend(high.to_be_bytes());
        assert!(super::words(&out) == list);
        std::fs::write("src/words.bin", out).unwrap();
    }

    #[test]
    fn words_come_out_right() {
        let w = super::words(include_bytes!("words.bin"));
        let sum = w.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| c >> 1 ^ (c & 1) * 0xedb88320));
        assert_eq!((w.len(), !sum), (122_784, 0x5136cb04));
    }
}
