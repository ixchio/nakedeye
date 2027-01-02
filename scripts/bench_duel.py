#!/usr/bin/env python3
"""Temporary: nakedeye and Blood Browser on the site-check list, one at a time, three visits each, against the same Chrome.

    python3 scripts/bench_duel.py BLOOD_BIN NAKEDEYE_BIN SHARE SHARES [ROUNDS]
"""
import json, os, re, signal, statistics, subprocess, sys, tempfile, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sitecheck as s

blood, nake, share, shares = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
rounds = int(sys.argv[5]) if len(sys.argv) > 5 else 3
HOME = tempfile.mkdtemp()
ENV = {"PATH": "/usr/bin:/bin", "HOME": HOME, "LANG": "C.UTF-8"}  # neither browser sees anything of the job
LINK = re.compile(r"\]\((?:[^()\s]|\([^()\s]*\))*(?:\s+\"[^\"]*\")?\)")  # addresses are not page words
# cookie banners are not what anybody reads a page for: they don't count, for either browser
BANNERS = ("#onetrust-consent-sdk,#onetrust-banner-sdk,#CybotCookiebotDialog,#usercentrics-root,#usercentrics-cmp-ui,.truste_overlay,.truste_box_overlay,"
           "#truste-consent-track,#consent_blackbar,.qc-cmp2-container,#didomi-host,[id^=sp_message_container],.osano-cm-window,#cookiescript_injected,"
           ".cc-window,#transcend-consent-manager,#ketch-banner,.fc-consent-root,#cmpbox,.evidon-banner,#tarteaucitronRoot,.iubenda-cs-container,"
           "[id*=cookie-banner i],[class*=cookie-banner i],[id*=cookiebanner i],[class*=cookiebanner i],[id*=cookie-consent i],[class*=cookie-consent i],"
           "[id*=cookieconsent i],[class*=cookieconsent i],[role=dialog][aria-label*=cookie i],[role=region][aria-label*=cookie i],[role=alertdialog][aria-label*=cookie i]")


def start(args):
    return subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=ENV, cwd=HOME, start_new_session=True)


