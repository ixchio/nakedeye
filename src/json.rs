// Just enough JSON: reading it into a tree, and writing text so that it can stand in it.
use std::fmt::{Display, Formatter, Result, Write};

pub enum Json {
    Null,
    Bool(bool),
    Num(String), // as it was written
    Str(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

static NULL: Json = Json::Null;

impl Json {
    pub fn read(s: &str) -> Option<Json> {
        let mut r = Reader { s: s.as_bytes(), i: 0, deep: 0 };
        let v = r.value()?;
        r.space();
        (r.i == s.len()).then_some(v)
    }

    /// What stands under a name (the last one counts), or null.
    pub fn get(&self, k: &str) -> &Json {
        self.map().iter().rfind(|m| m.0 == k).map_or(&NULL, |m| &m.1)
    }

    pub fn at(&self, i: usize) -> &Json {
        self.list().get(i).unwrap_or(&NULL)
    }

    pub fn str(&self) -> Option<&str> {
        if let Json::Str(s) = self { Some(s) } else { None }
    }

    pub fn list(&self) -> &[Json] {
        if let Json::List(l) = self { l } else { &[] }
    }

    pub fn map(&self) -> &[(String, Json)] {
        if let Json::Map(m) = self { m } else { &[] }
    }

    pub fn yes(&self) -> bool {
        matches!(self, Json::Bool(true)) || self.str() == Some("true")
    }

    /// A whole number, also where it came as text.
    pub fn whole(&self) -> Option<usize> {
        if let Json::Num(s) | Json::Str(s) = self { s.trim().parse().ok() } else { None }
    }
}

struct Reader<'a> {
    s: &'a [u8],
    i: usize,
    deep: u32,
}

impl Reader<'_> {
    fn space(&mut self) {
        while matches!(self.s.get(self.i), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.i += 1;
        }
    }

    fn is(&mut self, c: u8) -> bool {
        self.space();
        let yes = self.s.get(self.i) == Some(&c);
        self.i += yes as usize;
        yes
    }

    fn value(&mut self) -> Option<Json> {
        self.space();
        let from = self.i;
        let (list, map) = (self.is(b'['), self.is(b'{'));
        if list || map {
            self.deep += 1;
            let (mut l, mut m) = (vec![], vec![]);
            let end = if list { b']' } else { b'}' };
            if self.deep > 100 {
                return None;
            }
            while !self.is(end) {
                if !(l.is_empty() && m.is_empty()) && !self.is(b',') {
                    return None;
                }
                if map {
                    self.space();
                    let k = self.text()?;
                    if !self.is(b':') {
                        return None;
                    }
                    m.push((k, self.value()?));
                } else {
                    l.push(self.value()?);
                }
            }
            self.deep -= 1;
            return Some(if list { Json::List(l) } else { Json::Map(m) });
        }
        if self.s.get(from) == Some(&b'"') {
            return self.text().map(Json::Str);
        }
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'+' | b'.')) {
            self.i += 1;
        }
        Some(match &self.s[from..self.i] {
            b"null" => Json::Null,
            b"true" => Json::Bool(true),
            b"false" => Json::Bool(false),
            n if n.first().is_some_and(|c| c.is_ascii_digit() || *c == b'-') => Json::Num(String::from_utf8_lossy(n).into_owned()),
            _ => return None,
        })
    }

    fn text(&mut self) -> Option<String> {
        if self.s.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = vec![];
        loop {
            let c = *self.s.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let c = *self.s.get(self.i)?;
                    self.i += 1;
                    let c = match c {
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'b' => '\x08',
                        b'f' => '\x0c',
                        b'u' => {
                            let mut u = self.hex()?;
                            // (two halves make one letter; half a one is a mark that something is missing)
                            if (0xd800..0xdc00).contains(&u) && self.s[self.i..].starts_with(b"\\u") {
                                let was = self.i;
                                self.i += 2;
                                match self.hex()? {
                                    v @ 0xdc00..0xe000 => u = 0x10000 + ((u - 0xd800) << 10) + (v - 0xdc00),
                                    _ => self.i = was,
                                }
                            }
                            char::from_u32(u).unwrap_or('\u{fffd}')
                        }
                        c => c as char,
                    };
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                c => out.push(c),
            }
        }
    }

    fn hex(&mut self) -> Option<u32> {
        let h = std::str::from_utf8(self.s.get(self.i..self.i + 4)?).ok()?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }
}

/// Text as it stands in JSON, with its quotes.
pub struct Quoted<'a>(pub &'a str);

impl Display for Quoted<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        f.write_char('"')?;
        let mut from = 0;
        for (i, c) in self.0.bytes().enumerate().filter(|(_, c)| *c < 32 || matches!(c, b'"' | b'\\')) {
            f.write_str(&self.0[from..i])?;
            from = i + 1;
            match c {
                b'\n' => f.write_str("\\n")?,
                b'"' | b'\\' => {
                    f.write_char('\\')?;
                    f.write_char(c as char)?;
                }
                _ => write!(f, "\\u{c:04x}")?,
            }
        }
        f.write_str(&self.0[from..])?;
        f.write_char('"')
    }
}

/// (only what an answer repeats: names and numbers)
impl Display for Json {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Json::Str(s) => Quoted(s).fmt(f),
            Json::Num(n) => f.write_str(n),
            Json::Bool(b) => f.write_str(if *b { "true" } else { "false" }),
            _ => f.write_str("null"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes() {
        let v = Json::read(r#" {"a":[1,-2.5e3,"x\n\"\u00e9\ud83d\ude00\ud83d"],"b":{"c":null,"d":true},"a2":[],"e":{}} "#).unwrap();
        assert_eq!(v.get("a").at(0).whole(), Some(1));
        assert_eq!(v.get("a").at(1).to_string(), "-2.5e3");
        assert_eq!(v.get("a").at(2).str(), Some("x\n\"é😀\u{fffd}"));
        assert!(v.get("b").get("d").yes() && matches!(v.get("b").get("c"), Json::Null) && matches!(v.get("no").get("way"), Json::Null));
        assert_eq!(Quoted("a\"b\\c\n\t\u{1}é").to_string(), r#""a\"b\\c\n\u0009\u0001é""#);
        for bad in ["", "{", "[1 2]", "[1,", "{\"a\"}", "{\"a\":}", "\"abc", "\"\\u12\"", "tru", "[1]]", "{1:2}"] {
            assert!(Json::read(bad).is_none(), "{bad}");
        }
        assert!(Json::read(&"[".repeat(100_000)).is_none());
        let any = "\u{1}\u{7f} \" \\ / é 😀 \r\n\t";
        assert_eq!(Json::read(&Quoted(any).to_string()).unwrap().str(), Some(any));
    }
}
