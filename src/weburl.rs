// Just enough URL handling for a browser: parse, resolve relative links, encode forms.
#[derive(Clone, Debug, PartialEq)]
pub struct Url {
    pub scheme: String,
    pub host: String, // lowercase, may include :port
    pub path: String, // starts with '/'
    pub query: Option<String>,
}

fn enc_into(out: &mut String, s: &str, keep: &str) {
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || keep.as_bytes().contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
}

// percent-encode characters that are not allowed raw in a URL (keeps existing %xx)
fn clean(s: &str) -> String {
    let mut o = String::new();
    enc_into(&mut o, s, "-._~:/?#[]@!$&'()*+,;=%");
    o
}

/// The part behind the #, which may hold almost anything.
pub fn clean_hash(s: &str) -> String {
    let mut o = String::new();
    enc_into(&mut o, s, "-._~:/?#[]@!$&'()*+,;=%{}|\\^");
    o
}

pub fn form_encode(pairs: &[(String, String)]) -> String {
    let mut o = String::new();
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            o.push('&');
        }
        for (j, s) in [k, v].iter().enumerate() {
            if j == 1 {
                o.push('=');
            }
            let mut t = String::new();
            enc_into(&mut t, s, "-._*~ ");
            o.push_str(&t.replace(' ', "+"));
        }
    }
    o
}

fn remove_dots(path: &str) -> String {
    let mut out: Vec<&str> = vec![];
    let segs: Vec<&str> = path.split('/').collect();
    let n = segs.len();
    for (i, s) in segs.iter().enumerate() {
        match *s {
            "." => {
                if i == n - 1 {
                    out.push("");
                }
            }
            ".." => {
                if out.len() > 1 {
                    out.pop();
                }
                if i == n - 1 {
                    out.push("");
                }
            }
            _ => out.push(s),
        }
    }
    let j = out.join("/");
    if j.starts_with('/') { j } else { format!("/{j}") }
}

impl Url {
    pub fn parse(s: &str) -> Option<Url> {
        let s = s.trim();
        let (scheme, rest) = s.split_once("://")?;
        let scheme = scheme.to_ascii_lowercase();
        if !scheme.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') || scheme.is_empty() {
            return None;
        }
        let rest = rest.split('#').next().unwrap_or("");
        let hend = rest.find(|c| c == '/' || c == '?').unwrap_or(rest.len());
        let mut host = rest[..hend].to_ascii_lowercase();
        if let Some(at) = host.rfind('@') {
            host = host[at + 1..].to_string(); // drop user:pass@
        }
        // (a port that goes without saying is left out)
        let usual = match &scheme[..] {
            "https" | "wss" => ":443",
            "http" | "ws" => ":80",
            _ => "/",
        };
        if let Some(h) = host.strip_suffix(usual) {
            host.truncate(h.len());
        }
        // (only web addresses need a host: apps build paths on bases like a://)
        if (host.is_empty() && matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp")) || !host.is_ascii() || host.contains(' ') {
            return None;
        }
        let tail = &rest[hend..];
        let (path, query) = match tail.split_once('?') {
            Some((p, q)) => (p, Some(clean(q))),
            None => (tail, None),
        };
        let path = if path.is_empty() { "/".to_string() } else { remove_dots(&clean(path)) };
        Some(Url { scheme, host, path, query })
    }

    pub fn origin(&self) -> String {
        format!("{}://{}", self.scheme, self.host)
    }

    pub fn host_only(&self) -> &str {
        if self.host.starts_with('[') {
            return self.host.split(']').next().map(|h| &h[1..]).unwrap_or(&self.host);
        }
        self.host.split(':').next().unwrap_or(&self.host)
    }

    pub fn join(&self, r: &str) -> Option<Url> {
        let r = r.trim();
        let r: String = r.chars().filter(|c| *c != '\n' && *c != '\r' && *c != '\t').collect();
        if let Some(ix) = r.find(':') {
            let sch = &r[..ix];
            if !sch.is_empty() && sch.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') && !sch.contains('/') {
                if r[ix + 1..].starts_with("//") {
                    return Url::parse(&r);
                }
                return None; // mailto:, javascript:, tel: ...
            }
        }
        let r = r.split('#').next().unwrap_or("");
        if r.is_empty() {
            return Some(self.clone());
        }
        if let Some(rest) = r.strip_prefix("//") {
            return Url::parse(&format!("{}://{}", self.scheme, rest));
        }
        if let Some(q) = r.strip_prefix('?') {
            let mut u = self.clone();
            u.query = Some(clean(q));
            return Some(u);
        }
        let (p, q) = match r.split_once('?') {
            Some((p, q)) => (p, Some(clean(q))),
            None => (r, None),
        };
        let path = if p.starts_with('/') {
            p.to_string()
        } else {
            let dir = &self.path[..self.path.rfind('/').map(|i| i + 1).unwrap_or(0)];
            format!("{dir}{p}")
        };
        Some(Url { scheme: self.scheme.clone(), host: self.host.clone(), path: remove_dots(&clean(&path)), query: q })
    }

    pub fn with_query(&self, q: &str) -> Url {
        let mut u = self.clone();
        u.query = if q.is_empty() { None } else { Some(q.to_string()) };
        u
    }
}

