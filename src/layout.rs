// Where everything on a page goes: boxes, lines, columns and tables.
// Places are relative to the border box of the nearest box around that is not inline.
use crate::css::{self, Len, Pseudo, Rule, Sheet, VIEW_H, view_w};
use crate::page::Doc;
use crate::style::{self, Edge, K, Style, Values, blockish, is_elem};
use crate::text::{self, Fonts, Glyph};
use std::rc::Rc;

pub const NONE: usize = usize::MAX;

#[derive(Clone, Debug)]
pub enum Kind {
    Block, // its display says how what is inside is arranged
    Inline,
    Text(Rc<str>),
    Break,
    Pic(Pic),
}

/// Things with a size of their own.
#[derive(Clone, Debug)]
pub enum Pic {
    Url(Rc<str>),
    Svg,
    Check(bool, bool), // round or not, chosen or not
    Bar(f32, bool),    // how full, and whether it has a handle
    Lost,              // stands beside the words of a picture that didn't come
    Empty,
}

pub struct Bx {
    pub style: Rc<Style>,
    pub node: usize,
    pub up: usize,
    pub kids: Vec<usize>,
    pub kind: Kind,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub pad: [f32; 4],
    pub rim: [f32; 4],
    pub lines: Vec<Line>,
    pub edges: Option<[Edge; 4]>, // what is left of the borders where table cells share them
    pub mark: Option<(K, i32)>,
    pub look: Option<Rc<Style>>, // of that mark, where the page says so
    pub natural: [Option<f32>; 3], // width, height, and one divided by the other
    cover: (usize, usize), // columns and rows a table cell takes up
    sink: f32,             // how far down its letters go to line up with its neighbors'
    mid: bool,
    auto: (Option<f32>, Option<f32>),
    alt: Option<Rc<str>>,  // what stands in for a picture that doesn't come
    subs: [Option<Tracks>; 2], // the columns and rows a grid shares with the one around it
    rows: Vec<f32>,        // how high the rows of a grid came out
    items: Option<Rc<Vec<Item>>>,
    spans: [Option<(f32, f32)>; 2],
    seen: Vec<(Ask, Out)>,
    last: Option<(Ask, Out)>,
}

/// The sizes of the tracks (NAN: as big as what is inside) and the room between them.
type Tracks = (Vec<f32>, f32);

/// Text in one look.
pub struct Run {
    pub style: Rc<Style>,
    pub node: usize,
    pub up: usize, // the box it is in
    pub glyphs: Vec<Glyph>,
}

pub struct Line {
    pub y: f32,
    pub h: f32,
    pub base: f32,
    pub frags: Vec<Frag>,
}

#[derive(Clone, Copy, Debug)]
pub struct Frag {
    pub x: f32,
    pub y: f32, // of text: where the letters stand
    pub w: f32,
    pub h: f32,
    pub what: What,
}

#[derive(Clone, Copy, Debug)]
pub enum What {
    Text { run: usize, from: usize, to: usize, wider: f32 }, // every space is this much wider
    Rim { b: usize, first: bool, last: bool },               // the stretch of an inline box on this line
    Atom(usize),
}

#[derive(Clone, Copy, Debug)]
enum Item {
    Word { run: usize, from: usize, to: usize, end: usize, w: f32, gap: f32, cut: bool },
    Open(usize),
    Close(usize),
    Atom(usize, bool),
    Br,
    Float(usize),
    Abs(usize),
}

/// The room a box gets, and what is already decided about it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ask {
    cw: f32,
    ch: Option<f32>,
    w: Option<f32>,
    h: Option<f32>,
    fit: bool,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Out {
    w: f32,
    h: f32,
    base: Option<f32>, // where the letters of its first and last line stand
    end: Option<f32>,
    bottom: Gap,
    through: bool,
}

#[derive(Default)]
struct Inner {
    h: f32,
    base: Option<f32>,
    end: Option<f32>,
    left: Gap,
    empty: bool,
}

/// Margins that fall together: the largest, and the most negative.
#[derive(Clone, Copy, Default, Debug)]
struct Gap(f32, f32);

impl Gap {
    fn of(x: f32) -> Gap {
        Gap(x.max(0.0), x.min(0.0))
    }
    fn join(self, o: Gap) -> Gap {
        Gap(self.0.max(o.0), self.1.min(o.1))
    }
    fn sum(self) -> f32 {
        self.0 + self.1
    }
}

/// Floats, and where the content of the box at hand starts among them.
#[derive(Default)]
struct Flow {
    all: Vec<(bool, [f32; 4])>, // right or left; left, top, right, bottom
    x: f32,
    y: f32,
}

impl Flow {
    fn free(&self, y: f32, h: f32, mut a: f32, mut z: f32) -> (f32, f32) {
        for (right, r) in &self.all {
            if r[1] < y + h.max(0.01) && r[3] > y + 0.01 && r[2] > r[0] {
                if *right { z = z.min(r[0]) } else { a = a.max(r[2]) }
            }
        }
        (a, z)
    }

    fn next(&self, y: f32) -> Option<f32> {
        self.all.iter().map(|f| f.1[3]).filter(|b| *b > y + 0.01).min_by(f32::total_cmp)
    }

    /// Where something fits, at `y` or under the floats in its way.
    fn slot(&self, mut y: f32, w: f32, h: f32, a: f32, z: f32) -> (f32, f32, f32) {
        loop {
            let (l, r) = self.free(y, h, a, z);
            if r - l >= w - 0.01 || (l, r) == (a, z) {
                return (y, l, r);
            }
            match self.next(y) {
                Some(n) => y = n,
                None => return (y, l, r),
            }
        }
    }

    fn below(&self, side: K) -> f32 {
        let hit = |right: bool| side == K::Both || right == (side == K::Right);
        self.all.iter().filter(|f| hit(f.0)).fold(f32::MIN, |a, f| a.max(f.1[3]))
    }
}

pub struct Tree {
    pub all: Vec<Bx>,
    pub runs: Vec<Run>,
    pub fonts: Fonts,
    /// what is not shown: the element, the box it would be in, and how many others come before it there
    pub hidden: Vec<(usize, usize, usize)>,
    pub height: f32,
}

// ---------- from elements to boxes ----------

fn flexy(display: K) -> bool {
    matches!(display, K::Flex | K::InlineFlex | K::Grid | K::InlineGrid)
}

struct Build<'a> {
    doc: &'a Doc,
    sheet: &'a Sheet,
    ua: Sheet,
    t: Tree,
    depth: u32,
    counts: Vec<(String, i32, u32)>, // each with how deep it was started
}

pub fn build(doc: &Doc, sheet: &Sheet) -> Tree {
    let mut ua = Sheet::default();
    ua.full = true;
    ua.add_css(crate::goods::text(crate::goods::UA));
    let t = Tree { all: vec![], runs: vec![], fonts: Fonts::new(&sheet.faces), hidden: vec![], height: 0.0 };
    let mut b = Build { doc, sheet, ua, t, depth: 0, counts: vec![] };
    let mut root = Style { display: K::Block, ..Style::root() };
    root.settle();
    let root = Rc::new(root);
    b.t.add(NONE, NONE, Kind::Block, root.clone());
    for &k in &doc.nodes[0].children {
        b.elem(k, 0, &root);
    }
    b.fix(0);
    b.t
}

