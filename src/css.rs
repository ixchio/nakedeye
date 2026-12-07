// Tiny CSS engine: just enough of the cascade to know what a human can see.
use std::collections::HashMap;

pub const VIEW_W: f32 = 1280.0;
pub const VIEW_H: f32 = 800.0;

#[derive(Clone, Debug)]
pub struct Decl {
    pub prop: String,
    pub value: String,
    pub important: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Comb {
    Desc,
    Child,
    Next,
    Sib,
}

#[derive(Clone, Debug, Default)]
pub struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, String, String)>, // name, op, value
    pub link: bool,
    pub first: bool,
    pub last: bool,
}

#[derive(Clone, Debug)]
pub struct Selector {
    // rightmost first: (compound, combinator to the next one on the left)
    pub parts: Vec<(Compound, Option<Comb>)>,
    pub spec: u32,
}

pub struct Rule {
    pub sel: Selector,
    pub decls: std::rc::Rc<Vec<Decl>>,
    pub order: u32,
}

#[derive(Default)]
pub struct Sheet {
    pub rules: Vec<Rule>,
    pub by_id: HashMap<String, Vec<usize>>,
    pub by_class: HashMap<String, Vec<usize>>,
    pub by_tag: HashMap<String, Vec<usize>>,
    pub any: Vec<usize>,
    order: u32,
}

fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    let mut last = 0;
    while i + 1 < b.len() {
        if b[i] == b'/' && b[i + 1] == b'*' {
            out.push_str(&s[last..i]);
            match s[i + 2..].find("*/") {
                Some(e) => {
                    i = i + 2 + e + 2;
                    last = i;
                }
                None => return out,
            }
        } else {
            i += 1;
        }
    }
    out.push_str(&s[last..]);
    out
}

