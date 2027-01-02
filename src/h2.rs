// HTTP/2 (RFC 9113): many requests at the same time on one connection. Only what a client needs, and that in
// its plainest form: requests are sent without compression, the server is given more room than it can fill, so
// that it never waits for word from here, and nothing is ever pushed. Whatever doesn't fit (a long upload, a
// server that wants HTTP/1.1 after all) is told to the caller, who then asks the old way.
use crate::net::{Reply, bad, gunzip, late, tls};
use nakedeye::goods;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

// what a connection begins with: the greeting, settings (2: no pushes, 4: 16 MB at once for each answer) and 1 GB for all together
const HELLO: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\
\0\0\x0c\x04\0\0\0\0\0\0\x02\0\0\0\0\0\x04\x01\0\0\0\
\0\0\x04\x08\0\0\0\0\0\x3f\xff\0\0";
const MOST: usize = 16384; // bytes in one frame
const IDLE: Duration = Duration::from_secs(20);

pub struct Multi {
    talk: Mutex<Talk>,
    /// it goes to this machine or this network
    pub local: bool,
}

/// One connection and all that is under way on it.
struct Talk {
    wire: Box<tls::Stream>,
    buf: Vec<u8>, // readable, but not taken apart yet
    block: Vec<u8>,
    last: bool, // the answer whose head is in `block` has no body
    words: Words,
    asks: Vec<Ask>,
    next: u32,
    room: usize,   // how many requests the server takes at once,
    window: usize, // and how many bytes of them, over all
    each: usize,   // and of each
    used: usize,   // of the room it was given here
    seen: Instant,
    closed: bool, // for new requests
}

struct Ask {
    id: u32,
    who: Thread,
    status: u16,
    head: Vec<(String, String)>,
    body: Vec<u8>,
    cap: usize,
    end: End,
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    Open,
    Done,
    /// not taken on by the server
    Refused,
    Broken,
}

fn frame(out: &mut Vec<u8>, kind: u8, flags: u8, id: u32, body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    out.extend_from_slice(&[kind, flags]);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(body);
}

/// A field of a request's head, spelled out.
pub fn field(out: &mut Vec<u8>, name: &str, value: &str) {
    out.push(0);
    for s in [name, value] {
        let mut n = s.len();
        if n < 127 {
            out.push(n as u8);
        } else {
            out.push(127);
            n -= 127;
            while n >= 128 {
                out.push(n as u8 | 128);
                n >>= 7;
            }
            out.push(n as u8);
        }
        out.extend_from_slice(s.as_bytes());
    }
}

impl Multi {
    /// Takes over a connection on which the server chose HTTP/2. A thread of its own listens from then on.
    pub fn start(mut wire: Box<tls::Stream>, local: bool) -> io::Result<Arc<Multi>> {
        wire.write_all(HELLO)?;
        wire.flush()?;
        let s = tls::socket(&mut wire);
        s.2 = Some(vec![]);
        let mut ear = s.0.try_clone()?;
        ear.set_read_timeout(Some(IDLE + IDLE))?;
        let talk = Talk {
            wire, buf: vec![], block: vec![], last: false, words: Words { new: vec![], size: 0, max: 4096 }, asks: vec![], next: 1,
            room: 100, window: 65535, each: 65535, used: 0, seen: Instant::now(), closed: false,
        };
        let m = Arc::new(Multi { talk: Mutex::new(talk), local });
        let me = m.clone();
        thread::spawn(move || {
            let mut b = vec![0; 1 << 16];
            let mut n = 1;
            while me.talk.lock().unwrap().listen(n > 0) {
                n = ear.read(&mut b).unwrap_or(0);
                if let Some(heard) = &mut tls::socket(&mut me.talk.lock().unwrap().wire).2 {
                    heard.extend_from_slice(&b[..n]);
                }
            }
        });
        Ok(m)
    }

    /// Whether another request may go out on it. One that was idle for long may be gone without a word.
    pub fn alive(&self) -> bool {
        let mut t = self.talk.lock().unwrap();
        if t.asks.is_empty() && t.seen.elapsed() > IDLE && !t.closed {
            t.closed = true;
            let _ = tls::socket(&mut t.wire).0.shutdown(std::net::Shutdown::Both);
        }
        !t.closed
    }

