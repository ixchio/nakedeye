// CSS: reading style sheets and working out values. What applies to which element is in style.rs.
use crate::weburl::Url;
use std::{collections::HashMap, rc::Rc, sync::OnceLock};

/// How wide the window is, in pixels: a page that goes on paper gets a narrower one.
pub static WIDE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1280);
pub fn view_w() -> f32 {
    WIDE.load(std::sync::atomic::Ordering::Relaxed) as f32
}
pub const VIEW_H: f32 = 800.0;

/// What reading a page looks at,
const READ: &str = "display visibility opacity font-size font color background background-color background-image position left top right bottom text-indent clip clip-path width height max-height max-width overflow transform content-visibility margin-left margin-top -webkit-text-fill-color filter z-index line-height background-clip -webkit-background-clip animation animation-name animation-fill-mode";
/// and what a picture of it needs on top.
const DRAW: &str = "animation-iteration-count margin margin-right margin-bottom margin-inline margin-inline-start margin-inline-end margin-block margin-block-start margin-block-end padding padding-left padding-top padding-right padding-bottom padding-inline padding-inline-start padding-inline-end padding-block padding-block-start padding-block-end inset inset-inline inset-inline-start inset-inline-end inset-block inset-block-start inset-block-end border border-top border-right border-bottom border-left border-inline border-inline-start border-inline-end border-block border-block-start border-block-end border-width border-style border-color border-top-width border-right-width border-bottom-width border-left-width border-top-style border-right-style border-bottom-style border-left-style border-top-color border-right-color border-bottom-color border-left-color border-inline-width border-block-width border-inline-start-width border-inline-end-width border-block-start-width border-block-end-width border-inline-color border-block-color border-inline-start-color border-inline-end-color border-block-start-color border-block-end-color border-inline-style border-block-style border-radius border-top-left-radius border-top-right-radius border-bottom-right-radius border-bottom-left-radius border-start-start-radius border-start-end-radius border-end-end-radius border-end-start-radius border-collapse border-spacing min-width min-height inline-size block-size max-inline-size max-block-size min-inline-size min-block-size box-sizing float clear flex flex-direction flex-wrap flex-flow flex-grow flex-shrink flex-basis justify-content justify-items justify-self align-items align-self align-content place-items place-content place-self order gap row-gap column-gap grid-gap grid-row-gap grid-column-gap grid grid-template grid-template-columns grid-template-rows grid-template-areas grid-auto-flow grid-auto-rows grid-auto-columns grid-area grid-row grid-column grid-row-start grid-row-end grid-column-start grid-column-end font-family font-weight font-style letter-spacing word-spacing text-align text-transform text-decoration text-decoration-line text-decoration-color text-decoration-style text-decoration-thickness text-underline-offset white-space white-space-collapse text-wrap text-wrap-mode word-break overflow-wrap word-wrap vertical-align list-style list-style-type list-style-position list-style-image overflow-x overflow-y object-fit object-position aspect-ratio box-shadow background-size background-position background-position-x background-position-y background-repeat background-origin content text-overflow -webkit-line-clamp line-clamp translate scale rotate transform-origin fill stroke stroke-width stroke-linecap stroke-linejoin stroke-dasharray vector-effect fill-rule clip-rule fill-opacity stroke-opacity stop-color stop-opacity text-anchor mask mask-image mask-size mask-position mask-repeat -webkit-mask -webkit-mask-image -webkit-mask-size -webkit-mask-position -webkit-mask-repeat columns column-count column-width all outline outline-color outline-style outline-width outline-offset table-layout text-shadow font-variation-settings font-stretch direction caption-side text-wrap-style appearance -webkit-appearance -moz-appearance font-variant-ligatures font-feature-settings tab-size -moz-tab-size counter-reset counter-set counter-increment";

#[derive(Clone, Debug)]
pub struct Decl {
    pub prop: &'static str, // "--" for a custom property, which `name` tells apart
    pub name: u64,
    pub value: Rc<str>,
    pub important: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Comb {
    Desc,
    Child,
    Next,
    Sib,
}

#[derive(Clone, Debug)]
pub enum Test {
    Never, // :hover, :focus and the like: not how a page looks at rest
    Root,
    Link,
    Empty,
    Checked,
    Disabled,
    Required,
    Blank, // :placeholder-shown
    Nth { a: i32, b: i32, last: bool, typed: bool },
    Is(Vec<Selector>),
    Not(Vec<Selector>),
    Has(Vec<Selector>),
}

#[derive(Clone, Debug, Default)]
pub struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, u8, String, bool)>, // name, the character before `=`, value, any case
    pub tests: Vec<Test>,
}

