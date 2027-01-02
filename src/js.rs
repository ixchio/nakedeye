// Runs a page's scripts in QuickJS against nakedeye's mini page model (dom.js), then hands
// the resulting HTML back to the normal shield. Scripts get no files, no network except
// through nakedeye's own HTTP (same cookies, same Tor circuit), and a hard time budget.
use nakedeye::page::{Doc, Node};
use nakedeye::weburl::Url;
use rquickjs::context::EvalOptions;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::{Declared, Module};
use rquickjs::{Context, Ctx, Function, Runtime};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

const DOM_JS_Z: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dom.js.z"));

fn dom_js() -> Vec<u8> {
    miniz_oxide::inflate::decompress_to_vec_zlib(DOM_JS_Z).unwrap_or_default()
}
/// Fetches a URL for a script: (method, url, body, headers and credentials mode as JSON)
/// -> (final url, status, content type, body)
pub type Fetch = Rc<dyn Fn(&str, &str, Option<String>, &str) -> Result<(String, u16, String, Vec<u8>), String>>;
/// Fetches many script files at once (in parallel), returning each body if it loaded.
pub type Prefetch = Rc<dyn Fn(Vec<String>) -> Vec<Option<Vec<u8>>>>;

// what one page (or one click on it) may download
const MAX_FILES: usize = 1000;
const MAX_BYTES: usize = 32 << 20;
const MAX_TIME: Duration = Duration::from_secs(20);

/// The script files and modules of a page: where names point, what has arrived, what is left.
struct Web {
    page: String,
    /// import map: (scope, [(specifier, address)]), the most specific scope first
    maps: Vec<(String, Vec<(String, String)>)>,
    got: RefCell<HashMap<String, Vec<u8>>>,
    /// files already handed to the engine
    taken: RefCell<HashSet<String>>,
    prefetch: Prefetch,
    deadline: Rc<Cell<Instant>>,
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
        self.files.get() >= MAX_FILES || self.bytes.get() >= MAX_BYTES || self.started.get().elapsed() >= MAX_TIME
    }

    /// Downloads what is not here yet, all at once. Time on the network is not the running script's.
    fn want(&self, urls: &[String]) {
        let mut missing: Vec<String> = vec![];
        for u in urls {
            if !self.got.borrow().contains_key(u) && !missing.contains(u) && !tracker(u) && missing.len() < MAX_FILES {
                missing.push(u.clone());
            }
        }
        if missing.is_empty() || self.spent() {
            return;
        }
        let t = Instant::now();
        let bodies = (self.prefetch)(missing.clone());
        self.deadline.set(self.deadline.get() + t.elapsed());
        self.t_files.set(self.t_files.get() + t.elapsed());
        let mut got = self.got.borrow_mut();
        for (u, b) in missing.into_iter().zip(bodies) {
            if let Some(b) = b {
                got.insert(u, b);
            }
        }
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
        self.want(&[url.to_string()]);
        let b = self.got.borrow_mut().remove(url).filter(|_| !self.spent());
        if b.is_none() && std::env::var("NAKEDEYE_DEBUG").is_ok() {
            let over = format!(" (over this page's download limit: {} files, {} bytes)", self.files.get(), self.bytes.get());
            eprintln!("js: fetch failed: file {url}{}", if self.spent() { over.as_str() } else { "" });
        }
        let b = b?;
        self.taken.borrow_mut().insert(url.to_string());
        self.files.set(self.files.get() + 1);
        self.bytes.set(self.bytes.get() + b.len());
        Some(String::from_utf8_lossy(&b).into_owned())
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

struct Names(Rc<Web>);
impl Resolver for Names {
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
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        let table = |v: &serde_json::Value| -> Vec<(String, String)> {
            let key = |k: &str| if k.starts_with('/') || k.starts_with('.') { join(page, k) } else { k.to_string() };
            v.as_object().map(|o| o.iter().filter_map(|(k, v)| Some((key(k), join(page, v.as_str()?)))).collect()).unwrap_or_default()
        };
        if let Some(scopes) = v.get("scopes").and_then(|s| s.as_object()) {
            out.extend(scopes.iter().map(|(scope, m)| (join(page, scope), table(m))));
        }
        out.push((String::new(), table(&v["imports"])));
    }
    out.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    out
}

