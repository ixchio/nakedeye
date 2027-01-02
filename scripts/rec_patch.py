"""Temporary: lets a build of nakedeye write down everything it fetches (NE_RECORD=file), and read it back later (NE_REPLAY=file)."""
p = 'src/net.rs'
s = open(p).read()
sig = '(&self, method: &str, u: &Url, head: &[(&str, &str)], body: Option<&[u8]>, limit: Duration, cap: usize, public: bool) -> io::Result<Reply> {\n'
assert s.count('    pub fn send' + sig) == 1
s = s.replace('    pub fn send' + sig, '    pub fn send' + sig + '''        let key = format!("{} {u}", method.to_ascii_uppercase());
        if let Some(r) = rec::replay(&key) {
            return r;
        }
        let t = Instant::now();
        let r = self.send0(method, u, head, body, limit, cap, public);
        rec::record(&key, &r, t.elapsed().as_millis() as u64);
        r
    }

    fn send0''' + sig)
s += '''
mod rec {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::OnceLock;

    pub fn record(key: &str, r: &io::Result<Reply>, ms: u64) {
        static FILE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
        let Some(f) = FILE.get_or_init(|| std::env::var("NE_RECORD").ok().and_then(|p| std::fs::File::create(p).ok()).map(Mutex::new)) else { return };
        let (status, head, body) = match r {
            Ok(r) => (r.status, r.head.iter().map(|(k, v)| [k, "\\t", v].concat()).collect::<Vec<_>>().join("\\n"), &r.body[..]),
            Err(e) => (0, e.to_string(), &[][..]),
        };
        let h = format!("{key}\\n{ms}\\n{status}\\n{head}");
        let mut out = (h.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(h.as_bytes());
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(body);
        let _ = f.lock().unwrap().write_all(&out);
    }

    type One = (u64, u16, String, Vec<u8>);

    fn read(p: &str) -> HashMap<String, VecDeque<One>> {
        let b = std::fs::read(p).expect("recording");
        let (mut at, mut out) = (0, HashMap::<String, VecDeque<One>>::new());
        let part = |at: &mut usize| {
            let n = u32::from_be_bytes(b.get(*at..*at + 4)?.try_into().ok()?) as usize;
            *at += 4 + n;
            b.get(*at - n..*at)
        };
        while let (Some(h), Some(body)) = (part(&mut at), part(&mut at)) {
            let h = String::from_utf8_lossy(h).into_owned();
            let mut l = h.splitn(4, '\\n');
            let (key, ms, status, head) = (l.next().unwrap(), l.next().unwrap(), l.next().unwrap(), l.next().unwrap_or(""));
            out.entry(key.into()).or_default().push_back((ms.parse().unwrap(), status.parse().unwrap(), head.into(), body.to_vec()));
        }
        out
    }

    pub fn replay(key: &str) -> Option<io::Result<Reply>> {
        static ALL: OnceLock<Option<(Mutex<HashMap<String, VecDeque<One>>>, f64)>> = OnceLock::new();
        let &(ref all, lag) = ALL.get_or_init(|| {
            let p = std::env::var("NE_REPLAY").ok()?;
            Some((Mutex::new(read(&p)), std::env::var("NE_LAG").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0)))
        }).as_ref()?;
        let got = {
            let mut all = all.lock().unwrap();
            let cut = |k: &str| k.split(['?', '#']).next().unwrap().to_string();
            let near = if all.contains_key(key) { Some(key.to_string()) } else { all.keys().filter(|k| cut(k) == cut(key)).min_by_key(|k| (k.len().abs_diff(key.len()), k.to_string())).cloned() };
            near.and_then(|k| all.get_mut(&k).and_then(|q| if q.len() > 1 { q.pop_front() } else { q.front().cloned() }))
        };
        let Some((ms, status, head, body)) = got else {
            if std::env::var("NE_MISS").is_ok() {
                eprintln!("MISS {key}");
            }
            return Some(Err(io::Error::other("not recorded")));
        };
        if lag > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(ms as f64 * lag / 1000.0));
        }
        Some(if status == 0 { Err(io::Error::other(head)) } else {
            Ok(Reply { status, head: head.split('\\n').filter_map(|l| l.split_once('\\t')).map(|(k, v)| (k.into(), v.into())).collect(), body, local: false })
        })
    }
}
'''
open(p, 'w').write(s)

# the recorded day: pages say different things when they are older ("2 hours ago")
p = 'src/js.rs'
s = open(p).read()
a = 'g.set("__now0", now)?;'
assert s.count(a) == 1
s = s.replace(a, 'g.set("__now0", std::env::var("NE_CLOCK").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(now as f64))?;')
open(p, 'w').write(s)

# whole messages, and more of them
p = 'src/dom.js'
s = open(p).read()
assert s.count('.join(" ").slice(0, 200)') == 1 and s.count('if (notes.length < 5)') == 1
s = s.replace('.join(" ").slice(0, 200)', '.join(" ").slice(0, 3000)').replace('if (notes.length < 5)', 'if (notes.length < 40)')
open(p, 'w').write(s)
p = 'src/js.rs'
s = open(p).read()
assert s.count('e.chars().take(3000)') == 1
s = s.replace('e.chars().take(3000)', 'e.chars().take(300000)')
i = s.index('"__err"'); print(s[i-700:i+500]) if False else None
open(p, 'w').write(s)

# NE_LIMIT=ms: more time for scripts than they get
p = 'src/js.rs'
s = open(p).read()
a = 'fn budget(&self, ms: u64) {\n'
assert s.count(a) == 1
s = s.replace(a, a + '        let ms = std::env::var("NE_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(ms);\n')
# NE_DUMP=file: the page as its scripts left it
a = 'eprintln!("time: settled {} ms'
assert s.count(a) == 1
s = s.replace(a, 'if let Ok(f) = std::env::var("NE_DUMP") { let h = self.ctx.with(|ctx| ctx.eval::<Txt, _>("document.documentElement.outerHTML").map(|t| t.0).unwrap_or_default()); let _ = std::fs::write(f, h); }\n            ' + a)
open(p, 'w').write(s)