impl Build<'_> {
    fn full(&self, u: &str) -> Rc<str> {
        let page = self.sheet.page.as_ref().filter(|_| !u.starts_with("data:"));
        page.and_then(|p| p.join(u)).map_or(u.into(), |u| u.to_string().into())
    }

    fn look(&self, i: usize, up: &Style, which: Pseudo, rules: &[&Rule]) -> Option<Style> {
        let n = &self.doc.nodes[i];
        let (values, vars) = style::declared(self.doc, self.sheet, i, which, rules, &up.vars);
        let mut all: Values = vec![];
        for r in style::rules(self.doc, &self.ua, i).iter().filter(|r| r.sel.pseudo == which) {
            all.extend(r.decls.iter().map(|d| (d.prop, d.value.clone())));
        }
        let own = all.len();
        if which == Pseudo::None {
            self.hints(i, &mut all);
        }
        all.extend(values);
        // (`all` takes back what was said before it; to `revert` is to keep what the browser itself says)
        if let Some(k) = all.iter().rposition(|(p, _)| *p == "all") {
            let back = all[k].1.starts_with("revert");
            all.drain(if back { own..k + 1 } else { 0..k });
        }
        if all.is_empty() && which != Pseudo::None {
            return None;
        }
        let mut s = up.child();
        s.vars = vars;
        // what the others are measured against goes first
        let first = |p: &str| p.starts_with("font") || p == "color" || p == "all";
        let font = all.iter().rposition(|(p, _)| *p == "font").unwrap_or(0);
        for (p, v) in all.iter().filter(|(p, _)| first(p)) {
            s.apply(p, v, up);
        }
        // (browsers set the one family `monospace` smaller, unless told a size)
        let mono = |s: &Style| &*s.family == "monospace";
        if mono(&s) != mono(up) && !s.fixed && !all.iter().any(|(p, v)| p.starts_with("font-size") && &**v != "inherit") {
            s.size *= if mono(&s) { 13.0 / 16.0 } else { 16.0 / 13.0 };
        }
        if n.tag == "html" {
            s.rem = s.size;
        }
        for (k, (p, v)) in all.iter().enumerate() {
            if !first(p) && !(*p == "line-height" && k < font) {
                s.apply(p, v, up);
            }
        }
        s.settle();
        Some(s)
    }

    /// What attributes say about looks, as old pages do it.
    fn hints(&self, i: usize, out: &mut Values) {
        let n = &self.doc.nodes[i];
        let tag = n.tag.as_str();
        let size = |v: &str| -> Option<Rc<str>> {
            let v = v.trim();
            let end = v.bytes().position(|c| !c.is_ascii_digit() && c != b'.').unwrap_or(v.len());
            (end > 0).then(|| format!("{}{}", &v[..end], if v[end..].starts_with('%') { "%" } else { "px" }).into())
        };
        let color = |v: &str| -> Rc<str> { if css::parse_color(v).is_some() { v.into() } else { format!("#{v}").into() } };
        let sized = matches!(tag, "img" | "video" | "canvas" | "iframe" | "embed" | "object" | "table" | "td" | "th" | "tr" | "col" | "hr" | "input");
        for (k, v) in &n.attrs {
            let mut set = |p: &'static str, v: Option<Rc<str>>| out.extend(v.map(|v| (p, v)));
            match k.as_str() {
                "width" if sized => set("width", size(v)),
                "height" if sized => set("height", size(v)),
                "width" | "height" if tag == "svg" => {
                    let v = if css::num(v).is_some() && !v.contains('%') { format!("{v}px") } else { v.clone() };
                    set(if k == "width" { "width" } else { "height" }, Some(v.into()));
                }
                "bgcolor" => set("background-color", Some(color(v))),
                "text" if tag == "body" => set("color", Some(color(v))),
                "color" if tag == "font" => set("color", Some(color(v))),
                "face" if tag == "font" => set("font-family", Some(v.as_str().into())),
                "size" if tag == "font" => {
                    let k = v.trim().parse::<i32>().map_or(3, |x| if v.contains(['+', '-']) { 3 + x } else { x }).clamp(1, 7);
                    set("font-size", Some(["10px", "13px", "16px", "18px", "24px", "32px", "48px"][k as usize - 1].into()));
                }
                "align" => {
                    let v = v.to_ascii_lowercase();
                    match (tag, v.as_str()) {
                        ("table", "center") => set("margin", Some("0 auto".into())),
                        ("table" | "img" | "iframe", "left" | "right") => set("float", Some(v.into())),
                        ("img", _) => set("vertical-align", Some(v.into())),
                        ("table" | "hr", _) => {}
                        (_, "center" | "middle") => set("text-align", Some("-webkit-center".into())),
                        _ => set("text-align", Some(v.into())),
                    }
                }
                "valign" => set("vertical-align", Some(v.to_ascii_lowercase().into())),
                "nowrap" => set("white-space", Some("nowrap".into())),
                "cellspacing" => set("border-spacing", size(v)),
                "border" if tag == "table" && v != "0" => set("border", Some(format!("{} outset gray", size(v).unwrap_or("1px".into())).into())),
                _ if tag == "svg" => out.extend(crate::svg::look(k, v)),
                "type" if matches!(tag, "ol" | "li") => {
                    let kind = [("a", "lower-alpha"), ("A", "upper-alpha"), ("i", "lower-roman"), ("I", "upper-roman")];
                    set("list-style-type", kind.iter().find(|x| x.0 == v).map(|x| x.1.into()));
                }
                _ => {}
            }
        }
        if matches!(tag, "td" | "th") {
            let table = std::iter::successors(n.parent, |&p| self.doc.nodes[p].parent).find(|&p| self.doc.nodes[p].tag == "table");
            if let Some(t) = table.map(|t| &self.doc.nodes[t]) {
                out.extend(t.attr("cellpadding").and_then(size).map(|v| ("padding", v)));
                if t.attr("border").is_some_and(|b| b != "0") {
                    out.push(("border", "1px inset gray".into()));
                }
            }
        }
    }

    fn elem(&mut self, i: usize, up: usize, ps: &Rc<Style>) {
        let doc = self.doc;
        let n = &doc.nodes[i];
        if n.tag.is_empty() {
            self.words(i, up, ps, &n.text);
            return;
        }
        if !is_elem(n) || self.depth > 250 {
            return;
        }
        let rules = style::rules(doc, self.sheet, i);
        let Some(mut s) = self.look(i, ps, Pseudo::None, &rules) else { return };
        if s.display == K::None {
            let at = self.t.all[up].kids.len();
            self.t.hidden.push((i, up, at));
            return;
        }
        self.count(&s);
        if flexy(self.t.all[up].style.display) && !s.out_of_flow() && s.display != K::Contents {
            (s.display, s.float) = (blockish(s.display), K::None);
        }
        let tag = n.tag.as_str();
        let value = || n.attr("data-ne-value").or(n.attr("value")).unwrap_or("");
        let on = || (n.attr("data-ne-checked").is_some() || n.attr("checked").is_some()) && n.attr("data-ne-unchecked").is_none();
        let num = |k: &str| n.attr(k).and_then(|v| css::real(v.trim().trim_end_matches("px")));
        let (mut pic, mut natural, mut auto, mut shown) = (None, [None; 3], (None, None), None);
        match tag {
            "br" => {
                self.t.add(i, up, Kind::Break, Rc::new(s));
                return;
            }
            "wbr" => {
                self.words(NONE, up, ps, "\u{200b}");
                return;
            }
            "img" => {
                let (w, h) = (num("width"), num("height"));
                natural[2] = w.zip(h).filter(|(w, h)| w * h > 0.0).map(|(w, h)| w / h);
                match source(doc, i) {
                    Some(u) => pic = Some(Pic::Url(self.full(&u))),
                    None => shown = n.attr("alt"),
                }
            }
            "svg" => {
                let shape = crate::image::drawn(&|k| n.attr(k).or(n.attr(&k.to_ascii_lowercase())).filter(|_| k == "viewBox").map(|v| v.to_string()))[2];
                natural = if shape.is_some() { [None, None, shape] } else { [Some(300.0), Some(150.0), None] };
                pic = Some(Pic::Svg);
            }
            "video" | "canvas" | "iframe" | "embed" | "object" | "audio" => {
                let (w, h) = (num("width").unwrap_or(300.0), num("height").unwrap_or(if tag == "audio" { 54.0 } else { 150.0 }));
                natural = [Some(w), Some(h), (w * h > 0.0 && matches!(tag, "video" | "canvas")).then(|| w / h)];
                let poster = n.attr("poster").filter(|p| !p.is_empty());
                pic = Some(poster.map_or(Pic::Empty, |p| Pic::Url(self.full(p))));
            }
            "progress" | "meter" => {
                let max = num("max").unwrap_or(1.0);
                natural = [Some(10.0 * s.size), Some(s.size), None];
                pic = Some(Pic::Bar(num("value").map_or(0.0, |v| v / max), false));
            }
            "input" => match n.attr("type").unwrap_or("text").to_ascii_lowercase().as_str() {
                k @ ("checkbox" | "radio") => {
                    natural = [Some(13.0), Some(13.0), None];
                    pic = Some(Pic::Check(k == "radio", on()));
                }
                "range" => {
                    let (a, z) = (num("min").unwrap_or(0.0), num("max").unwrap_or(100.0));
                    natural = [Some(129.0), Some(16.0), None];
                    pic = Some(Pic::Bar(((css::real(&value()).unwrap_or((a + z) / 2.0) - a) / (z - a)).clamp(0.0, 1.0), true));
                }
                "image" => pic = Some(Pic::Url(self.full(n.attr("src").unwrap_or("")))),
                "color" => auto = (Some(44.0), Some(23.0)),
                "file" => shown = Some("Choose File  No file chosen"),
                k @ ("submit" | "reset" | "button") => {
                    shown = Some(if !value().is_empty() || k == "button" { value() } else if k == "submit" { "Submit" } else { "Reset" });
                }
                k => {
                    auto.0 = Some(num("size").unwrap_or(20.0) * 0.441 * s.size + 2.05 * s.size);
                    let v = value();
                    shown = Some(v);
                    s.white = K::Pre;
                    s.over = (K::Hidden, K::Hidden);
                    if v.is_empty() {
                        self.hint(i, up, s, &rules, auto, n.attr("placeholder").unwrap_or(""));
                        return;
                    }
                    if k == "password" {
                        let dots = "•".repeat(v.chars().count());
                        let b = self.t.add(i, up, Kind::Block, Rc::new(s));
                        (self.t.all[b].auto, self.t.all[b].mid) = (auto, true);
                        self.words(NONE, b, &self.t.all[b].style.clone(), &dots);
                        return;
                    }
                }
            },
            "textarea" => {
                auto = (Some(num("cols").unwrap_or(20.0) * 0.6 * s.size + 17.0), Some(num("rows").unwrap_or(2.0) * s.line_px(1.15 * s.size)));
                let typed = n.attr("data-ne-value");
                let text = typed.map(|t| t.to_string()).unwrap_or_else(|| n.children.iter().map(|&c| doc.nodes[c].text.as_str()).collect());
                if text.is_empty() {
                    self.hint(i, up, s, &rules, auto, n.attr("placeholder").unwrap_or(""));
                } else {
                    let s = Rc::new(s);
                    let b = self.t.add(i, up, Kind::Block, s.clone());
                    self.t.all[b].auto = auto;
                    self.words(NONE, b, &s, &text);
                }
                return;
            }
            "select" => {
                let (mut all, mut stack) = (vec![], vec![i]);
                while let Some(k) = stack.pop() {
                    let o = &doc.nodes[k];
                    if o.tag == "option" {
                        all.push((o.attr("label").map_or_else(|| crate::page::text_of(doc, k), |l| l.into()), o));
                    } else {
                        stack.extend(o.children.iter().rev());
                    }
                }
                let has = |o: &crate::page::Node, k: &str| o.attr(k).is_some();
                let pick = all.iter().find(|(_, o)| has(o, "data-ne-selected")).or(all.iter().find(|(_, o)| has(o, "selected") && !has(o, "data-ne-unselected"))).or(all.first());
                let text = pick.map_or(String::new(), |o| o.0.clone());
                s.white = K::NoWrap;
                s.over = (K::Hidden, K::Hidden);
                s.display = if s.display == K::Inline { K::InlineBlock } else { s.display };
                let wide = all.iter().map(|(t, _)| self.t.fonts.shape(&s, t).iter().map(|g| g.adv).sum::<f32>()).fold(0.0, f32::max);
                let s = Rc::new(s);
                let b = self.t.add(i, up, Kind::Block, s.clone());
                (self.t.all[b].auto, self.t.all[b].mid) = ((Some(wide + if s.bare { 0.0 } else { 17.0 }), None), true);
                self.t.all[b].mark = (!s.bare).then_some((K::Down, 0));
                self.words(NONE, b, &s, &text);
                return;
            }
            _ => {}
        }
        if let Some(p) = pic {
            if s.display == K::Inline {
                s.display = K::InlineBlock;
            }
            let b = self.t.add(i, up, Kind::Pic(p), Rc::new(s));
            self.t.all[b].natural = natural;
            self.t.all[b].alt = n.attr("alt").filter(|_| tag == "img").map(|a| a.trim().into());
            return;
        }
        if s.display == K::Contents {
            let s = Rc::new(s);
            self.inside(i, up, &s, &rules);
            return;
        }
        let kind = if s.display == K::Inline { Kind::Inline } else { Kind::Block };
        let s = Rc::new(s);
        let b = self.t.add(i, up, kind, s.clone());
        self.t.all[b].auto = auto;
        self.t.all[b].mid = matches!(tag, "button" | "input");
        let many = |k: &str| num(k).map_or(1, |x| (x as usize).clamp(1, 1000));
        self.t.all[b].cover = if matches!(tag, "td" | "th") { (many("colspan"), many("rowspan")) } else { (many("span"), 1) };
        if s.display == K::ListItem && s.marker != K::None {
            let list = n.parent.map(|p| &doc.nodes[p]);
            let mut at = list.and_then(|l| l.attr("start")).and_then(|v| v.trim().parse().ok()).unwrap_or(1);
            for &k in list.map_or(&[][..], |l| &l.children) {
                let o = &doc.nodes[k];
                if o.tag == "li" {
                    at = o.attr("value").and_then(|v| v.trim().parse().ok()).unwrap_or(at);
                    if k == i {
                        break;
                    }
                    at += 1;
                }
            }
            let look = if rules.iter().any(|r| r.sel.pseudo == Pseudo::Marker) { self.look(i, &s, Pseudo::Marker, &rules).map(Rc::new) } else { None };
            let gone = look.as_ref().is_some_and(|l| l.display == K::None || l.content.as_deref() == Some("\"\""));
            if gone {
            } else if s.inside || tag == "summary" {
                let t = numeral(s.marker, at) + " ";
                self.words(NONE, b, look.as_ref().unwrap_or(&s), &t);
            } else {
                self.t.all[b].mark = Some((s.marker, at));
                self.t.all[b].look = look;
            }
        }
        match shown {
            Some(t) => self.words(NONE, b, &s, t),
            None => self.inside(i, b, &s, &rules),
        }
        self.fix(b);
    }

    /// An empty field shows what it is for.
    fn hint(&mut self, i: usize, up: usize, s: Style, rules: &[&Rule], auto: (Option<f32>, Option<f32>), text: &str) {
        let look = self.look(i, &s, Pseudo::Placeholder, rules).unwrap_or(s.plain(K::Inline));
        let b = self.t.add(i, up, Kind::Block, Rc::new(s));
        (self.t.all[b].auto, self.t.all[b].mid) = (auto, auto.1.is_none());
        let look = Rc::new(Style { display: K::Inline, ..look });
        let k = self.t.add(NONE, b, Kind::Inline, look.clone());
        self.words(NONE, k, &look, if text.is_empty() { "\u{200b}" } else { text });
    }

    fn inside(&mut self, i: usize, b: usize, s: &Rc<Style>, rules: &[&Rule]) {
        self.depth += 1;
        let n = &self.doc.nodes[i];
        self.pseudo(i, b, s, rules, Pseudo::Before);
        let shut = n.tag == "details" && n.attr("open").is_none();
        let first = n.children.iter().find(|&&c| self.doc.nodes[c].tag == "summary");
        // (in browsers something hidden stands between these and what is inside, so less is handed on)
        let between = matches!(&*n.tag, "details" | "summary") && s.border_box;
        let over = if between { Rc::new(Style { border_box: false, ..(**s).clone() }) } else { s.clone() };
        for &c in &n.children {
            if !shut || Some(&c) == first {
                self.elem(c, b, &over);
            } else if is_elem(&self.doc.nodes[c]) {
                let at = self.t.all[b].kids.len();
                self.t.hidden.push((c, b, at));
            }
        }
        if shut && first.is_some() {
            // (what is folded away still keeps the margin above it inside)
            self.t.add(NONE, b, Kind::Block, Rc::new(s.plain(K::FlowRoot)));
        }
        self.pseudo(i, b, s, rules, Pseudo::After);
        self.depth -= 1;
        self.counts.retain(|c| c.2 <= self.depth);
    }

    /// Starts counters and moves them on.
    fn count(&mut self, s: &Style) {
        for (k, v) in s.counts.iter().enumerate().filter(|x| !x.1.is_empty() && &**x.1 != "none") {
            let mut w = css::words(v).into_iter().peekable();
            while let Some(name) = w.next() {
                let by = w.next_if(|n| n.parse::<i32>().is_ok()).and_then(|n| n.parse().ok());
                let at = self.counts.iter().rposition(|c| c.0 == name && (k == 1 || c.2 == self.depth));
                let at = at.unwrap_or_else(|| {
                    self.counts.push((name.into(), 0, self.depth));
                    self.counts.len() - 1
                });
                let c = &mut self.counts[at].1;
                *c = if k == 1 { c.wrapping_add(by.unwrap_or(1)) } else { by.unwrap_or(0) };
            }
        }
    }

    /// `counter(name)`, or all of that name with something in between.
    fn counted(&self, args: &str, all: bool) -> String {
        let a = css::split(args, b',');
        let kind = a.get(1 + all as usize).and_then(|k| style::kw(k.trim())).unwrap_or(K::Decimal);
        let of = self.counts.iter().filter(|c| a.first().is_some_and(|n| n.trim() == c.0)).map(|c| numeral(kind, c.1).trim_end_matches('.').to_string());
        let mut of: Vec<String> = of.collect();
        if of.is_empty() {
            of.push(numeral(kind, 0).trim_end_matches('.').into());
        }
        if all { of.join(&a.get(1).map_or(String::new(), |s| css::unquote(s))) } else { of.pop().unwrap_or_default() }
    }

    /// Text that the style sheet adds.
    fn pseudo(&mut self, i: usize, up: usize, ps: &Rc<Style>, rules: &[&Rule], which: Pseudo) {
        if self.doc.nodes[i].tag != "q" && !rules.iter().any(|r| r.sel.pseudo == which) {
            return;
        }
        let Some(mut s) = self.look(i, ps, which, rules) else { return };
        let (Some(content), true) = (s.content.clone(), s.display != K::None) else { return };
        self.count(&s);
        if flexy(self.t.all[up].style.display) && !s.out_of_flow() {
            (s.display, s.float) = (blockish(s.display), K::None);
        }
        let kind = if s.display == K::Inline { Kind::Inline } else { Kind::Block };
        let s = Rc::new(s);
        let b = self.t.add(NONE, up, kind, s.clone());
        for w in css::words(&content) {
            let arg = |name: &str| w.strip_prefix(name)?.strip_suffix(')');
            if w == "/" {
                break;
            } else if w.starts_with(['"', '\'']) {
                self.words(NONE, b, &s, &css::unquote(w));
            } else if let Some(a) = arg("attr(") {
                let v = self.doc.nodes[i].attr(a.split([',', ' ']).next().unwrap_or("")).unwrap_or("").to_string();
                self.words(NONE, b, &s, &v);
            } else if let Some(a) = arg("counter(") {
                self.words(NONE, b, &s, &self.counted(a, false));
            } else if let Some(a) = arg("counters(") {
                self.words(NONE, b, &s, &self.counted(a, true));
            } else if let Some(u) = arg("url(") {
                let inner = s.plain(K::InlineBlock);
                self.t.add(NONE, b, Kind::Pic(Pic::Url(css::unquote(u).into())), Rc::new(inner));
            } else if let Some(k) = ["open-quote", "close-quote"].iter().position(|q| *q == w) {
                self.words(NONE, b, &s, ["“", "”"][k]);
            }
        }
        self.fix(b);
    }

    fn words(&mut self, node: usize, up: usize, s: &Rc<Style>, t: &str) {
        if !t.is_empty() {
            self.t.add(node, up, Kind::Text(t.into()), s.clone());
        }
    }

    /// Puts boxes of their own around what can't stand where it is.
    fn fix(&mut self, b: usize) {
        let s = self.t.all[b].style.clone();
        let kids = self.t.all[b].kids.clone();
        let blank = |t: &Tree, k: usize| matches!(&t.all[k].kind, Kind::Text(x) if x.trim_matches([' ', '\n', '\t', '\r', '\x0c']).is_empty());
        let d = |t: &Tree, k: usize| if t.boxy(k) { t.all[k].style.display } else { K::Inline };
        let group = |d: K| matches!(d, K::Body | K::Head | K::Foot);
        // (which kids may stand here as they are, and what goes around the rest)
        let (ok, wrap): (Box<dyn Fn(&Tree, usize) -> bool>, K) = match s.display {
            d if flexy(d) => (Box::new(|t, k| t.boxy(k)), K::Block),
            K::Table | K::InlineTable => (Box::new(move |t, k| group(d(t, k)) || matches!(d(t, k), K::Row | K::Caption | K::Col | K::Cols)), K::Row),
            x if group(x) => (Box::new(move |t, k| d(t, k) == K::Row), K::Row),
            K::Row => (Box::new(move |t, k| d(t, k) == K::Cell), K::Cell),
            _ => {
                let t = &self.t;
                let loose = kids.iter().any(|&k| matches!(d(t, k), K::Row | K::Cell) || group(d(t, k)));
                if loose {
                    (Box::new(move |t, k| !(matches!(d(t, k), K::Row | K::Cell) || group(d(t, k)))), K::Table)
                } else if kids.iter().any(|&k| t.blocky(k)) {
                    if matches!(t.all[b].kind, Kind::Inline) {
                        // a block inside a line of text: the box around both becomes a block too
                        self.t.all[b].kind = Kind::Block;
                        let m = &mut *Rc::make_mut(&mut self.t.all[b].style);
                        (m.display, m.w, m.h) = (K::Block, Len::Auto, Len::Auto);
                        (m.margin[0], m.margin[2]) = (Len::ZERO, Len::ZERO);
                    }
                    (Box::new(|t, k| t.blocky(k) || t.away(k)), K::Block)
                } else {
                    return;
                }
            }
        };
        let flexy = flexy(s.display);
        let (mut out, mut k): (Vec<usize>, usize) = (vec![], 0);
        let mut renamed: Vec<(usize, usize)> = vec![];
        while k < kids.len() {
            renamed.push((k, out.len()));
            let t = &mut self.t;
            if ok(t, kids[k]) {
                out.push(kids[k]);
                k += 1;
                continue;
            }
            // (the parts of a table stay together whatever spaces are between them)
            let end = k + kids[k..].iter().take_while(|&&x| !ok(t, x) || wrap == K::Table && blank(t, x)).count();
            let keep = s.keeps() && !flexy && wrap == K::Block;
            if kids[k..end].iter().any(|&x| keep || !blank(t, x)) {
                let id = t.add(NONE, b, Kind::Block, Rc::new(s.plain(wrap)));
                t.all[b].kids.pop();
                for &x in &kids[k..end] {
                    t.all[x].up = id;
                }
                t.all[id].kids = kids[k..end].to_vec();
                out.push(id);
                if wrap != K::Block {
                    self.fix(id);
                }
            }
            k = end;
        }
        let t = &mut self.t;
        for h in t.hidden.iter_mut().filter(|h| h.1 == b) {
            h.2 = renamed.iter().rev().find(|r| r.0 <= h.2).map_or(0, |r| r.1);
        }
        t.all[b].kids = out;
        if wrap == K::Table {
            self.fix(b); // (now with a table among the rest)
        }
    }
}

/// The picture of an `img`: the smallest one offered that is sharp enough.
fn source(doc: &Doc, i: usize) -> Option<String> {
    let n = &doc.nodes[i];
    let sharp = 1.0;
    let pick = |set: &str, sizes: &str| -> Option<String> {
        let u = css::Units { em: 16.0, rem: 16.0, line: 20.0, zero: 9.0 };
        let slot = css::split(sizes, b',').into_iter().find_map(|one| {
            let w = css::words(one);
            let l = css::len(w.last()?, &u)?.at(Some(view_w()))?;
            let cond = one[..one.rfind(w.last()?)?].trim();
            (cond.is_empty() || css::media_applies(cond)).then_some(l)
        }).unwrap_or(view_w());
        let mut best: Option<(f32, &str)> = None;
        for one in set.split(", ").flat_map(|p| p.split(",\n")) {
            let mut w = one.split_whitespace();
            let Some(url) = w.next() else { continue };
            let d = w.next().map_or(1.0, |d| {
                let n = css::real(&d[..d.len() - d.chars().next_back().map_or(0, |c| c.len_utf8())]).unwrap_or(1.0);
                if d.ends_with('w') { n / slot.max(1.0) } else { n }
            });
            let better = match best {
                None => true,
                Some((b, _)) => if b < sharp { d > b } else { d >= sharp && d < b },
            };
            if better {
                best = Some((d, url.trim_end_matches(',')));
            }
        }
        best.map(|b| b.1.to_string())
    };
    if let Some(p) = n.parent.filter(|&p| doc.nodes[p].tag == "picture") {
        for &c in &doc.nodes[p].children {
            let s = &doc.nodes[c];
            if c == i {
                break;
            }
            let fine = s.tag == "source"
                && s.attr("media").is_none_or(css::media_applies)
                && s.attr("type").is_none_or(|t| matches!(t, "image/webp" | "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/svg+xml"));
            if let (true, Some(set)) = (fine, s.attr("srcset").filter(|s| !s.trim().is_empty())) {
                if let Some(u) = pick(set, s.attr("sizes").unwrap_or("")) {
                    return Some(u);
                }
            }
        }
    }
    if let Some(u) = n.attr("srcset").and_then(|set| pick(set, n.attr("sizes").unwrap_or(""))) {
        return Some(u);
    }
    n.attr("src").filter(|s| !s.trim().is_empty()).map(|s| s.trim().to_string())
}

/// What stands before an item of a list.
pub fn numeral(kind: K, n: i32) -> String {
    let letters = |from: u8| {
        let (mut n, mut out) = (n, vec![]);
        while n > 0 {
            n -= 1;
            out.insert(0, (from + (n % 26) as u8) as char);
            n /= 26;
        }
        out.into_iter().collect::<String>()
    };
    let roman = || {
        let (mut n, mut out) = (n.clamp(0, 3999), String::new());
        for (v, s) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
            while n >= v {
                out.push_str(s);
                n -= v;
            }
        }
        out
    };
    match kind {
        K::Disc => "•".into(),
        K::Circle => "◦".into(),
        K::Square => "▪".into(),
        K::Open => "▾".into(),
        K::Closed => "▸".into(),
        K::Decimal0 => format!("{n:02}."),
        K::Alpha | K::Alpha2 => letters(b'a') + ".",
        K::ALPHA | K::ALPHA2 => letters(b'A') + ".",
        K::Roman => roman() + ".",
        K::ROMAN => roman().to_uppercase() + ".",
        K::None => String::new(),
        _ => format!("{n}."),
    }
}

// ---------- from boxes to places ----------

fn spaced(c: char) -> bool {
    matches!(c, ' ' | '\t')
}

/// Letters of scripts that write without spaces, where a line may end at any of them.
fn wide(c: char) -> bool {
    matches!(c as u32, 0x2e80..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0xff01..=0xffee | 0x20000..=0x3ffff)
}

/// Whether a line may end between two letters of a word.
fn parts(before: char, a: char, b: char) -> bool {
    match a {
        '\u{200b}' => true,
        '-' | '\u{2010}' => before.is_alphanumeric() && b.is_alphabetic(),
        '?' => b.is_alphanumeric(),
        '–' | '—' => b.is_alphanumeric(),
        _ => (wide(a) || wide(b)) && !"、。，．・：；？！）］｝」』】〉》〕ーぁぃぅぇぉっゃゅょァィゥェォッャュョ,.)!?:;”’%".contains(b) && !"（［｛「『【〈《〔(“‘".contains(a),
    }
}

impl Tree {
    fn add(&mut self, node: usize, up: usize, kind: Kind, style: Rc<Style>) -> usize {
        let b = self.all.len();
        self.all.push(Bx {
            style,
            node,
            up,
            kids: vec![],
            kind,
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            pad: [0.0; 4],
            rim: [0.0; 4],
            lines: vec![],
            edges: None,
            mark: None,
            look: None,
            natural: [None; 3],
            cover: (1, 1),
            sink: 0.0,
            mid: false,
            auto: (None, None),
            alt: None,
            subs: [None, None],
            rows: vec![],
            items: None,
            spans: [None; 2],
            seen: vec![],
            last: None,
        });
        if up != NONE {
            self.all[up].kids.push(b);
        }
        b
    }