fn tracker(url: &str) -> bool {
    SKIP.iter().any(|t| url.contains(t))
}

pub struct Session {
    _rt: Runtime,
    ctx: Context,
    deadline: Rc<Cell<Instant>>,
    web: Rc<Web>,
}

pub struct Outcome {
    pub html: String,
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

// Trackers and ad networks: skipped, they never draw page content.
const SKIP: &[&str] = &[
    "googletagmanager.", "google-analytics.", "doubleclick.", "googlesyndication.", "facebook.net", "connect.facebook", "hotjar.",
    "segment.com", "segment.io", "clarity.ms", "scorecardresearch.", "quantserve.", "adsystem.", "adservice.", "criteo.", "taboola.",
    "outbrain.", "newrelic.", "nr-data.", "sentry.io", "browser.sentry-cdn", "intercom.", "hs-scripts.", "hs-analytics.", "mixpanel.",
    "amplitude.com", "optimizely.", "cookielaw.org", "onetrust.", "cookiebot.", "recaptcha", "hcaptcha.", "turnstile", "plausible.io",
    "matomo", "fullstory.", "heap.io", "heapanalytics.", "tiktok.com/i18n/pixel", "snap.licdn", "ads-twitter.", "bat.bing.",
    "posthog.", "datadoghq", "media.net/",
];

pub fn has_scripts(doc: &Doc) -> bool {
    doc.nodes.iter().any(|n| {
        n.tag == "script" && {
            let t = n.attr("type").unwrap_or("").to_ascii_lowercase();
            t.is_empty() || t.contains("javascript") || t == "module"
        }
    }) || doc.nodes.iter().any(|n| n.attrs.iter().any(|(k, _)| k == "onload" && n.tag == "body"))
}

// ---------- Doc -> JSON tree for dom.js ----------
fn jstr(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn node_json(doc: &Doc, i: usize, out: &mut String, depth: usize) {
    let n: &Node = &doc.nodes[i];
    if n.tag.is_empty() {
        jstr(out, &n.text);
        return;
    }
    if n.tag == "#comment" {
        out.push_str("{\"c\":");
        jstr(out, &n.text);
        out.push('}');
        return;
    }
    out.push('[');
    jstr(out, &n.tag);
    out.push_str(",[");
    for (k, (a, v)) in n.attrs.iter().enumerate() {
        if k > 0 {
            out.push(',');
        }
        out.push('[');
        jstr(out, a);
        out.push(',');
        jstr(out, v);
        out.push(']');
    }
    out.push_str("],[");
    if depth < 400 {
        let mut first = true;
        // raw text elements keep their text as one child
        if matches!(n.tag.as_str(), "script" | "style" | "textarea" | "title") && !n.text.is_empty() && n.children.is_empty() {
            jstr(out, &n.text);
            first = false;
        }
        for &c in &n.children {
            if !first {
                out.push(',');
            }
            first = false;
            node_json(doc, c, out, depth + 1);
        }
    }
    out.push_str("]]");
}

/// The parsed tree as the page model reads it. A whole page drops the blank text around <html>;
/// a piece of markup keeps every space, which frameworks count on when they walk it.
pub fn doc_json(doc: &Doc, piece: bool) -> String {
    let mut out = String::from("[");
    if let Some(root) = doc.nodes.first() {
        let mut first = true;
        for &c in &root.children {
            if !piece && doc.nodes[c].tag.is_empty() && doc.nodes[c].text.trim().is_empty() {
                continue;
            }
            if !first {
                out.push(',');
            }
            first = false;
            node_json(doc, c, &mut out, 0);
        }
    }
    out.push(']');
    out
}

fn wrap_document(doc: &Doc) -> bool {
    doc.nodes.iter().any(|n| n.tag == "html")
}

fn parts_json(u: &str) -> String {
    let (base, hash) = match u.find('#') {
        Some(i) => (&u[..i], &u[i..]),
        None => (u, ""),
    };
    let Some(p) = Url::parse(base) else {
        // about:blank, data:, mailto: and the like
        return match base.split_once(':') {
            Some((s, rest)) if s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) && !matches!(s, "http" | "https" | "ws" | "wss" | "ftp") => {
                let v = serde_json::json!({"opaque": true, "protocol": format!("{s}:"), "host": "", "hostname": "", "port": "", "pathname": rest, "search": "", "hash": hash, "origin": "null"});
                v.to_string()
            }
            _ => "{\"error\":1}".into(),
        };
    };
    let mut s = String::from("{");
    let (hostname, port) = match p.host.rsplit_once(':') {
        Some((h, pt)) if pt.chars().all(|c| c.is_ascii_digit()) => (h.to_string(), pt.to_string()),
        _ => (p.host.clone(), String::new()),
    };
    let search = p.query.as_ref().map(|q| format!("?{q}")).unwrap_or_default();
    let fields = [
        ("protocol", format!("{}:", p.scheme)),
        ("host", p.host.clone()),
        ("hostname", hostname),
        ("port", port),
        ("pathname", p.path.clone()),
        ("search", if search == "?" { String::new() } else { search }),
        ("hash", if hash == "#" { String::new() } else { hash.to_string() }),
        ("origin", format!("{}://{}", p.scheme, p.host)),
    ];
    for (k, (a, b)) in fields.iter().enumerate() {
        if k > 0 {
            s.push(',');
        }
        jstr(&mut s, a);
        s.push(':');
        jstr(&mut s, b);
    }
    s.push('}');
    s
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
    match serde_json::from_str::<serde_json::Value>(s) {
        Ok(serde_json::Value::Array(a)) => a.into_iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
        _ => vec![],
    }
}

/// Runs the queued promise jobs. One that throws does not stop the ones after it.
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