#[derive(Clone, Debug)]
pub struct Selector {
    // rightmost first: (compound, combinator to the next one on the left)
    pub parts: Vec<(Compound, Option<Comb>)>,
    pub spec: u32,
    pub pseudo: Pseudo,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Pseudo {
    #[default]
    None,
    Before,
    After,
    Marker,
    Placeholder,
}

pub struct Rule {
    pub sel: Selector,
    pub decls: Rc<Vec<Decl>>,
    pub order: u32,
    pub layer: u16,
}

/// What a page says about one of its custom properties.
pub struct Property {
    pub initial: Option<Rc<str>>,
    /// it isn't handed down to what is inside
    pub alone: bool,
}

/// A font a page brings along.
#[derive(Clone, Debug)]
pub struct Face {
    pub family: String,
    pub weight: (f32, f32),
    pub italic: bool,
    pub urls: Vec<String>,
    pub range: Vec<(u32, u32)>,
}

#[derive(Default)]
pub struct Sheet {
    pub rules: Vec<Rule>,
    pub by_id: HashMap<String, Vec<usize>>,
    pub by_class: HashMap<String, Vec<usize>>,
    pub by_tag: HashMap<String, Vec<usize>>,
    pub any: Vec<usize>,
    /// how each animation ends, and the values custom properties start with
    pub ends: HashMap<String, Rc<Vec<Decl>>>,
    pub initial: HashMap<u64, Property>,
    pub faces: Vec<Face>,
    imports: Vec<String>,
    /// for a picture: every property, and addresses made absolute
    pub full: bool,
    /// the page's own address, and that of the sheet being read
    pub page: Option<Url>,
    base: Option<Url>,
    layers: Vec<String>,
    order: u32,
}

pub fn known(p: &str) -> Option<(&'static str, bool)> {
    static ALL: OnceLock<HashMap<&'static str, bool>> = OnceLock::new();
    let all = ALL.get_or_init(|| READ.split(' ').map(|p| (p, true)).chain(DRAW.split(' ').map(|p| (p, false))).collect());
    all.get_key_value(p).map(|(k, v)| (*k, *v))
}

pub fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find("/*") {
        out.push_str(&rest[..a]);
        match rest[a + 2..].find("*/") {
            Some(e) => rest = &rest[a + e + 4..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// The next byte in `b` from `i` on that `hit` takes, past quotes, brackets and escapes.
fn seek(b: &[u8], mut i: usize, hit: impl Fn(u8) -> bool) -> usize {
    let (mut depth, mut quote) = (0, 0u8);
    while i < b.len() {
        let c = b[i];
        if c == b'\\' {
            i += 1;
        } else if quote != 0 {
            if c == quote || c == b'\n' {
                quote = 0;
            }
        } else if depth == 0 && hit(c) {
            return i;
        } else {
            match c {
                b'"' | b'\'' => quote = c,
                b'(' | b'[' => depth += 1,
                b')' | b']' if depth > 0 => depth -= 1,
                _ => {}
            }
        }
        i += 1;
    }
    b.len()
}

/// Where the block that starts at `i` (after its brace) ends.
fn block_end(b: &[u8], mut i: usize) -> usize {
    let mut depth = 0;
    loop {
        i = seek(b, i, |c| c == b'{' || c == b'}');
        if i >= b.len() {
            return b.len();
        }
        if b[i] == b'{' {
            depth += 1;
        } else if depth == 0 {
            return i;
        } else {
            depth -= 1;
        }
        i += 1;
    }
}

pub fn split(s: &str, sep: u8) -> Vec<&str> {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    loop {
        let j = seek(b, i, |c| c == sep);
        out.push(s[i..j].trim());
        if j >= b.len() {
            return out;
        }
        i = j + 1;
    }
}

/// The parts of a value: split at spaces, with `/` and `,` as parts of their own.
pub fn words(s: &str) -> Vec<&str> {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let j = seek(b, i, |c| c.is_ascii_whitespace() || c == b'/' || c == b',');
        if j > i {
            out.push(&s[i..j]);
        }
        if j < b.len() && !b[j].is_ascii_whitespace() {
            out.push(&s[j..j + 1]);
        }
        i = j + 1;
    }
    out
}

// ---------- conditions ----------

/// `a and b`, `a or b`, `not a`, brackets; `leaf` judges what is inside the innermost ones.
fn cond(q: &str, leaf: &dyn Fn(&str) -> bool) -> bool {
    let q = q.trim();
    if let Some(r) = q.strip_prefix("not ").or(q.strip_prefix("not(").map(|_| &q[3..])) {
        return !cond(r, leaf);
    }
    for (word, all) in [(" or ", false), (" and ", true)] {
        let (mut depth, mut from, mut parts) = (0, 0, vec![]);
        for (i, c) in q.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                ' ' if depth == 0 && i >= from && q[i..].starts_with(word) => {
                    parts.push(&q[from..i]);
                    from = i + word.len();
                }
                _ => {}
            }
        }
        if !parts.is_empty() {
            parts.push(&q[from..]);
            return if all { parts.iter().all(|p| cond(p, leaf)) } else { parts.iter().any(|p| cond(p, leaf)) };
        }
    }
    match q.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        Some(r) if r.trim_start().starts_with(['(', 'n']) && (r.contains('(') || r.contains("not ")) => cond(r, leaf),
        Some(r) => leaf(r.trim()),
        None => leaf(q),
    }
}

fn quantity(v: &str) -> Option<f32> {
    if let Some((a, b)) = v.split_once('/') {
        return Some(quantity(a.trim())? / quantity(b.trim())?);
    }
    let v = v.trim();
    if let Some(d) = v.strip_suffix("dppx").or(v.strip_suffix('x').filter(|x| !x.ends_with('p'))) {
        return real(d);
    }
    if let Some(d) = v.strip_suffix("dpi") {
        return real(d).map(|d| d / 96.0);
    }
    px(v, 16.0)
}

fn feature(f: &str) -> bool {
    let size = |k: &str| match k.trim() {
        "width" | "device-width" | "inline-size" => Some(view_w()),
        "height" | "device-height" | "block-size" => Some(VIEW_H),
        "aspect-ratio" | "device-aspect-ratio" => Some(view_w() / VIEW_H),
        "resolution" | "device-pixel-ratio" | "-webkit-device-pixel-ratio" => Some(1.0),
        "color" => Some(8.0),
        _ => None,
    };
    if let Some((k, v)) = f.split_once(':') {
        let (k, v) = (k.trim(), v.trim());
        let bare = k.replacen("min-", "", 1).replacen("max-", "", 1);
        if let Some(have) = size(&bare) {
            let Some(want) = quantity(v) else { return true };
            return if k.contains("min-") { have >= want } else if k.contains("max-") { have <= want } else { (have - want).abs() < 0.01 };
        }
        return match k {
            "prefers-color-scheme" => v != "dark",
            // (a picture shows a page at rest, and reading it skips what waits for an animation)
            "prefers-reduced-motion" => v == "reduce",
            "prefers-contrast" | "forced-colors" | "inverted-colors" | "-ms-high-contrast" | "prefers-reduced-transparency" | "prefers-reduced-data" => v == "none" || v == "no-preference",
            "orientation" => v == "landscape",
            "hover" | "any-hover" => v == "hover",
            "pointer" | "any-pointer" => v == "fine",
            "scripting" => v == "enabled",
            "display-mode" => v == "browser",
            _ => true,
        };
    }
    if f.contains(['<', '>', '=']) {
        // 400px <= width < 700px
        let parts: Vec<&str> = f.split(['<', '>', '=']).filter(|p| !p.trim().is_empty()).collect();
        let ops: Vec<u8> = f.bytes().enumerate().filter(|(i, c)| matches!(c, b'<' | b'>') || (*c == b'=' && *i > 0 && !matches!(f.as_bytes()[i - 1], b'<' | b'>'))).map(|(_, c)| c).collect();
        let val = |p: &str| size(p).or_else(|| quantity(p));
        return parts.windows(2).zip(ops).all(|(p, op)| match (val(p[0]), val(p[1])) {
            (Some(a), Some(b)) => match op {
                b'<' => a <= b,
                b'>' => a >= b,
                _ => a == b,
            },
            _ => true,
        });
    }
    !matches!(f, "print" | "speech" | "tty" | "tv" | "handheld" | "projection" | "monochrome") && !f.contains("contrast") && !f.ends_with("-colors")
}

pub fn media_applies(q: &str) -> bool {
    let q = q.to_ascii_lowercase().replace(")and", ") and").replace(")or", ") or");
    q.trim().is_empty() || split(&q, b',').iter().any(|one| cond(one.strip_prefix("only ").unwrap_or(one), &feature))
}

// ---------- selectors ----------

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c > 127
}