    fn of(&self, b: usize) -> Rc<Style> {
        self.all[b].style.clone()
    }

    /// A box of its own rather than a stretch of text.
    pub fn boxy(&self, b: usize) -> bool {
        matches!(self.all[b].kind, Kind::Block | Kind::Pic(_))
    }

    /// Whether it stands on its own line.
    pub fn blocky(&self, b: usize) -> bool {
        let s = &self.all[b].style;
        let inline = matches!(s.display, K::Inline | K::InlineBlock | K::InlineFlex | K::InlineGrid | K::InlineTable | K::InlineBox);
        self.boxy(b) && !inline && !self.away(b)
    }

    /// Floated, or placed by hand (the words in such a box share its style, but not this).
    fn away(&self, b: usize) -> bool {
        let s = &self.all[b].style;
        self.boxy(b) && (s.float != K::None || s.out_of_flow())
    }

    /// Keeps its floats and margins to itself.
    fn walled(&self, b: usize) -> bool {
        let s = &self.all[b].style;
        let plain = |k: K| matches!(k, K::Visible | K::Clip);
        !matches!(s.display, K::Block | K::ListItem) || !plain(s.over.0) || !plain(s.over.1) || !matches!(self.all[b].kind, Kind::Block) || s.columns != (0, None) || self.all[b].mid
    }

    /// Whether what is inside is lines of text rather than blocks.
    fn lined(&self, b: usize) -> bool {
        let k = &self.all[b].kids;
        !k.iter().any(|&k| self.blocky(k)) && k.iter().any(|&k| !self.away(k))
    }

    fn frame(&self, b: usize, cw: f32) -> ([f32; 4], [f32; 4]) {
        let s = &self.all[b].style;
        if matches!(s.display, K::Row | K::Body | K::Head | K::Foot | K::Col | K::Cols) {
            return ([0.0; 4], [0.0; 4]);
        }
        let edges = self.all[b].edges.as_ref().unwrap_or(&s.edge);
        let bare = s.joined && matches!(s.display, K::Table | K::InlineTable);
        (std::array::from_fn(|k| if bare { 0.0 } else { s.pad[k].or0(cw).max(0.0) }), std::array::from_fn(|k| edges[k].w))
    }

    fn margins(&self, b: usize, cw: f32) -> [f32; 4] {
        let s = &self.all[b].style;
        std::array::from_fn(|k| s.margin[k].or0(cw))
    }

    fn corner(&self, b: usize) -> (f32, f32) {
        let x = &self.all[b];
        (x.pad[3] + x.rim[3], x.pad[0] + x.rim[0])
    }

    /// The box whose corner a box counts from.
    pub fn base(&self, b: usize) -> usize {
        let mut p = self.all[b].up;
        while p != NONE && matches!(self.all[p].kind, Kind::Inline) {
            p = self.all[p].up;
        }
        p
    }

    /// Everything that counts from the corner of a box.
    pub fn within(&self, b: usize) -> Vec<usize> {
        let mut out = vec![];
        for &k in &self.all[b].kids {
            out.push(k);
            if matches!(self.all[k].kind, Kind::Inline) {
                out.extend(self.within(k));
            }
        }
        out
    }

    fn shift(&mut self, b: usize, dx: f32, dy: f32) {
        for k in self.within(b) {
            (self.all[k].x, self.all[k].y) = (self.all[k].x + dx, self.all[k].y + dy);
        }
        for l in &mut self.all[b].lines {
            l.y += dy;
            for f in &mut l.frags {
                (f.x, f.y) = (f.x + dx, f.y + dy);
            }
        }
    }

    // ---------- text ----------

    fn items(&mut self, b: usize) -> Rc<Vec<Item>> {
        if let Some(i) = &self.all[b].items {
            return i.clone();
        }
        let mut out = vec![];
        self.gather(b, &mut out, &mut (true, 0.0));
        let out = Rc::new(out);
        self.all[b].items = Some(out.clone());
        out
    }

    /// `at`: whether the last thing was a space, and how far a line of code has come (for tabs).
    fn gather(&mut self, b: usize, out: &mut Vec<Item>, at: &mut (bool, f32)) {
        let nowrap = self.all[b].style.nowrap();
        for k in self.all[b].kids.clone() {
            let s = self.of(k);
            if s.out_of_flow() && self.boxy(k) {
                out.push(Item::Abs(k));
                continue;
            }
            if s.float != K::None && self.boxy(k) {
                out.push(Item::Float(k));
                continue;
            }
            match self.all[k].kind.clone() {
                Kind::Text(t) => {
                    let t = text::cased(&t, s.case, at.0);
                    if s.keeps() || s.white == K::PreLine {
                        for (n, one) in t.split('\n').enumerate() {
                            if n > 0 {
                                out.push(Item::Br);
                                *at = (true, 0.0);
                            }
                            self.letters(k, &s, one.trim_end_matches('\r'), out, at);
                        }
                    } else {
                        self.letters(k, &s, &t, out, at);
                    }
                }
                Kind::Break => {
                    out.push(Item::Br);
                    *at = (true, 0.0);
                }
                Kind::Inline => {
                    out.push(Item::Open(k));
                    self.gather(k, out, at);
                    out.push(Item::Close(k));
                }
                _ => {
                    out.push(Item::Atom(k, !nowrap));
                    at.0 = false;
                }
            }
        }
    }

    fn letters(&mut self, k: usize, s: &Rc<Style>, t: &str, out: &mut Vec<Item>, at: &mut (bool, f32)) {
        let (keeps, nowrap) = (s.keeps(), s.nowrap());
        let mut text = String::with_capacity(t.len());
        for c in t.chars() {
            let space = matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c');
            if !space || keeps {
                text.push(c);
            } else if !at.0 {
                text.push(' ');
            }
            at.0 = space && !keeps;
        }
        let mut g = self.fonts.shape(s, &text);
        if keeps {
            let tab = s.tab * self.fonts.set(s).space;
            for g in g.iter_mut() {
                if g.c == '\t' && tab > 0.0 {
                    g.adv = tab - at.1 % tab;
                }
                at.1 += g.adv;
            }
        }
        let run = self.runs.len();
        let mut from = 0;
        while from < g.len() {
            let mut to = if nowrap { g.len() } else { from };
            while !nowrap && to < g.len() && !spaced(g[to].c) {
                to += 1;
                if to < g.len() && parts(if to > 1 { g[to - 2].c } else { ' ' }, g[to - 1].c, g[to].c) {
                    break;
                }
            }
            let mut end = to;
            while nowrap && !keeps && to > from && spaced(g[to - 1].c) {
                to -= 1;
            }
            while end < g.len() && spaced(g[end].c) {
                end += 1;
            }
            let sum = |a: usize, b: usize| g[a..b].iter().map(|g| g.adv).sum::<f32>();
            let cut = !nowrap && (end > to || to < g.len() || g[to - 1].c == '\u{200b}' || wide(g[to - 1].c));
            out.push(Item::Word { run, from, to, end, w: sum(from, to), gap: sum(to, end), cut });
            from = end;
        }
        self.runs.push(Run { style: s.clone(), node: self.all[k].node, up: self.all[k].up, glyphs: g });
    }

    fn adv(&self, run: usize, from: usize, to: usize) -> f32 {
        let w: f32 = self.runs[run].glyphs[from..to].iter().map(|g| g.adv).sum();
        (w * 64.0).ceil() / 64.0
    }

    /// The edges of an inline box at its start or end.
    fn side(&self, c: usize, k: usize, cw: f32) -> f32 {
        let s = &self.all[c].style;
        s.margin[k].or0(cw) + s.pad[k].or0(cw) + s.edge[k].w
    }

    // ---------- how wide things want to be ----------

    /// The narrowest and the widest that what is inside can use, edges included.
    fn inner_span(&mut self, b: usize) -> (f32, f32) {
        if let Some(x) = self.all[b].spans[0] {
            return x;
        }
        let s = self.of(b);
        let (pad, rim) = self.frame(b, 0.0);
        let px = pad[1] + pad[3] + rim[1] + rim[3];
        let (lo, hi) = match &self.all[b].kind {
            Kind::Pic(_) => {
                let w = self.pic(b, &Ask { cw: 300.0, ch: None, w: None, h: None, fit: true }, false).0 - px;
                let loose = |l: &Len| *l != Len::Auto && l.at(None).is_none();
                (if loose(&s.w) || loose(&s.max.0) { 0.0 } else { w }, w)
            }
            _ if self.all[b].auto.0.is_some() => {
                let w = self.all[b].auto.0.unwrap_or(0.0);
                (w, w)
            }
            _ => match s.display {
                K::Flex | K::InlineFlex => self.flex_span(b),
                K::Grid | K::InlineGrid => self.grid_span(b),
                K::Table | K::InlineTable => self.table_span(b),
                _ if self.lined(b) => self.line_span(b),
                _ => {
                    let (mut lo, mut hi, mut floats) = (0.0f32, 0.0f32, 0.0);
                    for k in self.all[b].kids.clone() {
                        let ks = self.of(k);
                        if ks.out_of_flow() {
                            continue;
                        }
                        let (a, z) = self.outer_span(k);
                        lo = lo.max(a);
                        if ks.float != K::None {
                            floats += z;
                        } else {
                            floats = if self.walled(k) { floats } else { 0.0 };
                            hi = hi.max(z + floats);
                            floats = 0.0;
                        }
                        hi = hi.max(floats);
                    }
                    (lo, hi)
                }
            },
        };
        let (n, w) = s.columns;
        let many = if n > 1 { n as f32 } else { 1.0 };
        let gap = (many - 1.0) * s.gap.1.at(None).unwrap_or(s.size);
        let up = |x: f32| (x * 64.0 - 0.1).ceil() / 64.0;
        let x = (up(lo.max(w.unwrap_or(0.0).min(hi)) * many + gap + px), up(hi * many + gap + px));
        self.all[b].spans[0] = Some(x);
        x
    }

    /// The same with its own say about its width.
    fn span(&mut self, b: usize) -> (f32, f32) {
        if let Some(x) = self.all[b].spans[1] {
            return x;
        }
        let s = self.of(b);
        let (pad, rim) = self.frame(b, 0.0);
        let px = pad[1] + pad[3] + rim[1] + rim[3];
        let extra = if s.border_box { 0.0 } else { px };
        let inner = self.inner_span(b);
        let set = |l: &Len| match l {
            Len::Min => Some(inner.0),
            Len::Max => Some(inner.1),
            l => l.at(None).map(|w| (w + extra).max(px)),
        };
        let (mut lo, mut hi) = set(&s.w).map_or(inner, |w| (w, w));
        if let Some(m) = set(&s.max.0) {
            (lo, hi) = (lo.min(m), hi.min(m));
        }
        if let Some(m) = set(&s.min.0) {
            (lo, hi) = (lo.max(m), hi.max(m));
        }
        self.all[b].spans[1] = Some((lo, hi));
        (lo, hi)
    }

    fn outer_span(&mut self, b: usize) -> (f32, f32) {
        let m = self.margins(b, 0.0);
        let (lo, hi) = self.span(b);
        (lo + m[1] + m[3], hi + m[1] + m[3])
    }