    /// Runs timers (and promise jobs, and scripts that scripts add) up to `virtual_ms` of page time.
    fn settle(&self, virtual_ms: u32) {
        self.jobs();
        let limit = self.ctx.with(|ctx| ctx.eval::<f64, _>("performance.now()").unwrap_or(0.0)) + virtual_ms as f64;
        for _ in 0..600 {
            if Instant::now() > self.deadline.get() {
                break;
            }
            let ran = self.ctx.with(|ctx| {
                let f: Function = ctx.globals().get("__tick").ok()?;
                f.call::<_, i32>((limit,)).ok()
            });
            self.jobs();
            if !self.run_added() && ran != Some(1) {
                break;
            }
        }
    }

    /// Runs one script's source. `name` is its address, which imports are resolved against.
    fn eval(&self, code: String, name: &str, module: bool) -> bool {
        if std::env::var("NAKEDEYE_DEBUG").is_ok() {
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
        if std::env::var("NAKEDEYE_DEBUG").is_ok() {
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

    /// Runs the script files that scripts have added since last time. True if there were any.
    fn run_added(&self) -> bool {
        let list: String = self.ctx.with(|ctx| ctx.globals().get::<_, Function>("__injected").ok().and_then(|f| f.call::<_, String>(()).ok()).unwrap_or_default());
        if list.is_empty() {
            return false;
        }
        let added: Vec<serde_json::Value> = serde_json::from_str(&list).unwrap_or_default();
        let src = |a: &serde_json::Value| a.get(1).and_then(|v| v.as_str()).map(|s| join(&self.web.page, s));
        self.web.want(&added.iter().filter_map(src).collect::<Vec<_>>());
        for a in &added {
            let id = a.get(0).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let module = a.get(3).and_then(|v| v.as_bool()).unwrap_or(false);
            self.host("__begin", id, None);
            let ok = match src(a) {
                Some(url) if tracker(&url) => false,
                Some(url) if module => self.import(&url),
                Some(url) => match self.web.take(&url) {
                    Some(code) => {
                        self.eval(code, &url, false);
                        true
                    }
                    None => false,
                },
                None => self.eval(a.get(2).and_then(|v| v.as_str()).unwrap_or("").to_string(), &format!("{}#added-{id}", self.web.page), module),
            };
            self.host("__loaded", id, Some(ok));
            self.jobs();
        }
        true
    }

    fn outcome(&self, ran: usize, failed: usize, skipped: usize) -> Outcome {
        self.ctx.with(|ctx| {
            let g = ctx.globals();
            let call = |name: &str| -> String { g.get::<_, Function>(name).ok().and_then(|f| f.call::<_, String>(()).ok()).unwrap_or_default() };
            let html = call("__html");
            let nav_s = call("__nav");
            let dialogs = json_list(&call("__dialogs"));
            let nav = if nav_s.is_empty() {
                None
            } else {
                match serde_json::from_str::<serde_json::Value>(&nav_s) {
                    Ok(serde_json::Value::String(u)) => Some(Nav::Get(u)),
                    Ok(serde_json::Value::Object(o)) => {
                        let url = o.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let method = o.get("method").and_then(|v| v.as_str()).unwrap_or("get").to_string();
                        let pairs = o
                            .get("body")
                            .and_then(|v| v.as_array())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|p| Some((p.get(0)?.as_str()?.to_string(), p.get(1)?.as_str().unwrap_or("").to_string())))
                                    .collect()
                            })
                            .unwrap_or_default();
                        Some(Nav::Submit { url, method, pairs })
                    }
                    _ => None,
                }
            };
            Outcome { html, nav, dialogs, ran, failed, skipped }
        })
    }

