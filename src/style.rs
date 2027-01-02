// Which rules apply to an element, and the look they add up to.
use crate::css::{self, Color, Comb, Compound, Decl, Len, Pseudo, Rule, Selector, Sheet, Test, Units};
use crate::page::{Doc, Node};
use std::cell::RefCell;
use std::rc::Rc;

// ---------- matching ----------

pub fn is_elem(n: &Node) -> bool {
    !n.tag.is_empty() && !n.tag.starts_with('#')
}

fn siblings(doc: &Doc, i: usize) -> &[usize] {
    doc.nodes[i].parent.map_or(&[], |p| &doc.nodes[p].children)
}

fn before(doc: &Doc, i: usize) -> impl Iterator<Item = usize> + '_ {
    let all = siblings(doc, i);
    let at = all.iter().position(|&s| s == i).unwrap_or(0);
    all[..at].iter().rev().copied().filter(|&s| is_elem(&doc.nodes[s]))
}

fn after(doc: &Doc, i: usize) -> impl Iterator<Item = usize> + '_ {
    siblings(doc, i).iter().copied().skip_while(move |&s| s != i).skip(1).filter(|&s| is_elem(&doc.nodes[s]))
}

fn passes(doc: &Doc, i: usize, t: &Test) -> bool {
    let n = &doc.nodes[i];
    match t {
        Test::Never => false,
        Test::Root => n.tag == "html",
        Test::Link => matches!(n.tag.as_str(), "a" | "area") && n.attr("href").is_some(),
        Test::Empty => n.children.iter().all(|&c| doc.nodes[c].tag == "#comment" || (doc.nodes[c].tag.is_empty() && doc.nodes[c].text.is_empty())),
        Test::Checked => {
            n.attr("data-ne-checked").is_some()
                || n.attr("data-ne-selected").is_some()
                || ((n.attr("checked").is_some() || n.attr("selected").is_some()) && n.attr("data-ne-unchecked").is_none() && n.attr("data-ne-unselected").is_none())
        }
        Test::Disabled => n.attr("disabled").is_some(),
        Test::Required => n.attr("required").is_some(),
        Test::Blank => n.attr("placeholder").is_some() && n.attr("data-ne-value").or(n.attr("value")).unwrap_or("").is_empty(),
        Test::Nth { a, b, last, typed } => {
            let (at, all) = if *typed {
                let like = |k: &usize| doc.nodes[*k].tag == n.tag;
                let at = before(doc, i).filter(like).count();
                (at, if *last { at + 1 + after(doc, i).filter(like).count() } else { 0 })
            } else {
                (n.elem_index, n.elem_count)
            };
            let at = (if *last { all - at } else { at + 1 }) as i32 - b;
            if *a == 0 { at == 0 } else { at % a == 0 && at / a >= 0 }
        }
        Test::Is(all) => all.iter().any(|s| matches(doc, i, s)),
        Test::Not(all) => !all.iter().any(|s| matches(doc, i, s)),
        Test::Has(all) => all.iter().any(|s| {
            let beside = matches!(s.parts.last(), Some((_, Some(Comb::Next | Comb::Sib))));
            if beside { after(doc, i).any(|k| within(doc, k, s, i, true)) } else { within(doc, i, s, i, false) }
        }),
    }
}

fn within(doc: &Doc, k: usize, s: &Selector, of: usize, itself: bool) -> bool {
    (itself && tie(doc, k, &s.parts, Some(of))) || doc.nodes[k].children.iter().any(|&c| is_elem(&doc.nodes[c]) && within(doc, c, s, of, true))
}

fn fits(doc: &Doc, i: usize, c: &Compound) -> bool {
    let n = &doc.nodes[i];
    is_elem(n)
        && c.tag.as_ref().is_none_or(|t| *t == n.tag)
        && c.id.as_ref().is_none_or(|id| n.attr("id") == Some(id.as_str()))
        && c.classes.iter().all(|cl| n.classes.iter().any(|x| x == cl))
        && c.attrs.iter().all(|(k, op, v, fold)| {
            let Some(a) = n.attr(k) else { return false };
            let (x, y);
            let (a, v) = if *fold {
                (x, y) = (a.to_ascii_lowercase(), v.to_ascii_lowercase());
                (x.as_str(), y.as_str())
            } else {
                (a, v.as_str())
            };
            match op {
                0 => true,
                b'=' => a == v,
                b'~' => a.split_whitespace().any(|w| w == v),
                b'|' => a.strip_prefix(v).is_some_and(|r| r.is_empty() || r.starts_with('-')),
                _ if v.is_empty() => false,
                b'^' => a.starts_with(v),
                b'$' => a.ends_with(v),
                _ => a.contains(v),
            }
        })
        && c.tests.iter().all(|t| passes(doc, i, t))
}

fn tie(doc: &Doc, i: usize, parts: &[(Compound, Option<Comb>)], of: Option<usize>) -> bool {
    if !fits(doc, i, &parts[0].0) {
        return false;
    }
    let rest = &parts[1..];
    let up = doc.nodes[i].parent;
    if rest.is_empty() {
        // (a selector can only start with a combinator inside :has)
        return match (parts[0].1, of) {
            (None, None) => true,
            (Some(_), None) => false,
            (Some(Comb::Child), of) => up == of,
            (Some(Comb::Next), of) => before(doc, i).next() == of,
            (Some(Comb::Sib), Some(of)) => before(doc, i).any(|k| k == of),
            (_, Some(_)) => true,
        };
    }
    match parts[0].1 {
        Some(Comb::Child) => up.is_some_and(|p| tie(doc, p, rest, of)),
        Some(Comb::Next) => before(doc, i).next().is_some_and(|s| tie(doc, s, rest, of)),
        Some(Comb::Sib) => before(doc, i).any(|s| tie(doc, s, rest, of)),
        _ => std::iter::successors(up, |&p| doc.nodes[p].parent).any(|p| tie(doc, p, rest, of)),
    }
}

pub fn matches(doc: &Doc, i: usize, s: &Selector) -> bool {
    tie(doc, i, &s.parts, None)
}

/// The rules for an element (and for what `::before` and so on add to it), the weakest first.
pub fn rules<'a>(doc: &Doc, sheet: &'a Sheet, i: usize) -> Vec<&'a Rule> {
    let n = &doc.nodes[i];
    let id = n.attr("id").and_then(|id| sheet.by_id.get(id));
    let classes = n.classes.iter().filter_map(|c| sheet.by_class.get(c));
    let lists = id.into_iter().chain(classes).chain(sheet.by_tag.get(&n.tag)).chain([&sheet.any]);
    let mut out: Vec<&Rule> = lists.flatten().map(|&r| &sheet.rules[r]).filter(|r| matches(doc, i, &r.sel)).collect();
    out.sort_by_key(|r| (r.layer, r.sel.spec, r.order));
    out.dedup_by_key(|r| (r.order, r.sel.pseudo));
    out
}

// ---------- custom properties ----------

#[derive(Default)]
pub struct Vars {
    up: Option<Rc<Vars>>,
    /// (one that is made of others is put together when something first asks for it)
    own: RefCell<Vec<(u64, Rc<str>)>>,
    /// whether any of its own stay with the element they are set on
    alone: bool,
}

/// Where the next var() is.
fn var(v: &str) -> Option<usize> {
    v.as_bytes().windows(4).position(|w| w == b"var(")
}

