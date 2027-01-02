// Runs a page's scripts in QuickJS against nakedeye's mini page model (dom.js), then hands
// the resulting HTML back to the normal shield. Scripts get no files, no network except
// through nakedeye's own HTTP (same cookies, same Tor circuit), and a hard time budget.
use crate::browser::{Got, debug};
use crate::net::{Files as Downloads, Gate, Load};
use crate::nodes;
use nakedeye::goods;
use nakedeye::json::{Json, Quoted};
use nakedeye::page::{Doc, Node, SHADOW};
use nakedeye::weburl::{Url, clean_hash};
use rquickjs::context::EvalOptions;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::{Declared, Module};
use rquickjs::{Array, Atom, Coerced, Context, Ctx, FromJs, Function, Object, Runtime, TypedArray};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

/// Fetches a URL for a script: (method, url, body, headers and credentials mode as JSON)
pub type Fetch = Arc<dyn Fn(&str, &str, Option<String>, &str) -> Result<Got, String> + Send + Sync>;
/// The page's files, downloading in the background
type FileBox = Rc<RefCell<Downloads>>;

/// The number of a page's first node; the others follow in the order they came in.
pub const NODE: u32 = 1000;

// what one page (or one click on it) may download
const MAX_FILES: usize = 1000;
const MAX_BYTES: usize = 32 << 20;
const MAX_TIME: Duration = Duration::from_secs(20);

/// An answer as the page model takes it: what it is as JSON, and its text.
type Answer = (String, String);

fn answer(r: Result<Got, String>) -> Answer {
    match r {
        Ok(g) => {
            let head: Vec<String> = g.head.iter().map(|(k, v)| format!("{}:{}", Quoted(k), Quoted(v))).collect();
            let meta = format!("{{\"status\":{},\"url\":{},\"ctype\":{},\"head\":{{{}}}}}", g.status, Quoted(&g.url), Quoted(&g.ctype), head.join(","));
            (meta, String::from_utf8_lossy(&g.body).into_owned())
        }
        Err(e) => {
            if debug() {
                eprintln!("js: fetch failed: {e}");
            }
            (format!("{{\"error\":{}}}", Quoted(&e)), String::new())
        }
    }
}

/// The script files and modules of a page: where names point, what has arrived, what is left.
struct Web {
    page: String,
    /// import map: (scope, [(specifier, address)]), the most specific scope first
    maps: Vec<(String, Vec<(String, String)>)>,
    store: FileBox,
    /// files already handed to the engine
    taken: RefCell<HashSet<String>>,
    fetch: Fetch,
    /// requests the page made and waits for, and where their answers arrive
    open: RefCell<HashSet<u32>>,
    seq: Cell<u32>,
    door: (mpsc::Sender<(u32, Answer)>, mpsc::Receiver<(u32, Answer)>),
    gate: Arc<Gate>,
    /// seconds without any answer after which the page is read as it is
    patience: u64,
    deadline: Rc<Cell<Instant>>,
    desk: Arc<Desk>,
    started: Cell<Instant>,
    files: Cell<usize>,
    bytes: Cell<usize>,
    /// where the time went, for NAKEDEYE_DEBUG: downloading files, then answering the page's own requests
    t_files: Cell<Duration>,
    t_asks: Cell<Duration>,
    asks: Cell<usize>,
}

impl Web {
    fn fresh(&self) {
        self.started.set(Instant::now());
        self.files.set(0);
        self.bytes.set(0);
    }

    fn spent(&self) -> bool {
        self.desk.left() || self.files.get() >= MAX_FILES || self.bytes.get() >= MAX_BYTES || self.started.get().elapsed() >= MAX_TIME
    }

    /// Starts downloading what is not here yet. Nothing waits for it until it is taken.
    fn want(&self, urls: &[String]) {
        for u in urls.iter().filter(|u| !tracker(u) && !self.spent()).take(MAX_FILES) {
            self.store.borrow_mut().want(u);
        }
    }

    /// Runs something that waits for the network: that time is not the running script's.
    fn wait<T>(&self, sum: &Cell<Duration>, f: impl FnOnce() -> T) -> T {
        let t = Instant::now();
        let out = f();
        self.deadline.set(self.deadline.get() + t.elapsed());
        sum.set(sum.get() + t.elapsed());
        out
    }

    /// The modules a file imports, fetched together before the engine asks for them one at a time.
    fn ahead(&self, base: &str, code: &str) {
        let next: Vec<String> = {
            let taken = self.taken.borrow();
            imports(code).filter_map(|name| self.resolve(base, name)).filter(|u| !taken.contains(u)).take(100).collect()
        };
        self.want(&next);
    }

    /// One file's text, counted against the page's limits.
    fn take(&self, url: &str) -> Option<String> {
        let text = if self.spent() { None } else { self.wait(&self.t_files, || self.store.borrow_mut().take(url).map(|b| String::from_utf8_lossy(b).into_owned())) };
        if text.is_none() && debug() {
            let over = format!(" (over this page's download limit: {} files, {} bytes)", self.files.get(), self.bytes.get());
            eprintln!("js: fetch failed: file {url}{}", if self.spent() { over.as_str() } else { "" });
        }
        let text = text?;
        self.taken.borrow_mut().insert(url.to_string());
        self.files.set(self.files.get() + 1);
        self.bytes.set(self.bytes.get() + text.len());
        Some(text)
    }

    /// A request by a script, answered later: see `Session::deliver`. 0: it is not sent.
    fn ask(&self, m: String, url: String, body: String, wants: String, counts: bool) -> u32 {
        self.asks.set(self.asks.get() + 1);
        self.files.set(self.files.get() + 1);
        if tracker(&url) || self.spent() {
            return 0;
        }
        let id = self.seq.get() + 1;
        self.seq.set(id);
        if counts {
            self.open.borrow_mut().insert(id);
        }
        let (fetch, gate, door) = (self.fetch.clone(), self.gate.clone(), self.door.0.clone());
        std::thread::spawn(move || {
            let body = (m != "get" && m != "head").then_some(body);
            let _ = door.send((id, answer(gate.pass(&url, || fetch(&m, &url, body, &wants)))));
        });
        id
    }

    /// What `import name` means when written in the file at `base`.
    fn resolve(&self, base: &str, name: &str) -> Option<String> {
        let base = if base.starts_with("http") { base } else { &self.page };
        let url = if name.starts_with('/') || name.starts_with("./") || name.starts_with("../") {
            Some(join(base, name))
        } else {
            name.contains("://").then(|| name.to_string())
        };
        let key = url.as_deref().unwrap_or(name);
        for (_, map) in self.maps.iter().filter(|(scope, _)| base.starts_with(scope.as_str())) {
            if let Some((_, v)) = map.iter().find(|(k, _)| k == key) {
                return Some(v.clone());
            }
            if let Some((k, v)) = map.iter().filter(|(k, _)| k.ends_with('/') && key.starts_with(k.as_str())).max_by_key(|(k, _)| k.len()) {
                return Some(format!("{v}{}", &key[k.len()..]));
            }
        }
        url
    }
}

/// The names a script file imports as it loads: `from "…"` and `import "…"`.
fn imports(code: &str) -> impl Iterator<Item = &str> {
    ["from", "import"].into_iter().flat_map(move |word| {
        code.match_indices(word).filter_map(move |(i, _)| {
            let rest = code[i + word.len()..].trim_start();
            let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let name = rest[1..].split_once(quote)?.0;
            let file = name.split(['?', '#']).next().unwrap_or(name);
            (name.len() < 512 && (file.ends_with(".js") || file.ends_with(".mjs"))).then_some(name)
        })
    })
}

struct Points(Rc<Web>);
impl Resolver for Points {
    fn resolve<'js>(&mut self, _ctx: &Ctx<'js>, base: &str, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<String> {
        self.0.resolve(base, name).ok_or_else(|| rquickjs::Error::new_resolving(base, name))
    }
}

struct Files(Rc<Web>);
impl Loader for Files {
    fn load<'js>(&mut self, ctx: &Ctx<'js>, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<Module<'js, Declared>> {
        let code = self.0.take(name).ok_or_else(|| rquickjs::Error::new_loading(name))?;
        self.0.ahead(name, &code);
        let m = Module::declare(ctx.clone(), name, code)?;
        if let Ok(meta) = m.meta() {
            let _ = meta.set("url", name);
        }
        Ok(m)
    }
}

fn import_maps(doc: &Doc, page: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut out = vec![];
    for n in doc.nodes.iter().filter(|n| n.tag == "script" && n.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("importmap"))) {
        let text: String = if n.children.is_empty() { n.text.clone() } else { n.children.iter().map(|&c| doc.nodes[c].text.as_str()).collect() };
        let Some(v) = Json::read(&text) else { continue };
        let table = |v: &Json| -> Vec<(String, String)> {
            let key = |k: &str| if k.starts_with('/') || k.starts_with('.') { join(page, k) } else { k.to_string() };
            v.map().iter().filter_map(|(k, v)| Some((key(k), join(page, v.str()?)))).collect()
        };
        out.extend(v.get("scopes").map().iter().map(|(scope, m)| (join(page, scope), table(m))));
        out.push((String::new(), table(v.get("imports"))));
    }
    out.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    out
}

fn tracker(url: &str) -> bool {
    goods::text(goods::TRACKERS).split('^').any(|t| url.contains(t))
}