// find matching close brace for block starting after '{' at pos
fn block_end(s: &[u8], mut i: usize) -> usize {
    let mut depth = 1;
    let mut quote = 0u8;
    while i < s.len() {
        let c = s[i];
        if quote != 0 {
            if c == b'\\' {
                i += 1;
            } else if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'{' {
            depth += 1;
        } else if c == b'}' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    s.len()
}

fn len_px(v: &str) -> Option<f32> {
    let v = v.trim();
    let num: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+').collect();
    let n: f32 = num.parse().ok()?;
    let unit = v[num.len()..].trim();
    Some(match unit {
        "" | "px" => n,
        "em" | "rem" => n * 16.0,
        "pt" => n * 4.0 / 3.0,
        "vw" => n * VIEW_W / 100.0,
        "vh" => n * VIEW_H / 100.0,
        _ => return None,
    })
}

fn media_applies(q: &str) -> bool {
    let q = q.to_ascii_lowercase();
    q.split(',').any(|one| {
        let one = one.trim();
        if one.starts_with("not ") || one.contains("print") || one.contains("speech") {
            return false;
        }
        for feat in one.split('(').skip(1) {
            let f = feat.split(')').next().unwrap_or("");
            let (k, v) = match f.split_once(':') {
                Some((k, v)) => (k.trim(), v.trim()),
                None => continue,
            };
            let ok = match k {
                "min-width" => len_px(v).map_or(true, |x| x <= VIEW_W),
                "max-width" => len_px(v).map_or(true, |x| x >= VIEW_W),
                "min-height" => len_px(v).map_or(true, |x| x <= VIEW_H),
                "max-height" => len_px(v).map_or(true, |x| x >= VIEW_H),
                "prefers-color-scheme" => v != "dark",
                "orientation" => v == "landscape",
                "hover" | "any-hover" => v == "hover",
                "pointer" | "any-pointer" => v == "fine",
                _ => true,
            };
            if !ok {
                return false;
            }
        }
        true
    })
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            if let Some(n) = it.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || c as u32 > 127
}

// read identifier honoring backslash escapes; returns (ident, new index)
fn read_ident(ch: &[char], mut i: usize) -> (String, usize) {
    let mut s = String::new();
    while i < ch.len() {
        if ch[i] == '\\' && i + 1 < ch.len() {
            s.push(ch[i + 1]);
            i += 2;
        } else if is_ident(ch[i]) {
            s.push(ch[i]);
            i += 1;
        } else {
            break;
        }
    }
    (s, i)
}

fn parse_selector(src: &str) -> Option<Selector> {
    let ch: Vec<char> = src.trim().chars().collect();
    let mut parts: Vec<(Compound, Option<Comb>)> = vec![];
    let mut cur = Compound::default();
    let mut has = false;
    let mut pending: Option<Comb> = None;
    let (mut a, mut b, mut c) = (0u32, 0u32, 0u32);
    let mut i = 0;
    let push = |parts: &mut Vec<(Compound, Option<Comb>)>, cur: &mut Compound, comb: Option<Comb>| {
        parts.push((std::mem::take(cur), comb));
    };
    while i < ch.len() {
        let x = ch[i];
        if x.is_whitespace() || x == '>' || x == '+' || x == '~' {
            let mut comb = Comb::Desc;
            while i < ch.len() && (ch[i].is_whitespace() || ch[i] == '>' || ch[i] == '+' || ch[i] == '~') {
                match ch[i] {
                    '>' => comb = Comb::Child,
                    '+' => comb = Comb::Next,
                    '~' => comb = Comb::Sib,
                    _ => {}
                }
                i += 1;
            }
            if has {
                // the combinator links this compound to the one before
                push(&mut parts, &mut cur, pending.take());
                pending = Some(comb);
                has = false;
            } else if !parts.is_empty() || comb != Comb::Desc {
                if parts.is_empty() {
                    return None;
                }
                pending = Some(comb);
            }
            continue;
        }
        has = true;
        match x {
            '*' => i += 1,
            '#' => {
                let (id, j) = read_ident(&ch, i + 1);
                cur.id = Some(id);
                a += 1;
                i = j;
            }
            '.' => {
                let (cl, j) = read_ident(&ch, i + 1);
                if cl.is_empty() {
                    return None;
                }
                cur.classes.push(cl);
                b += 1;
                i = j;
            }
            '[' => {
                let end = ch[i..].iter().position(|&q| q == ']')? + i;
                let inner: String = ch[i + 1..end].iter().collect();
                let inner = inner.trim();
                let ops = ["~=", "|=", "^=", "$=", "*=", "="];
                let mut done = false;
                for op in ops {
                    if let Some(p) = inner.find(op) {
                        let name = inner[..p].trim().to_ascii_lowercase();
                        let mut val = inner[p + op.len()..].trim();
                        if val.ends_with(" i") || val.ends_with(" s") {
                            val = val[..val.len() - 2].trim();
                        }
                        let val = val.trim_matches(|q| q == '"' || q == '\'');
                        cur.attrs.push((name, op.to_string(), unescape(val)));
                        done = true;
                        break;
                    }
                }
                if !done {
                    cur.attrs.push((inner.to_ascii_lowercase(), String::new(), String::new()));
                }
                b += 1;
                i = end + 1;
            }
            ':' => {
                let pe = i + 1 < ch.len() && ch[i + 1] == ':';
                if pe {
                    return None; // pseudo-elements: not real content we track
                }
                let (name, j) = read_ident(&ch, i + 1);
                if j < ch.len() && ch[j] == '(' {
                    return None; // :not(), :nth-child() ... unsupported -> never matches
                }
                match name.to_ascii_lowercase().as_str() {
                    "root" => {
                        cur.tag = Some("html".into());
                        b += 1;
                    }
                    "link" | "any-link" => {
                        cur.link = true;
                        b += 1;
                    }
                    "first-child" => {
                        cur.first = true;
                        b += 1;
                    }
                    "last-child" => {
                        cur.last = true;
                        b += 1;
                    }
                    _ => return None, // :hover, :focus, :checked ... not the resting state
                }
                i = j;
            }
            _ if is_ident(x) || x == '\\' => {
                let (t, j) = read_ident(&ch, i);
                cur.tag = Some(t.to_ascii_lowercase());
                c += 1;
                i = j;
            }
            _ => return None,
        }
    }
    if !has {
        return None;
    }
    parts.push((cur, pending));
    // parts are left-to-right with comb pointing to the left neighbour; reverse to rightmost first
    parts.reverse();
    Some(Selector { parts, spec: a * 1_000_000 + b * 1000 + c })
}

pub fn parse_decls(s: &str) -> Vec<Decl> {
    let mut out = vec![];
    for d in split_top(s, ';') {
        if let Some((p, v)) = d.split_once(':') {
            let prop = p.trim().to_ascii_lowercase();
            let mut v = v.trim().to_string();
            let mut important = false;
            let low = v.to_ascii_lowercase();
            if let Some(ix) = low.find("!important") {
                important = true;
                v.truncate(ix);
            }
            if !prop.is_empty() {
                out.push(Decl { prop, value: v.trim().to_ascii_lowercase(), important });
            }
        }
    }
    out
}

fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut last = 0;
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                _ if c == sep && depth == 0 => {
                    out.push(&s[last..i]);
                    last = i + c.len_utf8();
                }
                _ => {}
            },
        }
    }
    out.push(&s[last..]);
    out
}