    fn line_span(&mut self, b: usize) -> (f32, f32) {
        let items = self.items(b);
        let (mut lo, mut hi, mut unit, mut line, mut gap, mut floats) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0, 0.0);
        line += self.all[b].style.indent.at(None).unwrap_or(0.0).max(0.0);
        for it in items.iter() {
            match *it {
                Item::Word { run, from, to, w, gap: g, cut, .. } => {
                    line += gap + w;
                    if matches!(self.runs[run].style.breaks, K::Anywhere | K::BreakAll) {
                        unit = self.runs[run].glyphs[from..to].iter().fold(unit, |a, g| a.max(g.adv));
                    } else {
                        unit += w;
                    }
                    gap = g;
                    if cut {
                        lo = lo.max(unit);
                        unit = 0.0;
                    }
                }
                Item::Open(c) | Item::Close(c) => {
                    let e = self.side(c, if matches!(it, Item::Open(_)) { 3 } else { 1 }, 0.0);
                    (unit, line) = (unit + e, line + e);
                }
                Item::Atom(c, cut) => {
                    let (a, z) = self.outer_span(c);
                    line += gap + z;
                    gap = 0.0;
                    if cut {
                        lo = lo.max(unit).max(a);
                        unit = 0.0;
                    } else {
                        unit += a;
                    }
                }
                Item::Br => {
                    (lo, hi) = (lo.max(unit), hi.max(line));
                    (unit, line, gap) = (0.0, 0.0, 0.0);
                }
                Item::Float(c) => {
                    let (a, z) = self.outer_span(c);
                    (lo, floats) = (lo.max(a), floats + z);
                }
                Item::Abs(_) => {}
            }
        }
        (lo.max(unit), hi.max(line) + floats)
    }

    /// The size of a picture (or the like), edges included.
    fn pic(&self, b: usize, a: &Ask, known: bool) -> (f32, f32) {
        let x = &self.all[b];
        let s = &x.style;
        let (pad, rim) = self.frame(b, if known { a.cw } else { 0.0 });
        let (px, py) = (pad[1] + pad[3] + rim[1] + rim[3], pad[0] + pad[2] + rim[0] + rim[2]);
        let (ex, ey) = if s.border_box { (px, py) } else { (0.0, 0.0) };
        let cw = known.then_some(a.cw);
        let wide = |l: &Len| l.at(cw).map(|v| (v - ex).max(0.0));
        let high = |l: &Len| l.at(a.ch).map(|v| (v - ey).max(0.0));
        let w = a.w.map(|w| (w - px).max(0.0)).or(wide(&s.w));
        let h = a.h.map(|h| (h - py).max(0.0)).or(high(&s.h));
        let [nw, nh, nr] = x.natural;
        let r = s.ratio.or(nr);
        let (mut cw, mut ch) = match (w, h) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, r.map(|r| w / r).or(nh).unwrap_or(0.0)),
            (None, Some(h)) => (r.map(|r| h * r).or(nw).unwrap_or(0.0), h),
            (None, None) => match (nw, nh, r) {
                (Some(w), Some(h), _) => (w, h),
                (Some(w), None, Some(r)) => (w, w / r),
                (None, Some(h), Some(r)) => (h * r, h),
                (None, None, Some(r)) => {
                    let m = self.margins(b, a.cw);
                    let w = (a.cw - m[1] - m[3] - px).max(0.0);
                    (w, w / r)
                }
                _ => (nw.unwrap_or(0.0), nh.unwrap_or(0.0)),
            },
        };
        // limits keep the shape where the other side is free
        let keep = |on: bool, other: f32, k: f32| if on && r.is_some() && k.is_finite() { other * k } else { other };
        if let Some(m) = wide(&s.max.0).filter(|m| cw > *m && a.w.is_none()) {
            (ch, cw) = (keep(h.is_none(), ch, m / cw), m);
        }
        if let Some(m) = high(&s.max.1).filter(|m| ch > *m && a.h.is_none()) {
            (cw, ch) = (keep(w.is_none(), cw, m / ch), m);
        }
        if let Some(m) = wide(&s.min.0).filter(|m| cw < *m && a.w.is_none()) {
            (ch, cw) = (keep(h.is_none(), ch, m / cw), m);
        }
        if let Some(m) = high(&s.min.1).filter(|m| ch < *m && a.h.is_none()) {
            (cw, ch) = (keep(w.is_none(), cw, m / ch), m);
        }
        (cw + px, ch + py)
    }

    fn width_of(&mut self, b: usize, a: &Ask) -> f32 {
        if let Some(w) = a.w {
            return w;
        }
        if matches!(self.all[b].kind, Kind::Pic(_)) {
            return self.pic(b, a, true).0;
        }
        let s = self.of(b);
        let (pad, rim) = self.frame(b, a.cw);
        let px = pad[1] + pad[3] + rim[1] + rim[3];
        let m = self.margins(b, a.cw);
        let room = a.cw - m[1] - m[3];
        let extra = if s.border_box { 0.0 } else { px };
        let fit = |me: &mut Tree| {
            let (lo, hi) = me.inner_span(b);
            hi.min(room.max(lo))
        };
        let mut set = |l: &Len| match l {
            Len::Min => Some(self.inner_span(b).0),
            Len::Max => Some(self.inner_span(b).1),
            Len::Fit => Some(fit(self)),
            l => l.at(Some(a.cw)).map(|w| (w + extra).max(px)),
        };
        let (own, max, min) = (set(&s.w), set(&s.max.0), set(&s.min.0));
        let tight = a.fit || self.all[b].auto.0.is_some() || matches!(s.display, K::Table | K::InlineTable) || self.all[b].mid;
        let mut w = match own {
            Some(w) => w,
            None => match (s.ratio, s.h.at(a.ch).or(a.h)) {
                (Some(r), Some(h)) => h * r,
                _ if tight => fit(self),
                _ => room.max(px),
            },
        };
        if let Some(m) = max {
            w = w.min(m);
        }
        if let Some(m) = min {
            w = w.max(m);
        }
        if matches!(s.display, K::Table | K::InlineTable) {
            w = w.max(self.inner_span(b).0);
        }
        w.max(px)
    }

    // ---------- blocks ----------

    /// The margin above a box, joined with the margins of what it starts with.
    fn lead(&self, b: usize, cw: f32) -> Gap {
        let s = &self.all[b].style;
        let mut g = Gap::of(s.margin[0].or0(cw));
        if self.walled(b) || s.pad[0].or0(cw) > 0.0 || s.edge[0].w > 0.0 || self.lined(b) {
            return g;
        }
        for &k in &self.all[b].kids {
            let ks = &self.all[k].style;
            if ks.out_of_flow() || ks.float != K::None {
                continue;
            }
            if ks.clear != K::None {
                break;
            }
            g = g.join(self.lead(k, cw));
            if !self.hollow(k) {
                break;
            }
            g = g.join(Gap::of(ks.margin[2].or0(cw)));
        }
        g
    }

    fn hollow(&self, b: usize) -> bool {
        let s = &self.all[b].style;
        let none = |l: &Len| l.at(None).unwrap_or(0.0) == 0.0;
        !self.walled(b)
            && !self.lined(b)
            && none(&s.pad[0])
            && none(&s.pad[2])
            && none(&s.h)
            && none(&s.min.1)
            && s.edge[0].w + s.edge[2].w == 0.0
            && self.all[b].kids.iter().all(|&k| !self.blocky(k) || self.hollow(k))
    }

    fn lay(&mut self, b: usize, ask: Ask) -> Out {
        if let Some((a, o)) = &self.all[b].last {
            if *a == ask {
                return *o;
            }
        }
        let out = self.lay_in(b, ask, None);
        self.all[b].last = Some((ask, out));
        if self.all[b].seen.len() > 7 {
            self.all[b].seen.remove(0);
        }
        self.all[b].seen.push((ask, out));
        out
    }

    /// Only the size matters for now.
    fn measure(&mut self, b: usize, ask: Ask) -> Out {
        match self.all[b].seen.iter().find(|s| s.0 == ask) {
            Some(s) => s.1,
            None => self.lay(b, ask),
        }
    }

    fn lay_in(&mut self, b: usize, ask: Ask, outer: Option<&mut Flow>) -> Out {
        let s = self.of(b);
        let w = self.width_of(b, &ask);
        let (pad, rim) = self.frame(b, ask.cw);
        let (px, py) = (pad[1] + pad[3] + rim[1] + rim[3], pad[0] + pad[2] + rim[0] + rim[2]);
        let x = &mut self.all[b];
        (x.pad, x.rim, x.w) = (pad, rim, w);
        x.lines.clear();
        let bottom = Gap::of(s.margin[2].or0(ask.cw));
        if matches!(x.kind, Kind::Pic(_)) {
            let h = self.pic(b, &Ask { w: Some(w), ..ask }, true).1;
            self.all[b].h = h;
            return Out { w, h, bottom, ..Out::default() };
        }
        let iw = (w - px).max(0.0);
        let extra = if s.border_box { 0.0 } else { py };
        let tall = |l: &Len| l.at(ask.ch).map(|h| (h + extra).max(py));
        let (min, max) = (tall(&s.min.1).unwrap_or(0.0), tall(&s.max.1).unwrap_or(f32::MAX));
        let ratio = s.ratio.map(|r| if s.border_box { w / r } else { iw / r + py });
        let given = ask.h.or_else(|| tall(&s.h).or(ratio.filter(|_| s.h == Len::Auto)).or(x.auto.1.map(|h| h + py)).map(|h| h.min(max).max(min)));
        // (a shape given by its ratio still grows with what is in it)
        let soft = ask.h.is_none() && tall(&s.h).is_none() && ratio.is_some() && !s.clips();
        let ih = given.map(|h| (h - py).max(0.0));
        let root = outer.is_none();
        let mut mine = Flow::default();
        let flow = outer.unwrap_or(&mut mine);
        let was = (flow.x, flow.y);
        (flow.x, flow.y) = (flow.x + pad[3] + rim[3], flow.y + pad[0] + rim[0]);
        let low = (min - py).max(0.0);
        let open = (!root && pad[0] + rim[0] == 0.0, !root && pad[2] + rim[2] == 0.0 && given.is_none());
        let mut r = match s.display {
            K::Flex | K::InlineFlex => self.flex(b, iw, ih, low, (max - py).max(low)),
            K::Grid | K::InlineGrid => self.grid(b, iw, ih, low),
            K::Table | K::InlineTable => self.table(b, iw, ih.unwrap_or(0.0).max(low)),
            _ => {
                let gap = s.gap.1.at(Some(iw)).unwrap_or(s.size);
                let n = match s.columns {
                    (n, Some(w)) => (((iw + gap) / (w + gap).max(1.0)) as usize).clamp(1, if n > 0 { n } else { 99 }),
                    (n, None) => n.max(1),
                };
                let cw = (iw - gap * (n as f32 - 1.0)) / n as f32;
                let mut r = if self.lined(b) { self.inline(b, cw, ih, flow) } else { self.blocks(b, cw, ih, flow, open.0) };
                if n > 1 {
                    r.h = self.columns(b, n, cw + gap, ih);
                }
                r
            }
        };
        if !open.1 {
            r.h = (r.h + r.left.sum()).max(0.0);
        }
        if root {
            r.h = flow.all.iter().fold(r.h, |h, f| h.max(f.1[3] - flow.y));
        }
        let h = match given {
            Some(h) if soft => h.max(r.h + py).min(max),
            Some(h) => h,
            None => (r.h + py).min(max).max(min),
        };
        (flow.x, flow.y) = was;
        let room = h - py - r.h;
        let down = if self.all[b].mid {
            // (words too tall for a field stick out above and below it)
            let field = s.over.0 == K::Hidden && s.white == K::Pre;
            if field { room / 2.0 } else { (room / 2.0).max(0.0) }
        } else if s.display == K::Cell {
            match s.valign {
                Ok(K::Middle) => (room / 2.0).max(0.0),
                Ok(K::Bottom) => room.max(0.0),
                Ok(K::Top) => 0.0,
                _ => self.all[b].sink,
            }
        } else {
            0.0
        };
        if down != 0.0 {
            self.shift(b, 0.0, down);
            (r.base, r.end) = (r.base.map(|v| v + down), r.end.map(|v| v + down));
        }
        self.all[b].h = h;
        self.all[b].last = None;
        let through = open.0 && open.1 && r.empty && h == 0.0;
        Out { w, h, base: r.base, end: r.end, bottom: if open.1 && h <= r.h + 0.01 { bottom.join(r.left) } else { bottom }, through }
    }

    fn blocks(&mut self, b: usize, iw: f32, ih: Option<f32>, flow: &mut Flow, open: bool) -> Inner {
        let (ox, oy) = self.corner(b);
        let s = self.of(b);
        let (mut y, mut left, mut top) = (0.0f32, Gap::default(), open);
        let mut r = Inner { empty: true, ..Inner::default() };
        for k in self.all[b].kids.clone() {
            let ks = self.of(k);
            let here = y + if top { 0.0 } else { left.sum() };
            if ks.out_of_flow() {
                (self.all[k].x, self.all[k].y) = (ox, oy + here);
                continue;
            }
            if ks.float != K::None {
                self.float(k, iw, ih, flow, here, (ox, oy));
                continue;
            }
            let lead = self.lead(k, iw);
            let mut ky = if top { y } else { y + left.join(lead).sum() };
            let under = if ks.clear == K::None { f32::MIN } else { flow.below(ks.clear) - flow.y };
            if under > ky {
                ky = under;
            }
            let side = |n: usize| ks.margin[n].at(Some(iw));
            let edges = side(3).unwrap_or(0.0) + side(1).unwrap_or(0.0);
            let mut ask = Ask { cw: iw, ch: ih, w: None, h: None, fit: false };
            let (mut from, mut room) = (0.0, iw);
            let walled = self.walled(k);
            if walled && !flow.all.is_empty() {
                let auto = ks.w == Len::Auto && !matches!(ks.display, K::Table) && !matches!(self.all[k].kind, Kind::Pic(_));
                let need = if auto { self.span(k).0 } else { self.width_of(k, &ask) } + edges;
                let (yy, a, z) = flow.slot(flow.y + ky, need, 1.0, flow.x, flow.x + iw);
                (ky, from, room) = (yy - flow.y, a - flow.x, z - a);
                if auto && room < iw {
                    ask.w = Some(self.width_of(k, &ask).min(room - edges));
                }
            }
            let w = self.width_of(k, &ask);
            let free = room - w - edges;
            let x = from + match (side(3), side(1)) {
                (None, None) => (free / 2.0).max(0.0),
                (None, _) => free.max(0.0),
                (Some(l), _) => l + if free > 0.0 { match s.align { K::Middle => free / 2.0, _ if s.rtl => free, _ => 0.0 } } else { 0.0 },
            };
            (self.all[k].x, self.all[k].y) = (ox + x, oy + ky);
            let out = if walled {
                self.lay(k, ask)
            } else {
                let was = (flow.x, flow.y);
                (flow.x, flow.y) = (was.0 + x, was.1 + ky);
                let o = self.lay_in(k, ask, Some(flow));
                (flow.x, flow.y) = was;
                o
            };
            if out.through {
                if !top {
                    left = left.join(lead).join(out.bottom);
                }
                continue;
            }
            (y, left, top, r.empty) = (ky + out.h, out.bottom, false, false);
            r.base = r.base.or(out.base.map(|v| oy + ky + v));
            r.end = out.end.map(|v| oy + ky + v).or(r.end);
        }
        (r.h, r.left) = (y, left);
        r
    }

    fn float(&mut self, k: usize, iw: f32, ih: Option<f32>, flow: &mut Flow, y: f32, at: (f32, f32)) {
        let s = self.of(k);
        let m = self.margins(k, iw);
        let o = self.lay(k, Ask { cw: iw, ch: ih, w: None, h: None, fit: true });
        let (w, h) = (o.w + m[1] + m[3], o.h + m[0] + m[2]);
        let mut top = flow.all.iter().fold(flow.y + y, |a, f| a.max(f.1[1]));
        if s.clear != K::None {
            top = top.max(flow.below(s.clear));
        }
        let (yy, a, z) = flow.slot(top, w, h, flow.x, flow.x + iw);
        let right = s.float == K::Right;
        let x = if right { z - w } else { a };
        flow.all.push((right, [x, yy, x + w, yy + h]));
        (self.all[k].x, self.all[k].y) = (at.0 + x - flow.x + m[3], at.1 + yy - flow.y + m[0]);
    }

    /// Spreads what was laid out as one tall column over several.
    fn columns(&mut self, mut b: usize, n: usize, step: f32, ih: Option<f32>) -> f32 {
        let flowing = |t: &Tree, b: usize| t.all[b].kids.iter().copied().filter(|&k| !t.all[k].style.out_of_flow()).collect::<Vec<_>>();
        let (mut kids, top) = (flowing(self, b), b);
        while let ([k], true) = (&kids[..], self.all[b].lines.is_empty()) {
            b = *k;
            kids = flowing(self, b);
        }
        let lines = !self.all[b].lines.is_empty();
        let all: Vec<(f32, f32)> = if lines { self.all[b].lines.iter().map(|l| (l.y, l.y + l.h)).collect() } else { kids.iter().map(|&k| (self.all[k].y, self.all[k].y + self.all[k].h)).collect() };
        let Some(start) = all.first().map(|a| a.0) else { return 0.0 };
        let total = all.iter().fold(0.0f32, |a, x| a.max(x.1)) - start;
        // the lowest columns that hold everything
        let split = |h: f32| {
            let (mut c, mut from, mut out) = (0usize, start, vec![]);
            for a in &all {
                if a.1 - from > h + 0.1 && a.0 > from {
                    (c, from) = (c + 1, a.0);
                }
                out.push((c, from - start));
            }
            (c < n, out)
        };
        let mut h = ih.unwrap_or(total / n as f32);
        while ih.is_none() && !split(h).0 && h < total {
            h += 4.0;
        }
        for (k, (c, up)) in split(h).1.into_iter().enumerate() {
            let (dx, dy) = (c as f32 * step, -up);
            if !lines {
                (self.all[kids[k]].x, self.all[kids[k]].y) = (self.all[kids[k]].x + dx, self.all[kids[k]].y + dy);
                continue;
            }
            let mut l = std::mem::replace(&mut self.all[b].lines[k], Line { y: 0.0, h: 0.0, base: 0.0, frags: vec![] });
            l.y += dy;
            for f in &mut l.frags {
                (f.x, f.y) = (f.x + dx, f.y + dy);
                if let What::Atom(a) = f.what {
                    (self.all[a].x, self.all[a].y) = (self.all[a].x + dx, self.all[a].y + dy);
                }
            }
            self.all[b].lines[k] = l;
        }
        let mut k = b;
        while k != top {
            self.all[k].h = self.all[k].h.min(h + 1.0);
            self.all[k].last = None;
            k = self.all[k].up;
        }
        h
    }
}

// ---------- lines ----------

/// A piece of a line, how far it reaches above and below, and how far down it was moved.
type Piece = (Frag, f32, f32, f32);

impl Tree {
    /// How far down `vertical-align` moves something inside a line of the given look.
    fn drop(&mut self, v: &Result<K, Len>, up: &Style) -> f32 {
        match v {
            Err(l) => -l.or0(0.0),
            Ok(K::Sub) => up.size / 5.0 + 1.0,
            Ok(K::Super) => -up.size / 3.0 - 1.0,
            _ => 0.0,
        }
    }

    /// From item `k` on: what has to stay together, and how wide it is.
    fn unit(&mut self, items: &[Item], k: usize, part: usize, ask: Ask) -> (usize, f32, K) {
        let (mut j, mut w, mut gap, mut seen, mut breaks) = (k, 0.0, 0.0, false, K::Normal);
        while j < items.len() {
            match items[j] {
                Item::Word { run, from, to, w: ww, gap: g, cut, .. } => {
                    w += gap + if j == k && part > 0 { self.adv(run, from + part, to) } else { ww };
                    if !seen || breaks == K::Normal {
                        let s = &self.runs[run].style;
                        breaks = if s.nowrap() { K::Normal } else { s.breaks };
                    }
                    (gap, seen, j) = (g, true, j + 1);
                    if cut {
                        break;
                    }
                }
                Item::Open(c) => {
                    w += self.side(c, 3, ask.cw);
                    j += 1;
                }
                Item::Close(c) => {
                    w += self.side(c, 1, ask.cw);
                    j += 1;
                }
                Item::Atom(c, cut) => {
                    if seen && cut {
                        return (j, w, breaks);
                    }
                    let m = self.margins(c, ask.cw);
                    w += gap + self.lay(c, ask).w + m[1] + m[3];
                    (gap, seen, j) = (0.0, true, j + 1);
                    if cut {
                        break;
                    }
                }
                _ => return (j, w, breaks),
            }
        }
        while let Some(Item::Close(c)) = items.get(j) {
            w += self.side(*c, 1, ask.cw);
            j += 1;
        }
        (j, w, breaks)
    }

    fn inline(&mut self, b: usize, iw: f32, ih: Option<f32>, flow: &mut Flow) -> Inner {
        let r = self.broken(b, iw, ih, flow, f32::MAX);
        let n = self.all[b].lines.len();
        if !self.all[b].style.even || !(2..=6).contains(&n) || !flow.all.is_empty() {
            return r;
        }
        let (mut lo, mut hi) = (iw / 2.0 / n as f32, iw);
        for _ in 0..9 {
            let mid = (lo + hi) / 2.0;
            self.all[b].lines.clear();
            self.broken(b, iw, ih, flow, mid);
            (lo, hi) = if self.all[b].lines.len() > n { (mid, hi) } else { (lo, mid) };
        }
        self.all[b].lines.clear();
        self.broken(b, iw, ih, flow, hi)
    }