pub struct Session {
    _rt: Runtime,
    ctx: Context,
    deadline: Rc<Cell<Instant>>,
    web: Rc<Web>,
}

pub struct Outcome {
    pub doc: Doc,
    pub nav: Option<Nav>,
    pub dialogs: Vec<String>,
    pub ran: usize,
    pub failed: usize,
    pub skipped: usize,
}

pub enum Nav {
    Get(String),
    Submit { url: String, method: String, pairs: Vec<(String, String)> },
}

/// What a page is asked to do once its scripts have run.
pub enum Act {
    Click(u32),
    Set(u32, String, bool),
    Submit(u32, Option<u32>),
}

/// Where a page's scripts, in a thread of their own, and whoever reads the page leave things for each other.
#[derive(Default)]
pub struct Desk {
    /// what to do next, and what came of the last thing (None in it: the page was not up to it)
    on: Mutex<(Option<Act>, Option<Option<Outcome>>)>,
    bell: Condvar,
    /// nobody reads this page any more
    left: AtomicBool,
}

impl Desk {
    fn left(&self) -> bool {
        self.left.load(Relaxed)
    }

    fn tell(&self, out: Option<Outcome>) {
        self.on.lock().unwrap().1 = Some(out);
        self.bell.notify_all();
    }

    fn next(&self) -> Option<Act> {
        let mut on = self.on.lock().unwrap();
        while on.0.is_none() && !self.left() {
            on = self.bell.wait(on).unwrap();
        }
        on.0.take()
    }
}

/// A page's scripts at work. They can go on while the page is being read.
pub struct Live(Arc<Desk>);

impl Live {
    pub fn start(html: String, url: String, ua: &'static str, fetch: Fetch, load: Load, gate: Arc<Gate>, cookie: Box<dyn Fn(Option<String>) -> String + Send>, patience: u64) -> Live {
        let desk = Arc::new(Desk::default());
        let d = desk.clone();
        let work = move || {
            let mut files = Downloads::new(load);
            files.gate = gate;
            let doc = nakedeye::parse::parse(&html);
            let Some((page, out)) = Session::start(&doc, &url, ua, fetch, Rc::new(RefCell::new(files)), cookie, patience, d.clone()) else { return d.tell(None) };
            d.tell(Some(out));
            while let Some(act) = d.next() {
                d.tell(match act {
                    Act::Click(id) => page.click(id),
                    Act::Set(id, v, check) => page.set(id, &v, check),
                    Act::Submit(form, by) => page.submit(form, by),
                });
            }
        };
        // (scripts nest deep: a page of elements in elements takes more than the usual 2 MB)
        if std::thread::Builder::new().stack_size(8 << 20).spawn(work).is_err() {
            desk.tell(None);
        }
        Live(desk)
    }

    /// What came of the scripts, or of the last thing they were asked. None: they are still at it.
    pub fn result(&self, until: Option<Instant>) -> Option<Option<Outcome>> {
        let mut on = self.0.on.lock().unwrap();
        while on.1.is_none() {
            let left = until.map_or(Duration::from_secs(3600), |t| t.saturating_duration_since(Instant::now()));
            if left.is_zero() {
                return None;
            }
            on = self.0.bell.wait_timeout(on, left).unwrap().0;
        }
        on.1.take()
    }

    pub fn act(&self, act: Act) -> Option<Outcome> {
        self.0.on.lock().unwrap().0 = Some(act);
        self.0.bell.notify_all();
        self.result(None)?
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let _on = self.0.on.lock();
        self.0.left.store(true, Relaxed);
        self.0.bell.notify_all();
    }
}

pub fn has_scripts(doc: &Doc) -> bool {
    doc.nodes.iter().any(|n| {
        n.tag == "script" && {
            let t = n.attr("type").unwrap_or("").to_ascii_lowercase();
            t.is_empty() || t.contains("javascript") || t == "module"
        }
    }) || doc.nodes.iter().any(|n| n.attrs.iter().any(|(k, _)| k == "onload" && n.tag == "body"))
}

/// An address taken apart, one thing on each line: protocol, hostname, port, path, search, hash, origin.
/// (Nothing for what is no address.)
fn parts(u: &str) -> String {
    let (base, hash) = u.split_at(u.find('#').unwrap_or(u.len()));
    let hash = if hash == "#" { String::new() } else { clean_hash(hash) };
    let Some(p) = Url::parse(base) else {
        // about:blank, data:, mailto: and the like
        return match base.split_once(':') {
            Some((s, rest)) if s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) && !matches!(s, "http" | "https" | "ws" | "wss" | "ftp") => {
                [s, ":\n\n\n", &rest.replace('\n', ""), "\n\n", &hash, "\nnull"].concat()
            }
            _ => String::new(),
        };
    };
    let (host, port) = match p.host.rsplit_once(':') {
        Some((h, pt)) if pt.chars().all(|c| c.is_ascii_digit()) => (h, pt),
        _ => (&p.host[..], ""),
    };
    let query = p.query.as_deref().unwrap_or("");
    [&p.scheme[..], ":\n", host, "\n", port, "\n", &p.path, "\n", if query.is_empty() { "" } else { "?" }, query, "\n", &hash, "\n", &p.scheme, "://", &p.host].concat()
}

pub fn join(base: &str, rel: &str) -> String {
    let rel = rel.trim();
    if rel.starts_with('#') {
        return format!("{}{}", base.split('#').next().unwrap_or(base), rel);
    }
    let (r, frag) = match rel.find('#') {
        Some(i) => (&rel[..i], &rel[i..]),
        None => (rel, ""),
    };
    let b = Url::parse(base.split('#').next().unwrap_or(base));
    match b.and_then(|b| if r.is_empty() { Some(b) } else { b.join(r) }) {
        Some(u) => format!("{u}{frag}"),
        None => rel.to_string(),
    }
}

fn opts(global: bool) -> EvalOptions {
    let mut o = EvalOptions::default();
    o.global = global;
    o.strict = false;
    o.promise = false;
    o
}

fn exc(ctx: &Ctx) -> String {
    let e = ctx.catch();
    if let Some(o) = e.as_object() {
        let m: String = o.get("message").unwrap_or_default();
        if !m.is_empty() {
            return m;
        }
    }
    e.as_string().and_then(|s| s.to_string().ok()).unwrap_or_else(|| "error".into())
}

fn json_list(s: &str) -> Vec<String> {
    Json::read(s).iter().flat_map(|v| v.list()).filter_map(|v| v.str().map(|s| s.to_string())).collect()
}

/// Text from a script. JavaScript text may hold half an emoji, which is not valid Unicode: that half
/// becomes a replacement mark, where a plain String would make the whole call fail. What is not text
/// is turned into text first, as in a browser.
struct Txt(String);

impl<'js> FromJs<'js> for Txt {
    fn from_js(ctx: &Ctx<'js>, v: rquickjs::Value<'js>) -> rquickjs::Result<Self> {
        // (half an emoji comes out as three marks, one for each of its bytes)
        let s = Coerced::<rquickjs::String>::from_js(ctx, v)?.0.to_string_lossy()?;
        Ok(Txt(if s.contains('\u{fffd}') { s.replace("\u{fffd}\u{fffd}\u{fffd}", "\u{fffd}") } else { s }))
    }
}

// TextEncoder and TextDecoder: pages stream megabytes of text through them
fn enc<'js>(ctx: Ctx<'js>, s: Txt) -> rquickjs::Result<TypedArray<'js, u8>> {
    TypedArray::new(ctx, s.0.into_bytes())
}

fn bytes_of<'a>(a: &'a TypedArray<u8>) -> &'a [u8] {
    // SAFETY: no script runs while the bytes are read, so the buffer cannot move or shrink
    unsafe { a.as_bytes() }.unwrap_or(&[])
}

fn dec(a: TypedArray<u8>) -> String {
    let b = bytes_of(&a);
    String::from_utf8_lossy(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b)).into_owned()
}

/// base64, which is about bytes: each is a letter from 0 to 255. how: 0 = read it, 1 = read text, 2 = write it.
fn b64(s: Txt, how: i32) -> String {
    if how < 2 {
        let b = nakedeye::image::base64(s.0.as_bytes());
        return if how == 1 && let Ok(t) = std::str::from_utf8(&b) { t.into() } else { b.iter().map(|&b| b as char).collect() };
    }
    let b: Vec<u8> = s.0.chars().map(|c| c as u32 as u8).collect();
    let mut out = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let v = (c[0] as usize) << 16 | (*c.get(1).unwrap_or(&0) as usize) << 8 | *c.get(2).unwrap_or(&0) as usize;
        for k in 0..4 {
            out.push(if k > c.len() { '=' } else { b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"[v >> (18 - 6 * k) & 63] as char });
        }
    }
    out
}

/// Where to stop so that no letter is cut in half.
fn cut(a: TypedArray<u8>) -> usize {
    let b = bytes_of(&a);
    let start = (1..=b.len().min(3)).find(|k| b[b.len() - k] >= 0xc0);
    match start {
        Some(k) if k < (if b[b.len() - k] >= 0xf0 { 4 } else if b[b.len() - k] >= 0xe0 { 3 } else { 2 }) => b.len() - k,
        _ => b.len(),
    }
}

/// The names of what the page model keeps on a node, looked up once.
struct Names<'js> {
    kind: Atom<'js>,
    data: Atom<'js>,
    tag: Atom<'js>,
    attrs: Atom<'js>,
    kids: Atom<'js>,
    root: Atom<'js>,
    marks: Function<'js>,
    inside: Function<'js>,
}

