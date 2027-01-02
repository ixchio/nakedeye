// A small HTTP client: HTTP/1.1 and HTTP/2 (h2.rs) over rustls (Windows: schannel), kept-alive
// connections, gzip, HTTP and SOCKS5 proxies, and one deadline for a whole exchange. It never falls
// back: with a proxy set (Tor is one), a request goes through it or fails.
use crate::h2::{self, Multi};
use nakedeye::weburl::Url;
use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

pub struct Reply {
    pub status: u16,
    pub head: Vec<(String, String)>, // names in lower case
    pub body: Vec<u8>,
    /// it came from this machine or this network
    pub local: bool,
}

impl Reply {
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.head.iter().filter(move |(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    pub fn get<'a>(&'a self, name: &'a str) -> &'a str {
        self.all(name).next().unwrap_or("")
    }
}

/// A proxy. With a user name, a SOCKS proxy must accept it (Tor keeps users on separate circuits).
#[derive(Clone)]
pub struct Via {
    /// Tor: nothing may go around it, and names are never looked up here
    pub tor: bool,
    pub socks: bool,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub pass: String,
}

impl Via {
    /// The proxy this machine is set up with, from the usual environment variables.
    pub fn from_env() -> Option<Via> {
        let v = ["ALL_PROXY", "all_proxy", "HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))?;
        let (scheme, rest) = v.trim().split_once("://").unwrap_or(("http", v.trim()));
        let rest = rest.split('/').next().unwrap_or("");
        let (who, at) = rest.rsplit_once('@').unwrap_or(("", rest));
        let (user, pass) = who.split_once(':').unwrap_or((who, ""));
        let socks = scheme.starts_with("socks");
        let (host, port) = match at.rsplit_once(':') {
            Some((h, p)) if p.parse::<u16>().is_ok() => (h, p.parse().ok()?),
            _ => (at, if socks { 1080 } else { 80 }),
        };
        let plain = |s: &str| crate::browser::pct_decode(s);
        Some(Via { tor: false, socks, host: host.trim_matches(['[', ']']).to_string(), port, user: plain(user), pass: plain(pass) })
    }
}

/// NO_PROXY: hosts to reach without the proxy.
fn direct(host: &str) -> bool {
    let list = std::env::var("NO_PROXY").or_else(|_| std::env::var("no_proxy")).unwrap_or_default();
    list.split(',').map(|e| e.trim().trim_start_matches("*.").trim_start_matches('.')).any(|e| e == "*" || (!e.is_empty() && (host == e || host.strip_suffix(e).is_some_and(|h| h.ends_with('.')))))
}

/// A socket that gives up at a set time. Where a thread listens on it all the time (HTTP/2), reading
/// from it means taking what that has heard so far.
pub struct Timed(pub TcpStream, pub Instant, pub Option<Vec<u8>>);

impl Timed {
    fn left(&self) -> io::Result<Option<Duration>> {
        let left = self.1.saturating_duration_since(Instant::now());
        if left.is_zero() { Err(late()) } else { Ok(Some(left)) }
    }
}

pub fn late() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "timed out")
}

pub fn bad(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

impl Read for Timed {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if let Some(heard) = &mut self.2 {
            let n = heard.len().min(b.len());
            b[..n].copy_from_slice(&heard[..n]);
            heard.drain(..n);
            return if n == 0 { Err(io::ErrorKind::WouldBlock.into()) } else { Ok(n) };
        }
        self.0.set_read_timeout(self.left()?)?;
        self.0.read(b).map_err(|e| if e.kind() == io::ErrorKind::WouldBlock { late() } else { e })
    }
}

impl Write for Timed {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.set_write_timeout(self.left()?)?;
        self.0.write(b).map_err(|e| if e.kind() == io::ErrorKind::WouldBlock { late() } else { e })
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(not(windows))]
pub mod tls {
    use super::*;
    use rustls::SignatureScheme;
    use rustls::crypto::WebPkiSupportedAlgorithms;
    use rustls::crypto::ring::{cipher_suite as suites, kx_group as groups};
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, TrustAnchor, pem::PemObject};
    use webpki::ring as w;
    pub type Stream = rustls::StreamOwned<rustls::ClientConnection, Timed>;
    /// the second one also offers HTTP/2
    pub type Setup = [Arc<rustls::ClientConfig>; 2];