impl Vars {
    fn get(&self, name: u64, sheet: &Sheet, depth: u32) -> Option<Rc<str>> {
        let known = sheet.initial.get(&name);
        let (mut at, mut set) = (Some(self), None);
        while let Some(v) = at {
            let found = v.own.borrow().iter().enumerate().rev().find(|(_, (k, _))| *k == name).map(|(i, (_, s))| (i, s.clone()));
            if let Some((i, mut s)) = found {
                if var(&s).is_some() {
                    s = v.fill(&s, sheet, depth).map_or("initial".into(), |s| s.into());
                    v.own.borrow_mut()[i].1 = s.clone();
                }
                set = Some(s).filter(|s| &**s != "initial");
                break;
            }
            at = v.up.as_deref().filter(|_| !known.is_some_and(|p| p.alone));
        }
        set.or_else(|| known?.initial.clone())
    }

    /// The value with every var() replaced; None when one of them has nothing to stand for.
    fn fill(&self, v: &str, sheet: &Sheet, depth: u32) -> Option<String> {
        let (mut out, mut rest) = (String::new(), v);
        while let Some(a) = var(rest) {
            out.push_str(&rest[..a]);
            let mut open = 1;
            let end = a + 4 + rest[a + 4..].bytes().position(|c| {
                open += (c == b'(') as i32 - (c == b')') as i32;
                open == 0
            }).unwrap_or(rest.len() - a - 4);
            let inner = &rest[a + 4..end];
            let (name, other) = match inner.split_once(',') {
                Some((n, o)) => (n, Some(o)),
                None => (inner, None),
            };
            let got = if depth < 20 { self.get(css::hash(name.trim()), sheet, depth + 1) } else { None };
            match (got, other) {
                (Some(g), _) => out.push_str(&g),
                (None, Some(o)) if depth < 20 => out.push_str(self.fill(o.trim(), sheet, depth + 1)?.as_str()),
                _ => return None,
            }
            if out.len() > 100_000 {
                return None;
            }
            rest = &rest[(end + 1).min(rest.len())..];
        }
        Some(out + rest)
    }
}

