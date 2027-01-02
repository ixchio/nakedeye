#!/usr/bin/env python3
"""nakedeye and Blood Browser on the same real sites, in turns, on the same machine, measured against Chrome.

    python3 scripts/compare.py NAKEDEYE BLOOD                 # all 110 sites, three visits each: a few hours
    python3 scripts/compare.py NAKEDEYE BLOOD --share 0/8     # one eighth of them, for eight machines at once
    python3 scripts/compare.py NAKEDEYE BLOOD --only nike     # the sites with "nike" in their address
    python3 scripts/compare.py --sum LOG...                   # adds up what these runs printed

What a browser has to bring: Chrome opens every page twice, before and after the two had their turns. The words that a
person can see on both visits count (pages show other videos, offers and ads each time), cookie banners don't.
"good" is 80% of these words or more, "partial" half or more. Sites that Chrome can't read from here count for nobody.

Every visit starts the program anew, with an empty environment. The middle one of the three visits counts. nakedeye is
timed twice: when its first answer is there, and when the page's scripts are done. Blood Browser is someone else's
program: get it from npm (@context-dot-dev/blood-browser-linux-x64) and run it where there is nothing to steal.
"""
import argparse, json, os, re, signal, statistics, subprocess, sys, tempfile, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sitecheck

LINK = re.compile(r"\]\((?:[^()\s]|\([^()\s]*\))*(?:\s+\"[^\"]*\")?\)")  # the addresses in Markdown are not page words
BANNERS = ("#onetrust-consent-sdk,#onetrust-banner-sdk,#CybotCookiebotDialog,#usercentrics-root,#usercentrics-cmp-ui,.truste_overlay,.truste_box_overlay,"
           "#truste-consent-track,#consent_blackbar,.qc-cmp2-container,#didomi-host,[id^=sp_message_container],.osano-cm-window,#cookiescript_injected,"
           ".cc-window,#transcend-consent-manager,#ketch-banner,.fc-consent-root,#cmpbox,.evidon-banner,#tarteaucitronRoot,.iubenda-cs-container,"
           "[id*=cookie-banner i],[class*=cookie-banner i],[id*=cookiebanner i],[class*=cookiebanner i],[id*=cookie-consent i],[class*=cookie-consent i],"
           "[id*=cookieconsent i],[class*=cookieconsent i],[role=dialog][aria-label*=cookie i],[role=region][aria-label*=cookie i],[role=alertdialog][aria-label*=cookie i]")
# What innerText gives and nobody sees: see-through text, text clipped away or in a one-pixel box (it is there for
# screen readers), text beside the page.
TIDY = """(() => { for (const e of document.querySelectorAll(BANNERS)) if (e !== document.body && e !== document.documentElement && (e.innerText || '').length < 6000) e.remove();
const no = [];
for (const e of document.querySelectorAll('body *')) { const s = getComputedStyle(e); if (s.display === 'none' || s.display === 'contents') continue;
const r = e.getBoundingClientRect(), box = s.display !== 'inline';
if (s.opacity === '0' || box && (/^rect\\((0|1)px,? (0|1)px,? (0|1)px,? (0|1)px\\)$/.test(s.clip) || /^inset\\((50|100)%/.test(s.clipPath) ||
(r.width <= 1 || r.height <= 1) && s.overflow !== 'visible' && s.position === 'absolute' || r.width > 0 && (r.right + scrollX <= 0 || r.bottom + scrollY <= 0))) no.push(e); }
no.forEach(e => e.style.setProperty('display', 'none', 'important')); })()""".replace("BANNERS", json.dumps(BANNERS))
middle = statistics.median


# ---------------------------------------------------------------- the two browsers
def start(args):
    home = tempfile.gettempdir()
    return subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, cwd=home,
                            env={"PATH": "/usr/bin:/bin", "HOME": home, "LANG": "C.UTF-8"}, start_new_session=True)