const INTEREST: &[&str] = &[
    "display", "visibility", "opacity", "font-size", "font", "color", "background", "background-color",
    "background-image", "position", "left", "top", "right", "bottom", "text-indent", "clip", "clip-path",
    "width", "height", "max-height", "max-width", "overflow", "transform", "content-visibility", "margin-left",
    "margin-top", "-webkit-text-fill-color", "filter", "z-index", "line-height", "background-clip", "-webkit-background-clip",
];

impl Sheet {
    pub fn add_css(&mut self, css: &str) {
        let css = strip_comments(css);
        self.add_block(&css, 0);
    }

    fn add_block(&mut self, css: &str, depth: u32) {
        if depth > 8 {
            return;
        }
        let b = css.as_bytes();
        let mut i = 0;
        while i < b.len() {
            // find next '{' or ';' (for @import etc.)
            let start = i;
            let mut j = i;
            let mut quote = 0u8;
            while j < b.len() {
                let c = b[j];
                if quote != 0 {
                    if c == quote {
                        quote = 0
                    }
                } else if c == b'"' || c == b'\'' {
                    quote = c
                } else if c == b'{' || c == b';' || c == b'}' {
                    break;
                }
                j += 1;
            }
            if j >= b.len() {
                break;
            }
            let prelude = css[start..j].trim();
            if b[j] == b';' || b[j] == b'}' {
                i = j + 1;
                continue;
            }
            let end = block_end(b, j + 1);
            let body = &css[j + 1..end.min(css.len())];
            i = end + 1;
            if let Some(at) = prelude.strip_prefix('@') {
                let low = at.to_ascii_lowercase();
                if let Some(q) = low.strip_prefix("media") {
                    if media_applies(q) {
                        self.add_block(body, depth + 1);
                    }
                } else if low.starts_with("supports") || low.starts_with("layer") || low.starts_with("container") || low.starts_with("scope") {
                    self.add_block(body, depth + 1);
                }
                continue;
            }
            let decls: Vec<Decl> = parse_decls(body).into_iter().filter(|d| INTEREST.contains(&d.prop.as_str())).collect();
            if decls.is_empty() {
                continue;
            }
            let decls = std::rc::Rc::new(decls);
            for s in split_top(prelude, ',') {
                if let Some(sel) = parse_selector(s) {
                    let idx = self.rules.len();
                    let key = &sel.parts[0].0;
                    if let Some(id) = &key.id {
                        self.by_id.entry(id.clone()).or_default().push(idx);
                    } else if let Some(cl) = key.classes.first() {
                        self.by_class.entry(cl.clone()).or_default().push(idx);
                    } else if let Some(t) = &key.tag {
                        self.by_tag.entry(t.clone()).or_default().push(idx);
                    } else {
                        self.any.push(idx);
                    }
                    self.order += 1;
                    self.rules.push(Rule { sel, decls: decls.clone(), order: self.order });
                }
            }
        }
    }
}

// ---------- values ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