/// A name, with its escapes undone.
fn ident(s: &str, i: &mut usize) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    while *i < b.len() {
        if b[*i] == b'\\' && *i + 1 < b.len() {
            let hex = b[*i + 1..].iter().take(6).take_while(|c| c.is_ascii_hexdigit()).count();
            if hex == 0 {
                out.push(b[*i + 1]);
                *i += 2;
            } else {
                let c = u32::from_str_radix(&s[*i + 1..*i + 1 + hex], 16).ok().and_then(char::from_u32).unwrap_or('\u{fffd}');
                out.extend(c.to_string().bytes());
                *i += 1 + hex;
                if b.get(*i).is_some_and(|c| c.is_ascii_whitespace()) {
                    *i += 1;
                }
            }
        } else if is_ident(b[*i]) {
            out.push(b[*i]);
            *i += 1;
        } else {
            break;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn unquote(s: &str) -> String {
    let t = s.trim();
    let t = t.strip_prefix(['"', '\'']).map(|x| x.strip_suffix(['"', '\'']).unwrap_or(x)).unwrap_or(t);
    if !t.contains('\\') {
        return t.to_string();
    }
    let (mut out, mut i) = (String::new(), 0);
    while i < t.len() {
        if t.as_bytes()[i] == b'\\' {
            // one escape at a time: what follows it is not part of a name here
            let end = (i + 2..=t.len()).find(|&e| t.is_char_boundary(e)).unwrap_or(t.len());
            let hex = t[i + 1..].bytes().take(6).take_while(|c| c.is_ascii_hexdigit()).count();
            if hex > 0 {
                let c = u32::from_str_radix(&t[i + 1..i + 1 + hex], 16).ok().and_then(char::from_u32).unwrap_or('\u{fffd}');
                out.push(c);
                i += 1 + hex;
                if t[i..].starts_with(' ') {
                    i += 1;
                }
            } else {
                out.push_str(t[i + 1..end].trim_start_matches('\n'));
                i = end;
            }
        } else {
            let c = t[i..].chars().next().unwrap_or(' ');
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

fn nth(s: &str) -> Option<(i32, i32)> {
    let s: String = s.split(" of ").next()?.chars().filter(|c| !c.is_whitespace()).collect();
    match s.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    match s.split_once('n') {
        Some((a, b)) => {
            let a = match a {
                "" | "+" => 1,
                "-" => -1,
                _ => a.parse().ok()?,
            };
            Some((a, if b.is_empty() { 0 } else { b.parse().ok()? }))
        }
        None => s.parse().ok().map(|b| (0, b)),
    }
}

/// Every selector of a list that can be read; the others never match.
pub fn selectors(s: &str) -> Vec<Selector> {
    split(s, b',').into_iter().filter_map(selector).collect()
}

fn selector(s: &str) -> Option<Selector> {
    let s = s.trim();
    let b = s.as_bytes();
    let mut parts: Vec<(Compound, Option<Comb>)> = vec![];
    let mut cur = Compound::default();
    let (mut has, mut pending, mut spec, mut pseudo, mut i) = (false, None, 0u32, Pseudo::None, 0);
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() || matches!(c, b'>' | b'+' | b'~') {
            let mut comb = Comb::Desc;
            while i < b.len() && (b[i].is_ascii_whitespace() || matches!(b[i], b'>' | b'+' | b'~')) {
                match b[i] {
                    b'>' => comb = Comb::Child,
                    b'+' => comb = Comb::Next,
                    b'~' => comb = Comb::Sib,
                    _ => {}
                }
                i += 1;
            }
            if has {
                parts.push((std::mem::take(&mut cur), pending.take()));
                has = false;
            }
            pending = Some(comb);
            continue;
        }
        if pseudo != Pseudo::None {
            return None; // ::before:hover and friends
        }
        has = true;
        i += 1;
        match c {
            b'*' => {}
            b'#' => {
                cur.id = Some(ident(s, &mut i));
                spec += 1_000_000;
            }
            b'.' => {
                let cl = ident(s, &mut i);
                if cl.is_empty() {
                    return None;
                }
                cur.classes.push(cl);
                spec += 1000;
            }
            b'[' => {
                let end = seek(b, i, |c| c == b']');
                let inner = s.get(i..end)?.trim();
                spec += 1000;
                i = end + 1;
                cur.attrs.push(match inner.find('=') {
                    Some(p) => {
                        let op = inner.as_bytes()[..p].last().copied().filter(|c| b"~|^$*".contains(c)).unwrap_or(b'=');
                        let name = inner[..p].trim_end_matches(op as char).trim().to_ascii_lowercase();
                        let mut v = inner[p + 1..].trim();
                        let fold = v.ends_with(" i");
                        if fold || v.ends_with(" s") {
                            v = v[..v.len() - 2].trim();
                        }
                        (name, op, unquote(v), fold)
                    }
                    None => (inner.to_ascii_lowercase(), 0, String::new(), false),
                });
            }
            b':' => {
                let twice = b.get(i) == Some(&b':');
                i += twice as usize;
                let name = ident(s, &mut i).to_ascii_lowercase();
                let arg = if b.get(i) == Some(&b'(') {
                    let end = seek(b, i + 1, |c| c == b')');
                    let a = s.get(i + 1..end)?;
                    i = end + 1;
                    Some(a)
                } else {
                    None
                };
                let mut add = 1000;
                let t = match (name.as_str(), arg) {
                    ("before" | "after" | "marker" | "placeholder" | "-webkit-input-placeholder" | "-moz-placeholder" | "-webkit-details-marker", None) => {
                        pseudo = match name.as_str() {
                            "before" => Pseudo::Before,
                            "after" => Pseudo::After,
                            "marker" | "-webkit-details-marker" => Pseudo::Marker,
                            _ => Pseudo::Placeholder,
                        };
                        spec += 1;
                        continue;
                    }
                    _ if twice => return None, // a part of an element that is not told apart here
                    ("is" | "where" | "not" | "has" | "matches" | "-webkit-any" | "-moz-any", Some(a)) => {
                        let list = selectors(a);
                        add = if name == "where" { 0 } else { list.iter().map(|s| s.spec).max().unwrap_or(0) };
                        match name.as_str() {
                            "not" => Test::Not(list),
                            "has" => Test::Has(list),
                            _ => Test::Is(list),
                        }
                    }
                    ("nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type", Some(a)) => {
                        let (a, b) = nth(&a.to_ascii_lowercase())?;
                        Test::Nth { a, b, last: name.contains("last"), typed: name.ends_with("type") }
                    }
                    ("first-child" | "last-child" | "first-of-type" | "last-of-type", _) => Test::Nth { a: 0, b: 1, last: name.starts_with("last"), typed: name.ends_with("type") },
                    ("only-child" | "only-of-type", _) => {
                        let typed = name.ends_with("type");
                        cur.tests.push(Test::Nth { a: 0, b: 1, last: false, typed });
                        Test::Nth { a: 0, b: 1, last: true, typed }
                    }
                    ("root" | "scope", _) => Test::Root,
                    ("link" | "any-link", _) => Test::Link,
                    ("empty", _) => Test::Empty,
                    ("checked", _) => Test::Checked,
                    ("disabled", _) => Test::Disabled,
                    ("enabled", _) => Test::Not(vec![Selector { parts: vec![(Compound { tests: vec![Test::Disabled], ..Default::default() }, None)], spec: 0, pseudo }]),
                    ("required", _) => Test::Required,
                    ("placeholder-shown", _) => Test::Blank,
                    ("defined", _) => Test::Is(selectors("*")),
                    _ => Test::Never,
                };
                spec += add;
                cur.tests.push(t);
            }
            _ if is_ident(c) || c == b'\\' => {
                i -= 1;
                let t = ident(s, &mut i).to_ascii_lowercase();
                if b.get(i) == Some(&b'|') {
                    return None;
                }
                cur.tag = Some(t);
                spec += 1;
            }
            _ => return None,
        }
    }
    if !has {
        return None;
    }
    parts.push((cur, pending));
    parts.reverse();
    Some(Selector { parts, spec, pseudo })
}

// ---------- sheets ----------

/// Makes the addresses in a value absolute.
fn absolute(v: &str, base: &Url) -> String {
    let (mut out, mut rest) = (String::new(), v);
    while let Some(a) = rest.find("url(") {
        let end = a + 4 + seek(&rest.as_bytes()[a + 4..], 0, |c| c == b')');
        let u = unquote(&rest[a + 4..end]);
        out.push_str(&rest[..a]);
        let full = if u.starts_with("data:") || u.starts_with('#') { Some(u.clone()) } else { base.join(&u).map(|u| u.to_string()) };
        out.push_str("url(\"");
        out.push_str(&full.unwrap_or(u).replace('"', "%22"));
        out.push_str("\")");
        rest = &rest[(end + 1).min(rest.len())..];
    }
    out + rest
}

fn decl(d: &str, full: bool, base: Option<&Url>) -> Option<Decl> {
    let (p, v) = d.split_once(':')?;
    let p = p.trim();
    let (prop, name) = if p.starts_with("--") {
        ("--", hash(p))
    } else {
        let (prop, read) = known(&p.to_ascii_lowercase())?;
        if !read && !full {
            return None;
        }
        (prop, 0)
    };
    let mut v = v.trim();
    let mut important = false;
    if let Some(x) = v.rfind('!') {
        if v[x + 1..].trim().eq_ignore_ascii_case("important") {
            important = true;
            v = v[..x].trim_end();
        }
    }
    let value = match base {
        Some(b) if v.contains("url(") => absolute(v, b).into(),
        _ if v.contains(['"', '\'']) || v.contains("url(") => v.into(),
        _ => lower(v).into(),
    };
    Some(Decl { prop, name, value, important })
}

/// In small letters, except for the names of custom properties, where the case counts.
fn lower(v: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(v.len()), v);
    while let Some(a) = rest.find("--") {
        let end = rest[a..].bytes().position(|c| !is_ident(c) && c != b'\\').map_or(rest.len(), |e| a + e);
        out.push_str(&rest[..a].to_ascii_lowercase());
        out.push_str(&rest[a..end]);
        rest = &rest[end..];
    }
    out + &rest.to_ascii_lowercase()
}

/// The declarations of a style="" attribute or a rule.
pub fn parse_decls(s: &str, full: bool, base: Option<&Url>) -> Vec<Decl> {
    split(s, b';').into_iter().filter_map(|d| decl(d, full, base)).collect()
}

impl Sheet {
    pub fn add_css(&mut self, css: &str) {
        self.block(&strip_comments(css), None, u16::MAX, 0);
    }

    /// The sheets this one starts by importing.
    pub fn imports(css: &str) -> Vec<String> {
        let mut s = Sheet::default();
        if css.contains("@import") {
            let css = strip_comments(css);
            // (they stand before everything else)
            s.add_css(&css[..css.find('{').unwrap_or(css.len())]);
        }
        s.imports
    }

    pub fn add_from(&mut self, css: &str, base: &Url) {
        self.base = Some(base.clone());
        self.add_css(css);
    }

    fn layer(&mut self, name: &str, within: u16) -> u16 {
        let name = match self.layers.get(within as usize) {
            Some(up) => format!("{up}.{name}"),
            None => name.to_string(),
        };
        if let Some(k) = self.layers.iter().position(|l| *l == name && !l.ends_with('?')) {
            return k as u16;
        }
        self.layers.push(name);
        self.layers.len() as u16 - 1
    }

    /// One level of rules. Inside a rule (`within`) it holds declarations and nested rules.
    fn block(&mut self, css: &str, within: Option<&str>, layer: u16, depth: u32) {
        if depth > 12 {
            return;
        }
        self.order += 1;
        let (b, mine, mut decls, mut i) = (css.as_bytes(), self.order, vec![], 0);
        while i < b.len() {
            let j = seek(b, i, |c| matches!(c, b'{' | b';' | b'}'));
            let head = css[i..j].trim();
            if j >= b.len() || b[j] != b'{' {
                i = j + 1;
                if let Some(at) = head.strip_prefix('@') {
                    self.statement(at, layer);
                } else if within.is_some() {
                    decls.extend(decl(head, self.full, self.base.as_ref()));
                }
                continue;
            }
            let end = block_end(b, j + 1);
            let body = &css[j + 1..end];
            i = end + 1;
            let Some(at) = head.strip_prefix('@') else {
                let sel = match within {
                    None => head.to_string(),
                    Some(up) => {
                        let up = if up.contains(',') { format!(":is({up})") } else { up.to_string() };
                        let one = |s: &str| if s.contains('&') { s.replace('&', &up) } else { format!("{up} {s}") };
                        split(head, b',').into_iter().map(one).collect::<Vec<_>>().join(",")
                    }
                };
                if body.contains('{') {
                    self.block(body, Some(&sel), layer, depth + 1);
                } else {
                    let d = parse_decls(body, self.full, self.base.as_ref());
                    self.order += 1;
                    self.rule(&sel, d, self.order, layer);
                }
                continue;
            };
            let low = at.to_ascii_lowercase();
            let cut = low.find(|c: char| !c.is_ascii_alphanumeric() && c != '-').unwrap_or(low.len());
            let (word, rest) = low.split_at(cut);
            let inside = match word {
                "media" => media_applies(rest),
                "supports" => cond(rest, &|_| true),
                "container" => cond(&rest[rest.find(['(', 'n']).unwrap_or(0)..], &|f| !f.starts_with("--") && feature(f)),
                "scope" | "-moz-document" | "document" => word == "scope",
                "layer" => {
                    let name = if rest.trim().is_empty() { "?" } else { at[cut..].trim() };
                    let l = self.layer(name, layer);
                    self.block(body, within, l, depth + 1);
                    false
                }
                "font-face" => {
                    self.face(body);
                    false
                }
                "property" => {
                    let say = |k: &str| split(body, b';').iter().find_map(|d| d.trim().strip_prefix(k)?.trim_start().strip_prefix(':').map(|v| v.trim()));
                    let p = Property { initial: say("initial-value").map(|v| v.into()), alone: say("inherits") == Some("false") };
                    self.initial.insert(hash(at[cut..].trim()), p);
                    false
                }
                _ if word.ends_with("keyframes") => {
                    let full = self.full;
                    let last = body.rmatch_indices('{').find(|(k, _)| {
                        let sel = body[..*k].rsplit('}').next().unwrap_or("").trim();
                        sel.ends_with("to") || sel.ends_with("100%")
                    });
                    let name = at[cut..].trim().to_ascii_lowercase();
                    let mut keep = |k: usize, name: String| {
                        let d = parse_decls(body[k + 1..].split('}').next().unwrap_or(""), self.full, self.base.as_ref());
                        self.ends.insert(name, Rc::new(d));
                    };
                    // (one that never ends is shown as it begins)
                    if let (Some(k), true) = (body.find('{'), full) {
                        if matches!(body[..k].trim(), "from" | "0%" | "from,to" | "0%,100%" | "0%, 100%" | "from, to") {
                            keep(k, format!("{name} "));
                        }
                    }
                    if let Some((k, _)) = last {
                        keep(k, name);
                    }
                    false
                }
                _ => false,
            };
            if inside {
                self.block(body, within, layer, depth + 1);
            }
        }
        if let Some(sel) = within {
            self.rule(sel, decls, mine, layer);
        }
    }

    fn statement(&mut self, at: &str, layer: u16) {
        if let Some(names) = at.strip_prefix("layer ") {
            for n in split(names, b',') {
                self.layer(n, layer);
            }
        } else if let Some(r) = at.strip_prefix("import") {
            let w = words(r.trim());
            let Some(first) = w.first() else { return };
            let u = unquote(first.strip_prefix("url(").and_then(|u| u.strip_suffix(')')).unwrap_or(first));
            let media: Vec<&str> = w[1..].iter().copied().filter(|w| !w.starts_with("layer") && !w.starts_with("supports")).collect();
            if media_applies(&media.join(" ")) {
                self.imports.push(u);
            }
        }
    }

    fn face(&mut self, body: &str) {
        if !self.full {
            return;
        }
        let mut f = Face { family: String::new(), weight: (400.0, 400.0), italic: false, urls: vec![], range: vec![] };
        for d in split(body, b';') {
            let Some((p, v)) = d.split_once(':') else { continue };
            let v = v.trim();
            match p.trim().to_ascii_lowercase().as_str() {
                "font-family" => f.family = unquote(v).to_ascii_lowercase(),
                "font-style" => f.italic = v.starts_with("italic") || v.starts_with("oblique"),
                "font-weight" => {
                    let w: Vec<f32> = v.split_whitespace().filter_map(weight).collect();
                    if let (Some(a), Some(b)) = (w.first(), w.last()) {
                        f.weight = (*a, *b);
                    }
                }
                "src" => {
                    let v = match &self.base {
                        Some(b) => absolute(v, b),
                        None => v.to_string(),
                    };
                    for one in split(&v, b',') {
                        let Some(u) = one.strip_prefix("url(") else { continue };
                        let u = unquote(&u[..seek(u.as_bytes(), 0, |c| c == b')')]);
                        let old = ["embedded-opentype", "format(\"svg", "format('svg", "format(svg"].iter().any(|x| one.contains(x));
                        if !old && !f.urls.contains(&u) {
                            // the best packed one first
                            let at = if one.contains("woff2") { 0 } else { f.urls.len() };
                            f.urls.insert(at, u);
                        }
                    }
                }
                "unicode-range" => {
                    for one in split(v, b',') {
                        let one = one.trim_start_matches(['U', 'u', '+']);
                        let (a, b) = one.split_once('-').unwrap_or((one, one));
                        let hex = |s: &str, fill: &str| u32::from_str_radix(&s.replace('?', fill), 16).ok();
                        if let (Some(a), Some(b)) = (hex(a, "0"), hex(b, "f")) {
                            f.range.push((a, b));
                        }
                    }
                }
                _ => {}
            }
        }
        if !f.urls.is_empty() {
            self.faces.push(f);
        }
    }

    fn rule(&mut self, sel: &str, decls: Vec<Decl>, order: u32, layer: u16) {
        if decls.is_empty() {
            return;
        }
        let decls = Rc::new(decls);
        for sel in selectors(sel) {
            if !self.full && sel.pseudo != Pseudo::None {
                continue;
            }
            let at = self.rules.len();
            self.index(&sel.parts[0].0, at);
            self.rules.push(Rule { sel, decls: decls.clone(), order, layer });
        }
    }

    /// Files a rule under the rarest thing an element must have for it to match.
    fn index(&mut self, c: &Compound, at: usize) {
        let list = if let Some(id) = &c.id {
            self.by_id.entry(id.clone()).or_default()
        } else if let Some(cl) = c.classes.last() {
            self.by_class.entry(cl.clone()).or_default()
        } else if let Some(t) = &c.tag {
            self.by_tag.entry(t.clone()).or_default()
        } else if let Some(Test::Is(all)) = c.tests.iter().find(|t| matches!(t, Test::Is(_))) {
            for s in all {
                self.index(&s.parts[0].0, at);
            }
            return;
        } else {
            &mut self.any
        };
        if list.last() != Some(&at) {
            list.push(at);
        }
    }
}

pub fn weight(v: &str) -> Option<f32> {
    match v {
        "normal" => Some(400.0),
        "bold" => Some(700.0),
        _ => real(v),
    }
}

// ---------- lengths ----------

#[derive(Clone, Debug, PartialEq)]
pub enum Len {
    Auto,
    Fix(f32, f32), // pixels, and a share of whatever it is measured against
    Pick(bool, Rc<Vec<Len>>), // the largest (or the smallest) of these
    Sum(Rc<(Len, Len)>),
    Scale(Rc<Len>, f32),
    Min,
    Max,
    Fit,
    Fr(f32),
}

impl Len {
    pub const ZERO: Len = Len::Fix(0.0, 0.0);

    /// In pixels; None when it is not a length, or a share of something not known yet.
    pub fn at(&self, base: Option<f32>) -> Option<f32> {
        match self {
            Len::Fix(p, s) if *s == 0.0 => Some(unit(*p)),
            Len::Fix(p, s) => base.map(|b| unit(p + s * b)),
            Len::Pick(most, all) => {
                let mut best: Option<f32> = None;
                for l in all.iter() {
                    let x = l.at(base)?;
                    best = Some(best.map_or(x, |b| if *most { b.max(x) } else { b.min(x) }));
                }
                best
            }
            Len::Sum(two) => Some(two.0.at(base)? + two.1.at(base)?),
            Len::Scale(l, k) => Some(l.at(base)? * k),
            _ => None,
        }
    }

    pub fn or0(&self, base: f32) -> f32 {
        self.at(Some(base)).unwrap_or(0.0)
    }
}

/// Browsers place things in steps of 1/64 of a pixel, which decides where many lines end up.
pub fn unit(x: f32) -> f32 {
    (x.min(3.3e7).max(-3.3e7) * 64.0).trunc() / 64.0
}

/// What lengths are measured in.
#[derive(Clone, Copy)]
pub struct Units {
    pub em: f32,
    pub rem: f32,
    pub line: f32,
    /// the width of a zero
    pub zero: f32,
}

enum Val {
    Num(f32),
    Len(Len),
}

struct Calc<'a> {
    s: &'a str,
    i: usize,
    u: &'a Units,
}

fn scale(l: Len, k: f32) -> Len {
    match l {
        Len::Fix(a, b) => Len::Fix(a * k, b * k),
        l => Len::Scale(Rc::new(l), k),
    }
}

impl Calc<'_> {
    fn space(&mut self) {
        while self.s.as_bytes().get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let hit = self.s.as_bytes().get(self.i) == Some(&c);
        self.i += hit as usize;
        hit
    }

    fn sum(&mut self) -> Option<Val> {
        let mut a = self.product()?;
        loop {
            let k = if self.eat(b'+') {
                1.0
            } else if self.eat(b'-') {
                -1.0
            } else {
                return Some(a);
            };
            a = match (a, self.product()?) {
                (Val::Num(a), Val::Num(b)) => Val::Num(a + b * k),
                (Val::Len(Len::Fix(a, b)), Val::Len(Len::Fix(c, d))) => Val::Len(Len::Fix(a + c * k, b + d * k)),
                (Val::Len(a), Val::Len(b)) => Val::Len(Len::Sum(Rc::new((a, scale(b, k))))),
                // (calc(0 + 4px) is not allowed, but 0 is clear enough)
                (Val::Num(_), Val::Len(b)) => Val::Len(scale(b, k)),
                (a, _) => a,
            };
        }
    }

    fn product(&mut self) -> Option<Val> {
        let mut a = self.atom()?;
        loop {
            if self.eat(b'*') {
                a = match (a, self.atom()?) {
                    (Val::Num(a), Val::Num(b)) => Val::Num(a * b),
                    (Val::Num(k), Val::Len(l)) | (Val::Len(l), Val::Num(k)) => Val::Len(scale(l, k)),
                    _ => return None,
                };
            } else if self.eat(b'/') {
                a = match (a, self.atom()?) {
                    (Val::Num(a), Val::Num(b)) => Val::Num(a / b),
                    (Val::Len(l), Val::Num(k)) => Val::Len(scale(l, 1.0 / k)),
                    (Val::Len(Len::Fix(a, _)), Val::Len(Len::Fix(b, _))) => Val::Num(a / b),
                    _ => return None,
                };
            } else {
                return Some(a);
            }
        }
    }

    fn atom(&mut self) -> Option<Val> {
        self.space();
        let b = self.s.as_bytes();
        let c = *b.get(self.i)?;
        if self.eat(b'(') {
            let v = self.sum()?;
            self.eat(b')');
            return Some(v);
        }
        if c.is_ascii_alphabetic() || (c == b'-' && b.get(self.i + 1).is_some_and(|c| c.is_ascii_alphabetic())) {
            let from = self.i;
            while b.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'-') {
                self.i += 1;
            }
            let word = self.s[from..self.i].to_ascii_lowercase();
            if !self.eat(b'(') {
                return match word.as_str() {
                    "infinity" => Some(Val::Num(1e9)),
                    "pi" => Some(Val::Num(std::f32::consts::PI)),
                    _ => None,
                };
            }
            if word == "env" {
                // env(safe-area-inset-top, 0px): nothing covers this screen
                while self.i < b.len() && b[self.i] != b',' && b[self.i] != b')' {
                    self.i += 1;
                }
                let v = if self.eat(b',') { self.sum()? } else { Val::Len(Len::ZERO) };
                self.eat(b')');
                return Some(v);
            }
            let mut all = vec![];
            loop {
                all.push(self.sum()?);
                if !self.eat(b',') {
                    break;
                }
            }
            self.eat(b')');
            return pick(&word, all);
        }
        let from = self.i;
        while let Some(c) = b.get(self.i) {
            let exp = (*c == b'e' || *c == b'E') && b.get(self.i + 1).is_some_and(|d| d.is_ascii_digit() || *d == b'-') && self.i > from;
            let sign = (*c == b'-' || *c == b'+') && (self.i == from || matches!(b[self.i - 1], b'e' | b'E'));
            if !(c.is_ascii_digit() || *c == b'.' || sign || exp) {
                break;
            }
            self.i += 1;
        }
        let n = real(&self.s[from..self.i])?;
        let from = self.i;
        while b.get(self.i).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'%') {
            self.i += 1;
        }
        let u = self.u;
        let (w, h) = (view_w() / 100.0, VIEW_H / 100.0);
        let unit = self.s[from..self.i].to_ascii_lowercase();
        let unit = unit.as_str();
        Some(Val::Len(Len::Fix(
            n * match unit {
                "" => return Some(Val::Num(n)),
                "%" => return Some(Val::Len(Len::Fix(0.0, n / 100.0))),
                "fr" => return Some(Val::Len(Len::Fr(n))),
                "px" => 1.0,
                "em" => u.em,
                "rem" => u.rem,
                "ch" => u.zero,
                "ex" => u.em * 0.5,
                "lh" | "rlh" => u.line,
                "pt" => 4.0 / 3.0,
                "pc" => 16.0,
                "in" => 96.0,
                "cm" => 96.0 / 2.54,
                "mm" => 96.0 / 25.4,
                "vw" | "svw" | "lvw" | "dvw" | "vi" | "cqw" | "cqi" => w,
                "vh" | "svh" | "lvh" | "dvh" | "vb" | "cqh" | "cqb" => h,
                "vmin" | "svmin" | "dvmin" | "cqmin" => w.min(h),
                "vmax" | "svmax" | "dvmax" | "cqmax" => w.max(h),
                _ => return None,
            },
            0.0,
        )))
    }
}