    #[derive(Debug)]
    struct NoKeys;
    impl rustls::crypto::KeyProvider for NoKeys {
        fn load_private_key(&self, _: PrivateKeyDer<'static>) -> Result<Arc<dyn rustls::sign::SigningKey>, rustls::Error> {
            Err(rustls::Error::General("no client keys".into()))
        }
    }

    #[derive(Debug)]
    struct Chance;
    impl rustls::crypto::SecureRandom for Chance {
        fn fill(&self, b: &mut [u8]) -> Result<(), rustls::crypto::GetRandomFailed> {
            ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), b).map_err(|_| rustls::crypto::GetRandomFailed)
        }
    }

    // What rustls offers with ring, but for three things that stay out to keep the file small: signing
    // with a key of our own (that is for servers), ChaCha20 (every site that has it has AES too, and TLS 1.3
    // demands it), and Ed25519 certificates (no authority that browsers trust gives them out).
    static SIGNED: WebPkiSupportedAlgorithms = WebPkiSupportedAlgorithms {
        all: &[
            w::ECDSA_P256_SHA256, w::ECDSA_P256_SHA384, w::ECDSA_P384_SHA256, w::ECDSA_P384_SHA384,
            w::RSA_PSS_2048_8192_SHA256_LEGACY_KEY, w::RSA_PSS_2048_8192_SHA384_LEGACY_KEY, w::RSA_PSS_2048_8192_SHA512_LEGACY_KEY,
            w::RSA_PKCS1_2048_8192_SHA256, w::RSA_PKCS1_2048_8192_SHA384, w::RSA_PKCS1_2048_8192_SHA512,
            w::RSA_PKCS1_2048_8192_SHA256_ABSENT_PARAMS, w::RSA_PKCS1_2048_8192_SHA384_ABSENT_PARAMS, w::RSA_PKCS1_2048_8192_SHA512_ABSENT_PARAMS,
        ],
        mapping: &[
            (SignatureScheme::ECDSA_NISTP384_SHA384, &[w::ECDSA_P384_SHA384, w::ECDSA_P256_SHA384]),
            (SignatureScheme::ECDSA_NISTP256_SHA256, &[w::ECDSA_P256_SHA256, w::ECDSA_P384_SHA256]),
            (SignatureScheme::RSA_PSS_SHA512, &[w::RSA_PSS_2048_8192_SHA512_LEGACY_KEY]),
            (SignatureScheme::RSA_PSS_SHA384, &[w::RSA_PSS_2048_8192_SHA384_LEGACY_KEY]),
            (SignatureScheme::RSA_PSS_SHA256, &[w::RSA_PSS_2048_8192_SHA256_LEGACY_KEY]),
            (SignatureScheme::RSA_PKCS1_SHA512, &[w::RSA_PKCS1_2048_8192_SHA512]),
            (SignatureScheme::RSA_PKCS1_SHA384, &[w::RSA_PKCS1_2048_8192_SHA384]),
            (SignatureScheme::RSA_PKCS1_SHA256, &[w::RSA_PKCS1_2048_8192_SHA256]),
        ],
    };

    /// Mozilla's list of certificate authorities, as build.rs packed it.
    fn built_in() -> Vec<TrustAnchor<'static>> {
        let mut all = nakedeye::goods::roots();
        let n = all.len() / 3;
        (0..n).map(|k| {
            let [name, key, limits] = [0, 1, 2].map(|part| std::mem::take(&mut all[k + n * part]));
            TrustAnchor { subject: name.into(), subject_public_key_info: key.into(), name_constraints: (!limits.is_empty()).then(|| limits.into()) }
        }).collect()
    }

    #[test]
    fn roots_are_mozillas() {
        assert_eq!(built_in(), webpki_roots::TLS_SERVER_ROOTS);
    }

    /// Mozilla's list of roots is built in; a custom CA file (corporate proxies) replaces it.
    pub fn setup() -> Setup {
        let mut roots = rustls::RootCertStore::empty();
        if let Some(pem) = super::own_roots() {
            for c in CertificateDer::pem_slice_iter(&pem).flatten() {
                let _ = roots.add(c);
            }
        }
        if roots.is_empty() {
            roots.extend(built_in());
        }
        let ring = Arc::new(rustls::crypto::CryptoProvider {
            cipher_suites: vec![
                suites::TLS13_AES_256_GCM_SHA384,
                suites::TLS13_AES_128_GCM_SHA256,
                suites::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
                suites::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
                suites::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
                suites::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
            ],
            kx_groups: vec![groups::X25519, groups::SECP256R1, groups::SECP384R1],
            signature_verification_algorithms: SIGNED,
            secure_random: &Chance,
            key_provider: &NoKeys,
        });
        let mut c = rustls::ClientConfig::builder_with_provider(ring)
            .with_safe_default_protocol_versions()
            .expect("tls")
            .with_root_certificates(roots)
            .with_no_client_auth();
        c.alpn_protocols = vec![b"http/1.1".to_vec()];
        let mut two = c.clone();
        two.alpn_protocols.insert(0, b"h2".to_vec());
        [Arc::new(c), Arc::new(two)]
    }

    pub fn start(setup: &Setup, two: bool, host: &str, s: Timed) -> io::Result<Stream> {
        let name = ServerName::try_from(host.to_string()).map_err(|_| bad("not a valid host name"))?;
        let mut t = rustls::StreamOwned::new(rustls::ClientConnection::new(setup[two as usize].clone(), name).map_err(io::Error::other)?, s);
        while t.conn.is_handshaking() {
            t.conn.complete_io(&mut t.sock).map_err(told)?;
        }
        Ok(t)
    }

    /// What went wrong, in words for anyone. (The library's own would be half empty: the names of its errors
    /// are left out of the small build, which saves 16 KB.)
    fn told(e: io::Error) -> io::Error {
        use rustls::{CertificateError as C, Error as E};
        io::Error::other(match e.get_ref().and_then(|e| e.downcast_ref::<E>()) {
            None => return e,
            Some(E::InvalidCertificate(c)) => match c {
                C::Expired | C::ExpiredContext { .. } => "the site's certificate has expired",
                C::NotValidYet | C::NotValidYetContext { .. } => "the site's certificate is not valid yet (is this computer's clock right?)",
                C::NotValidForName | C::NotValidForNameContext { .. } => "the site's certificate is for another name",
                C::UnknownIssuer => "nobody that browsers trust has signed the site's certificate",
                _ => "the site's certificate is not valid",
            },
            Some(E::AlertReceived(_) | E::PeerIncompatible(_)) => "the site refused an encrypted connection with what nakedeye can do",
            _ => "the encrypted connection did not work out",
        })
    }

    pub fn socket(s: &mut Stream) -> &mut Timed {
        &mut s.sock
    }

    /// The server wants to go on with HTTP/2.
    pub fn two(s: &Stream) -> bool {
        s.conn.alpn_protocol() == Some(b"h2")
    }
}