def stop(p):
    try:
        os.killpg(p.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass


def end(p):
    """waits for the program: what it gave back, its memory in MB, its seconds of CPU"""
    _, st, ru = os.wait4(p.pid, 0)
    p.returncode = os.waitstatus_to_exitcode(st)
    return p.returncode, round(ru.ru_maxrss / 1024), round(ru.ru_utime + ru.ru_stime, 2)


def plain(raw):
    text = "\n".join(l[2:] if l.startswith("> ") else l for l in raw.split("\n"))
    return "\n".join(l for l in text.split("\n") if not l.startswith(s.NOISE + ("\u26a0 [nakedeye", "[nakedeye]")))


def load_nakedeye(url):
    t0 = time.time()
    p = start([nake])
    guard = threading.Timer(60, stop, [p])
    guard.start()

    def ask(c):
        try:
            if c:
                p.stdin.write((c + "\n").encode())
                p.stdin.flush()
        except OSError:
            return ""
        b = b""
        while not b.endswith(b"\n> "):
            x = os.read(p.stdout.fileno(), 65536)
            if not x:
                break
            b += x
        return b.decode("utf-8", "replace")

    ask("")
    r = ask("open " + url)
    first = time.time() - t0
    try:
        f = open("/proc/%d/stat" % p.pid).read().rsplit(")", 1)[1].split()
        cpu1 = (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")
    except OSError:
        cpu1 = 0
    early, was = "This is the page as it came" in r, r
    while "(…page continues" in r:
        r = ask("more")
        was += r
    done = was
    if early:
        r = ask("more")
        done += r
        while "(…page continues" in r:
            r = ask("more")
            done += r
    whole = time.time() - t0
    try:
        p.stdin.write(b"quit\n")
        p.stdin.close()
    except OSError:
        pass
    rc, mb, cpu = end(p)
    guard.cancel()
    text = plain(done)
    return {"rc": rc, "text": text, "first": plain(was), "chars": len(text), "s": round(first, 2), "done": round(whole, 2), "early": early, "mb": mb, "cpu": cpu, "cpu1": round(cpu1, 2)}


def load_blood(url):
    t0 = time.time()
    p = start([blood, "markdown", url])
    p.stdin.close()
    guard = threading.Timer(60, stop, [p])
    guard.start()
    raw = p.stdout.read().decode("utf-8", "replace")
    rc, mb, cpu = end(p)
    guard.cancel()
    return {"rc": rc, "text": LINK.sub("]", raw), "chars": len(raw), "s": round(time.time() - t0, 2), "mb": mb, "cpu": cpu}


def words(t):
    return set(s.WORD.findall(t.lower()))


def judge(c_status, c_text, rc, text):
    cw, nw = words(c_text), words(text)
    cover = len(cw & nw) / len(cw) if cw else 0.0
    if c_status >= 400 or c_text.startswith("ERROR") or len(cw) < 25 or (s.WALL.search(c_text[:2000]) and len(cw) < 150):
        v = "no-reference"
    elif rc != 0:
        v = "failed"
    elif s.WALL.search(text[:3000]) and cover < 0.5:
        v = "blocked"
    else:
        v = "good" if cover >= 0.8 else "partial" if cover >= 0.5 else "broken"
    return v, round(cover, 3)


# What innerText gives and nobody sees: see-through text, text clipped away or in a 1-pixel box (it is there for screen
# readers), text beside the page. Left out of what a browser has to show; the other count, with all of it, is kept too.
UNSEEN = """(() => { const no = [];
for (const e of document.querySelectorAll('body *')) { const s = getComputedStyle(e); if (s.display === 'none' || s.display === 'contents') continue;
const r = e.getBoundingClientRect(), box = s.display !== 'inline';
if (s.opacity === '0' || box && (/^rect\\((0|1)px,? (0|1)px,? (0|1)px,? (0|1)px\\)$/.test(s.clip) || /^inset\\((50|100)%/.test(s.clipPath) ||
(r.width <= 1 || r.height <= 1) && s.overflow !== 'visible' && s.position === 'absolute' || r.width > 0 && (r.right + scrollX <= 0 || r.bottom + scrollY <= 0))) no.push(e); }
no.forEach(e => e.style.setProperty('display', 'none', 'important')); return no.length; })()"""
ALL = {}


def reference(chrome, url):
    """the page's words in Chrome, without a cookie banner"""
    call = chrome.call

    def asked(method, params=None, **more):
        if method == "Runtime.evaluate":
            call(method, {"expression": "document.querySelectorAll(%s).forEach(e => { if (e !== document.body && e !== document.documentElement && (e.innerText || '').length < 6000) e.remove() })" % json.dumps(BANNERS)})
            ALL[url] = (call(method, {"expression": "document.body ? document.body.innerText : ''", "returnByValue": True}).get("result") or {}).get("value") or ""
            call(method, {"expression": UNSEEN})
        return call(method, params, **more) if params is not None else call(method, **more)

    chrome.call = asked
    try:
        return chrome.read(url)
    finally:
        chrome.call = call


NAMES = {"nakedeye": load_nakedeye, "blood": load_blood}
for name, binary in (("nakedeye", nake), ("blood", blood)):
    v = subprocess.run([binary, "--version" if name == "nakedeye" else "version"], capture_output=True, env=ENV, cwd=HOME).stdout.decode().strip()
    print(name, v, "| file", os.path.getsize(binary), "bytes", flush=True)
chrome = None
ONLY = os.environ.get("ONLY", "").split()  # (parts of addresses: only these sites)
for i, url in enumerate([u for u in s.SITES if not ONLY or any(o in u for o in ONLY)]):
    if i % shares != share:
        continue
    got = {n: [] for n in NAMES}
    for r in range(rounds):
        for name in list(NAMES) if (i + r) % 2 == 0 else list(NAMES)[::-1]:
            got[name].append(NAMES[name](url))
    for _ in range(4):
        try:
            if chrome is None:
                scratch = os.path.abspath(".chrome")
                os.makedirs(scratch, exist_ok=True)
                chrome = s.Chrome(s.find_chrome(None), scratch)
            c_status, _, c_text = reference(chrome, url)
            break
        except Exception as e:
            c_status, c_text = 0, "ERROR: %r" % e
            try:
                chrome.close()
            except Exception:
                pass
            chrome = None
            time.sleep(2)
    row = {"url": url, "i": i}
    for name in NAMES:
        g = got[name]
        judged = sorted((judge(c_status, c_text, n["rc"], n["text"]) + (k,) for k, n in enumerate(g)), key=lambda j: j[1])
        v, cover, k = judged[len(judged) // 2]
        everything = sorted((judge(c_status, ALL.get(url, c_text), n["rc"], n["text"]) for n in g), key=lambda j: j[1])[len(g) // 2]
        row[name] = {"va": everything[0], "ca": everything[1], "v": v, "c": cover, "cs": [j[1] for j in judged], "s": [x["s"] for x in g], "cpu": [x["cpu"] for x in g], "mb": max(x["mb"] for x in g), "chars": g[k]["chars"]}
        if name == "nakedeye":
            at = sorted(judge(c_status, c_text, n["rc"], n["first"]) for n in g)
            at.sort(key=lambda j: j[1])
            row[name].update(v1=at[len(at) // 2][0], c1=at[len(at) // 2][1], done=[x["done"] for x in g], cpu1=[x["cpu1"] for x in g], early=sum(x["early"] for x in g))
            if "good" not in (v, ) or at[len(at) // 2][0] != "good":
                cw, nw = words(c_text), words(g[k]["text"])
                row["missing"] = sorted(cw - nw)[:60]
                row["got"] = g[k]["text"][:700]
                row["chrome"] = c_text[:500]
    rows = row
    m = statistics.median
    n, b = row["nakedeye"], row["blood"]
    print("[%d] %-48s nakedeye %s %.0f%% %.1fs, done %s %.0f%% %.1fs cpu %.1f %dMB | blood %s %.0f%% %.1fs cpu %.1f %dMB" % (
        i, url[:48], n["v1"], 100 * n["c1"], m(n["s"]), n["v"], 100 * n["c"], m(n["done"]), m(n["cpu"]), n["mb"], b["v"], 100 * b["c"], m(b["s"]), m(b["cpu"]), b["mb"]), flush=True)
    print("ROW " + json.dumps(row), flush=True)
if chrome:
    chrome.close()