fn named(n: &str) -> Option<(u8, u8, u8)> {
    Some(match n {
        "white" | "snow" | "ivory" | "ghostwhite" | "whitesmoke" | "floralwhite" | "mintcream" | "azure" | "aliceblue" | "seashell" => (255, 255, 255),
        "black" => (0, 0, 0),
        "red" => (255, 0, 0),
        "green" => (0, 128, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "gray" | "grey" => (128, 128, 128),
        "silver" => (192, 192, 192),
        "lightgray" | "lightgrey" => (211, 211, 211),
        "gainsboro" => (220, 220, 220),
        "darkgray" | "darkgrey" => (169, 169, 169),
        "navy" => (0, 0, 128),
        "orange" => (255, 165, 0),
        "purple" => (128, 0, 128),
        "beige" => (245, 245, 220),
        "linen" => (250, 240, 230),
        _ => return None,
    })
}

fn hsl(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    ((r + m) * 255.0, (g + m) * 255.0, (b + m) * 255.0)
}

pub fn parse_color(v: &str) -> Option<Color> {
    let v = v.trim();
    if v == "transparent" {
        return Some(Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 });
    }
    if let Some(h) = v.strip_prefix('#') {
        let h: String = h.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        let d = |s: &str| u8::from_str_radix(s, 16).ok().map(|x| x as f32);
        let ex = |c: char| {
            let s: String = [c, c].iter().collect();
            d(&s)
        };
        let cs: Vec<char> = h.chars().collect();
        return match cs.len() {
            3 | 4 => Some(Color {
                r: ex(cs[0])?,
                g: ex(cs[1])?,
                b: ex(cs[2])?,
                a: if cs.len() == 4 { ex(cs[3])? / 255.0 } else { 1.0 },
            }),
            6 | 8 => Some(Color {
                r: d(&h[0..2])?,
                g: d(&h[2..4])?,
                b: d(&h[4..6])?,
                a: if cs.len() == 8 { d(&h[6..8])? / 255.0 } else { 1.0 },
            }),
            _ => None,
        };
    }
    let low = v;
    for f in ["rgba(", "rgb(", "hsla(", "hsl("] {
        if let Some(rest) = low.strip_prefix(f) {
            let inner = rest.split(')').next()?;
            let parts: Vec<&str> = inner.split(|c| c == ',' || c == ' ' || c == '/').filter(|s| !s.is_empty()).collect();
            let num = |s: &str, scale: f32| -> Option<f32> {
                if let Some(p) = s.strip_suffix('%') {
                    p.trim().parse::<f32>().ok().map(|x| x / 100.0 * scale)
                } else {
                    s.trim().trim_end_matches("deg").parse::<f32>().ok()
                }
            };
            if parts.len() < 3 {
                return None;
            }
            let a = if parts.len() >= 4 {
                let s = parts[3];
                if let Some(p) = s.strip_suffix('%') { p.parse::<f32>().ok()? / 100.0 } else { s.parse::<f32>().ok()? }
            } else {
                1.0
            };
            let (r, g, b) = if f.starts_with("hsl") {
                hsl(num(parts[0], 360.0)?, num(parts[1], 1.0)?, num(parts[2], 1.0)?)
            } else {
                (num(parts[0], 255.0)?, num(parts[1], 255.0)?, num(parts[2], 255.0)?)
            };
            return Some(Color { r, g, b, a });
        }
    }
    named(v).map(|(r, g, b)| Color { r: r as f32, g: g as f32, b: b as f32, a: 1.0 })
}

fn lum(c: &Color) -> f32 {
    let f = |x: f32| {
        let x = x / 255.0;
        if x <= 0.03928 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
}

pub fn contrast(fg: &Color, bg: &Color) -> f32 {
    // blend fg over bg by alpha
    let a = fg.a;
    let mix = Color { r: fg.r * a + bg.r * (1.0 - a), g: fg.g * a + bg.g * (1.0 - a), b: fg.b * a + bg.b * (1.0 - a), a: 1.0 };
    let (l1, l2) = (lum(&mix), lum(bg));
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

pub fn px(v: &str, parent_px: f32) -> Option<f32> {
    let v = v.trim();
    match v {
        "xx-small" => return Some(9.0),
        "x-small" => return Some(10.0),
        "small" => return Some(13.0),
        "medium" => return Some(16.0),
        "large" => return Some(18.0),
        "x-large" => return Some(24.0),
        "xx-large" => return Some(32.0),
        "smaller" => return Some(parent_px * 0.83),
        "larger" => return Some(parent_px * 1.2),
        _ => {}
    }
    if let Some(p) = v.strip_suffix('%') {
        return p.trim().parse::<f32>().ok().map(|x| x / 100.0 * parent_px);
    }
    if let Some(p) = v.strip_suffix("em") {
        if !p.ends_with('r') {
            return p.trim().parse::<f32>().ok().map(|x| x * parent_px);
        }
    }
    if v.starts_with("calc(") || v.starts_with("clamp(") || v.starts_with("min(") || v.starts_with("max(") || v.starts_with("var(") {
        return None;
    }
    len_px(v)
}