impl<'js> Names<'js> {
    fn new(ctx: &Ctx<'js>) -> rquickjs::Result<Self> {
        let a = |s: &str| Atom::from_str(ctx.clone(), s);
        Ok(Names { kind: a("nodeType")?, data: a("_d")?, tag: a("localName")?, attrs: a("_a")?, kids: a("childNodes")?, root: a("_sr")?, marks: ctx.globals().get("__marks")?, inside: ctx.globals().get("__inside")? })
    }
}

/// Copies one node of the page model, and all inside it.
fn read_node<'js>(n: &Names<'js>, o: Object<'js>, nodes: &mut Vec<Node>, parent: usize, depth: usize) -> rquickjs::Result<()> {
    let kind: i32 = o.get(n.kind.clone())?;
    if kind == 3 || kind == 8 {
        let text = o.get::<_, Txt>(n.data.clone())?.0;
        nakedeye::parse::add(nodes, parent, if kind == 3 { String::new() } else { "#comment".into() }, vec![], text);
        return Ok(());
    }
    if depth > 400 {
        return Ok(());
    }
    let tag = o.get::<_, Txt>(n.tag.clone())?.0;
    let list: Array = o.get(n.attrs.clone())?;
    let mut attrs = Vec::with_capacity(list.len() + 1);
    for a in list.iter::<Array>() {
        let a = a?;
        attrs.push((a.get::<Txt>(0)?.0, a.get::<Txt>(1)?.0));
    }
    // what is not in the markup: its number, what was typed into it, whether a click does something
    let marks: Array = n.marks.call((o.clone(),))?;
    for k in 0..marks.len() / 2 {
        attrs.push((marks.get::<Txt>(2 * k)?.0, marks.get::<Txt>(2 * k + 1)?.0));
    }
    // (only real shadow roots show, and those are added here)
    if tag == "template" {
        attrs.retain(|a| a.0 != SHADOW);
    }
    let id = nakedeye::parse::add(nodes, parent, tag, attrs, String::new());
    if let Some(root) = o.get::<_, Option<Object>>(n.root.clone())? {
        let t = nakedeye::parse::add(nodes, id, "template".into(), vec![(SHADOW.into(), String::new())], String::new());
        for c in root.get::<_, Array>(n.kids.clone())?.iter::<Object>() {
            read_node(n, c?, nodes, t, depth + 1)?;
        }
    }
    // a template's children are kept apart, and rules added by script are not in a <style>'s text
    let special = matches!(nodes[id].tag.as_str(), "template" | "style" | "link" | "head");
    let (mut from, mut more) = (o.clone(), None);
    if special {
        let inside: Array = n.inside.call((o,))?;
        from = inside.get(0)?;
        if let Some(t) = inside.get::<Option<Txt>>(1)? {
            nakedeye::parse::add(nodes, id, String::new(), vec![], t.0);
            return Ok(());
        }
        more = inside.get::<Option<Txt>>(2)?;
    }
    for c in from.get::<_, Array>(n.kids.clone())?.iter::<Object>() {
        read_node(n, c?, nodes, id, depth + 1)?;
    }
    if let Some(t) = more {
        let style = nakedeye::parse::add(nodes, id, "style".into(), vec![], String::new());
        nakedeye::parse::add(nodes, style, String::new(), vec![], t.0);
    }
    Ok(())
}

/// Runs the queued promise jobs./// Runs the queued promise jobs. One that throws does not stop the ones after it.
fn drain(ctx: &Ctx, deadline: &Cell<Instant>) {
    for _ in 0..64 {
        if ctx.drain_jobs().is_ok() || Instant::now() > deadline.get() {
            break;
        }
    }
}

impl Session {
    fn budget(&self, ms: u64) {
        self.deadline.set(Instant::now() + Duration::from_millis(ms));
    }

    fn jobs(&self) {
        self.ctx.with(|ctx| drain(&ctx, &self.deadline));
    }

    /// Hands the page the answers that have arrived. True if there were any.
    fn deliver(&self, wait: Duration) -> bool {
        let w = &self.web;
        let mut next = if wait.is_zero() { w.door.1.try_recv().ok() } else { w.wait(&w.t_asks, || w.door.1.recv_timeout(wait).ok()) };
        let any = next.is_some();
        while let Some((id, (meta, text))) = next {
            w.open.borrow_mut().remove(&id);
            self.ctx.with(|ctx| {
                if let Ok(f) = ctx.globals().get::<_, Function>("__answer") {
                    let _ = f.call::<_, ()>((id, meta, text));
                }
            });
            self.jobs();
            next = w.door.1.try_recv().ok();
        }
        any
    }

    /// Runs timers (and promise jobs, and scripts that scripts add) up to `virtual_ms` of page time,
    /// and waits for the answers to the page's requests.
    fn settle(&self, virtual_ms: u32) {
        self.jobs();
        let from = self.ctx.with(|ctx| ctx.eval::<f64, _>("performance.now()").unwrap_or(0.0));
        let limit = from + virtual_ms as f64;
        let (begun, mut heard, patience) = (Instant::now(), Instant::now(), Duration::from_secs(self.web.patience));
        let (mut seen, mut ticks, mut last) = (0.0, 0, (0, 0));
        if debug() {
            eprintln!("settle: {}", crate::browser::clock());
        }
        for _ in 0..1500 {
            if debug() {
                let (n, at) = self.ctx.with(|ctx| (ctx.eval::<f64, _>("__shown()").unwrap_or(0.0), ctx.eval::<f64, _>("performance.now()").unwrap_or(0.0)));
                ticks += 1;
                if n != seen {
                    seen = n;
                    eprintln!("shown: {} {n}", crate::browser::clock());
                    last = (begun.elapsed().as_millis() as u64, (at - from) as i64);
                }
            }
            if Instant::now() > self.deadline.get() {
                break;
            }
            if self.deliver(Duration::ZERO) {
                heard = Instant::now();
            }
            // With requests out, page time keeps pace with real time: a page that gives a request two
            // seconds must not see them pass in an instant. Otherwise it jumps from timer to timer.
            let waiting = !self.web.open.borrow().is_empty() && heard.elapsed() < patience && begun.elapsed() < patience * 4;
            let until = if waiting { limit.min(from + begun.elapsed().as_secs_f64() * 1000.0) } else { limit };
            // 0: a timer ran. Otherwise how long until one is due.
            let next = self.ctx.with(|ctx| ctx.globals().get::<_, Function>("__tick").ok()?.call::<_, f64>((until,)).ok()).unwrap_or(1e9);
            self.jobs();
            if self.run_added() {
                heard = Instant::now();
            } else if next > 0.0 {
                if !waiting {
                    break;
                }
                let most = patience.saturating_sub(heard.elapsed()).max(Duration::from_millis(1));
                if self.deliver(Duration::from_secs_f64((next / 1000.0).min(60.0)).clamp(Duration::from_millis(1), most)) {
                    heard = Instant::now();
                }
            }
        }
        if debug() {
            eprintln!("time: settled {} ms, {ticks} turns; last change after {} ms, page time {} ms", begun.elapsed().as_millis() as u64, last.0, last.1);
        }
    }

    /// Runs one script's source. `name` is its address, which imports are resolved against.
    fn eval(&self, code: String, name: &str, module: bool) -> bool {
        if debug() {
            eprintln!("js: run {name} ({} bytes)", code.len());
        }
        self.budget(3000);
        let ok = self.ctx.with(|ctx| {
            let mut o = opts(!module);
            o.filename = Some(name.to_string());
            match ctx.eval_with_options::<rquickjs::Value, _>(code, o) {
                Ok(_) => true,
                Err(_) => {
                    let m = exc(&ctx);
                    if let Ok(f) = ctx.globals().get::<_, Function>("__err") {
                        let _ = f.call::<_, ()>((m,));
                    }
                    false
                }
            }
        });
        self.jobs();
        if debug() {
            eprintln!("js: done ok={ok}");
        }
        ok
    }

    /// Loads a module file (and what it imports) once, however many times it is asked for.
    fn import(&self, url: &str) -> bool {
        self.budget(3000);
        let ok = self.ctx.with(|ctx| {
            let loaded = Module::import(&ctx, url).and_then(|p| {
                drain(&ctx, &self.deadline);
                p.result::<rquickjs::Value>().unwrap_or_else(|| Ok(rquickjs::Value::new_undefined(ctx.clone())))
            });
            if loaded.is_ok() {
                return true;
            }
            let m = exc(&ctx);
            if let Ok(f) = ctx.globals().get::<_, Function>("__err") {
                let _ = f.call::<_, ()>((format!("{url}: {m}"),));
            }
            false
        });
        self.jobs();
        ok
    }

    fn host(&self, name: &str, id: u32, ok: Option<bool>) {
        self.ctx.with(|ctx| {
            if let Ok(f) = ctx.globals().get::<_, Function>(name) {
                let _ = match ok {
                    Some(ok) => f.call::<_, ()>((id, ok)),
                    None => f.call::<_, ()>((id,)),
                };
            }
        });
    }