fn pick(word: &str, mut all: Vec<Val>) -> Option<Val> {
    if all.len() == 1 && matches!(word, "calc" | "-webkit-calc" | "-moz-calc" | "min" | "max") {
        return all.pop();
    }
    if !matches!(word, "min" | "max" | "clamp") {
        return None;
    }
    if let Some(n) = all.iter().map(|v| if let Val::Num(n) = v { Some(*n) } else { None }).collect::<Option<Vec<f32>>>() {
        return Some(Val::Num(match word {
            "min" => n.iter().copied().fold(f32::MAX, f32::min),
            "max" => n.iter().copied().fold(f32::MIN, f32::max),
            _ => n.first()?.max(n.get(1)?.min(*n.get(2)?)),
        }));
    }
    let l: Vec<Len> = all.into_iter().map(|v| if let Val::Len(l) = v { l } else { Len::ZERO }).collect();
    let l = match word {
        "clamp" => Len::Pick(true, Rc::new(vec![l.first()?.clone(), Len::Pick(false, Rc::new(l.get(1..3)?.to_vec()))])),
        _ => Len::Pick(word == "max", Rc::new(l)),
    };
    Some(Val::Len(match l.at(None) {
        Some(x) => Len::Fix(x, 0.0),
        None => l,
    }))
}

