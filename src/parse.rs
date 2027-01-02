// A small, forgiving HTML parser. It builds the same tree shape a browser would for
// ordinary pages (implied </p>, </li>, </td>..., void tags, raw script/style text),
// without the weight of a full spec parser.
use crate::page::{Doc, Node};

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr", "keygen"];
const RAW: &[&str] = &["script", "style", "textarea", "title", "xmp", "iframe", "noembed", "noframes", "plaintext"];
const CLOSES_P: &[&str] = &[
    "address", "article", "aside", "blockquote", "details", "dialog", "div", "dl", "fieldset", "figcaption", "figure", "footer", "form",
    "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "hr", "main", "menu", "nav", "ol", "p", "pre", "section", "table", "ul", "summary",
];

// names of characters: those from U+00A0 to U+00FF in their order, and others with their codes
const LATIN: &str = " nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml ";
const NAMED: &str = " amp:26 lt:3c gt:3e quot:22 apos:27 Tab:9 NewLine:a excl:21 num:23 dollar:24 percnt:25 lpar:28 rpar:29 ast:2a plus:2b comma:2c period:2e sol:2f colon:3a semi:3b equals:3d quest:3f commat:40 lsqb:5b lbrack:5b bsol:5c rsqb:5d rbrack:5d Hat:5e lowbar:5f grave:60 lcub:7b lbrace:7b verbar:7c vert:7c rcub:7d rbrace:7d inodot:131 OElig:152 oelig:153 Scaron:160 scaron:161 Yuml:178 fnof:192 circ:2c6 tilde:2dc Alpha:391 Beta:392 Gamma:393 Delta:394 Theta:398 Lambda:39b Pi:3a0 Sigma:3a3 Phi:3a6 Psi:3a8 Omega:3a9 alpha:3b1 beta:3b2 gamma:3b3 delta:3b4 epsilon:3b5 zeta:3b6 eta:3b7 theta:3b8 iota:3b9 kappa:3ba lambda:3bb mu:3bc nu:3bd xi:3be pi:3c0 rho:3c1 sigmaf:3c2 sigma:3c3 tau:3c4 upsilon:3c5 phi:3c6 chi:3c7 psi:3c8 omega:3c9 ensp:2002 emsp:2003 numsp:2007 thinsp:2009 hairsp:200a zwnj:200c zwj:200d lrm:200e rlm:200f hyphen:2010 ndash:2013 mdash:2014 horbar:2015 lsquo:2018 rsquo:2019 sbquo:201a ldquo:201c rdquo:201d bdquo:201e dagger:2020 Dagger:2021 bull:2022 hellip:2026 permil:2030 prime:2032 Prime:2033 lsaquo:2039 rsaquo:203a oline:203e frasl:2044 NoBreak:2060 euro:20ac image:2111 numero:2116 copysr:2117 trade:2122 larr:2190 uarr:2191 rarr:2192 darr:2193 harr:2194 crarr:21b5 lArr:21d0 uArr:21d1 rArr:21d2 dArr:21d3 hArr:21d4 forall:2200 part:2202 exist:2203 empty:2205 nabla:2207 isin:2208 notin:2209 ni:220b prod:220f sum:2211 minus:2212 lowast:2217 radic:221a prop:221d infin:221e ang:2220 and:2227 or:2228 cap:2229 cup:222a int:222b there4:2234 sim:223c cong:2245 asymp:2248 ne:2260 equiv:2261 le:2264 ge:2265 sub:2282 sup:2283 nsub:2284 sube:2286 supe:2287 oplus:2295 otimes:2297 perp:22a5 sdot:22c5 vellip:22ee ctdot:22ef lceil:2308 rceil:2309 lfloor:230a rfloor:230b boxh:2500 block:2588 squ:25a1 utri:25b5 rtri:25b9 dtri:25bf ltri:25c3 loz:25ca cir:25cb starf:2605 star:2606 phone:260e spades:2660 clubs:2663 hearts:2665 diams:2666 check:2713 cross:2717 lang:27e8 rang:27e9 ";

/// The character with this name. Old names also work without the `;` after them.
fn entity(name: &str, closed: bool) -> Option<char> {
    if let Some(i) = LATIN.find(&format!(" {name} ")) {
        return char::from_u32(0xa0 + LATIN[..i].matches(' ').count() as u32);
    }
    let look = format!(" {name}:");
    let i = NAMED.find(&look).filter(|i| closed || *i < 20)?;
    u32::from_str_radix(NAMED[i + look.len()..].split(' ').next()?, 16).ok().and_then(char::from_u32)
}

pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).map(|e| e + 1).unwrap_or(rest.len());
        let name = &rest[1..end];
        let semi = rest[end..].starts_with(';');
        let mut done = false;
        if let Some(num) = name.strip_prefix('#') {
            let v = if let Some(h) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) { u32::from_str_radix(h, 16).ok() } else { num.parse::<u32>().ok() };
            if let Some(v) = v {
                out.push(char::from_u32(v).filter(|&c| c != '\0').unwrap_or('\u{fffd}'));
                done = true;
            }
        } else if let Some(e) = entity(name, semi).filter(|_| semi || !rest[end..].starts_with('=')) {
            out.push(e);
            done = true;
        }
        if done {
            rest = &rest[end + if semi { 1 } else { 0 }..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// What goes into the <head> as long as there is no <body>.
const HEAD: &[&str] = &["base", "link", "meta", "title", "noscript", "noframes", "style", "script", "template"];

struct P {
    nodes: Vec<Node>,
    stack: Vec<usize>,
    whole: bool, // a whole page, not a piece of one
}

impl P {
    fn cur(&self) -> usize {
        *self.stack.last().unwrap()
    }
    fn add(&mut self, tag: String, attrs: Vec<(String, String)>, text: String) -> usize {
        let parent = self.cur();
        add(&mut self.nodes, parent, tag, attrs, text)
    }
    fn has(&self, tag: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.tag == tag)
    }
    fn enter(&mut self, tag: &str) {
        let n = self.has(tag).unwrap_or_else(|| self.add(tag.into(), vec![], String::new()));
        self.stack.push(n);
    }
    /// A page always has an <html>, a <head> and a <body>, whatever its author left out. This opens the
    /// one where a thing of this kind goes.
    fn ready(&mut self, tag: &str) {
        if !self.whole || self.stack.len() > 3 || tag == "html" {
            return;
        }
        if self.stack.len() == 1 {
            self.enter("html");
        }
        let early = HEAD.contains(&tag) || tag == "head";
        if self.stack.len() == 3 && !early && self.nodes[self.cur()].tag == "head" {
            self.stack.pop();
        }
        if self.stack.len() == 2 && tag != "head" {
            if early && self.has("body").is_none() {
                return self.enter("head");
            }
            if self.has("head").is_none() {
                self.add("head".into(), vec![], String::new());
            }
            if tag != "body" && tag != "frameset" {
                self.enter("body");
            }
        }
    }
    fn text(&mut self, t: &str) {
        if t.is_empty() || self.whole && self.stack.len() < 3 && t.trim().is_empty() {
            return;
        }
        if !t.trim().is_empty() {
            self.ready("");
        }
        let p = self.cur();
        if let Some(&last) = self.nodes[p].children.last() {
            if self.nodes[last].tag.is_empty() {
                self.nodes[last].text.push_str(t);
                return;
            }
        }
        self.add(String::new(), vec![], t.to_string());
    }
    fn open_index(&self, tag: &str, stop: &[&str]) -> Option<usize> {
        for (i, &n) in self.stack.iter().enumerate().rev() {
            let t = &self.nodes[n].tag;
            if t == tag {
                return Some(i);
            }
            if stop.contains(&t.as_str()) {
                return None;
            }
        }
        None
    }
    fn close_to(&mut self, i: usize) {
        self.stack.truncate(i.max(1));
    }
    fn implied_close(&mut self, tag: &str) {
        let scope: &[&str] = &["table", "td", "th", "button", "html", "template"];
        if CLOSES_P.contains(&tag) {
            if let Some(i) = self.open_index("p", scope) {
                self.close_to(i);
            }
        }
        match tag {
            "li" => {
                if let Some(i) = self.open_index("li", &["ul", "ol", "menu", "table"]) {
                    self.close_to(i);
                }
            }
            "dt" | "dd" => {
                for t in ["dt", "dd"] {
                    if let Some(i) = self.open_index(t, &["dl", "table"]) {
                        self.close_to(i);
                    }
                }
            }
            "option" => {
                if let Some(i) = self.open_index("option", &["select", "datalist"]) {
                    self.close_to(i);
                }
            }
            "optgroup" => {
                for t in ["option", "optgroup"] {
                    if let Some(i) = self.open_index(t, &["select"]) {
                        self.close_to(i);
                    }
                }
            }
            "tr" => {
                if let Some(i) = self.open_index("tr", &["table"]) {
                    self.close_to(i);
                }
            }
            "td" | "th" => {
                for t in ["td", "th"] {
                    if let Some(i) = self.open_index(t, &["table", "tr"]) {
                        self.close_to(i);
                    }
                }
            }
            "thead" | "tbody" | "tfoot" => {
                for t in ["thead", "tbody", "tfoot"] {
                    if let Some(i) = self.open_index(t, &["table"]) {
                        self.close_to(i);
                    }
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                for t in ["h1", "h2", "h3", "h4", "h5", "h6"] {
                    if let Some(i) = self.open_index(t, &["div", "section", "article", "body"]) {
                        if i + 1 == self.stack.len() {
                            self.close_to(i);
                        }
                    }
                }
            }
            "a" => {
                if let Some(i) = self.open_index("a", &["td", "th", "table"]) {
                    self.close_to(i);
                }
            }
            "body" | "head" | "html" => {}
            _ => {}
        }
    }
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut out: Vec<(String, String)> = vec![];
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let ns = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'>' && !(b[i] == b'/' && i > ns) {
            i += 1;
        }
        if i == ns {
            i += 1;
            continue;
        }
        let name = s[ns..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i + 1;
                let ve = s[vs..].find(q as char).map(|e| vs + e).unwrap_or(b.len());
                val = decode_entities(&s[vs..ve]);
                i = ve + 1;
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                val = decode_entities(&s[vs..i]);
            }
        }
        // (data-ne-* are our own marks: a page can't set them)
        if !name.starts_with("data-ne-") && !out.iter().any(|(k, _)| *k == name) {
            out.push((name, val));
        }
    }
    out
}