    /// The address of a script that is a file.
    fn file(&self, script: &Json) -> Option<String> {
        script.at(1).str().map(|s| join(&self.web.page, s))
    }

    /// Runs one script and tells its element how that went. None: left out, as it only watches people.
    fn run_one(&self, script: &Json, name: &str) -> Option<bool> {
        let (id, module, file) = (script.at(0).whole().unwrap_or(0) as u32, script.at(3).yes(), self.file(script));
        self.host("__begin", id, None);
        let (mut came, mut ok) = (true, None);
        match file {
            Some(url) if tracker(&url) => came = false,
            Some(url) if module => {
                came = self.import(&url);
                ok = Some(came);
            }
            Some(url) => {
                let code = self.web.take(&url);
                came = code.is_some();
                ok = Some(code.is_some_and(|code| self.eval(code, &url, false)));
            }
            None => {
                let code = script.at(2).str().unwrap_or("").to_string();
                if module {
                    self.web.ahead(name, &code);
                }
                ok = Some(self.eval(code, name, module));
            }
        }
        self.host("__loaded", id, Some(came));
        ok
    }

    /// Runs the script files that scripts have added since last time. True if there were any.
    fn run_added(&self) -> bool {
        let list: String = self.ctx.with(|ctx| ctx.globals().get::<_, Function>("__injected").ok().and_then(|f| f.call::<_, Txt>(()).ok()).map(|t| t.0).unwrap_or_default());
        if list.is_empty() {
            return false;
        }
        let added = Json::read(&list).unwrap_or(Json::Null);
        let added = added.list();
        self.web.want(&added.iter().filter_map(|a| self.file(a)).collect::<Vec<_>>());
        for a in added {
            self.run_one(a, &format!("{}#added-{}", self.web.page, a.at(0).whole().unwrap_or(0)));
            self.jobs();
            self.deliver(Duration::ZERO);
        }
        true
    }

    /// The page as it stands, read straight from the page model's own nodes.
    fn page(&self) -> Doc {
        let mut nodes = vec![];
        nakedeye::parse::add(&mut nodes, 0, "#doc".into(), vec![], String::new());
        self.ctx.with(|ctx| {
            let root = ctx.globals().get::<_, Function>("__root").ok().and_then(|f| f.call::<_, Object>(()).ok());
            if let (Some(root), Ok(n)) = (root, Names::new(&ctx)) {
                let _ = read_node(&n, root, &mut nodes, 0, 0);
            }
        });
        nakedeye::parse::finish(nodes)
    }

    fn outcome(&self, ran: usize, failed: usize, skipped: usize) -> Outcome {
        // (a page that used up its time is read all the same, and to the end)
        self.budget(3000);
        let doc = self.page();
        self.ctx.with(|ctx| {
            let g = ctx.globals();
            let call = |name: &str| -> String { g.get::<_, Function>(name).ok().and_then(|f| f.call::<_, Txt>(()).ok()).map(|t| t.0).unwrap_or_default() };
            let nav_s = call("__nav");
            let dialogs = json_list(&call("__dialogs"));
            let nav = if nav_s.is_empty() {
                None
            } else {
                match Json::read(&nav_s) {
                    Some(Json::Str(u)) => Some(Nav::Get(u)),
                    Some(o @ Json::Map(_)) => {
                        let text = |v: &Json| v.str().unwrap_or("").to_string();
                        let pairs = o.get("body").list().iter().filter_map(|p| Some((p.at(0).str()?.to_string(), text(p.at(1))))).collect();
                        Some(Nav::Submit { url: text(o.get("url")), method: o.get("method").str().unwrap_or("get").to_string(), pairs })
                    }
                    _ => None,
                }
            };
            Outcome { doc, nav, dialogs, ran, failed, skipped }
        })
    }

    /// Loads a page: builds the page model, runs its scripts in order, fires load events and
    /// lets timers play out for a few seconds of page time.
    pub fn start(doc: &Doc, url: &str, ua: &str, fetch: Fetch, store: FileBox, cookie: Box<dyn Fn(Option<String>) -> String>, patience: u64, desk: Arc<Desk>) -> Option<(Session, Outcome)> {
        let begun = Instant::now();
        let rt = Runtime::new().ok()?;
        let deadline = Rc::new(Cell::new(Instant::now() + Duration::from_secs(4)));
        rt.set_memory_limit(640 << 20);
        rt.set_gc_threshold(8 << 20);
        let gate = store.borrow().gate.clone();
        let web = Rc::new(Web {
            page: url.to_string(),
            maps: import_maps(doc, url),
            gate,
            store,
            taken: Default::default(),
            fetch,
            open: Default::default(),
            seq: Default::default(),
            door: mpsc::channel(),
            patience,
            deadline: deadline.clone(),
            desk: desk.clone(),
            started: Cell::new(Instant::now()),
            files: Cell::new(0),
            bytes: Cell::new(0),
            t_files: Default::default(),
            t_asks: Default::default(),
            asks: Default::default(),
        });
        rt.set_loader(Points(web.clone()), Files(web.clone()));
        rt.set_max_stack_size(1 << 20);
        let d2 = deadline.clone();
        rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > d2.get() || desk.left())));
        if debug() {
            rt.set_host_promise_rejection_tracker(Some(Box::new(|_ctx, _p, reason, handled| {
                if !handled {
                    let m = reason.as_object().and_then(|o| o.get::<_, String>("message").ok()).unwrap_or_default();
                    let st = reason.as_object().and_then(|o| o.get::<_, String>("stack").ok()).unwrap_or_default();
                    eprintln!("js: unhandled rejection: {m} {}", st.chars().take(400).collect::<String>());
                }
            })));
        }
        use rquickjs::context::intrinsic::{self, Date, Eval, MapSet, Promise, Proxy, RegExp, RegExpCompiler, TypedArrays, WeakRef};
        let ctx = Context::custom::<(Date, Eval, RegExpCompiler, RegExp, intrinsic::Json, Proxy, MapSet, TypedArrays, Promise, WeakRef)>(&rt).ok()?;
        let s = Session { _rt: rt, ctx, deadline, web: web.clone() };
        let ok = s.ctx.with(|ctx| -> rquickjs::Result<()> {
            let g = ctx.globals();
            g.set("__url", url)?;
            g.set("__ua", ua)?;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0);
            g.set("__now0", now)?;
            g.set("__enc", Function::new(ctx.clone(), enc)?)?;
            g.set("__dec", Function::new(ctx.clone(), dec)?)?;
            g.set("__cut", Function::new(ctx.clone(), cut)?)?;
            g.set("__parse", Function::new(ctx.clone(), |ctx: Ctx<'_>, h: Txt, piece: i32, kit: Array<'_>, ids: i32, out: Array<'_>| {
                // (0: a page, 1: a piece of one, 2: xml, 3: a piece of a drawing)
                let read = [nakedeye::parse::parse, nakedeye::parse::piece, nakedeye::parse::xml][if piece == 3 { 1 } else { piece.clamp(0, 2) as usize }];
                nodes::grow(&ctx, &read(&h.0), piece > 0, piece == 3, &kit, ids, &out)
            })?)?;
            g.set("__join", Function::new(ctx.clone(), |b: Txt, r: Txt| join(&b.0, &r.0))?)?;
            g.set("__urlparts", Function::new(ctx.clone(), |u: Txt| parts(&u.0))?)?;
            g.set("__b64", Function::new(ctx.clone(), b64)?)?;
            let w = web.clone();
            g.set("__fetch", Function::new(ctx.clone(), move |m: String, u: Txt, body: Txt, h: Txt| -> Vec<String> {
                let m = m.to_ascii_lowercase();
                let body = (m != "get" && m != "head").then_some(body.0);
                w.asks.set(w.asks.get() + 1);
                w.files.set(w.files.get() + 1);
                let r = if w.spent() { Err("this page has downloaded enough".into()) } else { w.wait(&w.t_asks, || (w.fetch)(&m, &u.0, body, &h.0)) };
                let (meta, text) = answer(r);
                vec![meta, text]
            })?)?;
            let w = web.clone();
            g.set("__ask", Function::new(ctx.clone(), move |m: String, u: Txt, body: Txt, h: Txt, counts: bool| w.ask(m.to_ascii_lowercase(), u.0, body.0, h.0, counts))?)?;
            let w = web.clone();
            g.set("__forget", Function::new(ctx.clone(), move |id: u32| {
                w.open.borrow_mut().remove(&id);
            })?)?;
            g.set("__cookie", Function::new(ctx.clone(), move |v: Option<Txt>| cookie(v.map(|v| v.0)))?)?;
            nodes::install(&ctx);
            ctx.eval_with_options::<(), _>(goods::text(goods::DOM), opts(true))?;
            let top = Array::new(ctx.clone())?;
            // (the page model made a few nodes of its own before)
            let ids = nodes::grow(&ctx, doc, false, false, &g.get("__kit")?, NODE as i32, &top);
            g.get::<_, Function>("__load")?.call::<_, ()>((top, ids))?;
            Ok(())
        });
        if let Err(e) = ok {
            if debug() {
                let m = s.ctx.with(|ctx| exc(&ctx));
                eprintln!("js: page model failed to start: {e} {m}");
            }
            return None;
        }
        // run scripts in document order
        let list = s.ctx.with(|ctx| ctx.globals().get::<_, Function>("__scripts").ok()?.call::<_, Txt>(()).ok())?.0;
        let scripts = Json::read(&list).unwrap_or(Json::Null);
        let scripts = scripts.list();
        let (mut ran, mut failed, mut skipped) = (0usize, 0usize, 0usize);
        let src = |sc: &Json| sc.at(1).str().map(|src| join(url, src));
        // download every script file (and module the page says it will need) at once, as a browser does
        let mut wanted: Vec<String> = scripts.iter().filter_map(src).collect();
        let preload = doc.nodes.iter().filter(|n| n.tag == "link" && n.attr("rel").is_some_and(|r| r.eq_ignore_ascii_case("modulepreload")));
        wanted.extend(preload.filter_map(|n| n.attr("href")).map(|h| join(url, h)));
        web.want(&wanted);
        for (i, sc) in scripts.iter().take(400).enumerate() {
            let name = if sc.at(3).yes() { format!("{url}#module-{i}") } else { url.to_string() };
            match s.run_one(sc, &name) {
                Some(true) => ran += 1,
                Some(false) => failed += 1,
                None => skipped += 1,
            }
            s.deliver(Duration::ZERO);
        }
        // what those scripts added usually arrives before the page counts as loaded
        s.budget(3000);
        s.run_added();
        s.budget(3000);
        s.ctx.with(|ctx| {
            if let Ok(f) = ctx.globals().get::<_, Function>("__ready") {
                let _ = f.call::<_, ()>(());
            }
        });
        s.settle(5000);
        if debug() {
            let e = s.ctx.with(|ctx| ctx.globals().get::<_, Function>("__errors").ok().and_then(|f| f.call::<_, Txt>(()).ok()).map(|t| t.0).unwrap_or_default());
            eprintln!("js errors: {}", e.chars().take(3000).collect::<String>());
        }
        let out = s.outcome(ran, failed, skipped);
        if debug() {
            let w = &s.web;
            eprintln!(
                "time: scripts {} ms, of it {} ms on files and {} ms on {} requests; {} ran, {} failed, {} skipped",
                begun.elapsed().as_millis() as u64, w.t_files.get().as_millis() as u64, w.t_asks.get().as_millis() as u64, w.asks.get(), ran, failed, skipped
            );
        }
        Some((s, out))
    }

    fn act(&self, js: &str, args: (u32, String, String)) -> bool {
        self.web.fresh();
        self.budget(3000);
        let r = self.ctx.with(|ctx| {
            let f: Function = ctx.globals().get(js).ok()?;
            f.call::<_, i32>(args).ok()
        });
        self.settle(3000);
        r == Some(1)
    }

    pub fn click(&self, id: u32) -> Option<Outcome> {
        self.web.fresh();
        self.ctx.with(|ctx| {
            let f: Function = ctx.globals().get("__click").ok()?;
            self.budget(3000);
            f.call::<_, i32>((id,)).ok()
        })?;
        self.settle(3000);
        Some(self.outcome(0, 0, 0))
    }

    pub fn set(&self, id: u32, value: &str, check: bool) -> Option<Outcome> {
        if !self.act("__set", (id, value.to_string(), if check { "check".into() } else { "value".into() })) {
            return None;
        }
        Some(self.outcome(0, 0, 0))
    }

    pub fn submit(&self, form: u32, submitter: Option<u32>) -> Option<Outcome> {
        self.web.fresh();
        self.budget(3000);
        let r = self.ctx.with(|ctx| {
            let f: Function = ctx.globals().get("__submit").ok()?;
            f.call::<_, i32>((form, submitter.unwrap_or(0))).ok()
        });
        self.settle(3000);
        if r != Some(1) {
            return None;
        }
        Some(self.outcome(0, 0, 0))
    }
}