pub type Values = Vec<(&'static str, Rc<str>)>;

/// What an element (or its ::before…) is told, the weakest first, and the custom properties it has.
pub fn declared(doc: &Doc, sheet: &Sheet, i: usize, which: Pseudo, rules: &[&Rule], up: &Rc<Vars>) -> (Values, Rc<Vars>) {
    let own = if which == Pseudo::None { doc.nodes[i].attr("style") } else { None };
    let own = own.map(|s| css::parse_decls(s, sheet.full, sheet.page.as_ref())).unwrap_or_default();
    let of = |r: &&&Rule| r.sel.pseudo == which;
    let mut all: Vec<&Decl> = rules.iter().filter(of).flat_map(|r| r.decls.iter()).chain(&own).filter(|d| !d.important).collect();
    let weak = all.len();
    let mut last: Vec<&&Rule> = rules.iter().filter(of).filter(|r| r.decls.iter().any(|d| d.important)).collect();
    // (between layers, !important turns the order around)
    last.sort_by_key(|r| if r.layer == u16::MAX { 0 } else { u16::MAX - r.layer });
    all.extend(last.iter().flat_map(|r| r.decls.iter()).chain(&own).filter(|d| d.important));

    let mine: Vec<(u64, Rc<str>)> = all.iter().filter(|d| d.prop == "--").map(|d| (d.name, d.value.clone())).collect();
    let mut vars = up.clone();
    if !mine.is_empty() || up.alone {
        let alone = !sheet.initial.is_empty() && mine.iter().any(|(k, _)| sheet.initial.get(k).is_some_and(|p| p.alone));
        vars = Rc::new(Vars { up: Some(up.clone()), own: mine.into(), alone });
    }
    let value = |d: &Decl| match var(&d.value) {
        Some(_) => vars.fill(&d.value, sheet, 0).map_or("unset".into(), |s| s.into()),
        None => d.value.clone(),
    };
    let mut out: Values = vec![];
    // (the names of its animations, whether the last one keeps its end, and whether it goes on for ever)
    let (mut anim, mut kept, mut ever): (Rc<str>, bool, bool) = ("".into(), false, false);
    let play = |anim: &str, kept: bool, ever: bool, out: &mut Values| {
        let names = anim.split([' ', ',']);
        let a = match ever {
            true => names.filter_map(|w| sheet.ends.get(&format!("{w} "))).next_back(),
            false => names.filter_map(|w| sheet.ends.get(w)).next_back(),
        };
        if let (Some(a), true) = (a, kept || ever) {
            out.extend(a.iter().map(|d| (d.prop, value(d))));
        }
    };
    for (k, d) in all.iter().enumerate() {
        if k == weak {
            play(&anim, kept, ever, &mut out);
            anim = "".into();
        }
        if d.prop == "--" {
            continue;
        }
        let v = value(d);
        if d.prop.starts_with("anim") {
            if matches!(d.prop, "animation" | "animation-fill-mode") {
                kept = v.contains("forwards") || v.contains("both");
            }
            if matches!(d.prop, "animation" | "animation-iteration-count") {
                ever = sheet.full && v.contains("infinite");
            }
            if matches!(d.prop, "animation" | "animation-name") {
                anim = v;
            }
        } else {
            out.push((d.prop, v));
        }
    }
    play(&anim, kept, ever, &mut out);
    (out, vars)
}

// ---------- keywords ----------

macro_rules! words {
    ($($id:ident $s:literal)*) => {
        /// Every keyword a property here can have.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum K { $($id),* }
        const ALL: &[K] = &[$(K::$id),*];
        const WORDS: &str = concat!($($s, " "),*);
    };
}

words! {
    None "none" Auto "auto" Normal "normal"
    Block "block" Inline "inline" InlineBlock "inline-block" Flex "flex" InlineFlex "inline-flex" Grid "grid" InlineGrid "inline-grid"
    Table "table" InlineTable "inline-table" Row "table-row" Cell "table-cell" Body "table-row-group" Head "table-header-group" Foot "table-footer-group"
    Caption "table-caption" Col "table-column" Cols "table-column-group" ListItem "list-item" Contents "contents" FlowRoot "flow-root"
    Box "-webkit-box" InlineBox "-webkit-inline-box"
    Static "static" Relative "relative" Absolute "absolute" Fixed "fixed" Sticky "sticky"
    Left "left" Right "right" Center "center" Justify "justify" Start "start" End "end" FlexStart "flex-start" FlexEnd "flex-end"
    Between "space-between" Around "space-around" Evenly "space-evenly" Stretch "stretch" Baseline "baseline" Both "both"
    Across "row" AcrossBack "row-reverse" Down "column" DownBack "column-reverse" Wrap "wrap" NoWrap "nowrap" WrapBack "wrap-reverse"
    Visible "visible" Hidden "hidden" Scroll "scroll" Clip "clip" Collapse "collapse" Ellipsis "ellipsis"
    Solid "solid" Dashed "dashed" Dotted "dotted" Double "double" Groove "groove" Ridge "ridge" Inset "inset" Outset "outset" Wavy "wavy"
    Contain "contain" Cover "cover" Fill "fill" ScaleDown "scale-down"
    Upper "uppercase" Lower "lowercase" Capital "capitalize"
    Pre "pre" PreWrap "pre-wrap" PreLine "pre-line" BreakSpaces "break-spaces" Balance "balance"
    BreakAll "break-all" BreakWord "break-word" KeepAll "keep-all" Anywhere "anywhere"
    Disc "disc" Circle "circle" Square "square" Decimal "decimal" Decimal0 "decimal-leading-zero" Alpha "lower-alpha" Alpha2 "lower-latin" ALPHA "upper-alpha" ALPHA2 "upper-latin" Roman "lower-roman" ROMAN "upper-roman"
    Open "disclosure-open" Closed "disclosure-closed" Inside "inside" Outside "outside"
    Top "top" Bottom "bottom" Middle "middle" TextTop "text-top" TextBottom "text-bottom" Sub "sub" Super "super"
    Repeat "repeat" NoRepeat "no-repeat" RepeatX "repeat-x" RepeatY "repeat-y" Space "space" Round "round"
    BorderBox "border-box" PaddingBox "padding-box" ContentBox "content-box" Text "text"
    Separate "separate"
}

pub fn kw(v: &str) -> Option<K> {
    WORDS.split(' ').position(|s| s == v).and_then(|k| ALL.get(k).copied())
}

// ---------- the look of one element ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    Normal,
    Times(f32),
    Px(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Image {
    Url(Rc<str>),
    /// kind (l, r or c), where it points, colors with their places, whether it repeats
    Gradient(u8, Rc<str>, Vec<(Color, Option<Len>)>, bool),
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub image: Option<Image>,
    pub at: (Len, Len),
    pub size: Result<(Len, Len), K>,
    pub repeat: (K, K),
    pub clip: K,
    pub origin: K,
}

#[derive(Clone, Copy, Debug)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
    pub inset: bool,
}

#[derive(Clone, Debug)]
pub enum Move {
    By(Len, Len),
    Matrix([f32; 6]),
}

#[derive(Clone, Copy, Debug)]
pub struct Ruling {
    pub lines: u8,
    pub color: Color,
    pub kind: K,
    pub w: Option<f32>,
    pub gap: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub w: f32,
    pub kind: K,
    pub color: Option<Color>,
}

const NO_EDGE: Edge = Edge { w: 3.0, kind: K::None, color: None };

#[derive(Clone)]
pub struct Style {
    // passed on to children
    pub color: Color,
    pub size: f32,
    pub fixed: bool, // the size was given in pixels, here or further up
    pub family: Rc<str>,
    pub weight: f32,
    pub italic: bool,
    pub line: Line,
    pub letter: f32,
    pub word: f32,
    pub align: K,
    pub white: K,
    pub breaks: K,
    pub case: K,
    pub visible: bool,
    pub marker: K,
    pub inside: bool,
    pub gaps: (f32, f32), // between table cells
    pub joined: bool,
    pub indent: Len,
    pub ruled: Rc<Vec<Ruling>>, // the lines under, through and over the text
    pub line_gap: Option<f32>,
    pub svg: Rc<Values>,
    pub vars: Rc<Vars>,
    pub rtl: bool,
    pub even: bool, // lines of about the same length
    pub apart: bool, // letters never join
    pub tab: f32,
    pub glow: Rc<Vec<Shadow>>, // shadows of the letters
    // its own
    pub lines: u8, // 1 under, 2 through, 4 over
    pub line_color: Option<Color>,
    pub line_kind: K,
    pub line_w: Option<f32>,
    pub display: K,
    pub position: K,
    pub float: K,
    pub clear: K,
    pub border_box: bool,
    pub w: Len,
    pub h: Len,
    pub min: (Len, Len),
    pub max: (Len, Len),
    pub margin: [Len; 4],
    pub pad: [Len; 4],
    pub edge: [Edge; 4],
    pub radius: [(Len, Len); 4],
    pub inset: [Len; 4],
    pub over: (K, K),
    pub z: Option<i32>,
    pub opacity: f32,
    pub bg: Color,
    pub layers: Vec<Layer>,
    pub masks: Vec<Layer>,
    pub shadows: Vec<Shadow>,
    pub outline: Edge,
    pub outline_gap: f32,
    pub valign: Result<K, Len>,
    pub moves: Vec<Move>,
    pub moved: [Option<Move>; 3], // translate, rotate and scale
    pub origin: (Len, Len),
    pub flow: K,
    pub wrap: K,
    pub grow: f32,
    pub shrink: f32,
    pub basis: Len,
    pub justify: K,
    pub items: K,
    pub own: K,
    pub content_align: K,
    pub justify_items: K,
    pub justify_own: K,
    pub order: i32,
    pub gap: (Len, Len), // rows, columns
    pub cols: Rc<str>,
    pub rows: Rc<str>,
    pub areas: Rc<str>,
    pub auto_cols: Rc<str>,
    pub auto_rows: Rc<str>,
    pub auto_flow: Rc<str>,
    pub place: [Rc<str>; 4], // row start, column start, row end, column end
    pub fit: K,
    pub fit_at: (Len, Len),
    pub ratio: Option<f32>,
    pub content: Option<Rc<str>>,
    pub clamp: usize,
    pub ellipsis: bool,
    pub filter: Option<Rc<str>>,
    pub clip: Option<Rc<str>>,
    pub columns: (usize, Option<f32>),
    pub fixed_table: bool,
    pub bare: bool, // a form field without the looks a browser gives it
    pub counts: [Rc<str>; 2], // counters that start here, and those that go up
    pub rem: f32,
}

fn half() -> (Len, Len) {
    (Len::Fix(0.0, 0.5), Len::Fix(0.0, 0.5))
}

impl Style {
    pub fn root() -> Style {
        let none: Rc<str> = "".into();
        Style {
            color: Color::BLACK,
            size: 16.0,
            fixed: false,
            family: "serif".into(),
            weight: 400.0,
            italic: false,
            line: Line::Normal,
            letter: 0.0,
            word: 0.0,
            align: K::Start,
            white: K::Normal,
            breaks: K::Normal,
            case: K::None,
            visible: true,
            marker: K::Disc,
            inside: false,
            gaps: (0.0, 0.0),
            joined: false,
            indent: Len::ZERO,
            ruled: Rc::default(),
            line_gap: None,
            lines: 0,
            line_color: None,
            line_kind: K::Solid,
            line_w: None,
            svg: Rc::default(),
            vars: Rc::default(),
            rtl: false,
            even: false,
            apart: false,
            tab: 8.0,
            glow: Rc::default(),
            display: K::Inline,
            position: K::Static,
            float: K::None,
            clear: K::None,
            border_box: false,
            w: Len::Auto,
            h: Len::Auto,
            min: (Len::Auto, Len::Auto),
            max: (Len::Auto, Len::Auto),
            margin: [Len::ZERO; 4],
            pad: [Len::ZERO; 4],
            edge: [NO_EDGE; 4],
            radius: std::array::from_fn(|_| (Len::ZERO, Len::ZERO)),
            inset: [const { Len::Auto }; 4],
            over: (K::Visible, K::Visible),
            z: None,
            opacity: 1.0,
            bg: Color::CLEAR,
            layers: vec![],
            masks: vec![],
            shadows: vec![],
            outline: NO_EDGE,
            outline_gap: 0.0,
            valign: Ok(K::Baseline),
            moves: vec![],
            moved: [None, None, None],
            origin: half(),
            flow: K::Across,
            wrap: K::NoWrap,
            grow: 0.0,
            shrink: 1.0,
            basis: Len::Auto,
            justify: K::Normal,
            items: K::Normal,
            own: K::Auto,
            content_align: K::Normal,
            justify_items: K::Normal,
            justify_own: K::Auto,
            order: 0,
            gap: (Len::ZERO, Len::ZERO),
            cols: none.clone(),
            rows: none.clone(),
            areas: none.clone(),
            auto_cols: none.clone(),
            auto_rows: none.clone(),
            auto_flow: none.clone(),
            place: std::array::from_fn(|_| none.clone()),
            fit: K::Fill,
            fit_at: half(),
            ratio: None,
            content: None,
            clamp: 0,
            ellipsis: false,
            filter: None,
            clip: None,
            columns: (0, None),
            fixed_table: false,
            bare: false,
            counts: std::array::from_fn(|_| none.clone()),
            rem: 16.0,
        }
    }

    /// What a child starts with.
    pub fn child(&self) -> Style {
        let mut s = Style::root();
        s.copy("inherited", self);
        s.rem = self.rem;
        // (this one is not handed on)
        if s.svg.iter().any(|x| x.0 == "vector-effect") {
            Rc::make_mut(&mut s.svg).retain(|x| x.0 != "vector-effect");
        }
        s
    }

    /// A box that no element asked for.
    pub fn plain(&self, display: K) -> Style {
        let mut s = self.child();
        s.display = display;
        s.settle();
        s
    }

    fn copy(&mut self, p: &str, f: &Style) {
        macro_rules! c {
            ($($n:pat => $($x:ident)+,)*) => { match p { $($n => { $(self.$x = f.$x.clone();)+ })* _ => {} } };
        }
        c! {
            "inherited" => color size fixed family weight italic line letter word align white breaks case visible marker inside gaps joined indent ruled line_gap svg vars rtl even apart tab glow,
            "color" | "-webkit-text-fill-color" => color,
            "font-size" => size fixed,
            "font" => size fixed family weight italic line,
            "font-family" => family,
            "font-weight" => weight,
            "font-style" => italic,
            "line-height" => line,
            "letter-spacing" => letter,
            "text-align" => align,
            "white-space" => white,
            "text-transform" => case,
            "visibility" => visible,
            "list-style" | "list-style-type" => marker inside,
            "text-decoration" | "text-decoration-line" => lines line_color line_kind line_w,
            "display" => display,
            "position" => position,
            "float" => float,
            "box-sizing" => border_box,
            "width" => w,
            "height" => h,
            "min-width" | "min-height" => min,
            "max-width" | "max-height" => max,
            "margin" => margin,
            "padding" => pad,
            "border" | "border-width" | "border-style" | "border-color" => edge,
            "border-radius" => radius,
            "inset" => inset,
            "overflow" | "overflow-x" | "overflow-y" => over,
            "z-index" => z,
            "opacity" => opacity,
            "background" => bg layers,
            "background-color" => bg,
            "background-image" => layers,
            "box-shadow" => shadows,
            "vertical-align" => valign,
            "transform" => moves,
            "filter" => filter,
            "object-fit" => fit,
            "align-items" => items,
            "justify-content" => justify,
            "align-self" => own,
            "flex" => grow shrink basis,
            "flex-direction" => flow,
            "gap" => gap,
            "grid-template-columns" => cols,
            "text-indent" => indent,
            "word-break" | "overflow-wrap" => breaks,
            "content" => content,
        }
        for (k, side) in ["-top", "-right", "-bottom", "-left"].iter().enumerate() {
            match p.strip_suffix(side) {
                Some("margin") => self.margin[k] = f.margin[k].clone(),
                Some("padding") => self.pad[k] = f.pad[k].clone(),
                Some("border") => self.edge[k] = f.edge[k],
                _ if side[1..] == *p => self.inset[k] = f.inset[k].clone(),
                _ => {}
            }
        }
    }

    pub fn units(&self) -> Units {
        let code = ["mono", "courier", "consolas", "menlo", "code"].iter().any(|k| self.family.contains(k));
        Units { em: self.size, rem: self.rem, line: self.line_px(self.size * 1.15), zero: self.size * if code { 0.6 } else { 0.556 } }
    }

    /// The height of a line, where `normal` is what the font asks for.
    pub fn line_px(&self, normal: f32) -> f32 {
        match self.line {
            Line::Normal => normal,
            Line::Times(k) => css::unit(k * self.size),
            Line::Px(p) => css::unit(p),
        }
    }

    pub fn nowrap(&self) -> bool {
        matches!(self.white, K::NoWrap | K::Pre)
    }

    /// Whether spaces and line ends stay as written.
    pub fn keeps(&self) -> bool {
        matches!(self.white, K::Pre | K::PreWrap | K::BreakSpaces)
    }

    pub fn out_of_flow(&self) -> bool {
        matches!(self.position, K::Absolute | K::Fixed)
    }

    pub fn clips(&self) -> bool {
        self.over.0 != K::Visible || self.over.1 != K::Visible
    }

    pub fn font_size(v: &str, parent: f32, rem: f32) -> Option<f32> {
        match css::len(v, &Units { em: parent, rem, line: parent * 1.2, zero: parent * 0.556 }) {
            Some(l) => l.at(Some(parent)),
            None => css::px(v, parent),
        }
    }

    pub fn apply(&mut self, p: &'static str, v: &str, up: &Style) {
        if matches!(v, "inherit" | "initial" | "unset" | "revert" | "revert-layer") {
            let plain = Style::root();
            if p == "all" {
                let (rem, vars) = (self.rem, self.vars.clone());
                *self = if v == "initial" { plain } else { up.child() };
                (self.rem, self.vars) = (rem, vars);
                return;
            }
            let passed_on = matches!(p, "color" | "font" | "font-size" | "font-family" | "font-weight" | "font-style" | "line-height" | "letter-spacing" | "text-align" | "white-space" | "text-transform" | "visibility" | "list-style" | "list-style-type" | "text-indent");
            return self.copy(p, if v == "inherit" || (v != "initial" && passed_on) { up } else { &plain });
        }
        let u = self.units();
        let len = |v: &str| css::len(v, &u);
        let px = |v: &str| css::len(v, &u).and_then(|l| l.at(None));
        let now = self.color;
        let color = |v: &str| css::color(v, now);
        macro_rules! set {
            ($f:expr, $v:expr) => {
                if let Some(x) = $v {
                    $f = x;
                }
            };
        }
        for (stem, k) in [("margin", 0), ("padding", 1), ("inset", 2)] {
            let Some(on) = p.strip_prefix(stem).and_then(sides) else { continue };
            let list = match k {
                0 => &mut self.margin,
                1 => &mut self.pad,
                _ => &mut self.inset,
            };
            let w = css::words(v);
            for (n, &side) in on.iter().enumerate() {
                set!(list[side], w.get(spread(on.len(), n, w.len())).and_then(|v| len(v)));
            }
            return;
        }
        if let Some(rest) = p.strip_prefix("border") {
            if let Some(corner) = rest.strip_suffix("-radius") {
                let on: &[usize] = match corner {
                    "" => &[0, 1, 2, 3],
                    "-top-left" | "-start-start" => &[0],
                    "-top-right" | "-start-end" => &[1],
                    "-bottom-right" | "-end-end" => &[2],
                    _ => &[3],
                };
                let (a, b) = v.split_once('/').unwrap_or((v, v));
                let (a, b) = (css::words(a), css::words(b));
                let second = (on.len() == 1) as usize; // one corner: across, then down
                for (n, &k) in on.iter().enumerate() {
                    let x = a.get(spread(on.len(), n, a.len())).and_then(|v| len(v));
                    let y = b.get(if second == 1 { b.len().saturating_sub(1).min(1) } else { spread(on.len(), n, b.len()) }).and_then(|v| len(v));
                    if let (Some(x), Some(y)) = (x, y) {
                        self.radius[k] = (x, y);
                    }
                }
                return;
            }
            if p == "border-collapse" {
                self.joined = v == "collapse";
                return;
            }
            if p == "border-spacing" {
                let w = css::words(v);
                if let Some(a) = w.first().and_then(|v| px(v)) {
                    self.gaps = (a, w.get(1).and_then(|v| px(v)).unwrap_or(a));
                }
                return;
            }
            let (rest, what) = match rest.rsplit_once('-') {
                Some((r, k @ ("width" | "style" | "color"))) => (r, k),
                _ => (rest, ""),
            };
            let Some(on) = sides(rest) else { return };
            let w = css::words(v);
            if what.is_empty() {
                let e = edge(v, &px, &color);
                on.iter().for_each(|&k| self.edge[k] = e);
                return;
            }
            for (n, &k) in on.iter().enumerate() {
                let Some(v) = w.get(spread(on.len(), n, w.len())) else { continue };
                match what {
                    "width" => set!(self.edge[k].w, thick(v, &px)),
                    "style" => set!(self.edge[k].kind, kw(v)),
                    _ => self.edge[k].color = color(v).or(self.edge[k].color),
                }
            }
            return;
        }
        match p {
            "display" => {
                let v = match v {
                    "inline flex" => "inline-flex",
                    "inline grid" => "inline-grid",
                    "block flex" | "-webkit-flex" | "-ms-flexbox" => "flex",
                    "block grid" => "grid",
                    "inline flow-root" => "inline-block",
                    v => v,
                };
                set!(self.display, kw(v));
            }
            "position" => set!(self.position, kw(v.strip_prefix("-webkit-").unwrap_or(v))),
            "float" => self.float = if v.ends_with("start") { K::Left } else if v.ends_with("end") { K::Right } else { kw(v).unwrap_or(self.float) },
            "clear" => set!(self.clear, kw(v)),
            "box-sizing" => self.border_box = v == "border-box",
            "width" | "inline-size" => set!(self.w, len(v)),
            "height" | "block-size" => set!(self.h, len(v)),
            "min-width" | "min-inline-size" => set!(self.min.0, len(v)),
            "min-height" | "min-block-size" => set!(self.min.1, len(v)),
            "max-width" | "max-inline-size" => set!(self.max.0, len(v)),
            "max-height" | "max-block-size" => set!(self.max.1, len(v)),
            "top" => set!(self.inset[0], len(v)),
            "right" => set!(self.inset[1], len(v)),
            "bottom" => set!(self.inset[2], len(v)),
            "left" => set!(self.inset[3], len(v)),
            "visibility" => self.visible = v == "visible",
            "opacity" => set!(self.opacity, css::num(v).map(|x| x.clamp(0.0, 1.0))),
            "color" | "-webkit-text-fill-color" => set!(self.color, css::color(v, if p == "color" { up.color } else { now })),
            "font-size" => {
                set!(self.size, Style::font_size(v, up.size, self.rem));
                self.fixed |= v.contains("px") || v.contains("pt");
            }
            "font-family" => self.family = v.to_ascii_lowercase().into(),
            "font-style" => self.italic = v.starts_with("italic") || v.starts_with("oblique"),
            "font-weight" => match v {
                "bolder" => self.weight = if up.weight < 350.0 { 400.0 } else if up.weight < 550.0 { 700.0 } else { 900.0 },
                "lighter" => self.weight = if up.weight < 550.0 { 100.0 } else if up.weight < 750.0 { 400.0 } else { 700.0 },
                _ => set!(self.weight, css::weight(v)),
            },
            "font-variation-settings" => {
                if let Some(w) = v.split(',').find_map(|one| css::real(one.trim().strip_prefix(['"', '\''])?.strip_prefix("wght")?[1..].trim())) {
                    self.weight = w;
                }
            }
            "font" => {
                (self.weight, self.italic, self.line) = (400.0, false, Line::Normal);
                let w = css::words(v);
                for (k, one) in w.iter().enumerate() {
                    if matches!(*one, "italic" | "oblique") {
                        self.italic = true;
                    } else if let Some(x) = css::weight(one) {
                        self.weight = x;
                    } else if let Some(s) = Style::font_size(one, up.size, self.rem) {
                        self.size = s;
                        self.fixed |= one.contains("px") || one.contains("pt");
                        let mut from = k;
                        if w.get(k + 1) == Some(&"/") {
                            from = k + 2;
                            self.apply("line-height", w.get(from).unwrap_or(&"normal"), up);
                        }
                        if let Some(l) = w.get(from) {
                            let end = l.as_ptr() as usize - v.as_ptr() as usize + l.len();
                            self.family = v[end..].trim().to_ascii_lowercase().into();
                        }
                        break;
                    }
                }
            }
            "line-height" => {
                self.line = match css::num(v) {
                    Some(k) if !v.contains('%') => Line::Times(k),
                    _ => match len(v) {
                        Some(Len::Auto) => Line::Normal,
                        Some(l) => l.at(Some(self.size)).map_or(self.line, Line::Px),
                        None => self.line,
                    },
                }
            }
            "letter-spacing" => self.letter = len(v).map_or(self.letter, |l| l.or0(self.size)),
            "word-spacing" => self.word = len(v).map_or(self.word, |l| l.or0(self.size)),
            "text-align" => {
                // (the old <center> also puts whole blocks in the middle)
                let old = v.trim_start_matches("-webkit-").trim_start_matches("-moz-");
                self.align = if old == "center" && old != v { K::Middle } else { kw(old).unwrap_or(self.align) };
            }
            "text-transform" => set!(self.case, kw(v)),
            "text-indent" => set!(self.indent, css::words(v).first().and_then(|v| len(v))),
            "direction" => self.rtl = v == "rtl",
            "white-space" => set!(self.white, kw(css::words(v).first().unwrap_or(&""))),
            "white-space-collapse" if v.starts_with("preserve") => self.white = K::PreWrap,
            "appearance" | "-webkit-appearance" | "-moz-appearance" => self.bare = v == "none",
            "text-wrap-style" => self.even = v == "balance",
            "tab-size" | "-moz-tab-size" => set!(self.tab, css::num(v)),
            "font-variant-ligatures" => self.apart = v == "none" || v.contains("no-common"),
            "font-feature-settings" if v.contains("liga") => self.apart = v.replace('\'', "\"").contains("\"liga\" 0"),
            "text-wrap" | "text-wrap-mode" => {
                self.even = p == "text-wrap" && v.contains("balance");
                if v == "nowrap" {
                    self.white = if self.keeps() { K::Pre } else { K::NoWrap };
                } else if self.white == K::NoWrap {
                    self.white = K::Normal;
                }
            }
            "word-break" | "overflow-wrap" | "word-wrap" => {
                let k = kw(v).unwrap_or(K::Normal);
                // (two properties with one answer: where a word may break)
                if !(k == K::Normal && self.breaks != K::BreakAll && p != "overflow-wrap") {
                    self.breaks = k;
                }
            }
            "text-decoration" | "text-decoration-line" => {
                if p == "text-decoration" {
                    (self.line_color, self.line_kind, self.line_w) = (None, K::Solid, None);
                }
                self.lines = 0;
                for w in css::words(v) {
                    match w {
                        "none" => self.lines = 0,
                        "underline" => self.lines |= 1,
                        "line-through" => self.lines |= 2,
                        "overline" => self.lines |= 4,
                        "solid" | "double" | "dotted" | "dashed" | "wavy" => set!(self.line_kind, kw(w)),
                        _ => match px(w) {
                            Some(x) => self.line_w = Some(x),
                            None => self.line_color = color(w).or(self.line_color),
                        },
                    }
                }
            }
            "text-decoration-color" => self.line_color = color(v),
            "text-decoration-style" => set!(self.line_kind, kw(v)),
            "text-decoration-thickness" => self.line_w = px(v),
            "text-underline-offset" => self.line_gap = px(v),
            "vertical-align" => {
                self.valign = match kw(v) {
                    Some(k) => Ok(k),
                    None => match len(v) {
                        Some(l) => Err(Len::Fix(l.or0(self.line_px(self.size * 1.15)), 0.0)),
                        None => return,
                    },
                }
            }
            "list-style" | "list-style-type" | "list-style-position" => {
                for w in css::words(v) {
                    match kw(w) {
                        Some(K::Inside) => self.inside = true,
                        Some(K::Outside) => self.inside = false,
                        Some(k) => self.marker = k,
                        None => {}
                    }
                }
            }
            "overflow" | "overflow-x" | "overflow-y" => {
                let w: Vec<K> = css::words(v).iter().filter_map(|w| kw(w)).collect();
                if let (Some(&a), Some(&b)) = (w.first(), w.last()) {
                    if p != "overflow-y" {
                        self.over.0 = a;
                    }
                    if p != "overflow-x" {
                        self.over.1 = b;
                    }
                }
            }
            "z-index" => self.z = css::whole(v),
            "background-color" => set!(self.bg, color(v)),
            "background" => {
                self.bg = Color::CLEAR;
                self.layers = css::split(v, b',').into_iter().map(|one| layer(one, &len, &color, Some(&mut self.bg))).collect();
                self.layers.retain(|l| l.image.is_some() || l.clip == K::Text);
            }
            "mask" | "-webkit-mask" => {
                self.masks = css::split(v, b',').into_iter().map(|one| layer(one, &len, &color, None)).filter(|l| l.image.is_some()).collect();
            }
            _ if p.starts_with("background-") || p.contains("mask-") => {
                let bg = p.starts_with('b');
                let list = if bg { &mut self.layers } else { &mut self.masks };
                let what = p.rsplit_once(if bg { "background-" } else { "mask-" }).map_or("", |x| x.1);
                let parts = css::split(v, b',');
                if what == "image" {
                    // (the longhands that came before keep their say)
                    let was = list.first().cloned().unwrap_or(layer("", &len, &color, None));
                    let old = std::mem::take(list);
                    for (k, one) in parts.iter().enumerate() {
                        let mut l = old.get(k).cloned().unwrap_or(was.clone());
                        l.image = image(one, &len, &color);
                        list.push(l);
                    }
                    return;
                }
                while list.len() < parts.len() {
                    list.push(layer("", &len, &color, None));
                }
                for (k, l) in list.iter_mut().enumerate() {
                    let one = parts[k % parts.len()];
                    match what {
                        "size" => set!(l.size, size(one, &len)),
                        "position" => set!(l.at, place(one, &len)),
                        "position-x" => set!(l.at.0, place(one, &len).map(|p| p.0)),
                        "position-y" => set!(l.at.1, edge_place(one, &len)),
                        "repeat" => set!(l.repeat, repeat(one)),
                        "clip" => set!(l.clip, kw(one)),
                        "origin" => set!(l.origin, kw(one)),
                        _ => {}
                    }
                }
            }
            "-webkit-background-clip" => self.apply("background-clip", v, up),
            "box-shadow" | "text-shadow" => {
                let all = css::split(v, b',').into_iter().filter_map(|one| {
                    let mut s = Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, color: now, inset: false };
                    let mut n = vec![];
                    for w in css::words(one) {
                        if w == "inset" {
                            s.inset = true;
                        } else if let Some(x) = px(w) {
                            n.push(x);
                        } else {
                            s.color = color(w)?;
                        }
                    }
                    (s.x, s.y) = (*n.first()?, *n.get(1)?);
                    s.blur = n.get(2).copied().unwrap_or(0.0);
                    s.spread = n.get(3).copied().unwrap_or(0.0);
                    Some(s)
                }).collect();
                if p == "text-shadow" { self.glow = Rc::new(all) } else { self.shadows = all }
            }
            "outline" => self.outline = edge(v, &px, &color),
            "outline-width" => set!(self.outline.w, thick(v, &px)),
            "outline-style" => set!(self.outline.kind, kw(v)),
            "outline-color" => self.outline.color = color(v),
            "outline-offset" => set!(self.outline_gap, px(v)),
            "transform" => self.moves = moves(v, &len),
            "translate" | "rotate" | "scale" => {
                let k = (p == "rotate") as usize + 2 * (p == "scale") as usize;
                let args = css::words(v).join(",");
                self.moved[k] = if v == "none" { None } else { moves(&format!("{p}({args})"), &len).pop() };
            }
            "transform-origin" => set!(self.origin, place(v, &len)),
            "flex-direction" => set!(self.flow, kw(v)),
            "flex-wrap" => set!(self.wrap, kw(v)),
            "flex-flow" => {
                for w in css::words(v) {
                    self.apply(if w.contains("wrap") { "flex-wrap" } else { "flex-direction" }, w, up);
                }
            }
            "flex-grow" => set!(self.grow, css::num(v)),
            "flex-shrink" => set!(self.shrink, css::num(v)),
            "flex-basis" => set!(self.basis, if v == "content" { Some(Len::Max) } else { len(v) }),
            "flex" => {
                (self.grow, self.shrink, self.basis) = match v {
                    "none" => (0.0, 0.0, Len::Auto),
                    "auto" => (1.0, 1.0, Len::Auto),
                    _ => (1.0, 1.0, Len::ZERO),
                };
                let mut seen = 0;
                for w in css::words(v) {
                    match css::real(w) {
                        Some(x) if seen == 0 => self.grow = x,
                        Some(x) if seen == 1 => self.shrink = x,
                        _ => set!(self.basis, len(w)),
                    }
                    seen += 1;
                }
            }
            "justify-content" => set!(self.justify, side(v)),
            "align-items" => set!(self.items, side(v)),
            "align-self" => set!(self.own, side(v)),
            "align-content" => set!(self.content_align, side(v)),
            "justify-items" => set!(self.justify_items, side(v)),
            "justify-self" => set!(self.justify_own, side(v)),
            "place-items" | "place-content" | "place-self" => {
                let w = css::words(v);
                let (a, b) = (w.first().and_then(|v| side(v)), w.last().and_then(|v| side(v)));
                match p {
                    "place-items" => {
                        set!(self.items, a);
                        set!(self.justify_items, b);
                    }
                    "place-content" => {
                        set!(self.content_align, a);
                        set!(self.justify, b);
                    }
                    _ => {
                        set!(self.own, a);
                        set!(self.justify_own, b);
                    }
                }
            }
            "order" => set!(self.order, css::whole(v)),
            "gap" | "grid-gap" => {
                let w = css::words(v);
                set!(self.gap.0, w.first().and_then(|v| len(v)));
                set!(self.gap.1, w.last().and_then(|v| len(v)));
            }
            "row-gap" | "grid-row-gap" => set!(self.gap.0, len(v)),
            "column-gap" | "grid-column-gap" => set!(self.gap.1, len(v)),
            "grid-template-columns" => self.cols = v.into(),
            "grid-template-rows" => self.rows = v.into(),
            "grid-template-areas" => self.areas = v.into(),
            "grid-auto-columns" => self.auto_cols = v.into(),
            "grid-auto-rows" => self.auto_rows = v.into(),
            "grid-auto-flow" => self.auto_flow = v.into(),
            "grid-template" | "grid" => {
                let (a, b) = v.split_once('/').unwrap_or((v, "none"));
                if a.contains(['"', '\'']) {
                    // "head head" 40px "main side" 1fr / 1fr 200px
                    let (mut rows, mut areas) = (String::new(), String::new());
                    for w in css::words(a) {
                        if w.starts_with(['"', '\'']) {
                            if areas.split_whitespace().count() > 0 && rows.ends_with('|') {
                                rows.pop();
                                rows.push_str(" auto");
                            }
                            areas.push_str(w);
                            areas.push(' ');
                            rows.push('|');
                        } else {
                            if rows.ends_with('|') {
                                rows.pop();
                            }
                            rows.push(' ');
                            rows.push_str(w);
                        }
                    }
                    if rows.ends_with('|') {
                        rows.pop();
                        rows.push_str(" auto");
                    }
                    (self.rows, self.areas) = (rows.trim().into(), areas.into());
                } else {
                    self.rows = a.trim().into();
                }
                self.cols = b.trim().into();
            }
            "grid-area" | "grid-row" | "grid-column" | "grid-row-start" | "grid-row-end" | "grid-column-start" | "grid-column-end" => {
                let w: Vec<&str> = v.split('/').map(str::trim).collect();
                let on: &[usize] = match p {
                    "grid-area" => &[0, 1, 2, 3],
                    "grid-row" => &[0, 2],
                    "grid-column" => &[1, 3],
                    "grid-row-start" => &[0],
                    "grid-column-start" => &[1],
                    "grid-row-end" => &[2],
                    _ => &[3],
                };
                let named = |s: &str| !s.starts_with(|c: char| c.is_ascii_digit() || c == '-') && !s.starts_with("span") && s != "auto";
                for (k, &x) in on.iter().enumerate() {
                    // (a name given once stands for all the lines of that area)
                    let back = if k > 1 { k - 2 } else { 0 };
                    let v = w.get(k).copied().or_else(|| w.get(back).or(w.first()).copied().filter(|s| named(s))).unwrap_or("auto");
                    self.place[x] = v.into();
                }
            }
            "object-fit" => set!(self.fit, kw(v)),
            "object-position" => set!(self.fit_at, place(v, &len)),
            "aspect-ratio" => {
                let v = v.replace("auto", "");
                self.ratio = match v.split_once('/') {
                    Some((a, b)) => css::num(a).zip(css::num(b)).map(|(a, b)| a / b),
                    None => css::num(&v),
                }
                .filter(|r| r.is_finite() && *r > 0.0);
            }
            "content" => self.content = if matches!(v, "none" | "normal") { None } else { Some(v.into()) },
            "text-overflow" => self.ellipsis = v.contains("ellipsis"),
            "-webkit-line-clamp" | "line-clamp" => self.clamp = css::whole(v).unwrap_or(0) as _,
            "filter" => self.filter = if v == "none" { None } else { Some(v.into()) },
            "clip-path" | "clip" => {
                if !matches!(v, "none" | "auto") {
                    self.clip = Some(v.into());
                } else if p == "clip-path" {
                    self.clip = None;
                }
            }
            "columns" | "column-count" | "column-width" => {
                for w in css::words(v) {
                    match w.parse::<usize>() {
                        Ok(n) => self.columns.0 = n,
                        Err(_) => self.columns.1 = px(w).or(self.columns.1),
                    }
                }
            }
            "table-layout" => self.fixed_table = v == "fixed",
            "counter-reset" | "counter-set" | "counter-increment" => self.counts[(p == "counter-increment") as usize] = v.into(),
            "fill" | "stroke" | "stroke-width" | "stroke-linecap" | "stroke-linejoin" | "stroke-dasharray" | "fill-rule" | "fill-opacity" | "stroke-opacity" | "stop-color" | "stop-opacity" | "text-anchor" | "vector-effect" => {
                let mut all = (*self.svg).clone();
                all.retain(|(k, _)| *k != p);
                all.push((p, v.into()));
                self.svg = Rc::new(all);
            }
            _ => {}
        }
    }

    /// Once everything is applied: what depends on the rest.
    pub fn settle(&mut self) {
        for e in self.edge.iter_mut().chain([&mut self.outline]) {
            if matches!(e.kind, K::None | K::Hidden) {
                e.w = 0.0;
            }
        }
        if self.out_of_flow() || self.float != K::None {
            if self.out_of_flow() {
                self.float = K::None;
            }
            self.display = blockish(self.display);
        }
        // (an underline runs on under everything inside, except what stands apart)
        if self.out_of_flow() || self.float != K::None || matches!(self.display, K::InlineBlock | K::InlineFlex | K::InlineGrid | K::InlineTable) {
            self.ruled = Rc::default();
        }
        if self.lines != 0 {
            let r = Ruling { lines: self.lines, color: self.line_color.unwrap_or(self.color), kind: self.line_kind, w: self.line_w, gap: self.line_gap.unwrap_or(0.0) };
            Rc::make_mut(&mut self.ruled).push(r);
        }
        // one clipped direction clips the other too, unless it is asked for by name
        if self.over.0 == K::Visible && !matches!(self.over.1, K::Visible | K::Clip) {
            self.over.0 = K::Auto;
        }
        if self.over.1 == K::Visible && !matches!(self.over.0, K::Visible | K::Clip) {
            self.over.1 = K::Auto;
        }
    }
}

