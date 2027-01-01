#!/usr/bin/env python3
"""Score how well nakedeye reads popular sites, against real Chrome on the same machine.

For every site it opens the page twice, once in headless Chrome (what a person sees) and once in
nakedeye, and measures how many of Chrome's words nakedeye also got. Standard library only.

    python3 scripts/sitecheck.py                     # all sites, release binary
    python3 scripts/sitecheck.py --bin target/release/nakedeye --only broken.txt
    python3 scripts/sitecheck.py --out /tmp/check --limit 10

Chrome uses a fresh temporary profile: no logins, no cookies of yours.
It runs one site at a time at low priority and stops by itself when the machine is short of memory
(then run it again with --resume). The repository's "site check" workflow runs it on GitHub's machines.
"""
import argparse, base64, collections, concurrent.futures, hashlib, json, os, platform, re, shutil, signal, socket, struct
import subprocess, sys, tempfile, threading, time, urllib.request

RELEASE = "https://github.com/ixchio/nakedeye/releases/download/v0.3.1/"

SITES = """
https://github.com/microsoft/playwright
https://stackoverflow.com/questions/11227809
https://developer.mozilla.org/en-US/docs/Web/JavaScript
https://docs.python.org/3/library/asyncio.html
https://react.dev/learn
https://vuejs.org/guide/introduction.html
https://nextjs.org/docs
https://tailwindcss.com/docs
https://svelte.dev/docs
https://angular.dev/overview
https://nodejs.org/en
https://www.npmjs.com/package/express
https://pypi.org/project/requests/
https://crates.io/crates/serde
https://docs.rs/serde/latest/serde/
https://pkg.go.dev/net/http
https://kubernetes.io/docs/home/
https://docs.docker.com/get-started/
https://hub.docker.com/_/nginx
https://gitlab.com/gitlab-org/gitlab
https://huggingface.co/google-bert/bert-base-uncased
https://arxiv.org/abs/1706.03762
https://platform.openai.com/docs/overview
https://docs.anthropic.com/en/docs/welcome
https://ai.google.dev/gemini-api/docs
https://vercel.com/docs
https://developers.cloudflare.com/workers/
https://docs.aws.amazon.com/lambda/latest/dg/welcome.html
https://learn.microsoft.com/en-us/azure/azure-functions/functions-overview
https://cloud.google.com/run/docs
https://docs.stripe.com/
https://supabase.com/docs
https://firebase.google.com/docs
https://www.postgresql.org/docs/current/tutorial.html
https://redis.io/docs/latest/
https://www.mongodb.com/docs/
https://requests.readthedocs.io/en/latest/
https://duckduckgo.com/?q=rust+programming
https://lite.duckduckgo.com/lite/?q=rust+programming
https://www.bing.com/search?q=rust+programming
https://www.google.com/search?q=rust+programming
https://search.brave.com/search?q=rust+programming
https://en.wikipedia.org/wiki/Alan_Turing
https://www.britannica.com/biography/Alan-Turing
https://www.imdb.com/title/tt0111161/
https://www.bbc.com/news
https://edition.cnn.com/
https://www.nytimes.com/
https://www.theguardian.com/international
https://www.reuters.com/
https://apnews.com/
https://www.npr.org/
https://www.aljazeera.com/
https://techcrunch.com/
https://www.theverge.com/
https://arstechnica.com/
https://www.wired.com/
https://timesofindia.indiatimes.com/
https://www.ndtv.com/
https://news.ycombinator.com/
https://www.reddit.com/r/programming/
https://old.reddit.com/r/programming/
https://lobste.rs/
https://dev.to/
https://medium.com/tag/programming
https://newsletter.pragmaticengineer.com/
https://unix.stackexchange.com/questions/6/what-are-your-favorite-command-line-features-or-tricks
https://www.quora.com/What-is-Rust-programming-language
https://x.com/AnthropicAI
https://www.linkedin.com/company/anthropicresearch/
https://www.youtube.com/watch?v=aircAruvnKk
https://www.producthunt.com/
https://www.amazon.com/dp/B08N5WRWNW
https://www.amazon.in/s?k=headphones
https://www.flipkart.com/search?q=headphones
https://www.ebay.com/sch/i.html?_nkw=headphones
https://www.etsy.com/search?q=mug
https://www.walmart.com/search?q=headphones
https://www.bestbuy.com/
https://www.ikea.com/us/en/cat/desks-20649/
https://www.apple.com/iphone/
https://www.nike.com/w/mens-shoes-nik1zy7ok
https://www.allbirds.com/collections/mens
https://www.booking.com/city/in/mumbai.html
https://www.airbnb.com/
https://www.tripadvisor.com/Tourism-g304554-Mumbai_Maharashtra-Vacations.html
https://www.yelp.com/search?find_desc=coffee&find_loc=San+Francisco
https://www.zomato.com/mumbai
https://weather.com/weather/today
https://www.makemytrip.com/
https://openai.com/
https://www.anthropic.com/
https://deepmind.google/
https://www.microsoft.com/en-us/
https://www.notion.com/product
https://www.figma.com/
https://www.atlassian.com/software/jira
https://slack.com/
https://zoom.us/pricing
https://linear.app/
https://fly.io/docs/
https://www.usa.gov/
https://www.irs.gov/
https://www.gov.uk/
https://www.nasa.gov/
https://www.mit.edu/
https://www.ycombinator.com/jobs
https://www.naukri.com/software-engineer-jobs
https://www.indeed.com/jobs?q=rust
https://wellfound.com/jobs
""".split()