/// Windows: the system's own TLS (schannel) and certificate store, so no TLS code ships in the .exe
#[cfg(windows)]
pub mod tls {
    use super::*;
    pub type Stream = native_tls::TlsStream<Timed>;
    pub type Setup = [Arc<native_tls::TlsConnector>; 2];

    pub fn setup() -> Setup {
        let mut b = native_tls::TlsConnector::builder();
        if let Some(pem) = super::own_roots() {
            for one in String::from_utf8_lossy(&pem).split_inclusive("-----END CERTIFICATE-----") {
                if let Ok(c) = native_tls::Certificate::from_pem(one.trim().as_bytes()) {
                    b.add_root_certificate(c);
                }
            }
        }
        [&["http/1.1"][..], &["h2", "http/1.1"]].map(|names| Arc::new(b.request_alpns(names).build().expect("tls")))
    }

    pub fn start(setup: &Setup, two: bool, host: &str, s: Timed) -> io::Result<Stream> {
        setup[two as usize].connect(host, s).map_err(|e| match e {
            native_tls::HandshakeError::Failure(e) => io::Error::other(e.to_string()),
            native_tls::HandshakeError::WouldBlock(_) => io::ErrorKind::TimedOut.into(),
        })
    }

    pub fn socket(s: &mut Stream) -> &mut Timed {
        s.get_mut()
    }