    /// Sends one request and waits for its answer. None: the server did not take it on, so that it can be
    /// asked again on another connection, which for a long one should not be HTTP/2.
    pub fn ask(&self, head: &[u8], body: &[u8], end: Instant, cap: usize) -> io::Result<Option<Reply>> {
        let mut t = self.talk.lock().unwrap();
        while t.asks.len() >= t.room && !t.closed {
            drop(t);
            if Instant::now() >= end {
                return Err(late());
            }
            thread::sleep(Duration::from_millis(5));
            t = self.talk.lock().unwrap();
        }
        if t.closed || head.len() > MOST || body.len() > t.window.min(t.each) {
            return Ok(None);
        }
        let id = t.next;
        t.next += 2;
        t.closed = t.next > 1 << 30;
        t.window -= body.len();
        t.asks.push(Ask { id, who: thread::current(), status: 0, head: vec![], body: vec![], cap, end: End::Open });
        let mut m = vec![];
        frame(&mut m, 1, 4 | body.is_empty() as u8, id, head);
        let mut left = body.chunks(MOST).peekable();
        while let Some(part) = left.next() {
            frame(&mut m, 0, left.peek().is_none() as u8, id, part);
        }
        t.send(&m);
        loop {
            let over = Instant::now() >= end;
            let at = t.asks.iter().position(|a| a.id == id).filter(|&at| over || t.asks[at].end != End::Open);
            if let Some(at) = at {
                let a = t.asks.swap_remove(at);
                return match a.end {
                    End::Done if a.status > 0 => {
                        let mut r = Reply { status: a.status, head: a.head, body: a.body, local: self.local };
                        if r.get("content-encoding").contains("gzip") {
                            r.body = gunzip(&r.body, cap).unwrap_or(r.body);
                        }
                        Ok(Some(r))
                    }
                    End::Open => {
                        t.give_up(id);
                        Err(late())
                    }
                    End::Broken if a.status > 0 => Err(bad("the connection closed early")),
                    _ => Ok(None),
                };
            }
            drop(t);
            thread::park_timeout(end.saturating_duration_since(Instant::now()));
            t = self.talk.lock().unwrap();
        }
    }
}

impl Talk {
    fn send(&mut self, m: &[u8]) {
        self.seen = Instant::now();
        tls::socket(&mut self.wire).1 = self.seen + Duration::from_secs(10);
        if self.wire.write_all(m).and_then(|_| self.wire.flush()).is_err() {
            self.over(|_| true, End::Broken);
            self.closed = true;
        }
    }

    /// Tells the server to stop answering a request.
    fn give_up(&mut self, id: u32) {
        let mut m = vec![];
        frame(&mut m, 3, 0, id, &[0, 0, 0, 8]);
        self.send(&m);
    }

    /// Ends the requests that are meant, and wakes those who wait for them.
    fn over(&mut self, meant: impl Fn(u32) -> bool, how: End) {
        for a in self.asks.iter_mut().filter(|a| a.end == End::Open && meant(a.id)) {
            a.end = how;
            a.who.unpark();
        }
    }

    /// Takes in all that has arrived. False: this was the last of it.
    fn listen(&mut self, more: bool) -> bool {
        let fine = loop {
            let have = self.buf.len();
            self.buf.resize(have + MOST, 0);
            let got = self.wire.read(&mut self.buf[have..]);
            self.buf.truncate(have + *got.as_ref().unwrap_or(&0));
            match got {
                Ok(1..) if self.frames().is_some() => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break more,
                _ => break false,
            }
        };
        // (the encryption may have something to say, too)
        if !fine || self.wire.flush().is_err() {
            self.over(|_| true, End::Broken);
            self.closed = true;
        }
        !(self.closed && self.asks.iter().all(|a| a.end != End::Open))
    }

    /// Takes the frames that are complete apart. None: this is not how the protocol goes.
    fn frames(&mut self) -> Option<()> {
        self.seen = Instant::now();
        let mut at = 0;
        while let Some(h) = self.buf.get(at..at + 9) {
            let n = u32::from_be_bytes([0, h[0], h[1], h[2]]) as usize;
            let (kind, flags, id) = (h[3], h[4], u32::from_be_bytes([h[5] & 127, h[6], h[7], h[8]]));
            if n > MOST {
                return None;
            }
            let Some(f) = self.buf.get(at + 9..at + 9 + n) else { break };
            let f = f.to_vec();
            at += 9 + n;
            self.one(kind, flags, id, &f)?;
        }
        self.buf.drain(..at);
        Some(())
    }