WALL = re.compile(r"just a moment|verify(ing)? (that )?you('re| are) (a )?human|are you a (ro)?bot|access (to this page )?(has been )?denied"
                  r"|unusual traffic|pardon our interruption|attention required|request (has been |was )?blocked|security check"
                  r"|enable javascript and cookies to continue|you have been blocked|press (and|&) hold|robot or human|captcha", re.I)
WORD = re.compile(r"[^\W\d_]{4,}")


def get_binary(out):
    m = platform.machine().lower()
    arch = "arm64" if m in ("aarch64", "arm64") else "x86_64"
    name = f"nakedeye-{'macos' if sys.platform == 'darwin' else 'linux'}-{arch}"
    path = os.path.join(out, name)
    if not os.path.exists(path):
        data = urllib.request.urlopen(RELEASE + name, timeout=60).read()
        sums = urllib.request.urlopen(RELEASE + "SHA256SUMS", timeout=30).read().decode()
        want = next(line.split()[0] for line in sums.splitlines() if line.strip().endswith(name))
        if hashlib.sha256(data).hexdigest() != want:
            sys.exit("the download does not match SHA256SUMS")
        open(path, "wb").write(data)
        os.chmod(path, 0o755)
    return path


# ---------------------------------------------------------------- a tiny Chrome DevTools client
class WS:
    def __init__(self, url):
        hostport, _, path = url[5:].partition("/")
        host, _, port = hostport.partition(":")
        self.s = socket.create_connection((host, int(port)), timeout=20)
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall((f"GET /{path} HTTP/1.1\r\nHost: {hostport}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                        f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode())
        buf = b""
        while b"\r\n\r\n" not in buf:
            buf += self.s.recv(4096) or sys.exit("Chrome closed the connection")
        self.buf = bytearray(buf.partition(b"\r\n\r\n")[2])
        self.s.settimeout(None)
        self.lock = threading.Lock()

    def _need(self, n):
        while len(self.buf) < n:
            d = self.s.recv(1 << 20)
            if not d:
                raise EOFError("Chrome went away")
            self.buf += d
        out = bytes(self.buf[:n])
        del self.buf[:n]
        return out

    def send(self, text):
        p, mask = text.encode(), os.urandom(4)
        n = len(p)
        head = bytes([0x81, 0x80 | n]) if n < 126 else bytes([0x81, 0xFE]) + struct.pack(">H", n) if n < 65536 else bytes([0x81, 0xFF]) + struct.pack(">Q", n)
        with self.lock:
            self.s.sendall(head + mask + bytes(b ^ mask[i & 3] for i, b in enumerate(p)))

    def recv(self):
        parts = []
        while True:
            b0, b1 = self._need(2)
            n = b1 & 0x7F
            if n == 126:
                n = struct.unpack(">H", self._need(2))[0]
            elif n == 127:
                n = struct.unpack(">Q", self._need(8))[0]
            data = self._need(n)
            if b0 & 0x0F == 8:
                raise EOFError("Chrome closed")
            if b0 & 0x0F in (9, 10):
                continue
            parts.append(data)
            if b0 & 0x80:
                return b"".join(parts).decode("utf-8", "replace")


class Chrome:
    def __init__(self, exe, scratch):
        # inside the output folder, not /tmp: a snap-packaged Chromium has its own private /tmp
        self.profile = tempfile.mkdtemp(prefix="chrome-profile-", dir=scratch)
        args = [exe, "--headless=new", "--remote-debugging-port=0", f"--user-data-dir={self.profile}", "--no-first-run",
                "--no-default-browser-check", "--disable-extensions", "--mute-audio", "--password-store=basic",
                "--use-mock-keychain", "--window-size=1366,900", "--autoplay-policy=user-gesture-required",
                "--disable-background-networking", "--disable-component-update", "--disable-sync", "about:blank"]
        if hasattr(os, "geteuid") and os.geteuid() == 0:
            args.insert(1, "--no-sandbox")
        proxy = os.environ.get("HTTPS_PROXY") or os.environ.get("https_proxy")
        if proxy:
            args.insert(1, f"--proxy-server={proxy}")
        if sys.platform.startswith("linux") and shutil.which("setpriv"):
            args = ["setpriv", "--pdeathsig", "KILL"] + args  # Chrome dies with this script, however it ends
        self.p = subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        portfile = os.path.join(self.profile, "DevToolsActivePort")
        for _ in range(800):
            if os.path.exists(portfile) and open(portfile).read().strip():
                break
            time.sleep(0.05)
        port = int(open(portfile).read().split("\n")[0])
        for _ in range(200):
            pages = [t for t in json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=5)) if t.get("type") == "page"]
            if pages:
                break
            time.sleep(0.1)
        self.ws = WS(pages[0]["webSocketDebuggerUrl"])
        self.n, self.pending, self.events = 0, {}, collections.defaultdict(list)
        self.cv = threading.Condition()
        threading.Thread(target=self._reader, daemon=True).start()
        self.call("Page.enable")
        self.call("Network.enable")
        ua = self.call("Browser.getVersion")["userAgent"].replace("HeadlessChrome", "Chrome")
        self.call("Network.setUserAgentOverride", {"userAgent": ua})

    def _reader(self):
        try:
            while True:
                m = json.loads(self.ws.recv())
                with self.cv:
                    if "id" in m:
                        self.pending[m["id"]] = m
                    else:
                        if m.get("method") == "Page.javascriptDialogOpening":
                            self._post("Page.handleJavaScriptDialog", {"accept": False})
                        self.events[m.get("method")].append(m.get("params", {}))
                    self.cv.notify_all()
        except Exception:
            with self.cv:
                self.pending["dead"] = True
                self.cv.notify_all()

    def _post(self, method, params=None):
        self.n += 1
        self.ws.send(json.dumps({"id": self.n, "method": method, "params": params or {}}))
        return self.n

    def call(self, method, params=None, timeout=30):
        i = self._post(method, params)
        with self.cv:
            if not self.cv.wait_for(lambda: i in self.pending or "dead" in self.pending, timeout):
                raise TimeoutError(method)
            m = self.pending.pop(i, None)
        if m is None or "error" in m:
            raise RuntimeError(method + ": " + str(m and m["error"].get("message")))
        return m.get("result", {})

    def read(self, url):
        """(status, title, visible text) as a person would see the page."""
        self.call("Page.navigate", {"url": "about:blank"})
        time.sleep(0.2)
        with self.cv:
            self.events.clear()
        nav = self.call("Page.navigate", {"url": url}, timeout=45)
        if nav.get("errorText"):
            return 0, "", "ERROR: " + nav["errorText"]
        with self.cv:
            self.cv.wait_for(lambda: self.events["Page.loadEventFired"], 20)
        time.sleep(3)
        docs = [e["response"]["status"] for e in list(self.events["Network.responseReceived"])
                if e.get("type") == "Document" and e.get("frameId") == nav.get("frameId")]
        r = self.call("Runtime.evaluate", {"returnByValue": True, "expression": "JSON.stringify([document.title, document.body ? document.body.innerText : ''])"})
        title, text = json.loads(r["result"]["value"])
        self.call("Page.navigate", {"url": "about:blank"})  # do not leave a heavy page running
        return (docs[-1] if docs else 0), title, text

    def close(self):
        try:
            self._post("Browser.close")
            self.p.wait(timeout=5)
        except Exception:
            self.p.kill()
        shutil.rmtree(self.profile, ignore_errors=True)