def stop(p):
    try:
        os.killpg(p.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass


def end(p):
    """Waits for the program: what it gave back, its memory in MB, its seconds of processor time."""
    _, status, used = os.wait4(p.pid, 0)
    p.returncode = os.waitstatus_to_exitcode(status)
    return p.returncode, round(used.ru_maxrss / (1 << 20 if sys.platform == "darwin" else 1 << 10)), round(used.ru_utime + used.ru_stime, 2)


def nakedeye(binary, url):
    """Opens the page and turns it to its end, as an agent would."""
    t0 = time.time()
    p = start([binary])
    guard = threading.Timer(60, stop, [p])
    guard.start()

    def ask(command):
        try:
            p.stdin.write(command.encode())
            p.stdin.flush()
        except OSError:
            return ""
        out = b""
        while not out.endswith(b"\n> "):
            more = os.read(p.stdout.fileno(), 65536)
            if not more:
                break
            out += more
        return out.decode("utf-8", "replace")

    def to_the_end(answer):
        out = answer
        while "(…page continues" in answer:
            answer = ask("more\n")
            out += answer
        return out

    ask("")
    answer = ask(f"open {url}\n")
    at_first = time.time() - t0
    first = to_the_end(answer)
    early = "This is the page as it came" in answer
    whole = first + to_the_end(ask("more\n")) if early else first
    done = time.time() - t0
    try:
        p.stdin.write(b"quit\n")
        p.stdin.close()
    except OSError:
        pass
    code, mb, cpu = end(p)
    guard.cancel()
    return {"code": code, "first": plain(first), "text": plain(whole), "s": round(at_first, 2), "done": round(done, 2), "early": early, "mb": mb, "cpu": cpu}


def plain(out):
    """The page's own text, without what nakedeye says about it."""
    lines = [l[2:] if l.startswith("> ") else l for l in out.split("\n")]
    return "\n".join(l for l in lines if not l.startswith(sitecheck.NOISE + ("\u26a0 [nakedeye",)))


def blood(binary, url):
    t0 = time.time()
    p = start([binary, "markdown", url])
    p.stdin.close()
    guard = threading.Timer(60, stop, [p])
    guard.start()
    text = p.stdout.read().decode("utf-8", "replace")
    code, mb, cpu = end(p)
    guard.cancel()
    return {"code": code, "text": text, "s": round(time.time() - t0, 2), "mb": mb, "cpu": cpu}


# ---------------------------------------------------------------- Chrome, and what counts
class Reference:
    def __init__(self):
        self.chrome = None

    def read(self, url):
        """(status, the text a person sees), or a status of 0."""
        for _ in range(3):
            try:
                if not self.chrome:
                    os.makedirs(".chrome", exist_ok=True)
                    self.chrome = sitecheck.Chrome(sitecheck.find_chrome(None), os.path.abspath(".chrome"))
                    call = self.chrome.call

                    def tidied(method, params=None, **more):
                        if method == "Runtime.evaluate":
                            call(method, {"expression": TIDY})
                        return call(method, params, **more)
                    self.chrome.call = tidied
                status, _, text = self.chrome.read(url)
                return (0 if text.startswith("ERROR") else status), text
            except Exception as e:
                text = repr(e)
                self.close()
                time.sleep(2)
        return 0, text

    def close(self):
        if self.chrome:
            self.chrome.close()
        self.chrome = None


def words(text):
    return set(sitecheck.WORD.findall(text.lower()))


def wanted(visits):
    """The words that a browser has to bring. None: Chrome saw no page that says anything."""
    seen = []
    for status, text in visits:
        w = words(text)
        if 0 < status < 400 and len(w) >= 25 and not (len(w) < 150 and sitecheck.WALL.search(text[:2000])):
            seen.append(w)
    both = set.intersection(*seen) if seen else set()
    return both if len(both) >= 25 else seen[0] if seen else None


def judge(want, visit, text):
    share = len(want & words(text)) / len(want)
    if visit["code"] != 0:
        return "failed", share
    if share < 0.5 and sitecheck.WALL.search(text[:3000]):
        return "blocked", share
    return ("good" if share >= 0.8 else "partial" if share >= 0.5 else "broken"), share


def measure(want, visits, read):
    """The middle visit: its verdict, its share of the words, and which one it was."""
    judged = sorted([judge(want, v, read(v)) + (i,) for i, v in enumerate(visits)], key=lambda j: j[1])
    verdict, share, i = judged[len(judged) // 2]
    return verdict, round(share, 3), i


def compare(a):
    at, shares = map(int, a.share.split("/"))
    browsers = {"nakedeye": lambda u: nakedeye(a.nakedeye, u), "blood": lambda u: blood(a.blood, u)}
    for name, path, flag in (("nakedeye", a.nakedeye, "--version"), ("blood", a.blood, "version")):
        version = subprocess.run([path, flag], capture_output=True, env={"HOME": tempfile.gettempdir()}).stdout.decode().strip()
        print(f"{name}: {version}, {os.path.getsize(path):,} bytes", flush=True)
    reference = Reference()
    sites = [u for u in sitecheck.SITES if not a.only or any(o in u for o in a.only)]
    for i, url in enumerate(sites):
        if i % shares != at:
            continue
        seen, got = [reference.read(url)], {n: [] for n in browsers}
        for r in range(a.rounds):
            for name in list(browsers)[:: 1 if (i + r) % 2 == 0 else -1]:
                got[name].append(browsers[name](url))
        seen.append(reference.read(url))
        want = wanted(seen)
        row = {"url": url, "i": i, "words": want and len(want)}
        for name, visits in got.items():
            r = {k: [v[k] for v in visits] for k in visits[0] if k not in ("text", "first", "code")}
            if want:
                read = (lambda v: LINK.sub("]", v["text"])) if name == "blood" else (lambda v: v["text"])
                r["verdict"], r["share"], n = measure(want, visits, read)
                r["chars"] = len(visits[n]["text"])
                if name == "nakedeye":
                    r["verdict1"], r["share1"], _ = measure(want, visits, lambda v: v["first"])
                # (as a check, what Chrome's first visit alone would have said)
                alone = wanted(seen[:1])
                r["alone"] = measure(alone, visits, read)[:2] if alone else None
                if r["verdict"] != "good":
                    r["missing"], r["began"] = sorted(want - words(read(visits[n])))[:60], visits[n]["text"][:500]
            row[name] = r
        print("ROW " + json.dumps(row), flush=True)
    reference.close()


# ---------------------------------------------------------------- adding up
def add_up(logs):
    rows = {}
    for log in logs:
        for m in re.finditer(r"ROW (\{.*\})\s*$", open(log, errors="replace").read(), re.M):
            row = json.loads(m[1])
            rows[row["url"]] = row
    rows = sorted(rows.values(), key=lambda r: r["i"])
    counted = [r for r in rows if r["words"]]
    print(f"{len(rows)} sites, {len(counted)} that Chrome could read from there\n")
    faces = {"nakedeye, first answer": ("nakedeye", "verdict1", "share1", "s"), "nakedeye, scripts done": ("nakedeye", "verdict", "share", "done"), "Blood Browser": ("blood", "verdict", "share", "s")}
    kinds = ("good", "partial", "broken", "blocked", "failed")
    print("| | " + " | ".join(kinds) + " | words, typical | seconds, typical | average | slowest tenth | memory, typical | most | characters |")
    print("|" + "---|" * (len(kinds) + 8))
    for face, (name, verdict, share, seconds) in faces.items():
        r = [x[name] for x in counted]
        t = sorted(middle(x[seconds]) for x in r)
        print(f"| {face} | " + " | ".join(str(sum(x[verdict] == k for x in r)) for k in kinds) +
              f" | {100 * middle(x[share] for x in r):.0f}% | {middle(t):.2f} | {statistics.mean(t):.2f} | {t[int(len(t) * .9)]:.2f} | {middle(max(x['mb']) for x in r):.0f} MB | {max(max(x['mb']) for x in r)} MB | {middle(x['chars'] for x in r):.0f} |")
    for what, seconds in (("first answer", "s"), ("finished page", "done")):
        print(f"\nnakedeye's {what} came before Blood's page on {sum(middle(r['nakedeye'][seconds]) < middle(r['blood']['s']) for r in counted)} of {len(counted)} sites.", end="")
    print("\n")
    for r in rows:
        n, b = r["nakedeye"], r["blood"]
        line = f"{r['url'].split('//')[1][:44]:44} {middle(n['s']):5.1f} s {middle(n['done']):5.1f} s {max(n['mb']):4} MB | {middle(b['s']):5.1f} s {max(b['mb']):4} MB"
        print(line + (f" | {n['verdict1']} {100 * n['share1']:.0f}%, {n['verdict']} {100 * n['share']:.0f}% | {b['verdict']} {100 * b['share']:.0f}%" if r["words"] else " | Chrome saw no page"))


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("nakedeye", nargs="?")
    ap.add_argument("blood", nargs="?")
    ap.add_argument("--share", default="0/1", help="which part of the sites: 0/8 is the first of eight")
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--only", nargs="+", help="only sites with one of these in their address")
    ap.add_argument("--sum", nargs="+", metavar="LOG", help="add up what earlier runs printed")
    a = ap.parse_args()
    if a.sum:
        add_up(a.sum)
    elif a.nakedeye and a.blood:
        a.nakedeye, a.blood = os.path.abspath(a.nakedeye), os.path.abspath(a.blood)
        compare(a)
    else:
        ap.print_help()