    fn one(&mut self, kind: u8, flags: u8, id: u32, mut b: &[u8]) -> Option<()> {
        let word = |b: &[u8], at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
        if kind == 0 {
            // padding counts, too
            self.used += b.len();
            if self.used > 1 << 28 {
                let mut m = vec![];
                frame(&mut m, 8, 0, 0, &(self.used as u32).to_be_bytes());
                self.used = 0;
                self.send(&m);
            }
        }
        if kind < 2 && flags & 8 != 0 {
            let pad = *b.first()? as usize;
            b = b.get(1..b.len().checked_sub(pad)?)?;
        }
        match kind {
            // a piece of a body
            0 => {
                let mut full = false;
                if let Some(a) = self.asks.iter_mut().find(|a| a.id == id && a.end == End::Open) {
                    let some = b.len().min(a.cap - a.body.len());
                    a.body.extend_from_slice(&b[..some]);
                    full = some < b.len();
                }
                if full || flags & 1 != 0 {
                    self.over(|i| i == id, End::Done);
                }
                if full {
                    self.give_up(id);
                }
            }
            // a head, in one piece or several
            1 | 9 => {
                if kind == 1 {
                    self.block.clear();
                    self.last = flags & 1 != 0;
                    b = b.get(if flags & 32 != 0 { 5 } else { 0 }..)?;
                }
                self.block.extend_from_slice(b);
                if self.block.len() > 1 << 18 {
                    return None;
                }
                if flags & 4 != 0 {
                    let head = self.words.read(&self.block)?;
                    let status = head.iter().find(|(k, _)| k == ":status").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
                    // (what comes before the answer itself has a number below 200, what comes after the body has none)
                    if let Some(a) = self.asks.iter_mut().find(|a| a.id == id && a.status == 0 && status >= 200) {
                        a.status = status;
                        a.head = head;
                    }
                    if self.last {
                        self.over(|i| i == id, End::Done);
                    }
                }
            }
            3 => {
                // 7: refused, 13: please use HTTP/1.1
                let why = word(b, 0)?;
                self.over(|i| i == id, if matches!(why, 7 | 13) { End::Refused } else { End::Broken });
                self.closed |= why == 13;
            }
            4 if flags & 1 == 0 => {
                for s in b.chunks_exact(6) {
                    let v = word(s, 2)? as usize;
                    match s[1] {
                        3 => self.room = v,
                        4 => self.each = v,
                        _ => {}
                    }
                }
                self.send(&[0, 0, 0, 4, 1, 0, 0, 0, 0]);
            }
            5 => return None,
            6 if flags & 1 == 0 => {
                let mut m = vec![];
                frame(&mut m, 6, 1, 0, b);
                self.send(&m);
            }
            // the server wants to close: what came after the last request it names was not taken on
            7 => {
                let last = word(b, 0)?;
                self.closed = true;
                self.over(|i| i > last, End::Refused);
            }
            8 if id == 0 => self.window += word(b, 0)? as usize,
            _ => {}
        }
        Some(())
    }
}

/// What a server calls fields of its answers by number (HPACK, RFC 7541): those everybody knows,
/// then the ones it has sent on this connection, the newest last.
struct Words {
    new: Vec<(String, String)>,
    size: usize,
    max: usize,
}

impl Words {
    fn word(&self, i: usize) -> Option<(String, String)> {
        if i > 61 {
            return self.new.iter().nth_back(i - 62).cloned();
        }
        let w = goods::text(goods::HPACK).split('^').nth(i.checked_sub(1)?)?;
        let (k, v) = w.split_once(' ').unwrap_or((w, ""));
        Some((k.into(), v.into()))
    }

    fn fit(&mut self) {
        while self.size > self.max {
            let (k, v) = self.new.remove(0);
            self.size -= k.len() + v.len() + 32;
        }
    }

    fn read(&mut self, mut b: &[u8]) -> Option<Vec<(String, String)>> {
        let mut out = vec![];
        while let Some(&c) = b.first() {
            if c & 0xe0 == 32 {
                self.max = number(&mut b, 5)?.min(4096);
                self.fit();
                continue;
            }
            let i = number(&mut b, if c > 127 { 7 } else if c > 63 { 6 } else { 4 })?;
            let mut w = if i > 0 { self.word(i)? } else { (string(&mut b)?, String::new()) };
            if c < 128 {
                w.1 = string(&mut b)?;
                if c > 63 {
                    self.size += w.0.len() + w.1.len() + 32;
                    self.new.push(w.clone());
                    self.fit();
                }
            }
            out.push(w);
            if out.len() > 500 {
                return None;
            }
        }
        Some(out)
    }
}

/// A number whose first `bits` share a byte with something else.
fn number(b: &mut &[u8], bits: u32) -> Option<usize> {
    let mut byte = || b.split_off_first().copied().map(usize::from);
    let most = (1 << bits) - 1;
    let mut n = byte()? & most;
    if n == most {
        for shift in [0, 7, 14, 21] {
            let c = byte()?;
            n += (c & 127) << shift;
            if c < 128 {
                return Some(n);
            }
        }
        return None;
    }
    Some(n)
}