pub fn blockish(d: K) -> K {
    match d {
        K::Inline | K::InlineBlock => K::Block,
        K::InlineFlex => K::Flex,
        K::InlineGrid => K::Grid,
        K::InlineTable => K::Table,
        K::Row | K::Cell | K::Body | K::Head | K::Foot | K::Caption => K::Block,
        d => d,
    }
}

/// The sides `-left`, `-inline`, `-block-start` and so on name, numbered clockwise from the top.
fn sides(tail: &str) -> Option<&'static [usize]> {
    Some(match tail {
        "" => &[0, 1, 2, 3],
        "-top" | "-block-start" => &[0],
        "-right" | "-inline-end" => &[1],
        "-bottom" | "-block-end" => &[2],
        "-left" | "-inline-start" => &[3],
        "-inline" => &[3, 1],
        "-block" => &[0, 2],
        _ => return None,
    })
}

/// Which of `n` values belongs to the `k`th of `on` sides.
fn spread(on: usize, k: usize, n: usize) -> usize {
    match (on, n) {
        (_, 0 | 1) | (1, _) => 0,
        (2, _) => k,
        (_, 2) => k % 2,
        (_, 3) => [0, 1, 2, 1][k],
        _ => k,
    }
}

fn thick(v: &str, px: &dyn Fn(&str) -> Option<f32>) -> Option<f32> {
    match v {
        "thin" => Some(1.0),
        "medium" => Some(3.0),
        "thick" => Some(5.0),
        _ => px(v),
    }
}