    /// Text in lines no longer than `limit`.
    fn broken(&mut self, b: usize, iw: f32, ih: Option<f32>, flow: &mut Flow, limit: f32) -> Inner {
        let items = self.items(b);
        let s = self.of(b);
        let (ox, oy) = self.corner(b);
        let strut = self.fonts.strut(&s);
        let most = if s.clamp > 0 && matches!(s.display, K::Box | K::InlineBox | K::FlowRoot) { s.clamp } else { usize::MAX };
        let ask = Ask { cw: iw, ch: ih, w: None, h: None, fit: true };
        for it in items.iter() {
            if let Item::Open(c) = *it {
                (self.all[c].pad, self.all[c].rim) = self.frame(c, iw);
            }
        }
        let side = |flow: &Flow, y: f32| {
            let (a, z) = flow.free(flow.y + y, strut.0 + strut.1, flow.x, flow.x + iw);
            (a - flow.x, z - flow.x)
        };
        let mut r = Inner { empty: true, ..Inner::default() };
        let (mut y, mut k, mut part, mut count) = (0.0f32, 0, 0, 0);
        let mut open: Vec<(usize, f32)> = vec![];
        while k < items.len() && count < most {
            let mut line: Vec<Piece> = vec![];
            let mut rims: Vec<usize> = vec![];
            for &(c, shift) in &open {
                rims.push(line.len());
                let (u, d) = self.fonts.strut(&self.all[c].style);
                line.push((Frag { x: 0.0, y: 0.0, w: 0.0, h: 0.0, what: What::Rim { b: c, first: false, last: false } }, u - shift, d + shift, shift));
            }
            let (mut a, mut z) = side(flow, y);
            let mut x = if count == 0 { s.indent.or0(iw) } else { 0.0 };
            // `bare`: nothing that takes up room is on the line yet; `joint`: where the last text ended
            // `late`: elements that ended after a space, which is theirs if the line goes on
            let (mut gap, mut bare, mut hard, mut joint) = (0.0f32, true, false, (NONE, 0));
            let mut late: Vec<usize> = vec![];
            'line: while k < items.len() {
                match items[k] {
                    Item::Float(c) => {
                        // (it goes under this line when there is no room left beside the text)
                        let m = self.margins(c, iw);
                        let w = self.lay(c, ask).w + m[1] + m[3];
                        let at = if bare || z - a - x - gap >= w { y } else { y + strut.0 + strut.1 };
                        self.float(c, iw, ih, flow, at, (ox, oy));
                        (a, z) = side(flow, y);
                        k += 1;
                        continue;
                    }
                    Item::Abs(c) => {
                        (self.all[c].x, self.all[c].y) = (ox + a + x + gap, oy + y);
                        k += 1;
                        continue;
                    }
                    Item::Br => {
                        k += 1;
                        hard = true;
                        // (what ends here ends on this line)
                        while let Some(Item::Close(c)) = items.get(k) {
                            x = self.close(*c, x, iw, &mut line, &mut rims);
                            open.pop();
                            k += 1;
                        }
                        break;
                    }
                    _ => {}
                }
                let (end, w, breaks) = self.unit(&items, k, part, ask);
                let over = x + gap + w > (z - a).min(limit) + 0.05;
                if over && !bare && breaks != K::BreakAll {
                    break;
                }
                let may = over && matches!(breaks, K::BreakAll | K::BreakWord | K::Anywhere);
                // (whether not even the first letter fits here)
                let mut first = x + gap;
                if over && part == 0 {
                    for it in &items[k..end] {
                        match *it {
                            Item::Open(c) => first += self.side(c, 3, iw),
                            Item::Word { run, from, .. } => {
                                first += self.runs[run].glyphs.get(from).map_or(0.0, |g| g.adv);
                                break;
                            }
                            _ => break,
                        }
                    }
                }
                let tight = first > (z - a).min(limit) + 0.05;
                if over && bare && (a, z) != (0.0, iw) && (!may || tight) {
                    if let Some(n) = flow.next(flow.y + y) {
                        y = n - flow.y;
                        (a, z) = side(flow, y);
                        continue;
                    }
                }
                if over && !bare && tight {
                    break;
                }
                let shift = |open: &Vec<(usize, f32)>| open.last().map_or(0.0, |o| o.1);
                for j in k..end {
                    match items[j] {
                        Item::Word { run, from: start, to, end: e, w, gap: g, .. } => {
                            let from = start + if j == k { part } else { 0 };
                            let w = if from > start { self.adv(run, from, to) } else { w };
                            let (mut upto, mut ww) = (to, w);
                            if may && x + gap + w > z - a + 0.05 {
                                (upto, ww) = (from, 0.0);
                                while upto < to {
                                    let d = self.runs[run].glyphs[upto].adv;
                                    if x + gap + ww + d > z - a + 0.05 && !(bare && upto == from) {
                                        break;
                                    }
                                    (upto, ww) = (upto + 1, ww + d);
                                }
                            }
                            if upto > from {
                                late.drain(..).for_each(|f| line[f].0.w += gap);
                                if joint == (run, from) {
                                    if let Some((Frag { w, what: What::Text { to, .. }, .. }, ..)) = line.last_mut() {
                                        *w += gap + ww;
                                        *to = upto;
                                    }
                                } else {
                                    let st = self.runs[run].style.clone();
                                    let (u, d) = self.fonts.strut(&st);
                                    let sh = shift(&open);
                                    line.push((Frag { x: x + gap, y: 0.0, w: ww, h: 0.0, what: What::Text { run, from, to: upto, wider: 0.0 } }, u - sh, d + sh, sh));
                                }
                                (x, gap, bare) = (x + gap + ww, 0.0, false);
                            }
                            if upto < to {
                                (part, k) = (upto - start, j);
                                break 'line;
                            }
                            joint = if upto > from || joint == (run, from) { (run, e) } else { (NONE, 0) };
                            gap += g;
                        }
                        Item::Open(c) => {
                            let cs = self.of(c);
                            let sh = shift(&open) + self.drop(&cs.valign, &s);
                            late.drain(..).for_each(|f| line[f].0.w += gap);
                            (x, gap) = (x + gap + cs.margin[3].or0(iw), 0.0);
                            let (u, d) = self.fonts.strut(&cs);
                            open.push((c, sh));
                            rims.push(line.len());
                            line.push((Frag { x, y: 0.0, w: 0.0, h: 0.0, what: What::Rim { b: c, first: true, last: false } }, u - sh, d + sh, sh));
                            x += self.all[c].pad[3] + self.all[c].rim[3];
                        }
                        Item::Close(c) => {
                            late.extend(rims.last().filter(|_| gap > 0.0));
                            x = self.close(c, x, iw, &mut line, &mut rims);
                            open.pop();
                        }
                        Item::Atom(c, _) => {
                            let o = self.lay(c, ask);
                            let (m, cs) = (self.margins(c, iw), self.of(c));
                            let whole = m[0] + o.h + m[2];
                            let base = match cs.display {
                                _ if matches!(self.all[c].kind, Kind::Pic(_)) => None,
                                K::InlineBlock | K::Block if cs.clips() && !self.all[c].mid => None,
                                K::InlineBlock | K::Block => o.end,
                                _ => o.base,
                            };
                            let up = base.map_or(whole, |v| m[0] + v);
                            let set = self.fonts.set(&s);
                            let sh = shift(&open);
                            let top = sh + match &cs.valign {
                                Ok(K::Middle) => -(set.ex + whole) / 2.0,
                                Ok(K::TextTop) => -set.up,
                                Ok(K::TextBottom) => set.down - whole,
                                // (these wait until the line is known: see below)
                                Ok(K::Top) => f32::MAX,
                                Ok(K::Bottom) => f32::MIN,
                                v => self.drop(v, &s) - up,
                            };
                            late.drain(..).for_each(|f| line[f].0.w += gap);
                            (x, gap) = (x + gap, 0.0);
                            self.all[c].x = x + m[3];
                            line.push((Frag { x, y: 0.0, w: m[3] + o.w + m[1], h: whole, what: What::Atom(c) }, -top, top + whole, sh));
                            (x, bare, joint) = (x + m[3] + o.w + m[1], false, (NONE, 0));
                        }
                        _ => {}
                    }
                }
                (k, part) = (end, 0);
            }
            if bare && !hard && line.iter().all(|p| p.0.w == 0.0) && rims.iter().all(|&f| line[f].0.x == x) {
                continue; // nothing to see: no line
            }
            for &f in &rims {
                line[f].0.w = x - line[f].0.x;
            }
            count += 1;
            let full = count >= most && k < items.len();
            if full || (s.ellipsis && s.over.0 != K::Visible && x > z - a + 0.5) {
                x = self.trim(&mut line, z - a, &s);
            }
            // how high it is
            let (mut up, mut down) = strut;
            for (_, u, d, _) in &line {
                if u.abs() < 1e30 {
                    (up, down) = (up.max(*u), down.max(*d));
                }
            }
            for (f, u, d, _) in line.iter_mut().filter(|p| p.1.abs() >= 1e30) {
                let more = (f.h - up - down).max(0.0);
                if *u < 0.0 {
                    down += more;
                    (*u, *d) = (up, f.h - up);
                } else {
                    up += more;
                    (*u, *d) = (f.h - down, down);
                }
            }
            let free = z - a - x;
            let align = match s.align {
                K::Start | K::Justify if s.rtl => K::Right,
                K::End if s.rtl => K::Left,
                k => k,
            };
            let dx = a + match align {
                K::Right | K::End => free.max(0.0),
                K::Center | K::Middle => free.max(0.0) / 2.0,
                _ => 0.0,
            };
            let mut wider = 0.0;
            if align == K::Justify && !hard && k < items.len() && free > 0.0 {
                let spaces: usize = line.iter().map(|p| if let What::Text { run, from, to, .. } = p.0.what { self.runs[run].glyphs[from..to].iter().filter(|g| spaced(g.c)).count() } else { 0 }).sum();
                // (a space at the end of a piece was counted into the next one's place, not as a letter)
                wider = if spaces > 0 { free / spaces as f32 } else { 0.0 };
            }
            let mut pushed = 0.0;
            for (f, u, _, sh) in line.iter_mut() {
                f.x += ox + dx + pushed;
                match &mut f.what {
                    What::Text { run, from, to, wider: w } => {
                        f.y = oy + y + up + *sh;
                        *w = wider;
                        let more = wider * self.runs[*run].glyphs[*from..*to].iter().filter(|g| spaced(g.c)).count() as f32;
                        (f.w, pushed) = (f.w + more, pushed + more);
                    }
                    What::Rim { b: c, first, .. } => {
                        let set = self.fonts.set(&self.all[*c].style.clone());
                        let x = &mut self.all[*c];
                        f.y = oy + y + up + *sh - set.up - x.pad[0] - x.rim[0];
                        f.h = set.up + set.down + x.pad[0] + x.pad[2] + x.rim[0] + x.rim[2];
                        if *first {
                            (x.x, x.y, x.w, x.h) = (f.x, f.y, f.w, f.h);
                        } else {
                            let (l, r) = (x.x.min(f.x), (x.x + x.w).max(f.x + f.w));
                            (x.x, x.w, x.h) = (l, r - l, f.y + f.h - x.y);
                        }
                    }
                    What::Atom(c) => {
                        f.y = oy + y + up - *u;
                        let m = self.margins(*c, iw);
                        self.all[*c].x += ox + dx + pushed;
                        self.all[*c].y = f.y + m[0];
                    }
                }
            }
            r.base = r.base.or(Some(oy + y + up));
            r.end = Some(oy + y + up);
            self.all[b].lines.push(Line { y: oy + y, h: up + down, base: oy + y + up, frags: line.into_iter().map(|p| p.0).collect() });
            y += up + down;
            r.empty = false;
        }
        r.h = y;
        r
    }

    /// Ends an element on a line and says where the next thing goes.
    fn close(&self, c: usize, mut x: f32, iw: f32, line: &mut [Piece], rims: &mut Vec<usize>) -> f32 {
        let b = &self.all[c];
        x += b.pad[1] + b.rim[1];
        if let Some(f) = rims.pop() {
            let f = &mut line[f].0;
            f.w = x - f.x;
            f.what = What::Rim { b: c, first: matches!(f.what, What::Rim { first: true, .. }), last: true };
        }
        x + b.style.margin[1].or0(iw)
    }

    /// Cuts a line so that it ends with … before `limit`.
    fn trim(&mut self, line: &mut Vec<Piece>, limit: f32, s: &Rc<Style>) -> f32 {
        let glyphs = self.fonts.shape(s, "…");
        let wide: f32 = glyphs.iter().map(|g| g.adv).sum();
        let (mut k, mut x) = (0, 0.0f32);
        while k < line.len() {
            let f = &mut line[k].0;
            if f.x + f.w > limit - wide {
                match &mut f.what {
                    What::Text { run, from, to, .. } => {
                        let (mut n, mut w) = (*from, 0.0);
                        while n < *to && f.x + w + self.runs[*run].glyphs[n].adv <= limit - wide {
                            w += self.runs[*run].glyphs[n].adv;
                            n += 1;
                        }
                        while n > *from && spaced(self.runs[*run].glyphs[n - 1].c) {
                            n -= 1;
                            w -= self.runs[*run].glyphs[n].adv;
                        }
                        (*to, f.w, x) = (n, w, f.x + w);
                        line.truncate(k + 1);
                        break;
                    }
                    What::Rim { .. } => f.w = f.w.min((limit - f.x).max(0.0)),
                    What::Atom(_) => {
                        x = f.x;
                        line.truncate(k);
                        break;
                    }
                }
            } else if !matches!(f.what, What::Rim { .. }) {
                x = f.x + f.w;
            }
            k += 1;
        }
        let run = self.runs.len();
        let to = glyphs.len();
        self.runs.push(Run { style: s.clone(), node: NONE, up: NONE, glyphs });
        line.push((Frag { x, y: 0.0, w: wide, h: 0.0, what: What::Text { run, from: 0, to, wider: 0.0 } }, 0.0, 0.0, 0.0));
        x + wide
    }
}

// ---------- flexible rows and columns ----------

struct Part {
    b: usize,
    s: Rc<Style>,
    m: [f32; 4],
    auto: [bool; 4],
    base: f32, // along the row: where it starts from, and its limits
    hypo: f32,
    min: f32,
    max: f32,
    edge: f32,
    size: f32,
    cross: f32,
    stretch: bool,
    out: Out,
    done: bool,
}

/// What is left over, and where it goes: before the first, and between each two.
fn spread(how: K, free: f32, n: usize) -> (f32, f32) {
    let k = n as f32;
    match how {
        K::Center => (free / 2.0, 0.0),
        K::End | K::FlexEnd | K::Right => (free, 0.0),
        K::Between if free > 0.0 && n > 1 => (0.0, free / (k - 1.0)),
        K::Around if free > 0.0 => (free / k / 2.0, free / k),
        K::Evenly if free > 0.0 => (free / (k + 1.0), free / (k + 1.0)),
        _ => (0.0, 0.0),
    }
}

impl Tree {
    /// The boxes inside that take part in the layout; the others are left at the corner.
    fn members(&mut self, b: usize) -> Vec<usize> {
        let (ox, oy) = self.corner(b);
        let mut kids = vec![];
        for k in self.all[b].kids.clone() {
            if self.all[k].style.out_of_flow() {
                (self.all[k].x, self.all[k].y) = (ox, oy);
            } else {
                kids.push(k);
            }
        }
        kids.sort_by_key(|&k| self.all[k].style.order);
        kids
    }

    fn flex_span(&mut self, b: usize) -> (f32, f32) {
        let s = self.of(b);
        let row = matches!(s.flow, K::Across | K::AcrossBack);
        let (mut lo, mut hi, mut n) = (0.0f32, 0.0f32, 0);
        for k in self.members(b) {
            let (mut a, z) = self.outer_span(k);
            let ks = self.of(k);
            if row {
                hi += z;
                if s.wrap == K::NoWrap {
                    if ks.shrink == 0.0 {
                        a = z;
                    }
                    lo += a;
                } else {
                    lo = lo.max(a);
                }
            } else {
                (lo, hi) = (lo.max(a), hi.max(z));
            }
            n += 1;
        }
        let gaps = if row && n > 1 { (n - 1) as f32 * s.gap.1.at(None).unwrap_or(0.0) } else { 0.0 };
        (if s.wrap == K::NoWrap { lo + gaps } else { lo }, hi + gaps)
    }

    fn flex(&mut self, b: usize, iw: f32, ih: Option<f32>, low: f32, high: f32) -> Inner {
        let s = self.of(b);
        let row = matches!(s.flow, K::Across | K::AcrossBack);
        let back = matches!(s.flow, K::AcrossBack | K::DownBack) != (row && s.rtl);
        let (ox, oy) = self.corner(b);
        let gaps = (s.gap.1.or0(iw), s.gap.0.or0(ih.unwrap_or(0.0)));
        let (gap, between) = if row { gaps } else { (gaps.1, gaps.0) };
        // sides along and across: before, after
        let (ma, mz, ca, cz) = if row { (3, 1, 0, 2) } else { (0, 2, 3, 1) };
        let room = if row { Some(iw) } else { ih };
        let mut all: Vec<Part> = vec![];
        for k in self.members(b) {
            let ks = self.of(k);
            let m = self.margins(k, iw);
            let auto: [bool; 4] = std::array::from_fn(|n| ks.margin[n] == Len::Auto);
            let (pad, rim) = self.frame(k, iw);
            let edge = if row { pad[1] + pad[3] + rim[1] + rim[3] } else { pad[0] + pad[2] + rim[0] + rim[2] };
            let extra = if ks.border_box { 0.0 } else { edge };
            let pic = matches!(self.all[k].kind, Kind::Pic(_));
            let (own, other) = if row { (&ks.w, &ks.h) } else { (&ks.h, &ks.w) };
            let align = if ks.own == K::Auto { s.items } else { ks.own };
            let stretch = matches!(align, K::Stretch | K::Normal) && *other == Len::Auto && !auto[ca] && !auto[cz] && !(pic && row && ks.ratio.or(self.all[k].natural[2]).is_some() && align == K::Normal);
            let set = |l: &Len| l.at(room).map(|v| (v + extra).max(edge));
            let basis = if ks.basis == Len::Auto { own } else { &ks.basis };
            // (a row item next to a height that is known may get its width from its shape)
            let content = |me: &mut Tree| -> (f32, f32) {
                if row {
                    if pic {
                        let h = if stretch && s.wrap == K::NoWrap { ih.map(|h| h - m[0] - m[2]) } else { None };
                        let w = me.pic(k, &Ask { cw: iw, ch: ih, w: None, h, fit: true }, true).0;
                        return (w, w);
                    }
                    me.inner_span(k)
                } else {
                    let ask = Ask { cw: iw, ch: ih, w: None, h: None, fit: !stretch };
                    let w = me.width_of(k, &ask);
                    let natural = Len::Auto;
                    let h = if ks.h == natural { me.measure(k, Ask { w: Some(w), ..ask }).h } else { me.tall(k, w, iw) };
                    (h, h)
                }
            };
            let base = match set(basis) {
                Some(v) => v,
                None => {
                    let c = content(self);
                    if *basis == Len::Min { c.0 } else { c.1 }
                }
            };
            let limits = if row { (&ks.min.0, &ks.max.0) } else { (&ks.min.1, &ks.max.1) };
            let max = match limits.1 {
                Len::Min => content(self).0,
                Len::Max | Len::Fit => content(self).1,
                l => set(l).unwrap_or(f32::MAX),
            };
            let clips = if row { ks.over.0 != K::Visible } else { ks.over.1 != K::Visible } && ks.over != (K::Clip, K::Clip);
            let min = match limits.0 {
                Len::Auto if clips => edge,
                Len::Auto if ks.shrink == 0.0 && base <= max => edge,
                Len::Auto => {
                    let c = content(self).0;
                    set(own).map_or(c, |w| w.min(c)).min(max)
                }
                Len::Min => content(self).0,
                Len::Max | Len::Fit => content(self).1,
                l => set(l).unwrap_or(edge),
            };
            let hypo = base.min(max).max(min).max(edge);
            all.push(Part { b: k, s: ks, m, auto, base, hypo, min, max, edge, size: hypo, cross: 0.0, stretch, out: Out::default(), done: false });
        }
        // into lines
        let mut lines: Vec<std::ops::Range<usize>> = vec![];
        let (mut from, mut sum) = (0, 0.0);
        for (k, p) in all.iter().enumerate() {
            let w = p.hypo + p.m[ma] + p.m[mz];
            if s.wrap != K::NoWrap && k > from && room.is_some_and(|r| sum + gap + w > r + 0.05) {
                lines.push(from..k);
                (from, sum) = (k, w);
            } else {
                sum += w + if k > from { gap } else { 0.0 };
            }
        }
        if !all.is_empty() {
            lines.push(from..all.len());
        }
        let sum = |l: &[Part]| l.iter().map(|p| p.size + p.m[ma] + p.m[mz]).sum::<f32>() + gap * (l.len().max(1) - 1) as f32;
        let longest = lines.iter().map(|l| sum(&all[l.clone()])).fold(0.0f32, f32::max);
        let main = room.unwrap_or(longest.max(low).min(high));
        let mut heights: Vec<f32> = vec![];
        for l in &lines {
            let l = &mut all[l.clone()];
            share(l, main, sum(l), ma, mz, gap);
            let one = lines.len() == 1 && s.wrap == K::NoWrap;
            let given = if row { ih.filter(|_| one) } else { Some(iw).filter(|_| one) };
            for p in l.iter_mut() {
                let side = p.m[ca] + p.m[cz];
                let ask = if row {
                    Ask { cw: iw, ch: ih, w: Some(p.size), h: given.filter(|_| p.stretch).map(|h| self.held(p.b, h - side, ih)), fit: false }
                } else {
                    let w = self.width_of(p.b, &Ask { cw: iw, ch: ih, w: None, h: Some(p.size), fit: !p.stretch || !one });
                    Ask { cw: iw, ch: Some(main), w: Some(w), h: Some(p.size), fit: false }
                };
                p.out = self.lay(p.b, ask);
                p.cross = if row { p.out.h } else { p.out.w };
            }
            // letters that stand on one line need room above and below it
            let lead = |p: &Part| p.out.base.unwrap_or(p.cross) + p.m[ca];
            let based = |p: &Part| row && (if p.s.own == K::Auto { s.items } else { p.s.own }) == K::Baseline;
            let up = l.iter().filter(|p| based(p)).map(lead).fold(0.0f32, f32::max);
            let most = l.iter().map(|p| if based(p) { up - lead(p) } else { 0.0 } + p.cross + p.m[ca] + p.m[cz]).fold(0.0f32, f32::max);
            heights.push(given.unwrap_or(if one && row { most.max(low).min(high) } else { most }));
        }
        let used = heights.iter().sum::<f32>() + between * (heights.len().max(1) - 1) as f32;
        let over = if row { ih.unwrap_or(used.max(low)) } else { iw } - used;
        let (mut y, mut more) = (0.0, 0.0);
        if s.wrap != K::NoWrap {
            if matches!(s.content_align, K::Stretch | K::Normal) {
                let n = heights.len().max(1) as f32;
                heights.iter_mut().for_each(|h| *h += over.max(0.0) / n);
            } else {
                (y, more) = spread(s.content_align, over, heights.len());
            }
        }
        let mut r = Inner { empty: false, ..Inner::default() };
        let order: Vec<usize> = if s.wrap == K::WrapBack { (0..lines.len()).rev().collect() } else { (0..lines.len()).collect() };
        for n in order {
            let (l, h) = (&mut all[lines[n].clone()], heights[n]);
            let free = main - sum(l);
            let autos = l.iter().map(|p| p.auto[ma] as u8 + p.auto[mz] as u8).sum::<u8>() as f32;
            let (mut x, step) = if autos > 0.0 { (0.0, 0.0) } else { spread(s.justify, free, l.len()) };
            let extra = if autos > 0.0 { free.max(0.0) / autos } else { 0.0 };
            let lead = |p: &Part| p.out.base.unwrap_or(p.cross) + p.m[ca];
            let align = |p: &Part| if p.s.own == K::Auto { s.items } else { p.s.own };
            let up = l.iter().filter(|p| align(p) == K::Baseline).map(lead).fold(0.0f32, f32::max);
            for p in l.iter_mut() {
                let side = p.m[ca] + p.m[cz];
                if p.stretch && row && (p.cross - (h - side)).abs() > 0.01 {
                    let h = self.held(p.b, h - side, ih);
                    p.out = self.lay(p.b, Ask { cw: iw, ch: ih, w: Some(p.size), h: Some(h), fit: false });
                    p.cross = p.out.h;
                } else if p.stretch && !row && lines.len() > 1 {
                    p.out = self.lay(p.b, Ask { cw: iw, ch: Some(main), w: Some(h - side), h: Some(p.size), fit: false });
                    p.cross = p.out.w;
                }
                let free = h - p.cross - side;
                let c = p.m[ca] + match (p.auto[ca], p.auto[cz]) {
                    (true, true) => free.max(0.0) / 2.0,
                    (true, false) => free.max(0.0),
                    (false, true) => 0.0,
                    _ => match align(p) {
                        K::Center => free / 2.0,
                        K::End | K::FlexEnd => free,
                        K::Baseline if row => up - lead(p),
                        _ if !row && s.rtl => free,
                        _ => 0.0,
                    },
                };
                x += p.m[ma] + if p.auto[ma] { extra } else { 0.0 };
                let at = if back { main - x - p.size } else { x };
                let (px, py) = if row { (at, y + c) } else { (y + c, at) };
                (self.all[p.b].x, self.all[p.b].y) = (ox + px, oy + py);
                r.base = r.base.or(Some(oy + py + p.out.base.unwrap_or(p.out.h)));
                x += p.size + p.m[mz] + if p.auto[mz] { extra } else { 0.0 } + gap + step;
            }
            y += h + between + more;
        }
        r.end = r.base;
        r.h = if row { used } else { longest };
        r
    }