pub fn len(v: &str, u: &Units) -> Option<Len> {
    let v = v.trim();
    match v {
        "auto" | "none" | "normal" => return Some(Len::Auto),
        "min-content" | "-webkit-min-content" => return Some(Len::Min),
        "max-content" | "-webkit-max-content" | "-moz-max-content" | "intrinsic" => return Some(Len::Max),
        "fit-content" | "-moz-fit-content" | "-webkit-fit-content" => return Some(Len::Fit),
        "stretch" | "-webkit-fill-available" | "-moz-available" => return Some(Len::Fix(0.0, 1.0)),
        _ => {}
    }
    let mut c = Calc { s: v, i: 0, u };
    let x = c.sum()?;
    c.space();
    if c.i < v.len() {
        return None;
    }
    match x {
        Val::Len(l) => Some(l),
        Val::Num(n) if n == 0.0 => Some(Len::ZERO),
        Val::Num(_) => None,
    }
}

/// A plain number (or a percentage as a share), calculated where needed.
pub fn num(v: &str) -> Option<f32> {
    let mut c = Calc { s: v.trim(), i: 0, u: &Units { em: 16.0, rem: 16.0, line: 20.0, zero: 9.0 } };
    match c.sum()? {
        Val::Num(n) => Some(n),
        Val::Len(Len::Fix(a, b)) if a == 0.0 => Some(b),
        _ => None,
    }
}