fn edge(v: &str, px: &dyn Fn(&str) -> Option<f32>, color: &dyn Fn(&str) -> Option<Color>) -> Edge {
    let mut e = NO_EDGE;
    for w in css::words(v) {
        if let Some(x) = thick(w, px) {
            e.w = x;
        } else if let Some(k) = kw(w) {
            e.kind = k;
        } else {
            e.color = color(w);
        }
    }
    e
}

fn side(v: &str) -> Option<K> {
    let v = v.trim_start_matches("safe ").trim_start_matches("unsafe ").trim_start_matches("first ").trim_start_matches("last ");
    Some(match v {
        "self-start" => K::Start,
        "self-end" => K::End,
        v => kw(v)?,
    })
}

type Lens<'a> = &'a dyn Fn(&str) -> Option<Len>;

fn edge_place(v: &str, len: Lens) -> Option<Len> {
    match v.trim() {
        "left" | "top" => Some(Len::ZERO),
        "center" => Some(Len::Fix(0.0, 0.5)),
        "right" | "bottom" => Some(Len::Fix(0.0, 1.0)),
        v => len(v),
    }
}

/// `center`, `left 10px`, `right 4px top 50%`…
pub fn place(v: &str, len: Lens) -> Option<(Len, Len)> {
    let w = css::words(v);
    let mut at: [Option<Len>; 2] = [None, None];
    let mut k = 0;
    while k < w.len() {
        let axis = match w[k] {
            "left" | "right" => 0,
            "top" | "bottom" => 1,
            // (center goes wherever there is room)
            _ => if at[0].is_none() && !(k == 0 && matches!(w.get(1), Some(&"left" | &"right"))) { 0 } else { 1 },
        };
        let mut x = edge_place(w[k], len)?;
        if matches!(w[k], "left" | "right" | "top" | "bottom") && w.len() > 2 {
            if let Some(Len::Fix(p, s)) = w.get(k + 1).and_then(|v| len(v)) {
                x = if matches!(w[k], "left" | "top") { Len::Fix(p, s) } else { Len::Fix(-p, 1.0 - s) };
                k += 1;
            }
        }
        at[axis] = Some(x);
        k += 1;
    }
    let mid = Len::Fix(0.0, 0.5);
    let [x, y] = at;
    if x.is_none() && y.is_none() { None } else { Some((x.unwrap_or(mid.clone()), y.unwrap_or(mid))) }
}

