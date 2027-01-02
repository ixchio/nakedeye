#!/usr/bin/env python3
"""Temporary: the released nakedeye and this build on a share of the site-check list, both against the same Chrome.

    python3 scripts/bench_old_new.py OLD_BIN NEW_BIN OUT SHARE SHARES
"""
import collections, concurrent.futures, json, os, re, signal, statistics, subprocess, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sitecheck as s

out, share, shares = sys.argv[3], int(sys.argv[4]), int(sys.argv[5])
BIN = {"new": os.path.abspath(sys.argv[2])}
os.makedirs(out, exist_ok=True)
HOME = tempfile.mkdtemp()
ENV = {"PATH": "/usr/bin:/bin", "HOME": HOME, "LANG": "C.UTF-8"}  # neither browser sees anything of the job
HIDDEN = "Text that is in the page code but a human would NOT see."


def run(args, stdin=b"", extra={}):
    """Run one browser: its status, output, seconds and peak memory (GNU time, so ours is not counted)."""
    with tempfile.TemporaryFile() as fin, tempfile.TemporaryFile() as fout, tempfile.TemporaryFile() as ferr, tempfile.NamedTemporaryFile("r") as peak:
        fin.write(stdin)
        fin.seek(0)
        t0 = time.time()
        p = subprocess.Popen(["/usr/bin/time", "-f", "%M %U %S", "-o", peak.name] + args, stdin=fin, stdout=fout,
                             stderr=ferr, env=dict(ENV, **extra), cwd=HOME, start_new_session=True)
        try:
            p.wait(timeout=90)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()
        sec = time.time() - t0
        fout.seek(0), ferr.seek(0)
        kb, us, sy = (peak.read().split() + ["0", "0", "0"])[-3:] if False else (peak.read().split()[-3:] + ["0", "0", "0"])[:3]
        ferr_text = ferr.read().decode("utf-8", "replace") + "\ncpu: %s %s\n" % (us, sy)
        return p.returncode, fout.read().decode("utf-8", "replace"), sec, int(kb) / 1024 if kb.isdigit() else 0, ferr_text


def load(name, url):
    rc, raw, sec, mb, err = run([BIN[name]], ("open %s\n" % url + "more\n" * 60 + "hidden\nquit\n").encode(), {"NAKEDEYE_DEBUG": "1"} if name == "new" else {})
    raw, _, hid = raw.partition(HIDDEN)
    text = "\n".join(l[2:] if l.startswith("> ") else l for l in raw.split("\n"))
    text = "\n".join(l for l in text.split("\n") if not l.startswith(s.NOISE + ("\u26a0 [nakedeye",)))
    return {"rc": rc, "text": text, "raw": raw, "chars": len(text), "seconds": sec, "mb": mb, "warned": "\u26a0" in raw, "hidden": hid, "err": err}


def both(i, url):
    order = ("new",)
    return {name: load(name, url) for name in order}


def judge(c_status, c_text, n):
    cw, nw = set(s.WORD.findall(c_text.lower())), set(s.WORD.findall(n["text"].lower()))
    cover = len(cw & nw) / len(cw) if cw else 0.0
    unseen = len(nw - cw) / len(nw) if nw else 0.0
    if c_status >= 400 or c_text.startswith("ERROR") or len(cw) < 25 or (s.WALL.search(c_text[:2000]) and len(cw) < 150):
        v = "no-reference"
    elif n["rc"] != 0:
        v = "failed"
    elif s.WALL.search(n["text"][:3000]) and cover < 0.5:
        v = "blocked"
    else:
        v = "good" if cover >= 0.8 else "partial" if cover >= 0.5 else "broken"
    return v, cover, unseen


NAMES = ("new",)
sites, rows = s.SITES[share::shares], []
for name, binary in BIN.items():
    print(name, run([binary, "--version"])[1].strip(), "| file", os.path.getsize(binary), "bytes", flush=True)


def start_chrome():
    for _ in range(5):
        try:
            scratch = os.path.abspath(".chrome")  # outside the uploaded folder
            os.makedirs(scratch, exist_ok=True)
            return s.Chrome(s.find_chrome(None), scratch)
        except Exception as e:
            print("chrome did not start (%r), trying again" % e, flush=True)
            time.sleep(5)
    sys.exit("chrome would not start")