/// A plain number like -12.5e3, and nothing else around it.
pub fn real(s: &str) -> Option<f32> {
    let (mut n, mut e, mut seen, mut dot) = (0.0f64, 0i32, false, false);
    let b = s.as_bytes();
    let signed = |b: &[u8]| matches!(b.first(), Some(b'-' | b'+')) as usize;
    let mut i = signed(b);
    while let Some(c) = b.get(i) {
        match c {
            b'0'..=b'9' => {
                n = n * 10.0 + (c - b'0') as f64;
                e -= dot as i32;
                seen = true;
            }
            b'.' if !dot => dot = true,
            b'e' | b'E' if seen => {
                let p = &b[i + 1..];
                let digits = &p[signed(p)..];
                if digits.is_empty() || !digits.iter().all(|c| c.is_ascii_digit()) {
                    return None;
                }
                let p = digits.iter().fold(0, |p, c| (p * 10 + (c - b'0') as i32).min(9999)) * if p[0] == b'-' { -1 } else { 1 };
                e += p;
                break;
            }
            _ => return None,
        }
        i += 1;
    }
    let far = (0..e.unsigned_abs().min(400)).fold(1.0f64, |p, _| p * 10.0);
    let n = if n == 0.0 { 0.0 } else if e < 0 { n / far } else { n * far };
    seen.then_some(if s.starts_with('-') { -n } else { n } as f32)
}