    pub fn two(s: &Stream) -> bool {
        matches!(s.negotiated_alpn(), Ok(Some(name)) if name == b"h2")
    }
}

fn own_roots() -> Option<Vec<u8>> {
    ["SSL_CERT_FILE", "CURL_CA_BUNDLE", "REQUESTS_CA_BUNDLE"].iter().find_map(|v| std::fs::read(std::env::var(v).ok()?).ok())
}

enum Wire {
    Plain(Timed),
    Tls(Box<tls::Stream>),
}

/// One connection and what has arrived on it but was not read yet.
struct Link {
    wire: Wire,
    buf: Vec<u8>,
    at: usize,
    local: bool,
}

impl Link {
    fn until(&mut self, end: Instant) {
        match &mut self.wire {
            Wire::Plain(s) => s.1 = end,
            Wire::Tls(s) => tls::socket(s).1 = end,
        }
    }

    fn write(&mut self, b: &[u8]) -> io::Result<()> {
        let w: &mut dyn Write = match &mut self.wire {
            Wire::Plain(s) => s,
            Wire::Tls(s) => s,
        };
        w.write_all(b)?;
        w.flush()
    }

    /// Waits for more bytes. False: the other side is done.
    fn more(&mut self) -> io::Result<bool> {
        self.buf.drain(..self.at);
        self.at = 0;
        let have = self.buf.len();
        self.buf.resize(have + 32768, 0);
        let got = match &mut self.wire {
            Wire::Plain(s) => s.read(&mut self.buf[have..]),
            Wire::Tls(s) => s.read(&mut self.buf[have..]),
        };
        self.buf.truncate(have + *got.as_ref().unwrap_or(&0));
        match got {
            Ok(n) => Ok(n > 0),
            // many servers close without saying goodbye first
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn take(&mut self, mut n: usize, out: &mut Vec<u8>) -> io::Result<()> {
        loop {
            let some = n.min(self.buf.len() - self.at);
            out.extend_from_slice(&self.buf[self.at..self.at + some]);
            self.at += some;
            n -= some;
            if n == 0 {
                return Ok(());
            }
            if !self.more()? {
                return Err(bad("the connection closed early"));
            }
        }
    }

    fn line(&mut self) -> io::Result<String> {
        loop {
            if let Some(n) = self.buf[self.at..].iter().position(|&b| b == b'\n') {
                let l = String::from_utf8_lossy(&self.buf[self.at..self.at + n]).trim_end().to_string();
                self.at += n + 1;
                return Ok(l);
            }
            if self.buf.len() - self.at > 1 << 18 || !self.more()? {
                return Err(bad("the server's answer was cut off or is not HTTP"));
            }
        }
    }

    /// Reads one answer. Also says whether the connection can carry another request.
    fn answer(&mut self, head_only: bool, cap: usize) -> io::Result<(Reply, bool)> {
        let (mut status, mut head);
        loop {
            let l = self.line()?;
            status = l.strip_prefix("HTTP/1.").and_then(|r| r.get(2..5)?.parse::<u16>().ok()).ok_or_else(|| bad("the server's answer is not HTTP"))?;
            head = vec![];
            loop {
                let l = self.line()?;
                if l.is_empty() {
                    break;
                }
                if let Some((k, v)) = l.split_once(':').filter(|_| head.len() < 500) {
                    head.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
                }
            }
            if status >= 200 {
                break;
            }
        }
        let mut r = Reply { status, head, body: vec![], local: self.local };
        let mut keep = !r.get("connection").to_ascii_lowercase().contains("close");
        if !(head_only || status == 204 || status == 304) {
            let mut body = vec![];
            if r.get("transfer-encoding").to_ascii_lowercase().contains("chunked") {
                loop {
                    let l = self.line()?;
                    let n = usize::from_str_radix(l.split(';').next().unwrap_or("").trim(), 16).map_err(|_| bad("the server sent a broken chunk"))?;
                    if n == 0 {
                        while !self.line()?.is_empty() {}
                        break;
                    }
                    if body.len() + n > cap {
                        self.take(cap - body.len(), &mut body)?;
                        keep = false;
                        break;
                    }
                    self.take(n, &mut body)?;
                    self.line()?;
                }
            } else if let Ok(n) = r.get("content-length").parse::<usize>() {
                keep &= n <= cap;
                self.take(n.min(cap), &mut body)?;
            } else {
                keep = false;
                loop {
                    body.extend_from_slice(&self.buf[self.at..]);
                    self.at = self.buf.len();
                    if body.len() >= cap || !self.more()? {
                        break;
                    }
                }
                body.truncate(cap);
            }
            r.body = if r.get("content-encoding").contains("gzip") { gunzip(&body, cap).unwrap_or(body) } else { body };
        }
        Ok((r, keep))
    }
}

/// Unpacks a gzip body, up to `cap` bytes; a cut-off one as far as it goes.
pub fn gunzip(b: &[u8], cap: usize) -> Option<Vec<u8>> {
    if b.len() < 18 || b[..3] != [0x1f, 0x8b, 8] {
        return None;
    }
    let (flags, mut at) = (b[3], 10);
    if flags & 4 != 0 {
        at += 2 + b[10] as usize + ((b[11] as usize) << 8);
    }
    for bit in [8, 16] {
        if flags & bit != 0 {
            at += b.get(at..)?.iter().position(|&c| c == 0)? + 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    Some(miniz_oxide::inflate::decompress_to_vec_with_limit(b.get(at..)?, cap).unwrap_or_else(|e| e.output))
}

/// How a site takes requests: one at a time on each of a few connections, or all on one (HTTP/2).
enum Way {
    /// somebody is finding out
    Opening,
    Single(usize),
    Many(Arc<Multi>),
}

/// Where requests go out: one set of TLS rules, one proxy (or none), and the connections kept open.
pub struct Net {
    tls: tls::Setup,
    via: Option<Via>,
    idle: Mutex<Vec<(String, Instant, Link)>>,
    ways: Mutex<Vec<(String, Way)>>,
    news: Condvar,
    agent: &'static str,
}

impl Net {
    pub fn new(via: Option<Via>, agent: &'static str) -> Arc<Net> {
        Arc::new(Net { tls: tls::setup(), via, idle: Default::default(), ways: Default::default(), news: Condvar::new(), agent })
    }

    /// The same rules through another proxy, with connections of its own.
    pub fn through(&self, via: Via, agent: &'static str) -> Arc<Net> {
        Arc::new(Net { tls: self.tls.clone(), via: Some(via), idle: Default::default(), ways: Default::default(), news: Condvar::new(), agent })
    }

    /// Connects by name or address. Also says whether that is on this machine or this network.
    fn dial(&self, host: &str, port: u16, end: Instant, public: bool) -> io::Result<(Timed, bool)> {
        let all: Vec<_> = (host, port).to_socket_addrs().map_err(|_| io::Error::other("no such host"))?.collect();
        let mut err = io::Error::other("no such host");
        for (i, a) in all.iter().enumerate() {
            // checked on the address that is dialled, so a name cannot answer one thing now and another later
            let local = private_ip(a.ip());
            if public && local {
                return Err(own_network());
            }
            let left = end.saturating_duration_since(Instant::now());
            // one address that stays silent must not use up the time of the others
            let some = if i + 1 < all.len() { left.min(Duration::from_secs(3)) } else { left };
            match TcpStream::connect_timeout(a, some.max(Duration::from_millis(1))) {
                Ok(s) => {
                    let _ = s.set_nodelay(true);
                    return Ok((Timed(s, end, None), local));
                }
                Err(e) => err = e,
            }
        }
        Err(err)
    }

    fn open(&self, u: &Url, via: Option<&Via>, two: bool, end: Instant, public: bool) -> io::Result<Link> {
        let secure = u.scheme == "https";
        let host = u.host_only();
        let port = u.host[u.host.rfind(']').unwrap_or(0)..].rsplit_once(':').and_then(|(_, p)| p.parse().ok()).unwrap_or(if secure { 443 } else { 80 });
        let (mut s, local) = match via {
            None => self.dial(host, port, end, public)?,
            Some(v) => {
                let local = !v.tor && (host, port).to_socket_addrs().is_ok_and(|mut a| a.any(|a| private_ip(a.ip())));
                if public && local {
                    return Err(own_network());
                }
                (self.dial(&v.host, v.port, end, false)?.0, local)
            }
        };
        if let Some(v) = via.filter(|v| v.socks) {
            socks(&mut s, v, host, port)?;
        } else if let Some(v) = via.filter(|_| secure) {
            let ask = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n{}\r\n", login(v));
            let mut l = Link { wire: Wire::Plain(s), buf: vec![], at: 0, local };
            l.write(ask.as_bytes())?;
            let (r, _) = l.answer(true, 0)?;
            if r.status != 200 {
                return Err(io::Error::other(format!("the proxy refused with {}", r.status)));
            }
            let Wire::Plain(t) = l.wire else { return Err(bad("proxy")) };
            s = t;
        }
        let wire = if secure { Wire::Tls(Box::new(tls::start(&self.tls, two, host, s)?)) } else { Wire::Plain(s) };
        Ok(Link { wire, buf: vec![], at: 0, local })
    }

    /// Sends one request and reads the whole answer, up to `cap` bytes, all within `limit`.
    /// `public`: refuse if the address turns out to be on this machine or this network.
    pub fn send(&self, method: &str, u: &Url, head: &[(&str, &str)], body: Option<&[u8]>, limit: Duration, cap: usize, public: bool) -> io::Result<Reply> {
        let end = Instant::now() + limit;
        if !matches!(u.scheme.as_str(), "http" | "https") || !u.host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._:[]".contains(&b)) {
            return Err(bad("not a web address"));
        }
        let via = self.via.as_ref().filter(|v| v.tor || !direct(u.host_only()));
        let method = method.to_ascii_uppercase();
        let data = body.unwrap_or(&[]);
        let long = data.len().to_string();
        let mut fields = vec![("User-Agent", self.agent), ("Accept-Encoding", "gzip")];
        fields.extend(head.iter().filter(|(k, v)| !k.bytes().chain(v.bytes()).any(|b| b < 32 && b != 9)));
        fields.extend(body.map(|_| ("Content-Length", &*long)));
        let path = [&*u.path, if u.query.is_some() { "?" } else { "" }, u.query.as_deref().unwrap_or("")].concat();

        // (a long upload would have to wait for room in HTTP/2, which is not worth the trouble)
        let two = u.scheme == "https" && data.len() < 60_000;
        let mut key = u.origin();
        if !two {
            key.push(' ');
        }
        let mut tries = 0;
        loop {
            match self.way(&key, two, end)? {
                Way::Opening => {
                    let way = self.open(u, via, true, end, public).and_then(|l| match l.wire {
                        Wire::Tls(s) if tls::two(&s) => Multi::start(s, l.local).map(Way::Many),
                        _ => {
                            self.idle.lock().unwrap().push((key.clone(), Instant::now(), l));
                            Ok(Way::Single(0))
                        }
                    });
                    let mut ways = self.ways.lock().unwrap();
                    ways.retain(|w| w.0 != key);
                    self.news.notify_all();
                    ways.push((key.clone(), way?));
                }
                Way::Many(m) => {
                    if public && m.local {
                        return Err(own_network());
                    }
                    let mut ask = vec![];
                    for (k, v) in [(":method", &*method), (":authority", &u.host), (":scheme", "https"), (":path", &path)] {
                        h2::field(&mut ask, k, v);
                    }
                    for (k, v) in &fields {
                        h2::field(&mut ask, &k.to_ascii_lowercase(), v);
                    }
                    if let Some(r) = m.ask(&ask, data, end, cap)? {
                        return Ok(r);
                    }
                    tries += 1;
                    if tries > 1 {
                        // this site is better off without
                        let mut ways = self.ways.lock().unwrap();
                        ways.retain(|w| w.0 != key);
                        ways.push((key.clone(), Way::Single(0)));
                    }
                }
                Way::Single(_) => {
                    let mut ask = [&*method, " "].concat();
                    let mut login_first = String::new();
                    if let Some(v) = via.filter(|v| !v.socks && u.scheme == "http") {
                        ask += &u.to_string();
                        login_first = login(v);
                    } else {
                        ask += &path;
                    }
                    ask += &[" HTTP/1.1\r\n", &login_first, "Host: ", &u.host, "\r\n"].concat();
                    for (k, v) in &fields {
                        ask += &[k, ": ", v, "\r\n"].concat();
                    }
                    ask += "\r\n";
                    let mut ask = ask.into_bytes();
                    ask.extend_from_slice(data);
                    let got = self.single(&key, u, via, &ask, method == "HEAD", end, cap, public);
                    for (k, w) in self.ways.lock().unwrap().iter_mut() {
                        if let Way::Single(busy) = w && *k == key {
                            *busy = busy.saturating_sub(1);
                        }
                    }
                    self.news.notify_all();
                    return got;
                }
            }
        }
    }

    /// Waits for a turn with this site. Opening: nobody knows yet whether it can do HTTP/2, so please find out.
    fn way(&self, key: &str, two: bool, end: Instant) -> io::Result<Way> {
        let mut ways = self.ways.lock().unwrap();
        loop {
            match ways.iter_mut().find(|w| w.0 == key).map(|w| &mut w.1) {
                Some(Way::Many(m)) if m.alive() => return Ok(Way::Many(m.clone())),
                Some(Way::Single(busy)) if *busy < 10 => {
                    *busy += 1;
                    return Ok(Way::Single(0));
                }
                Some(Way::Many(_)) | None => {
                    let (way, mine) = if two { (Way::Opening, Way::Opening) } else { (Way::Single(1), Way::Single(0)) };
                    ways.retain(|w| w.0 != key);
                    ways.push((key.to_string(), way));
                    return Ok(mine);
                }
                _ => {
                    let left = end.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(late());
                    }
                    ways = self.news.wait_timeout(ways, left).unwrap().0;
                }
            }
        }
    }

    /// One request and its answer with HTTP/1.1, on a kept connection if there is one.
    #[allow(clippy::too_many_arguments)]
    fn single(&self, key: &str, u: &Url, via: Option<&Via>, ask: &[u8], head_only: bool, end: Instant, cap: usize, public: bool) -> io::Result<Reply> {
        loop {
            let kept = {
                let mut idle = self.idle.lock().unwrap();
                idle.retain(|(_, since, _)| since.elapsed() < Duration::from_secs(20));
                idle.iter().rposition(|(k, _, _)| k == key).map(|i| idle.swap_remove(i).2)
            };
            let old = kept.is_some();
            let mut l = match kept {
                // opened for an address you asked for yourself: no way in for a public page
                Some(l) if public && l.local => return Err(own_network()),
                Some(l) => l,
                None => self.open(u, via, false, end, public)?,
            };
            l.until(end);
            let got = l.write(ask).and_then(|_| l.answer(head_only, cap));
            match got {
                Ok((r, keep)) => {
                    if keep && l.at == l.buf.len() {
                        self.idle.lock().unwrap().push((key.to_string(), Instant::now(), l));
                    }
                    return Ok(r);
                }
                // the server had closed a kept connection: nothing was answered, so ask on a new one
                Err(e) if old && l.buf.is_empty() && e.kind() != io::ErrorKind::TimedOut => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

fn own_network() -> io::Error {
    io::Error::other("blocked: that is on your own network")
}

fn login(v: &Via) -> String {
    if v.user.is_empty() { String::new() } else { format!("Proxy-Authorization: Basic {}\r\n", base64(format!("{}:{}", v.user, v.pass).as_bytes())) }
}

pub fn base64(b: &[u8]) -> String {
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

/// Asks a SOCKS5 proxy to connect to a host by name: the proxy looks the name up, not this machine.
fn socks(s: &mut Timed, v: &Via, host: &str, port: u16) -> io::Result<()> {
    let need = |ok: bool, why: &'static str| if ok { Ok(()) } else { Err(io::Error::other(why)) };
    need(host.len() < 256 && v.user.len() < 256 && v.pass.len() < 256, "name too long for the proxy")?;
    let mut two = [0u8; 2];
    let method = if v.user.is_empty() { 0 } else { 2 };
    s.write_all(&[5, 1, method])?;
    s.read_exact(&mut two)?;
    need(two == [5, method], "the SOCKS proxy refused this login")?;
    if method == 2 {
        let mut m = vec![1, v.user.len() as u8];
        m.extend_from_slice(v.user.as_bytes());
        m.push(v.pass.len() as u8);
        m.extend_from_slice(v.pass.as_bytes());
        s.write_all(&m)?;
        s.read_exact(&mut two)?;
        need(two[1] == 0, "the SOCKS proxy refused this login")?;
    }
    let mut m = vec![5, 1, 0, 3, host.len() as u8];
    m.extend_from_slice(host.as_bytes());
    m.extend_from_slice(&port.to_be_bytes());
    s.write_all(&m)?;
    let mut r = [0u8; 4];
    s.read_exact(&mut r)?;
    need(r[0] == 5, "the proxy does not speak SOCKS5")?;
    if r[1] != 0 {
        return Err(io::Error::other(format!("SOCKS: {}", ["", "the proxy failed", "not allowed", "network unreachable", "host unreachable", "connection refused", "timed out on the way"].get(r[1] as usize).unwrap_or(&"the proxy refused"))));
    }
    // the address it used: 4, 16 or a counted number of bytes, then a port
    let n = match r[3] {
        1 => 4,
        4 => 16,
        _ => {
            s.read_exact(&mut two[..1])?;
            two[0] as usize
        }
    };
    s.read_exact(&mut vec![0u8; n + 2])
}

pub fn private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_loopback() || v.is_link_local() || v.is_broadcast() || v.octets()[0] == 0 || (v.octets()[0] == 100 && v.octets()[1] & 0xc0 == 64),
        IpAddr::V6(v) => v.is_loopback() || v.is_unspecified() || v.segments()[0] & 0xfe00 == 0xfc00 || v.segments()[0] & 0xffc0 == 0xfe80 || v.to_ipv4_mapped().is_some_and(|m| private_ip(IpAddr::V4(m))),
    }
}

// ---------- many at once ----------

/// Keeps the number of requests under way reasonable: many per host, more over all. (How many of them a
/// host gets at the same time is decided when it is known how it takes them.)
#[derive(Default)]
pub struct Gate(Mutex<HashMap<String, usize>>, Condvar);

impl Gate {
    pub fn pass<T>(&self, url: &str, f: impl FnOnce() -> T) -> T {
        let host = Url::parse(url).map(|u| u.host).unwrap_or_default();
        let mut busy = self.0.lock().unwrap();
        while busy.values().sum::<usize>() >= 64 || *busy.get(&host).unwrap_or(&0) >= 40 {
            busy = self.1.wait(busy).unwrap();
        }
        *busy.entry(host.clone()).or_default() += 1;
        drop(busy);
        let out = f();
        *self.0.lock().unwrap().get_mut(&host).unwrap() -= 1;
        self.1.notify_all();
        out
    }
}

/// How a page's files (scripts, styles, fonts, pictures) are fetched: an address in, its bytes out.
pub type Load = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// The files of a page, downloading side by side while the page works on.
pub struct Files {
    load: Load,
    pub gate: Arc<Gate>,
    asked: HashSet<String>,
    here: HashMap<String, Option<Vec<u8>>>,
    door: (mpsc::Sender<(String, Option<Vec<u8>>)>, mpsc::Receiver<(String, Option<Vec<u8>>)>),
}

impl Files {
    pub fn new(load: Load) -> Files {
        Files { load, gate: Default::default(), asked: Default::default(), here: Default::default(), door: mpsc::channel() }
    }

    /// Starts a download unless this file was asked for before.
    pub fn want(&mut self, url: &str) {
        if self.asked.insert(url.to_string()) {
            let (load, gate, out, url) = (self.load.clone(), self.gate.clone(), self.door.0.clone(), url.to_string());
            std::thread::spawn(move || {
                let b = gate.pass(&url, || load(&url));
                let _ = out.send((url, b));
            });
        }
    }

    /// One file, waiting for it if need be. None: it could not be loaded, and is not tried again.
    pub fn take(&mut self, url: &str) -> Option<&[u8]> {
        self.want(url);
        while !self.here.contains_key(url) {
            let (u, b) = self.door.1.recv().ok()?;
            self.here.insert(u, b);
        }
        self.here[url].as_deref()
    }

    /// One file, if it gets here in time.
    pub fn by(&mut self, url: &str, when: Instant) -> Option<Vec<u8>> {
        while !self.here.contains_key(url) {
            let (u, b) = self.door.1.recv_timeout(when.saturating_duration_since(Instant::now())).ok()?;
            self.here.insert(u, b);
        }
        self.here[url].clone()
    }
}