    /// A height within the limits an element sets itself.
    fn held(&self, b: usize, h: f32, ch: Option<f32>) -> f32 {
        let s = &self.all[b].style;
        let (pad, rim) = self.frame(b, 0.0);
        let py = pad[0] + pad[2] + rim[0] + rim[2];
        let extra = if s.border_box { 0.0 } else { py };
        let set = |l: &Len| l.at(ch).map(|v| v + extra);
        h.min(set(&s.max.1).unwrap_or(f32::MAX)).max(set(&s.min.1).unwrap_or(0.0)).max(py)
    }

    /// The height of what is inside, whatever the element says about its own.
    fn tall(&mut self, b: usize, w: f32, cw: f32) -> f32 {
        let was = self.of(b);
        Rc::make_mut(&mut self.all[b].style).h = Len::Auto;
        let h = self.lay_in(b, Ask { cw, ch: None, w: Some(w), h: None, fit: false }, None).h;
        self.all[b].style = was;
        self.all[b].last = None;
        h
    }
}

/// Lets the parts of a row grow or shrink until they fill it.
fn share(l: &mut [Part], main: f32, sum: f32, ma: usize, mz: usize, gap: f32) {
    let grow = sum < main;
    let factor = |p: &Part| if grow { p.s.grow } else { p.s.shrink * (p.base - p.edge).max(0.0) };
    for p in l.iter_mut() {
        p.done = factor(p) == 0.0 || if grow { p.base > p.hypo } else { p.base < p.hypo };
        p.size = if p.done { p.hypo } else { p.base };
    }
    let around = l.iter().map(|p| p.m[ma] + p.m[mz]).sum::<f32>() + gap * (l.len().max(1) - 1) as f32;
    let first = main - around - l.iter().map(|p| p.size).sum::<f32>();
    for _ in 0..l.len() + 1 {
        if l.iter().all(|p| p.done) {
            break;
        }
        let mut free = main - around - l.iter().map(|p| if p.done { p.size } else { p.base }).sum::<f32>();
        let plain: f32 = l.iter().filter(|p| !p.done).map(|p| if grow { p.s.grow } else { p.s.shrink }).sum();
        if plain < 1.0 && (first * plain).abs() < free.abs() {
            free = first * plain;
        }
        let all: f32 = l.iter().filter(|p| !p.done).map(factor).sum();
        let mut off = 0.0;
        for p in l.iter_mut().filter(|p| !p.done) {
            let want = p.base + if all > 0.0 { free * factor(p) / all } else { 0.0 };
            p.size = want.min(p.max).max(p.min).max(p.edge);
            off += p.size - want;
        }
        for p in l.iter_mut().filter(|p| !p.done) {
            let want = p.base + if all > 0.0 { free * factor(p) / all } else { 0.0 };
            p.done = off.abs() < 0.001 || if off > 0.0 { p.size > want } else { p.size < want };
        }
    }
}

// ---------- grids ----------

#[derive(Clone)]
struct Track {
    min: Len,
    max: Len,
}

fn track(v: &str, u: &css::Units) -> Track {
    let one = |v: &str| css::len(v, u).unwrap_or(Len::Auto);
    if let Some(a) = v.strip_prefix("minmax(").and_then(|v| v.strip_suffix(')')) {
        let p = css::split(a, b',');
        let min = one(p[0]);
        return Track { min: if matches!(min, Len::Fr(_)) { Len::Auto } else { min }, max: p.get(1).map_or(Len::Auto, |v| one(v)) };
    }
    if v.starts_with("fit-content(") {
        return Track { min: Len::Auto, max: Len::Max };
    }
    match one(v) {
        Len::Fr(f) => Track { min: Len::Auto, max: Len::Fr(f) },
        l => Track { min: l.clone(), max: l },
    }
}

/// Whether a template says to take the tracks of the grid around it.
fn shared(v: &str) -> bool {
    v.starts_with("subgrid")
}

/// The tracks of a template, the names of its lines, and which tracks go away when they are empty.
fn tracks(v: &str, u: &css::Units, room: Option<f32>, gap: f32) -> (Vec<Track>, Vec<(String, usize)>, std::ops::Range<usize>) {
    let (mut out, mut names, mut fit) = (vec![], vec![], 0..0);
    let add = |w: &str, out: &mut Vec<Track>, names: &mut Vec<(String, usize)>| {
        if let Some(n) = w.strip_prefix('[') {
            names.extend(n.trim_end_matches(']').split_whitespace().map(|n| (n.to_string(), out.len())));
        } else if !matches!(w, "none" | "subgrid" | "masonry" | "/" | ",") {
            out.push(track(w, u));
        }
    };
    for w in css::words(v) {
        let Some(a) = w.strip_prefix("repeat(").and_then(|w| w.strip_suffix(')')) else {
            add(w, &mut out, &mut names);
            continue;
        };
        let (n, list) = a.split_once(',').unwrap_or((a, "auto"));
        let (n, list) = (n.trim(), css::words(list));
        let times = n.parse().unwrap_or_else(|_| {
            let sizes = list.iter().filter(|w| !w.starts_with('[')).map(|w| track(w, u));
            let each: f32 = sizes.map(|t| t.max.at(room).unwrap_or(0.0).max(t.min.at(room).unwrap_or(0.0)).max(1.0) + gap).sum();
            room.map_or(1, |r| ((r + gap + 0.01) / each.max(1.0)) as usize).max(1)
        });
        let from = out.len();
        for _ in 0..times.min(1000) {
            list.iter().for_each(|w| add(w, &mut out, &mut names));
        }
        if n == "auto-fit" {
            fit = from..out.len();
        }
    }
    (out, names, fit)
}

/// How big every track gets. `needs`: first track, how many, and the least and most wanted there.
fn sizes(list: &[Track], needs: &[(usize, usize, f32, f32)], room: Option<f32>, gap: f32, stretch: bool) -> Vec<f32> {
    let n = list.len();
    let gaps = gap * n.max(1) as f32 - gap;
    let fixed = |l: &Len| l.at(room);
    let mut base: Vec<f32> = list.iter().map(|t| fixed(&t.min).unwrap_or(0.0)).collect();
    let mut most: Vec<f32> = list.iter().zip(&base).map(|(t, b)| fixed(&t.max).unwrap_or(0.0).max(*b)).collect();
    let free = |l: &Len| fixed(l).is_none();
    let mut order: Vec<&(usize, usize, f32, f32)> = needs.iter().collect();
    order.sort_by_key(|x| x.1);
    for &&(at, span, lo, hi) in &order {
        let on: Vec<usize> = (at..(at + span).min(n)).collect();
        let flexible = on.iter().any(|&k| matches!(list[k].max, Len::Fr(_)));
        let inside = gap * (span.max(1) - 1) as f32;
        // the smallest it can be
        let open: Vec<usize> = on.iter().copied().filter(|&k| free(&list[k].min) && (span == 1 || !flexible || matches!(list[k].max, Len::Fr(_)))).collect();
        let want = if open.iter().any(|&k| list[k].min == Len::Max) { hi } else { lo };
        let short = want - inside - on.iter().map(|&k| base[k]).sum::<f32>();
        if short > 0.0 {
            for &k in &open {
                base[k] += short / open.len() as f32;
            }
        }
        // and the largest it would like to be
        let open: Vec<usize> = on.iter().copied().filter(|&k| free(&list[k].max) && !matches!(list[k].max, Len::Fr(_))).collect();
        on.iter().for_each(|&k| most[k] = most[k].max(base[k]));
        let want = if open.iter().any(|&k| list[k].max == Len::Min) { lo } else { hi };
        let short = want - inside - on.iter().map(|&k| most[k]).sum::<f32>();
        if short > 0.0 && !flexible {
            for &k in &open {
                most[k] += short / open.len() as f32;
            }
        }
    }
    let fr = |k: usize| if let Len::Fr(f) = list[k].max { f } else { 0.0 };
    // grow to what each would like, as far as there is room
    let mut left = room.map_or(f32::MAX, |r| r - gaps - base.iter().sum::<f32>());
    let mut growing: Vec<usize> = (0..n).filter(|&k| fr(k) == 0.0 && most[k] > base[k]).collect();
    while !growing.is_empty() && left > 0.01 {
        let step = growing.iter().map(|&k| most[k] - base[k]).fold(left / growing.len() as f32, f32::min);
        for &k in &growing {
            base[k] += step;
        }
        left -= step * growing.len() as f32;
        growing.retain(|&k| most[k] - base[k] > 0.01);
        if step <= 0.0 {
            break;
        }
    }
    let all: f32 = (0..n).map(fr).sum();
    if all > 0.0 {
        let mut stiff: Vec<bool> = (0..n).map(|k| fr(k) == 0.0).collect();
        let unit = match room {
            Some(r) => loop {
                let rest = r - gaps - (0..n).filter(|&k| stiff[k]).map(|k| base[k]).sum::<f32>();
                let sum: f32 = (0..n).filter(|&k| !stiff[k]).map(fr).sum();
                let unit = rest.max(0.0) / sum.max(1.0);
                // (a track that needs more than its share keeps what it has)
                match (0..n).find(|&k| !stiff[k] && base[k] > unit * fr(k) + 0.01) {
                    Some(k) => stiff[k] = true,
                    None => break unit,
                }
            },
            None => order.iter().filter(|x| (x.0..(x.0 + x.1).min(n)).any(|k| fr(k) > 0.0)).map(|x| {
                let on = x.0..(x.0 + x.1).min(n);
                let (rest, sum) = on.fold((x.3, 0.0), |a, k| if fr(k) > 0.0 { (a.0, a.1 + fr(k)) } else { (a.0 - base[k], a.1) });
                rest / sum.max(1.0)
            }).fold(0.0, f32::max),
        };
        for k in (0..n).filter(|&k| fr(k) > 0.0) {
            base[k] = base[k].max(unit * fr(k));
        }
    } else if let (true, Some(r)) = (stretch, room) {
        let auto: Vec<usize> = (0..n).filter(|&k| list[k].max == Len::Auto).collect();
        let rest = r - gaps - base.iter().sum::<f32>();
        if rest > 0.0 {
            for &k in &auto {
                base[k] += rest / auto.len() as f32;
            }
        }
    }
    base
}

/// Where items of a grid are: first column and row, and how many of each.
struct Spot {
    b: usize,
    at: [usize; 2],
    span: [usize; 2],
}

struct Grid {
    spots: Vec<Spot>,
    cols: Vec<Track>,
    rows: Vec<Track>,
    gap: (f32, f32),
}