fn size(v: &str, len: Lens) -> Option<Result<(Len, Len), K>> {
    match kw(v) {
        Some(k @ (K::Cover | K::Contain)) => Some(Err(k)),
        _ => {
            let w = css::words(v);
            let a = len(w.first()?)?;
            Some(Ok((a, w.get(1).and_then(|v| len(v)).unwrap_or(Len::Auto))))
        }
    }
}

fn repeat(v: &str) -> Option<(K, K)> {
    Some(match v {
        "repeat-x" => (K::Repeat, K::NoRepeat),
        "repeat-y" => (K::NoRepeat, K::Repeat),
        _ => {
            let w = css::words(v);
            let a = kw(w.first()?)?;
            (a, w.get(1).and_then(|v| kw(v)).unwrap_or(a))
        }
    })
}

fn image(v: &str, len: Lens, color: &dyn Fn(&str) -> Option<Color>) -> Option<Image> {
    let v = v.trim();
    let (name, rest) = v.split_once('(')?;
    let inner = rest.strip_suffix(')').unwrap_or(rest);
    if name == "url" {
        return Some(Image::Url(css::unquote(inner).into()));
    }
    if name.ends_with("image-set") {
        let one = css::split(inner, b',').into_iter().next()?;
        let w = css::words(one);
        let u = w.first()?;
        return if u.starts_with(['"', '\'']) { Some(Image::Url(css::unquote(u).into())) } else { image(u, len, color) };
    }
    let kind = name.strip_suffix("-gradient")?;
    let old = kind.starts_with("-webkit-");
    let again = kind.contains("repeating");
    let kind = *kind.rsplit('-').next()?.as_bytes().first()?;
    let mut parts = css::split(inner, b',');
    let mut stops = vec![];
    let mut aim = String::new();
    if let Some(first) = parts.first() {
        if css::words(first).iter().all(|w| color(w).is_none()) {
            aim = if old && !first.contains("deg") {
                // the old way named where it starts
                let back = [("top", "to bottom"), ("bottom", "to top"), ("left", "to right"), ("right", "to left")];
                back.iter().find(|(a, _)| first == a).map_or(String::new(), |x| x.1.into())
            } else {
                first.to_string()
            };
            parts.remove(0);
        }
    }
    for p in parts {
        let w = css::words(p);
        let Some(c) = w.iter().find_map(|w| color(w)) else { continue };
        let mut at = w.iter().filter_map(|w| match w.strip_suffix("deg").or(w.strip_suffix("turn")) {
            Some(d) => css::real(d).map(|d| Len::Fix(0.0, if w.ends_with("turn") { d } else { d / 360.0 })),
            None => len(w),
        });
        stops.push((c, at.next()));
        if let Some(b) = at.next() {
            stops.push((c, Some(b)));
        }
    }
    (!stops.is_empty()).then(|| Image::Gradient(kind, aim.into(), stops, again))
}