// case-insensitive find of an ASCII needle, without copying the haystack
fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    let mut from = 0;
    while let Some(p) = hay[from..].find('<') {
        let i = from + p;
        if i + n.len() <= h.len() && h[i..i + n.len()].eq_ignore_ascii_case(n) {
            return Some(i);
        }
        from = i + 1;
    }
    None
}

/// A whole page.
pub fn parse(html: &str) -> Doc {
    read(html, true)
}

/// A piece of a page, as scripts add them.
pub fn piece(html: &str) -> Doc {
    read(html, false)
}

fn read(html: &str, whole: bool) -> Doc {
    let mut p = P { nodes: vec![], stack: vec![0], whole };
    add(&mut p.nodes, 0, "#doc".into(), vec![], String::new());
    let s = html;
    let b = s.as_bytes();
    let mut i = 0;
    let mut text_start = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let next = b.get(i + 1).copied().unwrap_or(0);
        if !(next.is_ascii_alphabetic() || next == b'/' || next == b'!' || next == b'?') {
            i += 1;
            continue;
        }
        let t = decode_entities(&s[text_start..i]);
        p.text(&t);
        if s[i..].starts_with("<!--") {
            // (searching from the dashes: <!--> and <!---> are complete, empty comments)
            let end = s[i + 2..].find("-->").map(|e| i + 2 + e).unwrap_or(b.len());
            let c = s[(i + 4).min(end)..end].to_string();
            p.add("#comment".into(), vec![], c);
            i = (end + 3).min(b.len());
            text_start = i;
            continue;
        }
        if next == b'!' || next == b'?' {
            // the doctype makes no node; anything else like this (<!>, <?xml?>) is a comment, as in a browser
            let end = s[i..].find('>').map(|e| i + e).unwrap_or(b.len());
            if !b[i + 2..].get(..7).is_some_and(|w| w.eq_ignore_ascii_case(b"doctype")) {
                p.add("#comment".into(), vec![], s[i + if next == b'!' { 2 } else { 1 }..end].to_string());
            }
            i = (end + 1).min(b.len());
            text_start = i;
            continue;
        }
        // find end of tag, honouring quotes
        let mut j = i + 1;
        let mut q = 0u8;
        while j < b.len() {
            let c = b[j];
            if q != 0 {
                if c == q {
                    q = 0;
                }
            } else if c == b'"' || c == b'\'' {
                // only treat as quote when inside an attribute value position
                if j > 0 && (b[j - 1] == b'=' || b[j - 1].is_ascii_whitespace() && s[..j].trim_end().ends_with('=')) {
                    q = c;
                }
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        let inner = &s[i + 1..j.min(b.len())];
        i = (j + 1).min(b.len());
        text_start = i;
        if let Some(name) = inner.strip_prefix('/') {
            let tag: String = name.trim().split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
            if tag == "br" {
                p.ready("");
                p.add("br".into(), vec![], String::new());
                continue;
            }
            if tag == "p" && p.open_index("p", &["table", "td", "th", "button"]).is_none() {
                p.ready("");
                p.add("p".into(), vec![], String::new());
                continue;
            }
            if let Some(ix) = p.open_index(&tag, &["#doc"]) {
                // don't let a stray end tag close outer table/structure we are inside of
                p.close_to(ix);
            }
            continue;
        }
        let nend = inner.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(inner.len());
        let tag = inner[..nend].to_ascii_lowercase();
        let self_close = inner.trim_end().ends_with('/');
        let attrs = parse_attrs(&inner[nend..]);
        if matches!(tag.as_str(), "html" | "body" | "head") {
            // merge into a single element of that kind
            if let Some(n) = p.has(&tag) {
                for (k, v) in attrs {
                    if !p.nodes[n].attrs.iter().any(|(a, _)| *a == k) {
                        if k == "class" {
                            p.nodes[n].classes = v.split_whitespace().map(|s| s.to_string()).collect();
                        }
                        p.nodes[n].attrs.push((k, v));
                    }
                }
                continue;
            }
            if tag == "body" {
                if let Some(ix) = p.open_index("head", &[]) {
                    p.close_to(ix);
                }
            }
        }
        p.implied_close(&tag);
        p.ready(&tag);
        let id = p.add(tag.clone(), attrs, String::new());
        if VOID.contains(&tag.as_str()) || (self_close && (tag == "svg" || tag == "path" || p.stack.iter().any(|&n| p.nodes[n].tag == "svg"))) {
            continue;
        }
        if RAW.contains(&tag.as_str()) {
            let close = format!("</{tag}");
            let end = find_ci(&s[i..], &close).map(|e| i + e).unwrap_or(b.len());
            let raw = &s[i..end];
            let txt = if tag == "textarea" || tag == "title" { decode_entities(raw) } else { raw.to_string() };
            if !txt.is_empty() {
                p.stack.push(id);
                p.text(&txt);
                p.stack.pop();
            }
            i = s[end..].find('>').map(|e| end + e + 1).unwrap_or(b.len());
            text_start = i;
            continue;
        }
        p.stack.push(id);
    }
    let t = decode_entities(&s[text_start..]);
    p.text(&t);
    if p.has("body").is_none() && p.has("frameset").is_none() {
        p.stack.truncate(1);
        p.ready("");
    }
    finish(p.nodes)
}

/// A document from its nodes, with the sibling positions for :first-child / :last-child filled in.
pub fn finish(mut nodes: Vec<Node>) -> Doc {
    for n in 0..nodes.len() {
        let kids = std::mem::take(&mut nodes[n].children);
        let elem = |k: &&usize| !nodes[**k].tag.is_empty() && !nodes[**k].tag.starts_with('#');
        let elems: Vec<usize> = kids.iter().filter(elem).copied().collect();
        for (ix, &e) in elems.iter().enumerate() {
            nodes[e].elem_index = ix;
            nodes[e].elem_count = elems.len();
        }
        nodes[n].children = kids;
    }
    Doc { nodes, smuggled: vec![], scripted: false }
}

/// A new node under `parent`.
pub fn add(nodes: &mut Vec<Node>, parent: usize, tag: String, attrs: Vec<(String, String)>, text: String) -> usize {
    let classes = attrs.iter().find(|(k, _)| k == "class").map(|(_, v)| v.split_whitespace().map(|s| s.to_string()).collect()).unwrap_or_default();
    let id = nodes.len();
    nodes.push(Node { tag, attrs, text, parent: (id > 0).then_some(parent), children: vec![], classes, elem_index: 0, elem_count: 0 });
    if id > 0 {
        nodes[parent].children.push(id);
    }
    id
}