#[cfg(test)]
impl Outcome {
    /// The page as HTML, to look things up in.
    fn html(&self) -> String {
        fn write(d: &Doc, i: usize, out: &mut String) {
            let n = &d.nodes[i];
            let shown = !n.tag.is_empty() && !n.tag.starts_with('#');
            if shown {
                out.push_str(&format!("<{}", n.tag));
                n.attrs.iter().for_each(|(k, v)| out.push_str(&format!(" {k}=\"{v}\"")));
                out.push('>');
            }
            out.push_str(&n.text);
            n.children.iter().for_each(|&c| write(d, c, out));
            if shown {
                out.push_str(&format!("</{}>", n.tag));
            }
        }
        let mut s = String::new();
        write(&self.doc, 0, &mut s);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(url: &str) -> Option<Vec<u8>> {
        let body = match url {
            "http://shop.test/app.js" => "import {a} from './part.js'; import {b} from 'lib'; document.body.append(a + b); import('./late.js').then(m => document.body.append(m.c))",
            "http://shop.test/part.js" => "export const a = 'from-module ';",
            "http://shop.test/vendor/lib.js" => "export const b = 'from-import-map ';",
            "http://shop.test/late.js" => "export const c = 'from-dynamic-import ';",
            "http://shop.test/chunk.js" => "document.body.append('chunk-ran ')",
            _ => return None,
        };
        Some(body.as_bytes().to_vec())
    }

    fn run(html: &str) -> (Session, Outcome) {
        run_as(html, "test")
    }

    fn run_as(html: &str, agent: &'static str) -> (Session, Outcome) {
        let doc = nakedeye::parse::parse(html);
        let fetch: Fetch = Arc::new(|_m: &str, u: &str, _b: Option<String>, _h: &str| {
            if u.ends_with("/data.json") {
                Ok(Got { url: u.to_string(), status: 200, ctype: "application/json".into(), body: br#"{"items":["kettle","toaster"]}"#.to_vec(), ..Default::default() })
            } else if u.ends_with("/slow") {
                std::thread::sleep(Duration::from_millis(300));
                Ok(Got { url: u.to_string(), status: 200, ctype: "text/plain".into(), body: b"slow".to_vec(), ..Default::default() })
            } else {
                Err("offline".into())
            }
        });
        let store = Rc::new(RefCell::new(Downloads::new(Arc::new(files))));
        let jar = Rc::new(RefCell::new(String::new()));
        let cookie = Box::new(move |v: Option<String>| match v {
            Some(v) => {
                *jar.borrow_mut() = v;
                String::new()
            }
            None => jar.borrow().clone(),
        });
        Session::start(&doc, "http://shop.test/p", agent, fetch, store, cookie, 3, Default::default()).expect("js starts")
    }

    /// Over Tor (the browser there says it is Firefox) a page can't tell where in the world you are.
    #[test]
    fn over_tor_the_clock_says_utc() {
        let page = "<script>var d = new Date(2027, 0, 15, 10, 30), P = Date.prototype; document.title = [P.getHours === P.getUTCHours, d.getTime() === Date.UTC(2027, 0, 15, 10, 30), d.getTimezoneOffset(), new Date('2027-06-01T12:00').toISOString(), Date.parse('2027-06-01T12:00+02:00') === Date.UTC(2027, 5, 1, 10), Intl.DateTimeFormat().resolvedOptions().timeZone, String(d)].join()</script>";
        let (s, _) = run_as(page, "Mozilla/5.0 (Windows NT 10.0; rv:140.0) Gecko/20100101 Firefox/140.0");
        let got = s.ctx.with(|ctx| ctx.eval::<String, _>("document.title").unwrap());
        assert_eq!(got, "true,true,0,2027-06-01T12:00:00.000Z,true,UTC,Fri Jan 15 2027 10:30:00 GMT+0000 (Coordinated Universal Time)");
    }

    #[test]
    fn builds_content() {
        let (_, o) = run(r#"<div id=a>Loading</div><script>document.getElementById('a').innerHTML='<h1>Built</h1>'+[1,2].map(x=>`<p>n${x}</p>`).join('')</script>"#);
        assert!(o.html().contains("<h1") && o.html().contains("n2") && !o.html().contains("Loading"), "{}", o.html());
    }

    #[test]
    fn timers_fetch_and_promises() {
        let (_, o) = run(r#"<ul id=l></ul><script>setTimeout(()=>{fetch('/data.json').then(r=>r.json()).then(d=>{d.items.forEach(i=>{const li=document.createElement('li');li.textContent=i;document.getElementById('l').appendChild(li)})})},500)</script>"#);
        assert!(o.html().contains("toaster"), "{}", o.html());
    }

    #[test]
    fn selectors_say_what_a_browser_says() {
        let (_, o) = run(r#"<div id=a class="x  y"><p class=x>1</p><section><p class="x z">2</p><b data-k="v w" data-Q='"'>3</b></section></div><div id=b class="x-y"><p>4</p></div><my-tag></my-tag><script>
        var out = [], w = (n, v) => out.push(n + '=' + v), $ = (s, r) => [...(r || document).querySelectorAll(s)].map((e) => e.id || e.textContent).join(), a = document.getElementById('a');
        w('child', $(':scope > .x', a)); w('not', $('p:not(.z):not(.x)')); w('has', $('div:has(> section)') + '|' + $('div:has(> b)') + '|' + $('div:has(b)'));
        w('or', $('b, .z, #b')); w('attr', $('[data-k~=w]') + $('[DATA-Q=\'"\']') + $('b[data-k^="V" i]') + $('[data-k=v]')); w('nth', $('p:nth-child(1)') + '|' + $('section > :nth-last-child(2)'));
        w('sib', $('.x + section') + '|' + $('#a ~ div p')); w('class', document.getElementsByClassName('y x').length + '' + document.getElementsByClassName('none').length + a.matches('.y') + a.matches('.x-y'));
        for (var bad of ['p:visible', 'a[b!=c]', 'p:eq(0)', '> p', 'p >', '', 'p,,b', ':contains(x)', '#1:', 'p:not(']) try { document.querySelector(bad); w('accepted', bad); } catch (e) { if (e.name !== 'SyntaxError') w('threw', e); }
        w('never', document.querySelector('p:hover, a:focus-within, p::before')); w('defined', $(':not(:defined)').length + !!document.querySelector('my-tag:not(:defined)'));
        var kids = a.children, nodes = a.childNodes, n = document.createElement('i'); a.insertBefore(n, kids[1]); w('live', kids.length + kids[1].localName + nodes.length + kids.item(1).localName); n.remove(); a.appendChild(n); w('moved', [...kids].map((e) => e.localName));
        try { kids[0].appendChild(a); w('ring', 1); } catch (e) { w('ring', e.name + document.body.contains(a)); }
        a.className = 'q'; w('renamed', $('.q') + $('.y')); a.removeAttribute('class'); w('bare', $('.q') + a.classList.length); a.classList.add('m', 'n', 'm'); a.classList.remove('m', 'gone'); w('list', a.className + a.classList.contains('n'));
        var f = document.createDocumentFragment(); f.append(document.createElement('u'), 'text', document.createElement('s')); a.replaceChildren(f); w('fragment', f.childNodes.length + [...kids].map((e) => e.tagName).join(''));
        var u = new URL('../p?a=1 2&b=x#h', 'https://Site.com:8080/x/y/z'); w('url', u.href + '|' + u.host + '|' + u.searchParams.get('a') + '|' + u.origin); u.searchParams.set('b', 'y z'); u.hash = 'new'; w('url2', u); u.search = 'c=3'; w('url3', u.href + u.searchParams.get('c'));
        w('odd', new URL('mailto:me@x.org').pathname + new URL('mailto:me@x.org').href + URL.canParse('nope') + new URL('data:,a').origin);
        w('b64', btoa('h\u00e9llo') + '|' + (atob('aOlsbG8=') === 'h\u00e9llo') + '|' + btoa('') + btoa('ab') + btoa('abc') + atob(' YW Jj\n'));
        document.title = out.join(';');
        </script>"#);
        for want in [
            "child=1", "not=4", "has=a||a", "or=2,3,b", "attr=333", "nth=1,2,4|2", "sib=23|4", "class=10truefalse", "never=null", "defined=1", "live=3i3i", "moved=p,section,i", "ring=HierarchyRequestErrortrue", "renamed=a", "bare=0", "list=ntrue", "fragment=0US",
            "url=https://site.com:8080/x/p?a=1%202&b=x#h|site.com:8080|1 2|https://site.com:8080", "url2=https://site.com:8080/x/p?a=1+2&b=y+z#new", "url3=https://site.com:8080/x/p?c=3#new3", "odd=me@x.orgmailto:me@x.orgfalsenull", "b64=aOlsbG8=|true|YWI=YWJjabc",
        ] {
            assert!(o.html().replace("&amp;", "&").contains(&format!("{want};")) || o.html().contains(&format!("{want}</title>")), "{want}: {}", o.html());
        }
        assert!(!o.html().contains("accepted=") && !o.html().contains("threw="), "{}", o.html());
    }

    #[test]
    fn finding_ordering_and_watching() {
        let (_, o) = run(r#"<ul id=l><li class="a b">1</li><li class="b">2</li><li class="c a">3</li></ul><p id=p class="w-1/2 b">x</p><script>
        var w = (t) => document.body.append(' ' + t), l = document.getElementById('l'), k = l.children;
        w('both=' + document.querySelectorAll('.a.b').length + document.querySelectorAll('li.a').length + document.querySelectorAll('.w-1\\/2').length);
        w('order=' + [k[0].compareDocumentPosition(k[1]), k[1].compareDocumentPosition(k[0]), l.compareDocumentPosition(k[0]), k[0].compareDocumentPosition(l), l.compareDocumentPosition(l)]);
        w('missing=' + document.getElementById('n1'));
        var seen = []; new MutationObserver((r) => seen.push(...r.map((x) => x.type + ':' + (x.attributeName || x.addedNodes.length + '/' + x.removedNodes.length)))).observe(l, { childList: true, attributes: true, subtree: true });
        var n = document.createElement('li'); n.id = 'n1'; l.insertBefore(n, k[1]); w('found=' + (document.getElementById('n1') === n) + [...l.children].indexOf(n));
        n.id = 'n2'; w('renamed=' + document.getElementById('n1') + (document.getElementById('n2') === n)); n.remove(); w('gone=' + document.getElementById('n2'));
        for (var s = '', e = l.firstChild; e; e = e.nextSibling) s += e.textContent; w('walk=' + s);
        k[0].style.color = 'red'; k[0].style.fontSize = '9px'; k[0].setAttribute('style', k[0].getAttribute('style') + ';top: 1px'); w('style=' + k[0].style.top + k[0].style.color + k[0].style.length);
        setTimeout(() => w('watched=' + seen.slice(0, 4)), 1);
        </script>"#);
        for want in ["both=121", "order=4,2,20,10,0", "missing=null", "found=true1", "renamed=nulltrue", "gone=null", "walk=123", "style=1pxred3", "watched=childList:1/0,attributes:id,childList:0/1,attributes:style"] {
            assert!(o.html().contains(want), "{want}: {}", o.html());
        }
    }

    #[test]
    fn requests_run_side_by_side() {
        let t = Instant::now();
        let (_, o) = run(r#"<p id=p>x</p><script>
        var w = (t) => document.body.append(' ' + t);
        Promise.all([1, 2, 3, 4, 5].map((i) => fetch('/' + i + '/slow').then((r) => r.text()))).then((a) => w('all=' + a.length + a[4]));
        // page time keeps pace with the wait: this limit is not reached
        var c = new AbortController(); setTimeout(() => c.abort(), 2500); fetch('/9/slow', { signal: c.signal }).then(() => w('in-time'), () => w('too-late'));
        var d = new AbortController(); fetch('/8/slow', { signal: d.signal }).catch((e) => w('stopped=' + e.name)); d.abort();
        var x = new XMLHttpRequest(), seen = []; x.onreadystatechange = () => seen.push(x.readyState); x.onload = () => w('xhr=' + x.status + x.responseText + seen + x.getResponseHeader('Content-Type')); x.open('GET', '/7/slow'); x.send();
        fetch('/next', { headers: { 'Next-Router-Prefetch': '1' } }).then(() => w('prefetched'), () => w('prefetched'));
        </script>"#);
        for want in ["all=5slow", "in-time", "stopped=AbortError", "xhr=200slow1,2,4text/plain"] {
            assert!(o.html().contains(want), "{want}: {}", o.html());
        }
        assert!(!o.html().contains(" prefetched") && t.elapsed() < Duration::from_millis(1200), "{:?} {}", t.elapsed(), o.html());
    }

    #[test]
    fn half_an_emoji_and_cut_letters() {
        let (_, o) = run(r#"<p id=p>x</p><script>
        var w = (t) => document.body.append(' ' + t);
        document.getElementById('p').textContent = 'half \ud83d here';
        var b = new TextEncoder().encode('caf\u00e9 \u20ac \ud83d\ude00'), d = new TextDecoder(), s = '';
        for (var i = 0; i < b.length; i++) s += d.decode(b.subarray(i, i + 1), { stream: true });
        w('text=' + (s + d.decode()) + b.length + [...new TextEncoder().encode('\ud800')]);
        </script>"#);
        for want in ["half \u{fffd} here", "text=café € 😀14239,191,189"] {
            assert!(o.html().contains(want), "{want}: {}", o.html());
        }
    }

    #[test]
    fn click_handlers_and_inline_onclick() {
        let (s, o) = run(r#"<p id=c>0</p><button id=b>Add</button><span onclick="document.getElementById('c').textContent='inline'">x</span><script>document.querySelector('#b').addEventListener('click',()=>{document.getElementById('c').textContent='clicked'})</script>"#);
        let id = |o: &Outcome, tag: &str| -> u32 {
            let i = o.html().find(&format!("<{tag}")).unwrap();
            let r = &o.html()[i..];
            let k = r.find("data-ne-id=\"").unwrap() + 12;
            r[k..k + r[k..].find('"').unwrap()].parse().unwrap()
        };
        let o2 = s.click(id(&o, "button")).unwrap();
        assert!(o2.html().contains(">clicked<"), "{}", o2.html());
        let o3 = s.click(id(&o2, "span")).unwrap();
        assert!(o3.html().contains(">inline<"), "{}", o3.html());
    }

    #[test]
    fn script_navigation_and_cookies() {
        let (_, o) = run(r#"<script>document.cookie='a=1';if(document.cookie.indexOf('a=1')>=0)location.replace('/next#note')</script>"#);
        assert!(matches!(o.nav, Some(Nav::Get(ref u)) if u == "http://shop.test/next#note"));
    }

    #[test]
    fn modules_and_import_maps() {
        let (_, o) = run(r#"<script type="importmap">{"imports":{"lib":"/vendor/lib.js"}}</script><script type="module" src="/app.js"></script><p>x</p>"#);
        for want in ["from-module", "from-import-map", "from-dynamic-import"] {
            assert!(o.html().contains(want), "{want}: {}", o.html());
        }
    }

    #[test]
    fn scripts_added_by_scripts_run() {
        let (_, o) = run(r#"<p>x</p><script>var s=document.createElement('script');s.src='/chunk.js';s.onload=()=>document.body.append('loaded ');document.head.appendChild(s);var m=document.createElement('script');m.src='/nope.js';m.onerror=()=>document.body.append('failed ');document.head.appendChild(m);document.body.appendChild(Object.assign(document.createElement('div'),{innerHTML:"<script>document.body.append('NEVER')<\/script>"}))</script>"#);
        for want in ["chunk-ran", "loaded", "failed"] {
            assert!(o.html().contains(want), "{want}: {}", o.html());
        }
        assert!(!o.html().contains("body.append('NEVER')") || !o.html().contains(">NEVER"), "{}", o.html());
    }

    #[test]
    fn bare_event_calls_and_scratch_documents() {
        let (_, o) = run(r#"<p id=p>keep me</p><script>addEventListener('load', () => document.body.append('loaded ')); var d = document.implementation.createHTMLDocument(''); d.body.innerHTML = '<form></form><form></form>'; document.body.append('forms=' + d.body.childNodes.length)</script>"#);
        assert!(o.html().contains("keep me") && o.html().contains("loaded") && o.html().contains("forms=2"), "{}", o.html());
    }

    #[test]
    fn what_sites_expect_of_a_browser() {
        let (_, o) = run(r#"<p id=p>x</p><input id=i><canvas id=c></canvas><script>
        var w = (t) => document.body.append(' ' + t);
        var i = document.getElementById('i');
        w('types=' + [i instanceof HTMLInputElement, i instanceof HTMLIFrameElement, i instanceof HTMLElement, document.head instanceof HTMLHeadElement]);
        class A extends HTMLAnchorElement {} customElements.define('x-a', A); var a = new A(); w('sub=' + [a instanceof A, i instanceof A, a instanceof HTMLElement]);
        var g = document.getElementById('c').getContext('2d'); g.fillStyle = 'red'; g.fillRect(0, 0, 1, 1); g.createLinearGradient(0, 0, 1, 1).addColorStop(0, 'red'); w('canvas-' + g.measureText('ab').width);
        w('url=' + [new URL('/docs', 'a://').pathname, new URL('about:blank').href, new URL('/q?z=1', window.origin).href, new URL('r', document.baseURI).href, new URL('a://').href]);
        w('workers-' + [typeof navigator.serviceWorker.getRegistration, typeof navigator.permissions.query]);
        location.href = 'about:blank';
        </script>"#);
        for want in ["types=true,false,true,true", "sub=true,false,true", "canvas-14", "url=/docs,about:blank,http://shop.test/q?z=1,http://shop.test/r,a://", "workers-function,function"] {
            assert!(o.html().contains(want), "{want}: {}", o.html());
        }
        assert!(o.nav.is_none());
    }

    #[test]
    fn templates_walkers_and_odd_comments() {
        let (_, o) = run(r#"<div id=h>one<!--ngtns-->two<!--ngetn--><b>three</b></div><p id=c>a<!>b<!-->c</p><script>
        var w = (t) => document.body.append(' ' + t);
        var t = document.createElement('template'); t.innerHTML = '<ul><li>x</li></ul>';
        w('template=' + [t.content.firstChild.nodeName, t.childNodes.length, t.innerHTML, document.importNode(t.content, true).childNodes.length]);
        var h = document.getElementById('h');
        var it = document.createNodeIterator(h, NodeFilter.SHOW_COMMENT, { acceptNode: (n) => n.textContent === 'ngetn' ? 1 : 2 });
        var found = [], n; while ((n = it.nextNode())) found.push(n.textContent);
        var walker = document.createTreeWalker(h, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_COMMENT), all = []; while ((n = walker.nextNode())) all.push(n.nodeName);
        w('found=' + found + ' walked=' + all + ' comments=' + document.getElementById('c').childNodes.length);
        </script>"#);
        for want in ["template=UL,0,<ul><li>x</li></ul>,1", "found=ngetn walked=#comment,#comment,B comments=5"] {
            assert!(o.html().contains(want), "{want}: {}", o.html());
        }
        assert!(o.html().contains("three"), "{}", o.html());
    }

    #[test]
    fn what_app_frameworks_lean_on() {
        let (_, o) = run(r#"<div id=h></div><script>
        var w = (t) => document.body.append(' ' + t);
        var q = new URLSearchParams(new URLSearchParams('b=2&a=1')); q.sort(); w('query=' + q + ':' + q.size);
        class In extends HTMLElement { connectedCallback() { this.textContent = 'inner-connected'; } } customElements.define('x-in', In);
        var s = document.getElementById('h').attachShadow({ mode: 'open' }); s.innerHTML = '<x-in></x-in>'; w('shadow=' + s.firstChild.isConnected);
        document.adoptedStyleSheets.push(new CSSStyleSheet()); document.adoptedStyleSheets = [...document.adoptedStyleSheets, 1]; w('sheets=' + document.adoptedStyleSheets.length);
        var p = document.createElement('div'); p.innerHTML = '<b></b> <i></i>\n'; w('kids=' + p.childNodes.length);
        w('idb=' + (indexedDB.open('x') instanceof IDBRequest));
        fetch('data:application/json;base64,eyJrIjoiw6kifQ==').then(r => r.json()).then(j => w('data=' + j.k));
        </script>"#);
        for want in ["query=a=1&b=2:2", "inner-connected", "shadow=true", "sheets=2", "kids=4", "idb=true", "data=é"] {
            assert!(o.html().contains(want), "{want}: {}", o.html());
        }
    }

    #[test]
    fn shadow_roots_stay_apart_from_children() {
        let (_, mut o) = run(r#"<x-card><template shadowrootmode="open"><p>Head: <slot name="title">none</slot></p><p>Body: <slot>none</slot></p></template><span slot="title">Title</span>text<em slot="nowhere">UNSEEN</em></x-card>
        <div id=h></div><script>
        var log = [];
        customElements.define('x-b', class extends HTMLElement { connectedCallback() { log.push('b in ' + this.getRootNode().host.localName); this.textContent = 'inner'; } });
        customElements.define('x-a', class extends HTMLElement { constructor() { super(); this.attachShadow({ mode: 'open' }).innerHTML = '<x-b></x-b><slot></slot>'; } connectedCallback() { log.push('a'); } });
        var a = document.createElement('x-a'); a.textContent = 'slotted'; log.push(a.childNodes.length + ' child'); document.body.append(a);
        var h = document.getElementById('h'), s = h.attachShadow({ mode: 'closed' }); s.innerHTML = '<i>closed</i>'; h.append('UNSEEN'); log.push(String(h.shadowRoot));
        var c = document.querySelector('x-card'); log.push(c.children.length, c.shadowRoot instanceof ShadowRoot, c.shadowRoot.querySelectorAll('slot').length, document.querySelectorAll('slot').length);
        var t = document.createElement('div'); t.innerHTML = '<div><template shadowrootmode="open">UNSEEN</template>plain</div>'; document.body.append(t); log.push(t.firstChild.firstChild.localName);
        document.body.append(log.join(' | '));
        </script>"#);
        nakedeye::page::clean(&mut o.doc);
        let t = nakedeye::page::render(&o.doc, &nakedeye::css::Sheet::default()).text;
        for want in ["Head: Title", "Body: text", "innerslotted", "closed", "plain", "1 child | a | b in x-a | null | 2 | true | 2 | 0 | template"] {
            assert!(t.contains(want), "{want}: {t}");
        }
        assert!(!t.contains("UNSEEN"), "{t}");
    }

    #[test]
    fn every_kind_of_element_has_its_own() {
        let (_, o) = run(r#"<table><tr><td>1<td colspan=3>2<tr><th>3</table><form><input name=i value=5 required><select><option>One<option selected> Two  b</select></form><svg><g><foreignObject><p></p></foreignObject></g></svg><script>
        var q = (s) => document.querySelector(s), t = q('table'), i = q('input'), s = q('select'), x = (e) => Object.prototype.toString.call(e).slice(8, -1), log = [];
        log.push([x(t), x(q('svg')), x(q('g')), x(q('svg p')), q('g').tagName, q('p').tagName, x(document.createElementNS('http://www.w3.org/2000/svg', 'path')), x(document.createElement('b'))]);
        log.push(['value' in i, 'value' in t, 'href' in t, 'offsetWidth' in q('g'), 'ownerSVGElement' in t, t instanceof SVGElement, q('p') instanceof HTMLParagraphElement, q('p') instanceof HTMLDivElement]);
        log.push([t.rows.length, t.tBodies.length, t.rows[0].cells[1].colSpan, t.rows[0].cells[0].colSpan, t.rows[1].rowIndex, i.required, i.type, i.maxLength, s.type, s.value, s.options[1].text, s.form.length]);
        // a page's own functions in place of ours are for the page to call, not for us
        var e = document.createElement('div'), put = e.appendChild.bind(e), n = 0;
        e.insertBefore = () => n++; e.appendChild = (c) => { n++; return put(c); };
        e.appendChild(document.createElement('hr')); e.append('x'); log.push([n, e.innerHTML]);
        document.body.append(log.map((l) => l.join()).join(' ; '));
        </script>"#);
        let want = "HTMLTableElement,SVGSVGElement,SVGGElement,HTMLParagraphElement,g,P,SVGPathElement,HTMLElement ; true,false,false,false,false,false,true,false ; 2,1,3,1,1,true,text,-1,select-one,Two b,Two b,2 ; 1,<hr>x";
        assert!(o.html().contains(want), "{}", o.html());
    }

    #[test]
    fn dates_and_numbers_come_out_as_in_chrome() {
        let (_, o) = run(r#"<script>
        var d = new Date(Date.UTC(2027, 6, 4, 0, 5, 9)), z = { timeZone: 'America/New_York' }, f = (o, l) => new Intl.DateTimeFormat(l || 'en-US', Object.assign({}, z, o)).format(d);
        class Day extends Date { twice() { return 2; } }
        document.body.append([(3085).toLocaleString(), (1234567.891).toLocaleString('en-IN'), (12.5).toLocaleString('de-DE', { style: 'currency', currency: 'EUR' }), new Intl.NumberFormat('en', { notation: 'compact' }).format(15500),
            d.toLocaleDateString('en-US', z), d.toLocaleString('en-US', z), d.toLocaleString('sv-SE', { timeZone: 'UTC' }), d.toLocaleDateString('en-GB', z), f({ dateStyle: 'long', timeStyle: 'short' }), f({ hour: 'numeric', minute: '2-digit', timeZoneName: 'short' }),
            f({ weekday: 'short', month: 'short', day: 'numeric' }), f({ hour: 'numeric', timeZone: 'Asia/Kolkata', timeZoneName: 'short' }), new Intl.RelativeTimeFormat('en', { numeric: 'auto' }).format(-1, 'day'), new Intl.ListFormat('en').format(['a', 'b', 'c']),
            ['b', 'a', 'B', 'A', 'é', 'z', '_', '2', '10'].sort((a, b) => a.localeCompare(b)).join(''), ['a10', 'a2'].sort(new Intl.Collator('en', { numeric: true }).compare), new Day(0).twice(), new Day(0) instanceof Date, d.constructor === Date].join(' ; '));
        </script>"#);
        let want = "3,085 ; 12,34,567.891 ; 12,50\u{a0}€ ; 16K ; 7/3/2027 ; 7/3/2027, 8:05:09 PM ; 2027-07-04 00:05:09 ; 03/07/2027 ; July 3, 2027 at 8:05 PM ; 8:05 PM EDT ; Sat, Jul 3 ; 5 AM GMT+5:30 ; yesterday ; a, b, and c ; _102aAbBéz ; a2,a10 ; 2 ; true ; true";
        assert!(o.html().contains(want), "{}", o.html());
    }

    #[test]
    fn what_single_page_apps_measure_and_style() {
        let (_, o) = run(r#"<p class=secret>x</p><my-el></my-el><script>
        var w = (t) => document.body.append(' ' + t);
        var st = document.createElement('style'); document.head.appendChild(st);
        st.sheet.insertRule('.secret{display:none}', st.sheet.cssRules.length);
        var a = new CSSStyleSheet(); a.replaceSync('.adopted{display:none}'); document.adoptedStyleSheets = [a];
        customElements.define('my-el', class extends HTMLElement { connectedCallback() { this.options = 1; this.form = 2; this.rows = 3; this.textContent = 'own=' + (this.options + this.form + this.rows); } });
        var r = document.createRange(); r.selectNodeContents(document.body);
        w('at=' + [document.body.scrollTop + document.body.clientLeft, document.body.namespaceURI.includes('xhtml'), r.getClientRects().length, PerformanceObserver.supportedEntryTypes.length]);
        </script>"#);
        for want in [".secret{display:none}</style>", "<style>.adopted{display:none}</style></head>", "own=6", "at=0,true,1,0"] {
            assert!(o.html().contains(want), "{want}: {}", o.html());
        }
    }

    #[test]
    fn hashes_signals_and_prototypes_behave() {
        let (_, o) = run(r#"<div id=d></div><script>
        var w = (t) => document.body.append(' ' + t);
        var hex = (b) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, '0')).join('');
        var text = new TextEncoder().encode('abc');
        Promise.all([crypto.subtle.digest('SHA-256', text), crypto.subtle.digest({ name: 'sha-1' }, new TextEncoder().encode('a'.repeat(200)))]).then(([a, b]) => w('sha=' + hex(a) + ' ' + hex(b)));
        Object.defineProperty(HTMLTemplateElement.prototype, 'appendChild', { value: function () { throw new Error('templates only'); } });
        document.getElementById('d').appendChild(document.createElement('b')); w('kids=' + document.getElementById('d').children.item(0).tagName);
        w('has=' + ['transform' in document.body.style, new AbortController().signal instanceof AbortSignal]);
        navigator.locks.request('x', () => 'held').then((v) => w('lock=' + v));
        console.error(new Error('shown when debugging'));
        </script>"#);
        for want in [
            "sha=ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad e61cfffe0d9195a525fc6cf06ca2d77119c24a40",
            "kids=B",
            "has=true,true",
            "lock=held",
        ] {
            assert!(o.html().contains(want), "{want}: {}", o.html());
        }
    }

    #[test]
    fn scripts_from_blobs_and_data() {
        let (_, o) = run(r#"<script src="data:text/javascript;base64,ZG9jdW1lbnQuYm9keS5hcHBlbmQoJ2Zyb20tZGF0YSAnKQ=="></script><script>
        var s = document.createElement('script'); s.src = URL.createObjectURL(new Blob(["document.body.append('from-' + 'blob ')"]));
        s.onload = () => document.body.append('load' + 'ed '); document.head.appendChild(s);
        </script>"#);
        for want in ["from-data ", "from-blob ", "loaded "] {
            assert!(o.html().contains(want), "{want}: {}", o.html());
        }
    }

    #[test]
    fn frames_and_popups_do_not_move_the_page() {
        let (_, o) = run(r#"<iframe name=f></iframe><form action=/x target=f></form><p>stay</p><script>
        var i = document.querySelector('iframe'); i.contentWindow.location.replace('/a'); i.contentWindow.location.href = '/b'; i.contentDocument.location = '/c';
        window.open('/popup'); document.querySelector('form').submit();
        </script>"#);
        assert!(o.nav.is_none() && o.html().contains("stay"), "{}", o.html());
        // opening in this same window is no pop-up
        let (_, o) = run("<p>x</p><script>window.open('/go', '_self')</script>");
        assert!(o.nav.is_some(), "{}", o.html());
    }

    #[test]
    fn a_scripted_page_shows_no_noscript() {
        let mut d = nakedeye::page::parse("<p>shown</p><noscript>only without scripts</noscript>");
        d.scripted = true;
        let t = nakedeye::page::render(&d, &nakedeye::css::Sheet::default()).text;
        assert!(t.contains("shown") && !t.contains("only without"), "{t}");
    }

    #[test]
    fn static_imports_are_seen() {
        let code = r#"import{a}from"./a.js";import "./b.js?v=2"; export * from '../c.mjs'; import x from 'lib'; Array.from("./d.js"); import('./e.js')"#;
        let mut found: Vec<&str> = imports(code).collect();
        found.sort();
        assert_eq!(found, ["../c.mjs", "./a.js", "./b.js?v=2"]);
    }

    #[test]
    fn runaway_script_is_stopped() {
        let t = Instant::now();
        let (_, o) = run(r#"<p>ok</p><script>while(true){}</script><script>document.body.insertAdjacentHTML('beforeend','<p>after</p>')</script>"#);
        assert!(t.elapsed() < Duration::from_secs(8));
        assert!(o.html().contains("after"), "later scripts still run");
    }

    #[test]
    fn a_page_out_of_time_is_read_to_its_end() {
        let rows = "<p>a <b>row</b></p>".repeat(20_000);
        let (_, o) = run(&format!("{rows}<script>setTimeout(() => {{ while (true) {{}} }}, 10)</script><p>the end</p>"));
        assert_eq!(o.html().matches("row").count(), 20_000);
        assert!(o.html().contains("the end"));
    }

    /// Pages that write down what they see: real Chrome wrote the same.
    #[test]
    fn pages_see_what_they_see_in_chrome() {
        let pages = [
            ("names", include_str!("../tests/pages/chrome/names.html")),
            ("events", include_str!("../tests/pages/chrome/events.html")),
            ("shadow", include_str!("../tests/pages/chrome/shadow.html")),
            ("lean", include_str!("../tests/pages/chrome/lean.html")),
            ("left", include_str!("../tests/pages/chrome/left.html")),
            ("clock", include_str!("../tests/pages/chrome/clock.html")),
            ("tree", include_str!("../tests/pages/chrome/tree.html")),
        ];
        let chrome = include_str!("../tests/pages/chrome/expected.txt").replace("\r\n", "\n");
        for (name, html) in pages {
            let want: Vec<&str> = chrome.split_once(&format!("# {name}\n")).unwrap().1.lines().take_while(|l| !l.is_empty()).collect();
            let (s, _) = run(html);
            let got = s.ctx.with(|ctx| ctx.eval::<String, _>("document.title").unwrap());
            let got: Vec<&str> = got.split(';').map(str::trim).collect();
            assert_eq!(got, want, "{name}");
        }
    }
}