fn layer(v: &str, len: Lens, color: &dyn Fn(&str) -> Option<Color>, bg: Option<&mut Color>) -> Layer {
    let mut l = Layer { image: None, at: (Len::ZERO, Len::ZERO), size: Ok((Len::Auto, Len::Auto)), repeat: (K::Repeat, K::Repeat), clip: K::BorderBox, origin: K::PaddingBox };
    let (mut at, mut sized, mut after, mut reps, mut boxes) = (vec![], vec![], false, vec![], vec![]);
    let mut c = None;
    for w in css::words(v) {
        if w == "/" {
            after = true;
        } else if let Some(i) = image(w, len, color) {
            l.image = Some(i);
        } else if w.contains("repeat") || matches!(w, "space" | "round") {
            reps.push(w);
        } else if matches!(w, "border-box" | "padding-box" | "content-box" | "text") {
            boxes.push(w);
        } else if edge_place(w, len).is_some() || matches!(w, "cover" | "contain") {
            if after { sized.push(w) } else { at.push(w) }
        } else if let Some(x) = color(w) {
            c = Some(x);
        }
    }
    if let (Some(c), Some(bg)) = (c, bg) {
        *bg = c;
    }
    if let Some(p) = place(&at.join(" "), len) {
        l.at = p;
    }
    if let Some(s) = size(&sized.join(" "), len) {
        l.size = s;
    }
    if let Some(r) = repeat(&reps.join(" ")) {
        l.repeat = r;
    }
    if let Some(k) = boxes.last().and_then(|b| kw(b)) {
        l.clip = k;
        l.origin = boxes.first().and_then(|b| kw(b)).unwrap_or(k);
    }
    l
}