impl Tree {
    fn place(&mut self, b: usize, iw: Option<f32>, ih: Option<f32>) -> Grid {
        let s = self.of(b);
        let u = s.units();
        let gap = (s.gap.1.or0(iw.unwrap_or(0.0)), s.gap.0.or0(ih.unwrap_or(0.0)));
        let (mut cols, mut names, fit) = tracks(&s.cols, &u, iw, gap.0);
        let (mut rows, mut row_names, _) = tracks(&s.rows, &u, ih, gap.1);
        let mut gap = gap;
        let given = |l: &[f32]| -> Vec<Track> {
            let one = |w: f32| if w.is_nan() { Len::Auto } else { Len::Fix(w, 0.0) };
            l.iter().map(|&w| Track { min: one(w), max: one(w) }).collect()
        };
        if let (Some((l, g)), true) = (&self.all[b].subs[0], shared(&s.cols)) {
            (cols, gap.0) = (given(l), if s.gap.1 == Len::Auto { *g } else { gap.0 });
        }
        if let (Some((l, g)), true) = (&self.all[b].subs[1], shared(&s.rows)) {
            (rows, gap.1) = (given(l), if s.gap.0 == Len::Auto { *g } else { gap.1 });
        }
        // named areas
        let areas: Vec<Vec<&str>> = css::words(&s.areas).iter().filter(|w| w.starts_with(['"', '\''])).map(|w| w.trim_matches(['"', '\'']).split_whitespace().collect()).collect();
        let mut seen: Vec<&str> = vec![];
        for (y, line) in areas.iter().enumerate() {
            for (x, a) in line.iter().enumerate() {
                if *a == "." || seen.contains(a) {
                    continue;
                }
                seen.push(a);
                let w = line[x..].iter().take_while(|b| *b == a).count();
                let h = areas[y..].iter().take_while(|l| l.get(x) == Some(a)).count();
                names.extend([(format!("{a}-start"), x), (format!("{a}-end"), x + w)]);
                row_names.extend([(format!("{a}-start"), y), (format!("{a}-end"), y + h)]);
            }
        }
        let auto = |v: &str| -> Vec<Track> {
            let t = tracks(v, &u, None, 0.0).0;
            if t.is_empty() { vec![track("auto", &u)] } else { t }
        };
        let (auto_cols, auto_rows) = (auto(&s.auto_cols), auto(&s.auto_rows));
        while cols.len() < areas.iter().map(|l| l.len()).max().unwrap_or(0) {
            cols.push(auto_cols[0].clone());
        }
        while rows.len() < areas.len() {
            rows.push(auto_rows[0].clone());
        }
        // what each item says about its lines: a place or nothing, and how many tracks
        let line = |v: &str, names: &[(String, usize)], n: usize, end: bool| -> (Option<i32>, usize) {
            let v = v.trim();
            if let Some(r) = v.strip_prefix("span") {
                return (None, r.trim().parse().unwrap_or(1).clamp(1, 1000));
            }
            if let Ok(k) = v.split_whitespace().next().unwrap_or("").parse::<i32>() {
                return (Some(if k < 0 { n as i32 + 1 + k } else { k - 1 }.clamp(-1000, 1000)), 0);
            }
            let side = format!("{v}-{}", if end { "end" } else { "start" });
            (names.iter().find(|x| x.0 == side || x.0 == v).map(|x| x.1 as i32), 0)
        };
        let flow = &s.auto_flow;
        let down = flow.contains("column");
        let dense = flow.contains("dense");
        let mut spots: Vec<Spot> = vec![];
        let mut waiting: Vec<(usize, [Option<usize>; 2], [usize; 2])> = vec![];
        for k in self.members(b) {
            let p = &self.all[k].style.place;
            let (mut at, mut span) = ([None; 2], [1; 2]);
            for (axis, (a, z, names, n)) in [(&p[1], &p[3], &names, cols.len()), (&p[0], &p[2], &row_names, rows.len())].into_iter().enumerate() {
                let (from, s1) = line(a, names, n, false);
                let (to, s2) = line(z, names, n, true);
                (at[axis], span[axis]) = match (from, to) {
                    (Some(a), Some(z)) => (Some(a.min(z).max(0) as usize), (z - a).unsigned_abs().max(1) as usize),
                    (Some(a), None) => (Some(a.max(0) as usize), s2.max(1)),
                    (None, Some(z)) => (Some((z - s1.max(1) as i32).max(0) as usize), s1.max(1)),
                    (None, None) => (None, s1.max(s2).max(1)),
                };
            }
            waiting.push((k, at, span));
        }
        // `main` is the axis that fills up first
        let main = down as usize;
        let wide = waiting.iter().map(|w| w.1[main].unwrap_or(0) + w.2[main]).fold(if down { rows.len() } else { cols.len() }, usize::max).max(1);
        let mut taken: Vec<Vec<bool>> = vec![];
        let free = |taken: &Vec<Vec<bool>>, at: [usize; 2], span: [usize; 2]| (at[1 - main]..at[1 - main] + span[1 - main]).all(|l| taken.get(l).is_none_or(|t| !t[at[main].min(wide)..(at[main] + span[main]).min(wide)].contains(&true)));
        let mut put = |taken: &mut Vec<Vec<bool>>, b: usize, at: [usize; 2], span: [usize; 2]| {
            while taken.len() < at[1 - main] + span[1 - main] {
                taken.push(vec![false; wide]);
            }
            for l in &mut taken[at[1 - main]..at[1 - main] + span[1 - main]] {
                l[at[main].min(wide)..(at[main] + span[main]).min(wide)].fill(true);
            }
            spots.push(Spot { b, at, span });
        };
        for &(b, at, span) in waiting.iter().filter(|w| w.1[0].is_some() && w.1[1].is_some()) {
            put(&mut taken, b, [at[0].unwrap_or(0), at[1].unwrap_or(0)], span);
        }
        for &(b, at, span) in waiting.iter().filter(|w| w.1[1 - main].is_some() && w.1[main].is_none()) {
            let l = at[1 - main].unwrap_or(0);
            let of = |x: usize| if main == 0 { [x, l] } else { [l, x] };
            let x = (0..wide.saturating_sub(span[main]) + 1).find(|&x| free(&taken, of(x), span)).unwrap_or(0);
            put(&mut taken, b, of(x), span);
        }
        let (mut x, mut l) = (0usize, 0usize);
        for &(b, at, span) in waiting.iter().filter(|w| w.1[1 - main].is_none()) {
            if dense {
                (x, l) = (0, 0);
            }
            let of = |x: usize, l: usize| if main == 0 { [x, l] } else { [l, x] };
            if let Some(fixed) = at[main] {
                if fixed < x {
                    l += 1;
                }
                x = fixed;
                while !free(&taken, of(x, l), span) {
                    l += 1;
                }
            } else {
                while x + span[main] > wide && x > 0 || !free(&taken, of(x, l), span) {
                    x += 1;
                    if x + span[main] > wide {
                        (x, l) = (0, l + 1);
                    }
                }
            }
            put(&mut taken, b, of(x, l), span);
            x += span[main];
        }
        let most = |axis: usize| spots.iter().map(|s| s.at[axis] + s.span[axis]).max().unwrap_or(0);
        let (w, h) = (most(0), most(1));
        for k in 0..w.saturating_sub(cols.len()) {
            cols.push(auto_cols[k % auto_cols.len()].clone());
        }
        for k in 0..h.saturating_sub(rows.len()) {
            rows.push(auto_rows[k % auto_rows.len()].clone());
        }
        // empty tracks that were only there in case
        for k in fit.rev() {
            if k < cols.len() && !spots.iter().any(|s| (s.at[0]..s.at[0] + s.span[0]).contains(&k)) {
                cols.remove(k);
                spots.iter_mut().filter(|s| s.at[0] > k).for_each(|s| s.at[0] -= 1);
            }
        }
        Grid { spots, cols, rows, gap }
    }

    fn across(&mut self, g: &Grid) -> Vec<(usize, usize, f32, f32)> {
        let mut out = vec![];
        for p in &g.spots {
            let s = self.of(p.b);
            if shared(&s.cols) && flexy(s.display) {
                // what is in a grid that shares these columns asks for room in them itself
                self.share(p.b, 0, vec![f32::NAN; p.span[0]], g.gap.0);
                let (m, (pad, rim)) = (self.margins(p.b, 0.0), self.frame(p.b, 0.0));
                let inner = self.place(p.b, None, None);
                let half = (inner.gap.0 - g.gap.0) / 2.0;
                for (at, n, lo, hi) in self.across(&inner) {
                    let edge = if at == 0 { m[3] + pad[3] + rim[3] } else { half } + if at + n >= p.span[0] { m[1] + pad[1] + rim[1] } else { half };
                    out.push((p.at[0] + at, n, lo + edge, hi + edge));
                }
                continue;
            }
            let (mut lo, hi) = self.outer_span(p.b);
            if s.over.0 != K::Visible && s.min.0 == Len::Auto {
                lo = 0.0;
            }
            out.push((p.at[0], p.span[0], lo, hi));
        }
        out
    }

    /// Hands tracks to a grid inside this one.
    fn share(&mut self, b: usize, axis: usize, l: Vec<f32>, gap: f32) {
        let x = &mut self.all[b];
        x.subs[axis] = Some((l, gap));
        (x.last, x.spans) = (None, [None; 2]);
        x.seen.clear();
    }

    /// The same with their sizes, less what the inner grid has around it.
    fn share_out(&mut self, p: &Spot, axis: usize, list: &[f32], gap: f32, cw: f32) {
        let (m, (pad, rim)) = (self.margins(p.b, cw), self.frame(p.b, cw));
        let (a, z) = if axis == 0 { (3, 1) } else { (0, 2) };
        let mut l = list[p.at[axis].min(list.len())..(p.at[axis] + p.span[axis]).min(list.len())].to_vec();
        // (a gap of its own takes from the tracks beside it)
        let own = if axis == 0 { &self.all[p.b].style.gap.1 } else { &self.all[p.b].style.gap.0 };
        let (half, n) = (own.at(Some(cw)).map_or(0.0, |own| (own - gap) / 2.0), l.len());
        for (k, w) in l.iter_mut().enumerate() {
            let before = if k == 0 { m[a] + pad[a] + rim[a] } else { half };
            let after = if k + 1 == n { m[z] + pad[z] + rim[z] } else { half };
            *w = (*w - before - after).max(0.0);
        }
        self.share(p.b, axis, l, gap);
    }

    fn grid_span(&mut self, b: usize) -> (f32, f32) {
        let g = self.place(b, None, None);
        let needs = self.across(&g);
        let sum = |needs: &[(usize, usize, f32, f32)]| sizes(&g.cols, needs, None, g.gap.0, false).iter().sum::<f32>() + g.gap.0 * (g.cols.len().max(1) - 1) as f32;
        let least: Vec<_> = needs.iter().map(|n| (n.0, n.1, n.2, n.2)).collect();
        (sum(&least), sum(&needs))
    }

    fn grid(&mut self, b: usize, iw: f32, ih: Option<f32>, low: f32) -> Inner {
        let s = self.of(b);
        let (ox, oy) = self.corner(b);
        let g = self.place(b, Some(iw), ih);
        let needs = self.across(&g);
        let loose = |k: K| matches!(k, K::Normal | K::Stretch);
        let cols = sizes(&g.cols, &needs, Some(iw), g.gap.0, loose(s.justify));
        let area = |list: &[f32], at: usize, span: usize, gap: f32| list[at.min(list.len())..(at + span).min(list.len())].iter().sum::<f32>() + gap * (span.max(1) - 1) as f32;
        let mut asks = vec![];
        let mut needs = vec![];
        for p in &g.spots {
            let ks = self.of(p.b);
            let w = area(&cols, p.at[0], p.span[0], g.gap.0);
            let m = self.margins(p.b, w);
            let pic = matches!(self.all[p.b].kind, Kind::Pic(_));
            let side = if ks.justify_own == K::Auto { s.justify_items } else { ks.justify_own };
            let fill = (side == K::Stretch || side == K::Normal && !pic) && ks.w == Len::Auto && ks.margin[1] != Len::Auto && ks.margin[3] != Len::Auto;
            let ask = Ask { cw: w, ch: None, w: None, h: None, fit: !fill };
            let subs = [flexy(ks.display) && shared(&ks.cols), flexy(ks.display) && shared(&ks.rows)];
            if subs[0] {
                self.share_out(p, 0, &cols, g.gap.0, w);
            }
            if subs[1] {
                self.share(p.b, 1, vec![f32::NAN; p.span[1]], g.gap.1);
            }
            let h = self.measure(p.b, ask).h + m[0] + m[2];
            if subs[1] && p.span[1] > 1 {
                let (pad, rim) = self.frame(p.b, w);
                for (k, h) in self.all[p.b].rows.clone().into_iter().enumerate().take(p.span[1]) {
                    let edge = if k == 0 { m[0] + pad[0] + rim[0] } else { 0.0 } + if k + 1 == p.span[1] { m[2] + pad[2] + rim[2] } else { 0.0 };
                    needs.push((p.at[1] + k, 1, h + edge, h + edge));
                }
            } else {
                needs.push((p.at[1], p.span[1], h, h));
            }
            asks.push((ask, w, m, side, subs[1]));
        }
        let mut rows = sizes(&g.rows, &needs, ih, g.gap.1, loose(s.content_align));
        let gaps = g.gap.1 * (rows.len().max(1) - 1) as f32;
        let used = rows.iter().sum::<f32>() + gaps;
        if ih.is_none() && used < low {
            rows = sizes(&g.rows, &needs, Some(low), g.gap.1, loose(s.content_align));
        }
        let used = rows.iter().sum::<f32>() + gaps;
        let wide = cols.iter().sum::<f32>() + g.gap.0 * (cols.len().max(1) - 1) as f32;
        let (x0, dx) = spread(s.justify, iw - wide, cols.len());
        let (y0, dy) = spread(s.content_align, ih.unwrap_or(used.max(low)) - used, rows.len());
        let mut r = Inner { h: used, ..Inner::default() };
        for (p, (ask, w, m, side, sub)) in g.spots.iter().zip(asks) {
            if sub {
                self.share_out(p, 1, &rows, g.gap.1, w);
            }
            let ks = self.of(p.b);
            let h = area(&rows, p.at[1], p.span[1], g.gap.1 + dy);
            let w = w + dx * (p.span[0].max(1) - 1) as f32;
            let pic = matches!(self.all[p.b].kind, Kind::Pic(_));
            let own = if ks.own == K::Auto { s.items } else { ks.own };
            let auto = (ks.margin[0] == Len::Auto, ks.margin[2] == Len::Auto);
            let fill = (own == K::Stretch || own == K::Normal && !pic) && ks.h == Len::Auto && !auto.0 && !auto.1 && (ks.ratio.is_none() || own == K::Stretch);
            let o = self.lay(p.b, Ask { cw: w, ch: Some(h), h: fill.then(|| self.held(p.b, h - m[0] - m[2], Some(h))), ..ask });
            let (fx, fy) = (w - o.w - m[1] - m[3], h - o.h - m[0] - m[2]);
            let shift = |k: K, free: f32| match k {
                K::Center => free / 2.0,
                K::End | K::FlexEnd | K::Right => free,
                _ => 0.0,
            };
            let left = match (ks.margin[3] == Len::Auto, ks.margin[1] == Len::Auto) {
                (true, true) => fx.max(0.0) / 2.0,
                (true, _) => fx.max(0.0),
                _ => shift(side, fx),
            };
            let top = match auto {
                (true, true) => fy.max(0.0) / 2.0,
                (true, _) => fy.max(0.0),
                _ => shift(own, fy),
            };
            let x = x0 + area(&cols, 0, p.at[0], 0.0) + (g.gap.0 + dx) * p.at[0] as f32 + left + m[3];
            let y = y0 + area(&rows, 0, p.at[1], 0.0) + (g.gap.1 + dy) * p.at[1] as f32 + top + m[0];
            (self.all[p.b].x, self.all[p.b].y) = (ox + x, oy + y);
            r.base = r.base.or(Some(oy + y + o.base.unwrap_or(o.h)));
        }
        r.end = r.base;
        self.all[b].rows = rows;
        r
    }
}

// ---------- tables ----------

struct Cell {
    b: usize,
    at: [usize; 2], // column and row
    span: [usize; 2],
}

/// How wide a column wants to be: at least, at most, set to, and its share of the table.
#[derive(Clone, Copy, Default)]
struct Col {
    lo: f32,
    hi: f32,
    set: Option<f32>,
    share: f32,
}

impl Tree {
    fn cells(&mut self, b: usize) -> (Vec<usize>, Vec<Cell>, usize) {
        let mut rows = vec![];
        for want in 0..3 {
            for &k in &self.all[b].kids {
                let d = self.all[k].style.display;
                let part = match d {
                    K::Head => 0,
                    K::Foot => 2,
                    _ => 1,
                };
                if part == want && self.boxy(k) {
                    match d {
                        K::Row => rows.push(k),
                        K::Head | K::Foot | K::Body => rows.extend(self.all[k].kids.iter().copied().filter(|&r| self.all[r].style.display == K::Row)),
                        _ => {}
                    }
                }
            }
        }
        let (mut cells, mut busy, mut wide): (Vec<Cell>, Vec<usize>, usize) = (vec![], vec![], 0);
        for (y, &r) in rows.iter().enumerate() {
            let mut x = 0;
            for &k in self.all[r].kids.iter().filter(|&&k| self.all[k].style.display == K::Cell) {
                while busy.get(x).is_some_and(|&b| b > y) {
                    x += 1;
                }
                let (w, h) = self.all[k].cover;
                let h = h.min(rows.len() - y).max(1);
                if busy.len() < x + w {
                    busy.resize(x + w, 0);
                }
                busy[x..x + w].fill(y + h);
                cells.push(Cell { b: k, at: [x, y], span: [w, h] });
                x += w;
                wide = wide.max(x);
            }
        }
        (rows, cells, wide)
    }

    fn cols(&mut self, b: usize, cells: &[Cell], n: usize) -> Vec<Col> {
        let s = self.of(b);
        let gap = if s.joined { 0.0 } else { s.gaps.0 };
        let mut cols = vec![Col::default(); n];
        let mut at = 0;
        let own: Vec<usize> = self.all[b].kids.iter().flat_map(|&k| if self.all[k].style.display == K::Cols && !self.all[k].kids.is_empty() { self.all[k].kids.clone() } else { vec![k] }).filter(|&k| matches!(self.all[k].style.display, K::Col | K::Cols)).collect();
        for k in own {
            for c in cols.iter_mut().skip(at).take(self.all[k].cover.0) {
                match &self.all[k].style.w {
                    Len::Fix(p, share) if *share == 0.0 => c.set = Some(*p),
                    Len::Fix(_, share) => c.share = *share,
                    _ => {}
                }
            }
            at += self.all[k].cover.0;
        }
        for wide in [false, true] {
            for c in cells.iter().filter(|c| (c.span[0] > 1) == wide) {
                let (lo, hi) = self.span(c.b);
                let w = self.all[c.b].style.w.clone();
                let on = c.at[0]..c.at[0] + c.span[0];
                if !wide {
                    let col = &mut cols[c.at[0]];
                    (col.lo, col.hi) = (col.lo.max(if w.at(None).is_some() { self.inner_span(c.b).0 } else { lo }), col.hi.max(hi));
                    match w {
                        Len::Fix(_, share) if share > 0.0 => col.share = col.share.max(share),
                        Len::Auto => {}
                        _ => col.set = Some(col.set.unwrap_or(0.0).max(hi)),
                    }
                    continue;
                }
                let inside = gap * (c.span[0] - 1) as f32;
                let all: f32 = cols[on.clone()].iter().map(|c| c.hi).sum();
                let (lo, hi) = (lo - inside - cols[on.clone()].iter().map(|c| c.lo).sum::<f32>(), hi - inside - all);
                let n = c.span[0] as f32;
                for c in &mut cols[on] {
                    let k = if all > 0.0 { c.hi / all } else { 1.0 / n };
                    c.lo += lo.max(0.0) * k;
                    c.hi = (c.hi + hi.max(0.0) * k).max(c.lo);
                }
            }
        }
        for c in &mut cols {
            c.hi = c.set.unwrap_or(c.hi).max(c.lo);
        }
        cols
    }

    fn captions(&self, b: usize) -> Vec<usize> {
        self.all[b].kids.iter().copied().filter(|&k| self.all[k].style.display == K::Caption).collect()
    }

    fn table_span(&mut self, b: usize) -> (f32, f32) {
        let (_, cells, n) = self.cells(b);
        let cols = self.cols(b, &cells, n);
        let s = self.of(b);
        let gaps = if s.joined { 0.0 } else { s.gaps.0 * (n + 1) as f32 };
        let (lo, mut hi) = cols.iter().fold((0.0, 0.0f32), |a, c| (a.0 + c.lo, a.1 + c.hi));
        // (a column that is a share of the table makes the table wide enough for it)
        let plain: f32 = cols.iter().filter(|c| c.share == 0.0).map(|c| c.hi).sum();
        let rest = 1.0 - cols.iter().map(|c| c.share).sum::<f32>();
        hi = cols.iter().filter(|c| c.share > 0.0).fold(hi, |h, c| h.max(c.hi / c.share));
        if rest < 1.0 && plain > 0.0 {
            hi = hi.max(plain / rest.max(0.0001)).min(100_000.0);
        }
        let mut heads = 0.0f32;
        for k in self.captions(b) {
            heads = heads.max(self.outer_span(k).0);
        }
        ((lo + gaps).max(heads), (hi + gaps).max(heads))
    }