/// A whole number, which huge ones only come close to.
pub fn whole(v: &str) -> Option<i32> {
    v.trim().parse().ok().or_else(|| num(v).map(|n| n.round() as i32))
}

/// A length in pixels, where a percentage is of `parent`.
pub fn px(v: &str, parent: f32) -> Option<f32> {
    let v = v.trim();
    Some(match v {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "xxx-large" => 48.0,
        "smaller" => parent * 0.83,
        "larger" => parent * 1.2,
        _ => {
            let u = Units { em: parent, rem: 16.0, line: parent * 1.2, zero: parent * 0.56 };
            return match len(v, &u) {
                Some(l) => l.at(Some(parent)),
                None => num(v), // (old pages and loose scripts leave the unit out)
            };
        }
    })
}

// ---------- colors ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    pub const CLEAR: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    pub fn hex(x: u32) -> Color {
        Color { r: (x >> 16 & 255) as f32, g: (x >> 8 & 255) as f32, b: (x & 255) as f32, a: 1.0 }
    }
    pub fn fade(self, k: f32) -> Color {
        Color { a: self.a * k, ..self }
    }
    fn from(v: [f32; 3], a: f32) -> Color {
        let [r, g, b] = v.map(|x| (x * 255.0).clamp(0.0, 255.0));
        Color { r, g, b, a }
    }
    fn list(self) -> [f32; 3] {
        [self.r / 255.0, self.g / 255.0, self.b / 255.0]
    }
}

const NAMES: &str = "aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc bisque ffe4c4 black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 darkkhaki bdb76b darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f darkslategrey 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 dimgrey 696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod daa520 gray 808080 green 008000 greenyellow adff2f grey 808080 honeydew f0fff0 hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightgrey d3d3d3 lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa lightslategray 778899 lightslategrey 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff maroon 800000 mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371 mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585 midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead navy 000080 oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 sandybrown f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 slategrey 708090 snow fffafa springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 yellow ffff00 yellowgreen 9acd32";

fn hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let f = |n: f32| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [f(0.0), f(8.0), f(4.0)]
}

fn curve(v: [f32; 3]) -> [f32; 3] {
    v.map(|x| if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 })
}

pub fn linear(v: [f32; 3]) -> [f32; 3] {
    v.map(|x| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) })
}

fn times(m: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

fn oklab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let m = times([[1.0, 0.396_337_8, 0.215_803_76], [1.0, -0.105_561_346, -0.063_854_17], [1.0, -0.089_484_18, -1.291_485_5]], [l, a, b]).map(|x| x * x * x);
    curve(times([[4.076_741_7, -3.307_711_6, 0.230_969_94], [-1.268_438, 2.609_757_4, -0.341_319_4], [-0.004_196_086_3, -0.703_418_6, 1.707_614_7]], m))
}

fn to_oklab(c: [f32; 3]) -> [f32; 3] {
    let m = times([[0.412_221_46, 0.536_332_55, 0.051_445_995], [0.211_903_5, 0.680_699_5, 0.107_396_96], [0.088_302_46, 0.281_718_85, 0.629_978_7]], linear(c)).map(f32::cbrt);
    times([[0.210_454_26, 0.793_617_8, -0.004_072_047], [1.977_998_5, -2.428_592_2, 0.450_593_7], [0.025_904_037, 0.782_771_77, -0.808_675_77]], m)
}

fn lab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let y = (l + 16.0) / 116.0;
    let f = |t: f32| if t > 6.0 / 29.0 { t * t * t } else { (t - 4.0 / 29.0) * 108.0 / 841.0 };
    let xyz = [f(y + a / 500.0) * 0.9643, f(y), f(y - b / 200.0) * 0.8251];
    curve(times([[3.1339, -1.6169, -0.4906], [-0.9785, 1.9160, 0.0333], [0.0720, -0.2290, 1.4057]], xyz))
}

pub fn parse_color(v: &str) -> Option<Color> {
    if v.trim().eq_ignore_ascii_case("currentcolor") { None } else { color(v, Color::BLACK) }
}