def find_chrome(explicit):
    for c in [explicit, os.environ.get("CHROME"), "google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "brave-browser", "microsoft-edge"]:
        if c and shutil.which(c):
            return shutil.which(c)
    for p in ["/opt/google/chrome/chrome", "/snap/bin/chromium", "/opt/pw-browsers/chromium",
              "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"]:
        if os.path.exists(p):
            return p
    sys.exit("no Chrome or Chromium found (set CHROME=/path/to/it)")


# ---------------------------------------------------------------- nakedeye
NOISE = ("[nakedeye]", "URL:", "TITLE:", "STATUS:", "(…continuing", "(…page continues", "(end of page)", "nakedeye 0.")
FRAME = re.compile(r"(https?://[^\s()'\"]+?):(\d+):(\d+)")  # a place in a page's script, from a stack trace


def run_nakedeye(binary, url, args=()):
    t0 = time.time()
    try:
        p = subprocess.run([binary, *args], input=(f"open {url}\n" + "more\n" * 60 + "quit\n").encode(), capture_output=True,
                           timeout=90, env=dict(os.environ, NAKEDEYE_DEBUG="1"))
        out, err, code = p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace"), p.returncode
    except subprocess.TimeoutExpired as e:
        out, err, code = (e.stdout or b"").decode("utf-8", "replace"), "timed out after 90 s", -1
    status = re.search(r"^(?:> )?STATUS: (\d+)", out, re.M)
    failed = re.search(r"^> (ERROR: .*)$", out, re.M)
    text = "\n".join(l[2:] if l.startswith("> ") else l for l in out.split("\n"))
    text = "\n".join(l for l in text.split("\n") if not l.startswith(NOISE))
    errors = []
    for l in err.split("\n"):
        if l.startswith("js errors: "):
            try:
                errors += json.loads(l[11:])
            except ValueError:
                errors.append(l[11:300])
        elif l.startswith(("js: unhandled rejection: ", "js: page model failed", "js: fetch failed: ")):
            errors.append(l[4:300])
    logged = [str(e)[:220] for e in errors if str(e).startswith("console: ")]  # the page's own warnings
    errors = [e for e in errors if not str(e).startswith("console: ")]
    if code not in (0,):
        errors.insert(0, f"nakedeye exited with {code}: {err.strip().splitlines()[-1][:200] if err.strip() else ''}")
    frames = [m.groups() for m in (FRAME.search(str(e)) for e in errors) if m]
    return {"status": int(status.group(1)) if status else 200, "logged": logged, "text": text, "raw": out, "log": err, "error": failed.group(1)[:200] if failed else "",
            "errors": [str(e)[:300] for e in errors], "frames": list(dict.fromkeys(frames))[:3], "crashed": code != 0, "seconds": round(time.time() - t0, 1),
            "warnings": len(re.findall(r"\[nakedeye\] ⚠", out)),
            "flags": list(dict.fromkeys(l.strip()[:260] for l in out.split("\n") if "[nakedeye] ⚠" in l))[:4]}


def judge(c_status, c_text, n):
    cw, nw = set(WORD.findall(c_text.lower())), set(WORD.findall(n["text"].lower()))
    coverage = len(cw & nw) / len(cw) if cw else 0.0
    if c_status >= 400 or c_text.startswith("ERROR") or len(cw) < 25 or (WALL.search(c_text[:2000]) and len(cw) < 150):
        return "no-reference", coverage, len(cw), len(nw)
    if n["crashed"]:
        return "crash", coverage, len(cw), len(nw)
    if n["status"] >= 400 or (WALL.search(n["text"][:3000]) and coverage < 0.5):
        return "blocked", coverage, len(cw), len(nw)
    if n["error"]:
        return "error", coverage, len(cw), len(nw)
    return ("good" if coverage >= 0.8 else "partial" if coverage >= 0.5 else "broken"), coverage, len(cw), len(nw)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", help="a nakedeye binary (default: the v0.3.0 release, downloaded into --out)")
    ap.add_argument("--chrome")
    ap.add_argument("--out", default="sitecheck-out")
    ap.add_argument("--only", help="a file with one address per line, instead of the built-in list")
    ap.add_argument("--limit", type=int)
    ap.add_argument("--resume", action="store_true", help="keep the sites already in OUT/results.json and do only the rest")
    ap.add_argument("--jobs", type=int, default=1, help="how many nakedeye pages to load at once")
    ap.add_argument("--min-free-mb", type=int, default=1000, help="stop when less memory than this is available")
    a = ap.parse_args()
    if hasattr(os, "nice"):
        os.nice(10)  # everything started from here inherits it
    for name in ("SIGTERM", "SIGHUP"):
        if hasattr(signal, name):
            signal.signal(getattr(signal, name), lambda *_: sys.exit("stopped; run again with --resume"))
    os.makedirs(a.out, exist_ok=True)
    binary = os.path.abspath(a.bin) if a.bin else get_binary(os.path.abspath(a.out))
    sites = [s.strip() for s in open(a.only) if s.strip()] if a.only else SITES
    sites = sites[: a.limit]
    version = subprocess.run([binary, "--version"], capture_output=True, text=True).stdout.strip()
    print(f"{version} against Chrome on {len(sites)} sites", flush=True)
    state, rows = os.path.join(a.out, "results.json"), []
    if a.resume and os.path.exists(state):
        try:
            rows = [r for r in json.load(open(state)) if r["url"] in sites]
        except ValueError:
            pass  # cut off mid-write by an older copy of this script: start again
        print(f"resuming: {len(rows)} already done", flush=True)
    done = {r["url"] for r in rows}
    todo = [(i, u) for i, u in enumerate(sites) if u not in done]
    if todo:
        check(todo, len(sites), rows, binary, find_chrome(a.chrome), a.out, a.jobs, a.min_free_mb)
    report(rows, version, a.out)


def free_mb():
    try:
        return int(re.search(r"MemAvailable:\s+(\d+)", open("/proc/meminfo").read()).group(1)) // 1024
    except (OSError, AttributeError):
        return None  # not Linux: no check


def check(todo, total, rows, binary, exe, out, jobs, min_free):
    scratch = os.path.abspath(out)
    pool = concurrent.futures.ThreadPoolExecutor(jobs)
    chrome, ahead, used = None, {}, 0
    try:
        for n_done, (i, u) in enumerate(todo):
            free = free_mb()
            if free is not None and free < min_free:
                print(f"stopping: only {free} MB of memory available. Run again with --resume when there is more.", flush=True)
                break
            for _, later in todo[n_done:n_done + jobs]:
                if later not in ahead:
                    ahead[later] = pool.submit(run_nakedeye, binary, later)
            if chrome is None or used >= 25:  # a fresh Chrome now and then keeps its memory small
                if chrome:
                    chrome.close()
                chrome, used = Chrome(exe, scratch), 0
            used += 1
            try:
                c_status, c_title, c_text = chrome.read(u)
            except Exception as e:
                c_status, c_title, c_text = 0, "", f"ERROR: {e!r}"
                used = 25
            n = ahead[u].result()
            record(rows, out, i, u, c_status, c_text, n)
            if rows[-1]["verdict"] in ("partial", "broken", "crash", "error"):
                why_not(rows[-1], binary, c_status, c_text, n)
            elif rows[-1]["verdict"] == "good":
                rows[-1]["places"] = places(n["frames"][:2])
            print(f"  [{i + 1}/{total}] {rows[-1]['verdict']:12s} {rows[-1]['coverage']:4.0%}  {u}", flush=True)
    finally:
        pool.shutdown(wait=False, cancel_futures=True)
        if chrome:
            chrome.close()


def record(rows, out, i, u, c_status, c_text, n):
    verdict, coverage, cwords, nwords = judge(c_status, c_text, n)
    rows.append({"url": u, "verdict": verdict, "coverage": round(coverage, 2), "chrome_status": c_status, "status": n["status"],
                 "chrome_words": cwords, "words": nwords, "seconds": n["seconds"], "warnings": n["warnings"], "flags": n["flags"],
                 "error": n["error"], "script_errors": n["errors"][:8]})
    slug = f"{i:03d}-" + re.sub(r"\W+", "-", u.split("//")[1])[:50]
    if verdict != "good":
        os.makedirs(os.path.join(out, "pages"), exist_ok=True)
        open(os.path.join(out, "pages", slug + ".nakedeye.txt"), "w").write(n["raw"])
        open(os.path.join(out, "pages", slug + ".chrome.txt"), "w").write(c_text)
        open(os.path.join(out, "pages", slug + ".log"), "w").write(n["log"])
    # written whole or not at all, so that --resume can trust it after a logout or a reboot
    with open(os.path.join(out, "results.json.tmp"), "w") as f:
        json.dump(rows, f, indent=1)
    os.replace(os.path.join(out, "results.json.tmp"), os.path.join(out, "results.json"))


def source_at(url, line, col, files={}):
    """The code around one place in a page's script."""
    try:
        if url not in files:
            req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (compatible; nakedeye-sitecheck)"})
            files[url] = urllib.request.urlopen(req, timeout=15).read(8 << 20).decode("utf-8", "replace").split("\n")
        s = files[url][int(line) - 1]
        if int(col) > len(s) + 1:
            return f"(we got a different file: its line {line} is only {len(s)} characters)"
        return s[max(0, int(col) - 161):int(col) - 1] + " >>> " + s[int(col) - 1:int(col) + 79]
    except Exception as e:
        return f"(not fetched: {type(e).__name__})"


def plain(s):
    """Page text made safe to print in a build log, where lines that start with :: are commands."""
    return "".join(c if c.isprintable() else " " for c in s).replace("::", ": :")


def why_not(row, binary, c_status, c_text, n):
    """What helps to find out why a page was not read well."""
    have = set(WORD.findall(n["text"].lower()))
    row["missed"] = " ".join(list(dict.fromkeys(w for w in WORD.findall(c_text.lower()) if w not in have))[:30])
    row["read"] = " ".join(n["text"].split())[:240]
    row["without_scripts"] = round(judge(c_status, c_text, run_nakedeye(binary, row["url"], ("--no-js",)))[1], 2)
    row["requests"] = [l[4:200] for l in n["log"].split("\n") if l.startswith(("js: request ", "js: fetch failed: "))][:8]
    row["notes"] = [l[:200] for l in n["raw"].split("\n") if l.startswith("[nakedeye] ") and "clean:" not in l][:3]
    row["source"] = places(n["frames"])
    row["logged"] = n["logged"][:3]


def places(frames):
    return [f"{u.rsplit('/', 1)[-1][-60:]}:{line}:{col}  {source_at(u, line, col)}" for u, line, col in frames]


def report(rows, version, out):
    count = collections.Counter(r["verdict"] for r in rows)
    counted = len(rows) - count["no-reference"]
    lines = [f"{version}: reads {count['good']} of {counted} sites well ({count['good'] / max(counted, 1):.0%}).",
             "  " + ", ".join(f"{k} {v}" for k, v in count.most_common()) + "  (no-reference = Chrome itself was blocked or empty; not counted)",
             f"  median seconds per page: {sorted(r['seconds'] for r in rows)[len(rows) // 2]}, pages with a shield warning: {sum(r['warnings'] > 0 for r in rows)}",
             "", "NOT READ WELL (verdict, words covered, status, seconds, address, first problem)"]
    for r in sorted((r for r in rows if r["verdict"] not in ("good", "no-reference")), key=lambda r: (r["verdict"], r["coverage"])):
        why = r["error"] or (r["script_errors"][0] if r["script_errors"] else "")
        lines.append(f"  {r['verdict']:8s} {r['coverage']:4.0%} {r['status']:3d} {r['seconds']:5.1f}s {r['url']}  {why[:160]}")
        lines += [f"                 {plain(e)[:220]}" for e in r["script_errors"][0 if r["error"] else 1:4]]
        if "without_scripts" in r:
            lines += [f"         | with scripts off: {r['without_scripts']:.0%}", f"         | missed: {plain(r['missed'])}", f"         | read: {plain(r['read'])}"]
            lines += [f"         | at {plain(s)}" for s in r["source"]]
            lines += [f"         | {plain(s)}" for s in r["requests"] + r["notes"] + r["logged"]]
    lines += ["", "PAGES WITH A SHIELD WARNING (check these for false alarms)"]
    for r in rows:
        if r.get("flags"):
            lines += [f"  {r['url']}"] + [f"         | {plain(f)}" for f in r["flags"]]
    errs = collections.Counter()
    where = {}
    for r in rows:
        for e in {re.sub(r"\d+", "N", e.split("\n")[0])[:140] for e in r["script_errors"]}:
            errs[e] += 1
            where.setdefault(e, r["url"])
    lines += ["", "MOST COMMON SCRIPT ERRORS (sites, message, one example)"]
    lines += [f"  {n:3d}  {e}  ({where[e]})" for e, n in errs.most_common(25)]
    lines += ["", "PLACES THAT FAILED ON PAGES THAT STILL READ WELL"]
    for r in rows:
        if r.get("places"):
            lines += [f"  {r['url']}  {plain(r['script_errors'][0])[:160]}"] + [f"         | at {plain(s)}" for s in r["places"]]
    text = "\n".join(lines)
    open(os.path.join(out, "summary.txt"), "w").write(text + "\n")
    print("\n" + text)


if __name__ == "__main__":
    main()