pub fn angle(v: &str) -> Option<f32> {
    let v = v.trim();
    let units = [("deg", 1.0), ("grad", 0.9), ("rad", 57.295_78), ("turn", 360.0)];
    units.iter().find_map(|(u, k)| Some(css::real(v.strip_suffix(u)?.trim())? * k)).or_else(|| css::num(v).filter(|x| *x == 0.0))
}

pub fn moves(v: &str, len: Lens) -> Vec<Move> {
    let mut out = vec![];
    for one in css::words(v) {
        let Some((name, args)) = one.split_once('(') else { continue };
        let a = css::split(args.strip_suffix(')').unwrap_or(args), b',');
        let n = |k: usize| a.get(k).and_then(|v| css::num(v));
        let l = |k: usize| a.get(k).and_then(|v| len(v)).unwrap_or(Len::ZERO);
        let turn = |k: usize| a.get(k).and_then(|v| angle(v)).unwrap_or(0.0).to_radians();
        out.push(match name.trim() {
            "translate" | "translate3d" => Move::By(l(0), l(1)),
            "translatex" => Move::By(l(0), Len::ZERO),
            "translatey" => Move::By(Len::ZERO, l(0)),
            "scale" | "scale3d" => Move::Matrix([n(0).unwrap_or(1.0), 0.0, 0.0, n(1).or(n(0)).unwrap_or(1.0), 0.0, 0.0]),
            "scalex" => Move::Matrix([n(0).unwrap_or(1.0), 0.0, 0.0, 1.0, 0.0, 0.0]),
            "scaley" => Move::Matrix([1.0, 0.0, 0.0, n(0).unwrap_or(1.0), 0.0, 0.0]),
            "rotate" | "rotatez" => {
                let (s, c) = turn(0).sin_cos();
                Move::Matrix([c, s, -s, c, 0.0, 0.0])
            }
            "rotatex" => Move::Matrix([1.0, 0.0, 0.0, turn(0).cos(), 0.0, 0.0]),
            "rotatey" => Move::Matrix([turn(0).cos(), 0.0, 0.0, 1.0, 0.0, 0.0]),
            "skew" | "skewx" => Move::Matrix([1.0, turn(1).tan(), turn(0).tan(), 1.0, 0.0, 0.0]),
            "skewy" => Move::Matrix([1.0, turn(0).tan(), 0.0, 1.0, 0.0, 0.0]),
            "matrix" => {
                let v: Vec<f32> = (0..6).filter_map(n).collect();
                match v.try_into() {
                    Ok(m) => Move::Matrix(m),
                    Err(_) => continue,
                }
            }
            _ => continue,
        });
    }
    out
}