why = []
chrome = start_chrome()  # before the others start, on an idle machine
pool = concurrent.futures.ThreadPoolExecutor(1)
jobs = [pool.submit(both, i, u) for i, u in enumerate(sites)]
num = lambda pat, text: sum(int(x) for x in re.findall(pat, text))
for i, url in enumerate(sites):
    try:
        c_status, _, c_text = chrome.read(url)
    except Exception as e:
        c_status, c_text = 0, "ERROR: %r" % e
        chrome.close()
        chrome = start_chrome()
    got = jobs[i].result()
    row = {"url": url}
    for name in NAMES:
        n = got[name]
        v, cover, unseen = judge(c_status, c_text, n)
        row[name] = {"verdict": v, "cover": round(cover, 3), "unseen": round(unseen, 3), "rc": n["rc"], "chars": n["chars"],
                     "seconds": round(n["seconds"], 2), "mb": round(n["mb"], 1), "warned": n["warned"]}
    e = got["new"]["err"]
    files_ms, asks_ms = num(r"of it (\d+) ms on files", e), num(r"ms on files and (\d+) ms", e)
    settled = re.findall(r"time: settled (\d+) ms, (\d+) turns; last change after (\d+) ms, page time (-?\d+) ms", e)
    row["time"] = {"page": num(r"time: page (\d+)", e), "files": files_ms, "asks": asks_ms, "nasks": num(r"on (\d+) requests", e),
                   "cpu": num(r"time: scripts (\d+)", e) - files_ms - asks_ms, "styles": num(r"styles (\d+) ms", e), "reading": num(r"reading (\d+) ms", e),
                   "settled": [list(map(int, x)) for x in settled]}
    ev, last = [], None
    for m in re.finditer(r"^(shown|settle): (\d+) ?(\d*)", e, re.M):
        t, n = int(m[2]), int(m[3] or -1)
        if m[1] == "shown" and ev and ev[-1][1] >= 0 and t - ev[-1][0] < 15:
            ev[-1] = [ev[-1][0], n]
        else:
            ev.append([t, n])
    row["shown"] = ev
    row["nets"] = [[int(m[1]), int(m[2]), m[3][:4], int(m[5] or 0), re.sub(r"^https?://", "", m[6])[:60]] for m in re.finditer(r"^net: (\d+)-(\d+) (\S+) (\S+) (?:(\d+) bytes )?(\S+)", e, re.M)]
    row["cpu"] = (re.findall(r"^cpu: (.*)", e, re.M) or [""])[-1]
    rows.append(row)
    print("[%d/%d] %-52s " % (i + 1, len(sites), url[:52]) + "  ".join("%s %s %.0f%% %.1fs %.0fMB" % (
        k, row[k]["verdict"], 100 * row[k]["cover"], row[k]["seconds"], row[k]["mb"]) for k in NAMES) + "  | " + json.dumps(row["time"]) + " cpu " + row["cpu"], flush=True)
    if row["new"]["verdict"] in ("broken", "partial", "failed", "blocked"):
        cw, nw = collections.Counter(s.WORD.findall(c_text.lower())), set(s.WORD.findall(got["new"]["text"].lower()))
        hw = set(s.WORD.findall(got["new"]["hidden"].lower()))
        miss = [w for w, _ in cw.most_common() if w not in nw]
        reasons = collections.Counter(re.findall(r"^\d+\. \[([^\]]+)\]", got["new"]["hidden"], re.M))
        why.append("\n%s %s %s %.0f%% (old %.0f%%) chrome %d chars, ours %d\n  missing %d, of them %d in the hidden list %s\n  words: %s\n  chrome: %s\n  ours: %s\n  hidden: %s\n  notes: %s" % (
            "=" * 12, url, row["new"]["verdict"], 100 * row["new"]["cover"], 0, len(c_text), got["new"]["chars"], len(miss), sum(w in hw for w in miss), dict(reasons),
            " ".join(miss[:50]), re.sub(r"\s+", " ", c_text)[:500], re.sub(r"\s+", " ", got["new"]["text"])[:500],
            re.sub(r"\s+", " ", got["new"]["hidden"])[100:900],
            "\n         ".join([l[:420] for l in e.split("\n") if re.search(r"js errors|unhandled|failed|text after|sent us|did not|time:|^js: [^rd]", l)][:22])))
chrome.close()
json.dump(rows, open(os.path.join(out, "results-%d.json" % share), "w"), indent=1)
print("\n".join(why))
print("\nJSON " + json.dumps(rows, separators=(",", ":")))