fn string(b: &mut &[u8]) -> Option<String> {
    let packed = b.first()? & 128 != 0;
    let n = number(b, 7)?;
    let s = b.split_off(..n)?;
    Some(String::from_utf8_lossy(&if packed { unpacked(s)? } else { s.to_vec() }).into_owned())
}

/// The characters have between 5 and 30 bits. Those with as many bits are numbered one after the other.
fn unpacked(s: &[u8]) -> Option<Vec<u8>> {
    static KEY: OnceLock<Vec<Vec<u16>>> = OnceLock::new();
    let key = KEY.get_or_init(|| (b'<'..=b'Z').map(|len| goods::text(goods::HUFFMAN).bytes().zip(0..).filter(|(l, _)| *l == len).map(|(_, c)| c).collect()).collect());
    let (mut out, mut code, mut first, mut len) = (vec![], 0, 0, 0);
    for i in 0..s.len() * 8 {
        code = code << 1 | (s[i / 8] >> (7 - i % 8) & 1) as usize;
        first <<= 1;
        len += 1;
        let same = key.get(len)?;
        if let Some(&c) = same.get(code - first) {
            out.push(u8::try_from(c).ok()?);
            (code, first, len) = (0, 0, 0);
        } else {
            first += same.len();
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let d: Vec<u8> = s.bytes().filter(|c| c.is_ascii_hexdigit()).map(|c| (c as char).to_digit(16).unwrap() as u8).collect();
        d.chunks(2).map(|p| p[0] * 16 + p[1]).collect()
    }

    /// The examples of RFC 7541 (C.5 and C.6: three answers on one connection with room for 256 bytes).
    #[test]
    fn heads_are_read_like_in_the_standard() {
        let plain = ["4803333032580770726976617465611d4d6f6e2c203231204f637420323031332032303a31333a323120474d546e1768747470733a2f2f7777772e6578616d706c652e636f6d",
            "4803333037c1c0bf", "88c1611d4d6f6e2c203231204f637420323031332032303a31333a323220474d54c05a04677a69707738666f6f3d4153444a4b48514b425a584f5157454f50495541585157454f49553b206d61782d6167653d333630303b2076657273696f6e3d31"];
        let packed = ["488264025885aec3771a4b6196d07abe941054d444a8200595040b8166e082a62d1bff6e919d29ad171863c78f0b97c8e9ae82ae43d3",
            "4883640effc1c0bf", "88c16196d07abe941054d444a8200595040b8166e084a62d1bffc05a839bd9ab77ad94e7821dd7f2e6c7b335dfdfcd5b3960d5af27087f3672c1ab270fb5291f9587316065c003ed4ee5b1063d5007"];
        for three in [plain, packed] {
            let mut w = Words { new: vec![], size: 0, max: 256 };
            let all: Vec<_> = three.iter().map(|h| w.read(&hex(h)).unwrap()).collect();
            let line = |k: usize| all[k].iter().map(|(a, b)| format!("{a}={b}")).collect::<Vec<_>>().join("|");
            assert_eq!(line(0), ":status=302|cache-control=private|date=Mon, 21 Oct 2013 20:13:21 GMT|location=https://www.example.com");
            assert_eq!(line(1), ":status=307|cache-control=private|date=Mon, 21 Oct 2013 20:13:21 GMT|location=https://www.example.com");
            assert_eq!(line(2), ":status=200|cache-control=private|date=Mon, 21 Oct 2013 20:13:22 GMT|location=https://www.example.com|content-encoding=gzip|set-cookie=foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1");
            assert_eq!((w.new.len(), w.size), (3, 215));
        }
    }

    #[test]
    fn broken_heads_are_refused() {
        let good = hex("488264025885aec3771a4b6196d07abe941054d444a8200595040b8166e082a62d1bff6e919d29ad171863c78f0b97c8e9ae82ae43d3");
        let mut x = 7u32;
        for _ in 0..20_000 {
            let mut b = good.clone();
            for _ in 0..3 {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let n = b.len();
                b[(x >> 8) as usize % n] = (x >> 16) as u8;
            }
            b.truncate((x >> 20) as usize % (b.len() + 1));
            let mut w = Words { new: vec![], size: 0, max: 100 };
            let _ = w.read(&b);
            assert!(w.size <= 4096);
        }
        let mut m = vec![];
        field(&mut m, "x-long", &"y".repeat(5000));
        assert_eq!(Words { new: vec![], size: 0, max: 0 }.read(&m).unwrap(), [("x-long".to_string(), "y".repeat(5000))]);
    }
}