    /// Loads a page: builds the page model, runs its scripts in order, fires load events and
    /// lets timers play out for a few seconds of page time.
    pub fn start(doc: &Doc, url: &str, ua: &str, fetch: Fetch, prefetch: Prefetch, cookie: Rc<dyn Fn(Option<String>) -> String>) -> Option<(Session, Outcome)> {
        let begun = Instant::now();
        let rt = Runtime::new().ok()?;
        let deadline = Rc::new(Cell::new(Instant::now() + Duration::from_secs(4)));
        rt.set_memory_limit(256 << 20);
        let web = Rc::new(Web {
            page: url.to_string(),
            maps: import_maps(doc, url),
            got: Default::default(),
            taken: Default::default(),
            prefetch,
            deadline: deadline.clone(),
            started: Cell::new(Instant::now()),
            files: Cell::new(0),
            bytes: Cell::new(0),
            t_files: Default::default(),
            t_asks: Default::default(),
            asks: Default::default(),
        });
        rt.set_loader(Names(web.clone()), Files(web.clone()));
        rt.set_max_stack_size(1 << 20);
        let d2 = deadline.clone();
        let raw: Rc<Cell<*mut rquickjs::qjs::JSContext>> = Rc::new(Cell::new(std::ptr::null_mut()));
        let raw2 = raw.clone();
        let busy = Cell::new(false);
        rt.set_interrupt_handler(Some(Box::new(move || {
            if !raw2.get().is_null() && !busy.get() && std::env::var("NAKEDEYE_PROFILE").is_ok() {
                busy.set(true);
                let ctx = unsafe { Ctx::from_raw(std::ptr::NonNull::new(raw2.get()).unwrap()) };
                if let Ok(f) = ctx.globals().get::<_, Function>("__stackfn") {
                    if let Ok(s) = f.call::<_, String>(()) {
                        eprintln!("STACK {}", s.replace('\n', " | "));
                    }
                }
                busy.set(false);
            }
            Instant::now() > d2.get()
        })));
        if std::env::var("NAKEDEYE_DEBUG").is_ok() {
            rt.set_host_promise_rejection_tracker(Some(Box::new(|_ctx, _p, reason, handled| {
                if !handled {
                    let m = reason.as_object().and_then(|o| o.get::<_, String>("message").ok()).unwrap_or_default();
                    let st = reason.as_object().and_then(|o| o.get::<_, String>("stack").ok()).unwrap_or_default();
                    eprintln!("js: unhandled rejection: {m} {}", st.chars().take(400).collect::<String>());
                }
            })));
        }
        use rquickjs::context::intrinsic::{Date, Eval, Json, MapSet, Promise, Proxy, RegExp, RegExpCompiler, TypedArrays, WeakRef};
        let ctx = Context::custom::<(Date, Eval, RegExpCompiler, RegExp, Json, Proxy, MapSet, TypedArrays, Promise, WeakRef)>(&rt).ok()?;
        ctx.with(|c| { raw.set(c.as_raw().as_ptr()); let _ = c.eval::<(), _>("globalThis.__stackfn = function () { var l = Error.stackTraceLimit; Error.stackTraceLimit = 60; var s = new Error().stack; Error.stackTraceLimit = l; return s; }"); });
        let s = Session { _rt: rt, ctx, deadline, web: web.clone() };
        let ok = s.ctx.with(|ctx| -> rquickjs::Result<()> {
            let g = ctx.globals();
            g.set("__url", url)?;
            g.set("__ua", ua)?;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0);
            g.set("__now0", now)?;
            g.set("__parse", Function::new(ctx.clone(), |h: String, frag: Option<i32>| doc_json(&nakedeye::page::parse(&h), frag == Some(1)))?)?;
            g.set("__join", Function::new(ctx.clone(), |b: String, r: String| join(&b, &r))?)?;
            g.set("__urlparts", Function::new(ctx.clone(), |u: String| parts_json(&u))?)?;
            let f2 = fetch.clone();
            let w2 = web.clone();
            g.set("__fetch", Function::new(ctx.clone(), move |m: String, u: String, body: String, h: String| {
                let m = m.to_ascii_lowercase();
                let body = if m == "get" || m == "head" { None } else { Some(body) };
                let mut o = String::from("{");
                let t = Instant::now();
                let r = if w2.spent() { Err("this page has downloaded enough".into()) } else { f2(&m, &u, body, &h) };
                w2.deadline.set(w2.deadline.get() + t.elapsed());
                w2.t_asks.set(w2.t_asks.get() + t.elapsed());
                w2.asks.set(w2.asks.get() + 1);
                w2.files.set(w2.files.get() + 1);
                match r {
                    Ok((fu, st, ct, b)) => {
                        if std::env::var("NAKEDEYE_DEBUG").is_ok() {
                            eprintln!("js: request {m} {u} -> {st}, {} bytes", b.len());
                        }
                        o.push_str("\"status\":");
                        o.push_str(&st.to_string());
                        o.push_str(",\"url\":");
                        jstr(&mut o, &fu);
                        o.push_str(",\"ctype\":");
                        jstr(&mut o, &ct);
                        o.push_str(",\"body\":");
                        jstr(&mut o, &String::from_utf8_lossy(&b[..b.len().min(4 << 20)]));
                    }
                    Err(e) => {
                        if std::env::var("NAKEDEYE_DEBUG").is_ok() {
                            eprintln!("js: fetch failed: {e}");
                        }
                        o.push_str("\"error\":");
                        jstr(&mut o, &e);
                    }
                }
                o.push('}');
                o
            })?)?;
            let ck = cookie.clone();
            g.set("__cookie", Function::new(ctx.clone(), move |v: Option<String>| ck(v))?)?;
            ctx.eval_with_options::<(), _>(dom_js(), opts(true))?;
            let load: Function = g.get("__load")?;
            load.call::<_, ()>((doc_json(doc, false),))?;
            Ok(())
        });
        if let Err(e) = ok {
            if std::env::var("NAKEDEYE_DEBUG").is_ok() {
                let m = s.ctx.with(|ctx| exc(&ctx));
                eprintln!("js: page model failed to start: {e} {m}");
            }
            return None;
        }
        let _ = wrap_document(doc);
        // run scripts in document order
        let list: String = s.ctx.with(|ctx| ctx.globals().get::<_, Function>("__scripts").ok()?.call::<_, String>(()).ok())?;
        let scripts: Vec<serde_json::Value> = serde_json::from_str(&list).unwrap_or_default();
        let (mut ran, mut failed, mut skipped) = (0usize, 0usize, 0usize);
        let src = |sc: &serde_json::Value| sc.get(1).and_then(|v| v.as_str()).map(|src| join(url, src));
        // download every script file (and module the page says it will need) at once, as a browser does
        let mut wanted: Vec<String> = scripts.iter().filter_map(src).collect();
        let preload = doc.nodes.iter().filter(|n| n.tag == "link" && n.attr("rel").is_some_and(|r| r.eq_ignore_ascii_case("modulepreload")));
        wanted.extend(preload.filter_map(|n| n.attr("href")).map(|h| join(url, h)));
        web.want(&wanted);
        for (i, sc) in scripts.iter().take(400).enumerate() {
            let id = sc.get(0).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let module = sc.get(3).and_then(|v| v.as_bool()).unwrap_or(false);
            s.host("__begin", id, None);
            let ok = match src(sc) {
                Some(full) if tracker(&full) => {
                    skipped += 1;
                    continue;
                }
                Some(full) if module => s.import(&full),
                Some(full) => match web.take(&full) {
                    Some(code) => s.eval(code, &full, false),
                    None => false,
                },
                None => {
                    let code = sc.get(2).and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let name = if module { format!("{url}#module-{i}") } else { url.to_string() };
                    if module {
                        web.ahead(&name, &code);
                    }
                    s.eval(code, &name, module)
                }
            };
            if ok {
                ran += 1;
            } else {
                failed += 1;
            }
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
        if std::env::var("NAKEDEYE_DEBUG").is_ok() {
            let e: String = s.ctx.with(|ctx| ctx.globals().get::<_, Function>("__errors").ok().and_then(|f| f.call::<_, String>(()).ok()).unwrap_or_default());
            eprintln!("js errors: {}", e.chars().take(14000).collect::<String>());
        }
        let out = s.outcome(ran, failed, skipped);
        if std::env::var("NAKEDEYE_DEBUG").is_ok() {
            let w = &s.web;
            eprintln!(
                "time: scripts {} ms, of it {} ms on files and {} ms on {} requests; {} ran, {} failed, {} skipped",
                begun.elapsed().as_millis(), w.t_files.get().as_millis(), w.t_asks.get().as_millis(), w.asks.get(), ran, failed, skipped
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
        let doc = nakedeye::page::parse(html);
        let fetch: Fetch = Rc::new(|_m: &str, u: &str, _b: Option<String>, _h: &str| {
            if u.ends_with("/data.json") {
                Ok((u.to_string(), 200, "application/json".into(), br#"{"items":["kettle","toaster"]}"#.to_vec()))
            } else {
                Err("offline".into())
            }
        });
        let pre: Prefetch = Rc::new(|v: Vec<String>| v.iter().map(|u| files(u)).collect());
        let jar = Rc::new(RefCell::new(String::new()));
        let cookie: Rc<dyn Fn(Option<String>) -> String> = Rc::new(move |v: Option<String>| match v {
            Some(v) => {
                *jar.borrow_mut() = v;
                String::new()
            }
            None => jar.borrow().clone(),
        });
        Session::start(&doc, "http://shop.test/p", "test", fetch, pre, cookie).expect("js starts")
    }

    #[test]
    fn builds_content() {
        let (_, o) = run(r#"<div id=a>Loading</div><script>document.getElementById('a').innerHTML='<h1>Built</h1>'+[1,2].map(x=>`<p>n${x}</p>`).join('')</script>"#);
        assert!(o.html.contains("<h1") && o.html.contains("n2") && !o.html.contains("Loading"), "{}", o.html);
    }

    #[test]
    fn timers_fetch_and_promises() {
        let (_, o) = run(r#"<ul id=l></ul><script>setTimeout(()=>{fetch('/data.json').then(r=>r.json()).then(d=>{d.items.forEach(i=>{const li=document.createElement('li');li.textContent=i;document.getElementById('l').appendChild(li)})})},500)</script>"#);
        assert!(o.html.contains("toaster"), "{}", o.html);
    }

    #[test]
    fn click_handlers_and_inline_onclick() {
        let (s, o) = run(r#"<p id=c>0</p><button id=b>Add</button><span onclick="document.getElementById('c').textContent='inline'">x</span><script>document.querySelector('#b').addEventListener('click',()=>{document.getElementById('c').textContent='clicked'})</script>"#);
        let id = |o: &Outcome, tag: &str| -> u32 {
            let i = o.html.find(&format!("<{tag}")).unwrap();
            let r = &o.html[i..];
            let k = r.find("data-ne-id=\"").unwrap() + 12;
            r[k..k + r[k..].find('"').unwrap()].parse().unwrap()
        };
        let o2 = s.click(id(&o, "button")).unwrap();
        assert!(o2.html.contains(">clicked<"), "{}", o2.html);
        let o3 = s.click(id(&o2, "span")).unwrap();
        assert!(o3.html.contains(">inline<"), "{}", o3.html);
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
            assert!(o.html.contains(want), "{want}: {}", o.html);
        }
    }

    #[test]
    fn scripts_added_by_scripts_run() {
        let (_, o) = run(r#"<p>x</p><script>var s=document.createElement('script');s.src='/chunk.js';s.onload=()=>document.body.append('loaded ');document.head.appendChild(s);var m=document.createElement('script');m.src='/nope.js';m.onerror=()=>document.body.append('failed ');document.head.appendChild(m);document.body.appendChild(Object.assign(document.createElement('div'),{innerHTML:"<script>document.body.append('NEVER')<\/script>"}))</script>"#);
        for want in ["chunk-ran", "loaded", "failed"] {
            assert!(o.html.contains(want), "{want}: {}", o.html);
        }
        assert!(!o.html.contains("body.append('NEVER')") || !o.html.contains(">NEVER"), "{}", o.html);
    }

    #[test]
    fn bare_event_calls_and_scratch_documents() {
        let (_, o) = run(r#"<p id=p>keep me</p><script>addEventListener('load', () => document.body.append('loaded ')); var d = document.implementation.createHTMLDocument(''); d.body.innerHTML = '<form></form><form></form>'; document.body.append('forms=' + d.body.childNodes.length)</script>"#);
        assert!(o.html.contains("keep me") && o.html.contains("loaded") && o.html.contains("forms=2"), "{}", o.html);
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
            assert!(o.html.contains(want), "{want}: {}", o.html);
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
        for want in ["template=UL,0,&lt;ul&gt;&lt;li&gt;x&lt;/li&gt;&lt;/ul&gt;,1", "found=ngetn walked=#comment,#comment,B comments=5"] {
            assert!(o.html.contains(want), "{want}: {}", o.html);
        }
        assert!(o.html.contains("three"), "{}", o.html);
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
        for want in ["query=a=1&amp;b=2:2", "inner-connected", "shadow=true", "sheets=2", "kids=4", "idb=true", "data=é"] {
            assert!(o.html.contains(want), "{want}: {}", o.html);
        }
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
            assert!(o.html.contains(want), "{want}: {}", o.html);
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
            assert!(o.html.contains(want), "{want}: {}", o.html);
        }
    }

    #[test]
    fn scripts_from_blobs_and_data() {
        let (_, o) = run(r#"<script src="data:text/javascript;base64,ZG9jdW1lbnQuYm9keS5hcHBlbmQoJ2Zyb20tZGF0YSAnKQ=="></script><script>
        var s = document.createElement('script'); s.src = URL.createObjectURL(new Blob(["document.body.append('from-' + 'blob ')"]));
        s.onload = () => document.body.append('load' + 'ed '); document.head.appendChild(s);
        </script>"#);
        for want in ["from-data ", "from-blob ", "loaded "] {
            assert!(o.html.contains(want), "{want}: {}", o.html);
        }
    }

    #[test]
    fn frames_and_popups_do_not_move_the_page() {
        let (_, o) = run(r#"<iframe name=f></iframe><form action=/x target=f></form><p>stay</p><script>
        var i = document.querySelector('iframe'); i.contentWindow.location.replace('/a'); i.contentWindow.location.href = '/b'; i.contentDocument.location = '/c';
        window.open('/popup'); document.querySelector('form').submit();
        </script>"#);
        assert!(o.nav.is_none() && o.html.contains("stay"), "{}", o.html);
        // opening in this same window is no pop-up
        let (_, o) = run("<p>x</p><script>window.open('/go', '_self')</script>");
        assert!(o.nav.is_some(), "{}", o.html);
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
        assert!(o.html.contains("after"), "later scripts still run");
    }
}