impl std::fmt::Display for Url {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}://{}{}", self.scheme, self.host, self.path)?;
        if let Some(q) = &self.query {
            write!(f, "?{q}")?;
        }
        Ok(())
    }
}

// ---------- cookies ----------
#[derive(Clone, Debug)]
struct Cookie {
    name: String,
    value: String,
    domain: String,
    host_only: bool,
    path: String,
    secure: bool,
    http_only: bool,
}

#[derive(Default)]
pub struct Jar {
    list: Vec<Cookie>,
}

impl Jar {
    pub fn store(&mut self, url: &Url, header: &str) {
        let mut parts = header.split(';');
        let Some((name, value)) = parts.next().and_then(|nv| nv.split_once('=')) else { return };
        let mut c = Cookie {
            name: name.trim().to_string(),
            value: value.trim().to_string(),
            domain: url.host_only().to_string(),
            host_only: true,
            path: url.path[..url.path.rfind('/').unwrap_or(0).max(1)].to_string(),
            secure: false,
            http_only: false,
        };
        let mut expired = false;
        for a in parts {
            let (k, v) = a.split_once('=').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim())).unwrap_or((a.trim().to_ascii_lowercase(), ""));
            match k.as_str() {
                "domain" => {
                    let d = v.trim_start_matches('.').to_ascii_lowercase();
                    let h = url.host_only();
                    if h == d || h.ends_with(&format!(".{d}")) {
                        if d.contains('.') {
                            c.domain = d;
                            c.host_only = false;
                        }
                    } else {
                        return; // a site may not set cookies for another site
                    }
                }
                "path" => {
                    if v.starts_with('/') {
                        c.path = v.to_string();
                    }
                }
                "secure" => c.secure = true,
                "httponly" => c.http_only = true,
                "max-age" => expired = v.parse::<i64>().map_or(false, |x| x <= 0),
                "expires" => expired = v.contains("1970") || v.contains("Thu, 01 Jan 1970"),
                _ => {}
            }
        }
        self.list.retain(|o| !(o.name == c.name && o.domain == c.domain && o.path == c.path));
        if !expired {
            self.list.push(c);
        }
    }

    pub fn header(&self, url: &Url) -> Option<String> {
        self.cookies(url, false)
    }

    /// document.cookie: what a page's script may see. HttpOnly cookies stay hidden from it.
    pub fn script_header(&self, url: &Url) -> Option<String> {
        self.cookies(url, true)
    }

    /// A cookie set by a script, which may not replace an HttpOnly one.
    pub fn script_store(&mut self, url: &Url, header: &str) {
        let name = header.split('=').next().unwrap_or("").trim();
        let h = url.host_only();
        if !self.list.iter().any(|c| c.http_only && c.name == name && (h == c.domain || h.ends_with(&format!(".{}", c.domain)))) {
            self.store(url, header);
        }
    }

    fn cookies(&self, url: &Url, script: bool) -> Option<String> {
        let h = url.host_only();
        let v: Vec<String> = self
            .list
            .iter()
            .filter(|c| !(script && c.http_only))
            .filter(|c| if c.host_only { h == c.domain } else { h == c.domain || h.ends_with(&format!(".{}", c.domain)) })
            .filter(|c| url.path.starts_with(&c.path))
            .filter(|c| !c.secure || url.scheme == "https")
            .map(|c| format!("{}={}", c.name, c.value))
            .collect();
        if v.is_empty() { None } else { Some(v.join("; ")) }
    }
}