/// A color value; `now` is what currentcolor stands for.
pub fn color(v: &str, now: Color) -> Option<Color> {
    let v = v.trim();
    if let Some(h) = v.strip_prefix('#') {
        let x = u32::from_str_radix(h, 16).ok()?;
        let wide = |x: u32| (x >> 8 & 15) * 0x110000 + (x >> 4 & 15) * 0x1100 + (x & 15) * 0x11;
        return match h.len() {
            3 => Some(Color::hex(wide(x))),
            4 => Some(Color::hex(wide(x >> 4)).fade((x & 15) as f32 / 15.0)),
            6 => Some(Color::hex(x)),
            8 => Some(Color::hex(x >> 8).fade((x & 255) as f32 / 255.0)),
            _ => None,
        };
    }
    let low = v.to_ascii_lowercase();
    let Some((f, rest)) = low.split_once('(') else {
        return match low.as_str() {
            "transparent" => Some(Color::CLEAR),
            "currentcolor" => Some(now),
            "canvas" | "field" | "buttonhighlight" => Some(Color::hex(0xffffff)),
            "canvastext" | "fieldtext" | "buttontext" | "windowtext" | "text" => Some(Color::BLACK),
            "linktext" => Some(Color::hex(0x0000ee)),
            "buttonface" => Some(Color::hex(0xefefef)),
            "graytext" | "buttonborder" => Some(Color::hex(0x767676)),
            "highlight" => Some(Color::hex(0x3367d1)),
            n => NAMES.split(' ').zip(NAMES.split(' ').skip(1)).step_by(2).find(|(k, _)| *k == n).and_then(|(_, h)| u32::from_str_radix(h, 16).ok()).map(Color::hex),
        };
    };
    let inner = rest.strip_suffix(')').unwrap_or(rest);
    if f == "light-dark" {
        return color(split(inner, b',').first()?, now);
    }
    if f == "color-mix" {
        let parts = split(inner, b',');
        let [space, one, two] = parts[..] else { return None };
        let part = |p: &str| -> Option<(Color, Option<f32>)> {
            let w = words(p);
            let share = w.iter().find_map(|w| real(w.strip_suffix('%')?).map(|x| x / 100.0));
            let c = w.iter().find(|w| !w.ends_with('%'))?;
            Some((color(c, now)?, share))
        };
        let ((a, p), (b, q)) = (part(one)?, part(two)?);
        let (p, q) = match (p, q) {
            (None, None) => (0.5, 0.5),
            (Some(p), None) => (p, 1.0 - p),
            (None, Some(q)) => (1.0 - q, q),
            (Some(p), Some(q)) => (p, q),
        };
        let all = p + q;
        if all <= 0.0 {
            return None;
        }
        let (t, alpha) = (q / all, all.min(1.0));
        let mixed = a.a * (1.0 - t) + b.a * t;
        let plain = space.contains("srgb");
        let to = |c: Color| if plain { c.list() } else { to_oklab(c.list()) };
        let (x, y) = (to(a), to(b));
        let mut m = [0.0; 3];
        for k in 0..3 {
            m[k] = if mixed > 0.0 { (x[k] * a.a * (1.0 - t) + y[k] * b.a * t) / mixed } else { 0.0 };
        }
        return Some(Color::from(if plain { m } else { oklab(m) }, mixed * alpha));
    }
    let mut w: Vec<&str> = words(inner).into_iter().filter(|w| *w != "," && *w != "/").collect();
    let mut from = None;
    if w.first() == Some(&"from") {
        // relative colors: only the channels taken over as they are
        from = Some(color(w.get(1)?, now)?);
        w.drain(..2);
    }
    let space = if f == "color" { w.remove(0) } else { f };
    let n = |k: usize, whole: f32| -> Option<f32> {
        let s = *w.get(k)?;
        if let Some(c) = from {
            let have = match s {
                "r" => c.r,
                "g" => c.g,
                "b" => c.b,
                "alpha" => c.a,
                _ => f32::NAN,
            };
            if !have.is_nan() {
                return Some(have);
            }
        }
        if s == "none" {
            return Some(0.0);
        }
        if let Some(p) = s.strip_suffix('%') {
            return real(p).map(|p| p / 100.0 * whole);
        }
        let turn = [("deg", 1.0), ("grad", 0.9), ("rad", 57.295_78), ("turn", 360.0)];
        match turn.iter().find_map(|(u, k)| Some(real(s.strip_suffix(u)?)? * k)) {
            Some(x) => Some(x),
            None => num(s),
        }
    };
    let alpha = if w.len() > 3 { n(3, 1.0)?.clamp(0.0, 1.0) } else { from.map_or(1.0, |c| c.a) };
    if let (Some(c), false) = (from, space.starts_with("rgb")) {
        return Some(Color { a: alpha, ..c });
    }
    let round = |c: f32, h: f32| (c * h.to_radians().cos(), c * h.to_radians().sin());
    let rgb = match space {
        "rgb" | "rgba" => [n(0, 255.0)? / 255.0, n(1, 255.0)? / 255.0, n(2, 255.0)? / 255.0],
        "hsl" | "hsla" => hsl(n(0, 360.0)?, n(1, 100.0)? / 100.0, n(2, 100.0)? / 100.0),
        "hwb" => {
            let (white, black) = (n(1, 100.0)? / 100.0, n(2, 100.0)? / 100.0);
            hsl(n(0, 360.0)?, 1.0, 0.5).map(|x| x * (1.0 - white - black) + white)
        }
        "oklab" => oklab([n(0, 1.0)?, n(1, 0.4)?, n(2, 0.4)?]),
        "oklch" => {
            let (a, b) = round(n(1, 0.4)?, n(2, 360.0)?);
            oklab([n(0, 1.0)?, a, b])
        }
        "lab" => lab([n(0, 100.0)?, n(1, 125.0)?, n(2, 125.0)?]),
        "lch" => {
            let (a, b) = round(n(1, 150.0)?, n(2, 360.0)?);
            lab([n(0, 100.0)?, a, b])
        }
        "srgb" => [n(0, 1.0)?, n(1, 1.0)?, n(2, 1.0)?],
        "srgb-linear" => curve([n(0, 1.0)?, n(1, 1.0)?, n(2, 1.0)?]),
        "display-p3" => curve(times([[1.2249, -0.2247, 0.0], [-0.0420, 1.0419, 0.0], [-0.0197, -0.0786, 1.0979]], linear([n(0, 1.0)?, n(1, 1.0)?, n(2, 1.0)?]))),
        _ => return None,
    };
    Some(Color::from(rgb, alpha))
}

fn lum(c: &Color) -> f32 {
    let [r, g, b] = linear(c.list());
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn over(fg: &Color, bg: &Color) -> Color {
    let a = fg.a;
    Color { r: fg.r * a + bg.r * (1.0 - a), g: fg.g * a + bg.g * (1.0 - a), b: fg.b * a + bg.b * (1.0 - a), a: 1.0 }
}

pub fn contrast(fg: &Color, bg: &Color) -> f32 {
    let (l1, l2) = (lum(&over(fg, bg)), lum(bg));
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_numbers() {
        for s in ["0", "-0", "1", "+1", "-1.5", ".5", "5.", "0.1", "12.345", "1e3", "1E-3", "2.5e+2", "3.40282e38", "1e39", "1e-50", "0e999", "1e-999", "16777217", "0.30000001192092896", "123456789012345678901234567890", "1e99999999999"] {
            assert_eq!(real(s).map(f32::to_bits), s.parse::<f32>().ok().map(f32::to_bits), "{s}");
        }
        for s in ["", "+", "-", ".", "e5", "1e", "1e+", "1.2.3", "1 ", " 1", "1px", "inf", "NaN", "--1", "1e5.5", "é"] {
            assert_eq!(real(s), None, "{s}");
        }
        // every way that a fraction with up to six digits can be written
        for k in 0..200_000u32 {
            let s = format!("{}.{:0w$}", k % 1000, k / 7 % 10u32.pow(k % 6 + 1), w = (k % 6 + 1) as usize);
            assert_eq!(real(&s).unwrap().to_bits(), s.parse::<f32>().unwrap().to_bits(), "{s}");
        }
    }
}