    fn table(&mut self, b: usize, iw: f32, low: f32) -> Inner {
        let s = self.of(b);
        let (rows, cells, n) = self.cells(b);
        if s.joined {
            self.join(b, &cells);
        }
        let (gx, gy) = if s.joined { (0.0, 0.0) } else { s.gaps };
        let mut cols = self.cols(b, &cells, n);
        if s.fixed_table && s.w != Len::Auto {
            // only the first row counts
            for (k, c) in cols.iter_mut().enumerate() {
                let first = cells.iter().find(|x| x.at == [k, 0] && x.span[0] == 1).map(|x| &self.all[x.b].style.w);
                let set = c.set.filter(|_| first.is_none_or(|w| *w != Len::Auto));
                *c = Col { lo: set.unwrap_or(0.0), hi: set.unwrap_or(0.0), set, share: c.share };
            }
        }
        // give out the width: what everyone needs, then shares, set widths, what the rest would like
        let room = iw - gx * (n + 1) as f32;
        let mut w: Vec<f32> = cols.iter().map(|c| c.lo).collect();
        let mut rest = room - w.iter().sum::<f32>();
        for step in 0..3 {
            let want: Vec<f32> = cols.iter().zip(&w).map(|(c, w)| {
                let on = match step {
                    0 => c.share > 0.0,
                    1 => c.share == 0.0 && c.set.is_some(),
                    _ => c.share == 0.0 && c.set.is_none(),
                };
                if on { (if step == 0 { c.share * room } else { c.hi } - w).max(0.0) } else { 0.0 }
            }).collect();
            let all: f32 = want.iter().sum();
            let k = if all > 0.0 { (rest.max(0.0) / all).min(1.0) } else { 0.0 };
            w.iter_mut().zip(&want).for_each(|(w, x)| *w += x * k);
            rest -= all * k;
        }
        if rest > 0.01 && n > 0 {
            let free = |c: &Col| c.share == 0.0 && c.set.is_none();
            let some = cols.iter().any(free);
            let weight: Vec<f32> = cols.iter().map(|c| if some && !free(c) { 0.0 } else { c.hi.max(if s.fixed_table { 1.0 } else { 0.01 }) }).collect();
            let all: f32 = weight.iter().sum();
            w.iter_mut().zip(&weight).for_each(|(w, k)| *w += rest * k / all);
        }
        let x: Vec<f32> = (0..=n).map(|k| gx + w[..k].iter().sum::<f32>() + gx * k as f32).collect();
        // how high the rows are
        let (ox, oy) = self.corner(b);
        let mut y = 0.0;
        for k in self.captions(b) {
            let m = self.margins(k, iw);
            let o = self.lay(k, Ask { cw: iw, ch: None, w: None, h: None, fit: false });
            (self.all[k].x, self.all[k].y) = (ox + m[3], oy + y + m[0]);
            y += o.h + m[0] + m[2];
        }
        let head = y;
        let mut high: Vec<f32> = rows.iter().map(|&r| self.all[r].style.h.at(None).unwrap_or(0.0)).collect();
        let mut up = vec![0.0f32; rows.len()];
        let mut asks = vec![];
        for c in &cells {
            let cw = x[c.at[0] + c.span[0]] - x[c.at[0]] - gx;
            self.all[c.b].sink = 0.0;
            self.all[c.b].last = None;
            let was = self.of(c.b);
            // (its own height is only the least it has)
            let set = was.h.at(None).map(|h| {
                let (p, r) = self.frame(c.b, cw);
                h + if was.border_box { 0.0 } else { p[0] + p[2] + r[0] + r[2] }
            });
            if was.h != Len::Auto {
                Rc::make_mut(&mut self.all[c.b].style).h = Len::Auto;
            }
            let ask = Ask { cw, ch: None, w: Some(cw), h: None, fit: false };
            let o = self.lay_in(c.b, ask, None);
            self.all[c.b].style = was.clone();
            let based = !matches!(was.valign, Ok(K::Top | K::Middle | K::Bottom));
            let base = o.base.filter(|_| based);
            if let Some(v) = base {
                up[c.at[1]] = up[c.at[1]].max(v);
            }
            asks.push((ask, o.h.max(set.unwrap_or(0.0)), base));
        }
        for (c, (_, h, base)) in cells.iter().zip(&asks) {
            let h = h + base.map_or(0.0, |v| up[c.at[1]] - v);
            if c.span[1] == 1 {
                high[c.at[1]] = high[c.at[1]].max(h);
            }
        }
        for (c, (_, h, _)) in cells.iter().zip(&asks).filter(|c| c.0.span[1] > 1) {
            let on = c.at[1]..c.at[1] + c.span[1];
            let short = h - high[on.clone()].iter().sum::<f32>() - gy * (c.span[1] - 1) as f32;
            if short > 0.0 {
                high[on.end - 1] += short;
            }
        }
        let used = high.iter().sum::<f32>() + gy * (rows.len() + 1) as f32;
        if low - head > used && !rows.is_empty() {
            let (more, sum) = (low - head - used, high.iter().sum::<f32>());
            let n = rows.len() as f32;
            high.iter_mut().for_each(|h| *h += more * if sum > 0.0 { *h / sum } else { 1.0 / n });
        }
        let top: Vec<f32> = (0..=rows.len()).map(|k| head + gy + high[..k].iter().sum::<f32>() + gy * k as f32).collect();
        let mut r = Inner::default();
        for (c, (ask, _, base)) in cells.iter().zip(asks) {
            let h = top[c.at[1] + c.span[1]] - top[c.at[1]] - gy;
            self.all[c.b].sink = base.map_or(0.0, |v| up[c.at[1]] - v);
            let o = self.lay_in(c.b, Ask { h: Some(h), ch: Some(h), ..ask }, None);
            // (places count from the row)
            (self.all[c.b].x, self.all[c.b].y) = (x[c.at[0]] - gx, 0.0);
            if c.at[1] == 0 {
                r.base = r.base.or(o.base.map(|v| oy + top[0] + v));
            }
        }
        let wide = (x[n] - 2.0 * gx).max(0.0);
        for (k, &row) in rows.iter().enumerate() {
            let parent = self.all[row].up;
            (self.all[row].x, self.all[row].y, self.all[row].w, self.all[row].h) = (ox + gx, oy + top[k], wide, high[k]);
            if parent != b {
                let g = &mut self.all[parent];
                if g.kids.first() == Some(&row) {
                    (g.x, g.y, g.w, g.h) = (ox + gx, oy + top[k], wide, 0.0);
                }
                let (gy, bottom) = (g.y, oy + top[k] + high[k]);
                g.h = bottom - gy;
                (self.all[row].x, self.all[row].y) = (0.0, oy + top[k] - gy);
            }
        }
        r.h = if rows.is_empty() { head } else { top[rows.len()] };
        r.end = r.base;
        r
    }

    /// Cells that share their borders: of the two that meet, the heavier one is drawn.
    fn join(&mut self, b: usize, cells: &[Cell]) {
        let mut all: Vec<[Edge; 4]> = cells.iter().map(|c| self.all[c.b].style.edge).collect();
        let outer = self.all[b].style.edge;
        let find = |x: usize, y: usize| cells.iter().position(|c| (c.at[0]..c.at[0] + c.span[0]).contains(&x) && (c.at[1]..c.at[1] + c.span[1]).contains(&y));
        let (w, h) = cells.iter().fold((0, 0), |a, c| (a.0.max(c.at[0] + c.span[0]), a.1.max(c.at[1] + c.span[1])));
        for k in 0..cells.len() {
            let [x, y] = cells[k].at;
            for (mine, theirs, near) in [(3, 1, if x > 0 { find(x - 1, y) } else { None }), (0, 2, if y > 0 { find(x, y - 1) } else { None })] {
                match near {
                    Some(n) => {
                        let (a, z) = (all[k][mine], all[n][theirs]);
                        all[k][mine] = if a.w >= z.w { Edge { color: a.color.or(Some(self.all[cells[k].b].style.color)), ..a } } else { Edge { color: z.color.or(Some(self.all[cells[n].b].style.color)), ..z } };
                        all[n][theirs].w = 0.0;
                    }
                    None if outer[mine].w > all[k][mine].w => all[k][mine] = Edge { color: outer[mine].color.or(Some(self.all[b].style.color)), ..outer[mine] },
                    None => {}
                }
            }
            for (side, last) in [(1, x + cells[k].span[0] >= w), (2, y + cells[k].span[1] >= h)] {
                if last && outer[side].w > all[k][side].w {
                    all[k][side] = Edge { color: outer[side].color.or(Some(self.all[b].style.color)), ..outer[side] };
                }
            }
        }
        for (c, e) in cells.iter().zip(all) {
            self.all[c.b].edges = Some(e);
            self.all[c.b].spans = [None; 2];
        }
        self.all[b].edges = Some(outer.map(|e| Edge { w: 0.0, ..e }));
    }

    // ---------- the whole page ----------

    /// The addresses of the pictures on the page.
    pub fn pictures(&self) -> Vec<Rc<str>> {
        let mut out: Vec<Rc<str>> = vec![];
        for b in &self.all {
            if let Kind::Pic(Pic::Url(u)) = &b.kind {
                out.push(u.clone());
            }
            for l in b.style.layers.iter().chain(&b.style.masks) {
                if let Some(style::Image::Url(u)) = &l.image {
                    out.push(u.clone());
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// The addresses of the fonts that the text needs.
    pub fn letters_from(&self) -> Vec<Rc<str>> {
        let mut out = vec![];
        for b in &self.all {
            if let Kind::Text(t) = &b.kind {
                self.fonts.want(&b.style, t, &mut out);
            }
        }
        out
    }

    /// Tells every picture its own size.
    pub fn sized(&mut self, size: &dyn Fn(&str) -> [Option<f32>; 3]) {
        let mut lost = vec![];
        for (k, b) in self.all.iter_mut().enumerate() {
            if let Kind::Pic(Pic::Url(u)) = &b.kind {
                let s = size(u);
                if s[2].is_some() {
                    b.natural = s;
                } else {
                    lost.push(k);
                }
            }
        }
        for b in lost {
            // its words instead, unless it has none
            let (x, size) = (&mut self.all[b], Some(16.0));
            let (inline, alt) = (x.style.display == K::InlineBlock, x.alt.clone());
            let words = alt.as_ref().is_some_and(|a| !a.is_empty());
            if inline && (alt.is_some() || x.style.w == Len::Auto || x.style.h == Len::Auto) {
                let s = Rc::make_mut(&mut x.style);
                (s.w, s.h, s.ratio) = (Len::Auto, Len::Auto, None);
            }
            x.kind = Kind::Pic(Pic::Empty);
            x.natural = if words || alt.is_none() { [size, size, None] } else { [Some(0.0), Some(0.0), None] };
            if let (Some(a), true) = (alt, words) {
                x.kind = Kind::Block;
                let (mut s, up) = (x.style.plain(K::InlineBlock), x.up);
                if inline && up != NONE {
                    s.ruled = self.all[up].style.ruled.clone();
                }
                let s = Rc::new(s);
                let icon = self.add(NONE, b, Kind::Pic(Pic::Lost), Rc::new(Style { float: K::Left, display: K::Block, ..(*s).clone() }));
                self.all[icon].natural = [size, size, None];
                self.add(NONE, b, Kind::Text(a), s);
            }
        }
    }

    /// Gives every box its place on a page of the usual width.
    pub fn layout(&mut self) {
        self.lay(0, Ask { cw: view_w(), ch: Some(VIEW_H), w: Some(view_w()), h: Some(VIEW_H), fit: false });
        let mut stack = vec![(0usize, 0.0f32, 0.0f32, false)];
        let mut height = 0.0f32;
        while let Some((b, x, y, cut)) = stack.pop() {
            let s = self.of(b);
            if s.position == K::Relative && self.boxy(b) {
                let (cw, ch) = self.all.get(self.base(b)).map_or((view_w(), VIEW_H), |p| (p.w, p.h));
                let at = |k: usize, l: f32| s.inset[k].at(Some(l));
                self.all[b].x += at(3, cw).or(at(1, cw).map(|r| -r)).unwrap_or(0.0);
                self.all[b].y += at(0, ch).or(at(2, ch).map(|r| -r)).unwrap_or(0.0);
            } else if s.out_of_flow() && self.boxy(b) {
                self.absolute(b, &s);
            }
            let me = &self.all[b];
            let inline = matches!(me.kind, Kind::Inline);
            let (ax, ay) = if inline || matches!(me.kind, Kind::Text(_) | Kind::Break) { (x, y) } else { (x + me.x, y + me.y) };
            if !cut && s.position != K::Fixed && self.boxy(b) {
                height = height.max(ay + me.h);
            }
            let top = b == 0 || self.all[me.up].up == NONE || self.all[self.all[me.up].up].up == NONE;
            let cut = cut || (s.clips() && !top) || s.position == K::Fixed;
            stack.extend(me.kids.iter().rev().map(|&k| (k, ax, ay, cut)));
        }
        self.height = height.max(1.0);
    }

    /// Where a box is on the page.
    pub fn at(&self, b: usize) -> (f32, f32) {
        let (mut x, mut y, mut k) = (self.all[b].x, self.all[b].y, self.base(b));
        while k != NONE {
            (x, y) = (x + self.all[k].x, y + self.all[k].y);
            k = self.base(k);
        }
        (x, y)
    }

    /// What a box placed by hand counts from: the nearest one that holds such things, or the page.
    pub fn holder(&self, b: usize) -> usize {
        let fixed = self.all[b].style.position == K::Fixed;
        let mut p = self.all[b].up;
        while p != 0 && p != NONE {
            let s = &self.all[p].style;
            if !s.moves.is_empty() || s.moved.iter().any(|m| m.is_some()) || s.filter.is_some() || (s.position != K::Static && !fixed) {
                return p;
            }
            p = self.all[p].up;
        }
        NONE
    }

    fn absolute(&mut self, b: usize, s: &Rc<Style>) {
        let p = self.holder(b);
        let (bx, by, bw, bh) = if p == NONE {
            (0.0, 0.0, view_w(), VIEW_H)
        } else {
            let (x, y) = self.at(p);
            let q = &self.all[p];
            (x + q.rim[3], y + q.rim[0], q.w - q.rim[1] - q.rim[3], q.h - q.rim[0] - q.rim[2])
        };
        let from = self.base(b);
        let (fx, fy) = if from == NONE { (0.0, 0.0) } else { self.at(from) };
        let m = self.margins(b, bw);
        let side = |k: usize| s.inset[k].at(Some(if k % 2 == 1 { bw } else { bh }));
        let [t, r, d, l] = [side(0), side(1), side(2), side(3)];
        let pic = matches!(self.all[b].kind, Kind::Pic(_));
        let left = bw - l.unwrap_or(0.0) - r.unwrap_or(0.0);
        let mut ask = Ask { cw: left.max(0.0), ch: Some(bh), w: None, h: None, fit: l.is_none() || r.is_none() };
        if s.w != Len::Auto || s.min.0 != Len::Auto || s.max.0 != Len::Auto {
            // (a width of its own counts from the whole box, not from what the sides leave)
            let w = self.width_of(b, &Ask { cw: bw, ..ask });
            let auto = s.w == Len::Auto;
            let free = if auto { self.width_of(b, &ask).min(w) } else { w };
            let max = s.max.0.at(Some(bw));
            ask.w = Some(if auto && max.is_none() { self.width_of(b, &ask) } else if auto { free } else { w });
        }
        if let (Some(t), Some(d), true, false) = (t, d, s.h == Len::Auto && s.ratio.is_none(), pic) {
            let h = self.held(b, bh - t - d - m[0] - m[2], Some(bh));
            ask.h = Some(h);
        }
        ask.cw = if ask.w.is_some() { bw } else { ask.cw };
        let (sx, sy) = (self.all[b].x, self.all[b].y);
        let o = self.lay(b, ask);
        let auto = |k: usize| s.margin[k] == Len::Auto;
        // without sides it stays where it would have been: in a flexible row, where that would put it
        let up = self.all[b].up;
        let ps = self.of(up);
        let rest = |t: &Tree, tall: bool| {
            let q = &t.all[up];
            let flex = matches!(ps.display, K::Flex | K::InlineFlex);
            let grid = matches!(ps.display, K::Grid | K::InlineGrid);
            if !flex && !grid {
                return 0.0;
            }
            let row = grid || matches!(ps.flow, K::Across | K::AcrossBack);
            let free = if tall { q.h - q.pad[0] - q.pad[2] - q.rim[0] - q.rim[2] - o.h - m[0] - m[2] } else { q.w - q.pad[1] - q.pad[3] - q.rim[1] - q.rim[3] - o.w - m[1] - m[3] };
            let own = if s.own == K::Auto { ps.items } else { s.own };
            let how = if row == tall { own } else if grid { if s.justify_own == K::Auto { ps.justify_items } else { s.justify_own } } else { ps.justify };
            match how {
                K::Center | K::Around | K::Evenly => free / 2.0,
                K::End | K::FlexEnd | K::Right => free,
                _ => 0.0,
            }
        };
        let x = match (l, r) {
            (Some(l), Some(_)) => {
                let free = left - o.w - m[1] - m[3];
                bx + l + m[3] + match (auto(3), auto(1)) {
                    (true, true) => free.max(0.0) / 2.0,
                    (true, false) => free,
                    _ => 0.0,
                }
            }
            (Some(l), None) => bx + l + m[3],
            (None, Some(r)) => bx + bw - r - m[1] - o.w,
            _ => fx + sx + m[3] + rest(self, false),
        };
        let y = match (t, d) {
            (Some(t), Some(d)) if auto(0) && auto(2) => by + t + ((bh - t - d - o.h) / 2.0).max(0.0),
            (Some(t), _) => by + t + m[0],
            (None, Some(d)) => by + bh - d - m[2] - o.h,
            _ => fy + sy + m[0] + rest(self, true),
        };
        (self.all[b].x, self.all[b].y) = (x - fx, y - fy);
    }
}
