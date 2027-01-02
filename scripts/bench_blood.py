#!/usr/bin/env python3
"""Temporary: nakedeye and Blood Browser on the site-check list, both against the same Chrome.

    python3 scripts/bench_blood.py BLOOD_BIN NAKEDEYE_BIN OUT
"""
import concurrent.futures, json, os, re, signal, statistics, subprocess, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sitecheck as s

blood, nake, out = sys.argv[1], sys.argv[2], sys.argv[3]
os.makedirs(os.path.join(out, "pages"), exist_ok=True)
HOME = tempfile.mkdtemp()
ENV = {"PATH": "/usr/bin:/bin", "HOME": HOME, "LANG": "C.UTF-8"}  # neither browser sees anything of the job
LINK = re.compile(r"\]\((?:[^()\s]|\([^()\s]*\))*(?:\s+\"[^\"]*\")?\)")  # addresses are not page words


def run(args, stdin=b""):
    """Run one browser: its status, output, seconds and peak memory (GNU time, so ours is not counted)."""
    with tempfile.TemporaryFile() as fin, tempfile.TemporaryFile() as fout, tempfile.NamedTemporaryFile("r") as peak:
        fin.write(stdin)
        fin.seek(0)
        t0 = time.time()
        p = subprocess.Popen(["/usr/bin/time", "-f", "%M", "-o", peak.name] + args, stdin=fin, stdout=fout,
                             stderr=subprocess.DEVNULL, env=ENV, cwd=HOME, start_new_session=True)
        try:
            p.wait(timeout=90)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()
        sec = time.time() - t0
        fout.seek(0)
        kb = (peak.read().split() or ["0"])[-1]
        return p.returncode, fout.read().decode("utf-8", "replace"), sec, int(kb) / 1024 if kb.isdigit() else 0


def load(name, url):
    if name == "nakedeye":
        rc, raw, sec, mb = run([nake], ("open %s\n" % url + "more\n" * 60 + "quit\n").encode())
        text = "\n".join(l[2:] if l.startswith("> ") else l for l in raw.split("\n"))
        text = "\n".join(l for l in text.split("\n") if not l.startswith(s.NOISE + ("\u26a0 [nakedeye",)))
        return {"rc": rc, "text": text, "raw": raw, "chars": len(text), "seconds": sec, "mb": mb, "warned": "\u26a0" in raw}
    rc, raw, sec, mb = run([blood, "markdown", url])
    return {"rc": rc, "text": LINK.sub("]", raw), "raw": raw, "chars": len(raw), "seconds": sec, "mb": mb, "warned": False}


def both(i, url):
    order = ("nakedeye", "blood") if i % 2 == 0 else ("blood", "nakedeye")  # take turns at going first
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


NAMES = ("nakedeye", "blood")
sites, rows = s.SITES, []
for name, binary in (("nakedeye", nake), ("blood", blood)):
    print(name, run([binary, "--version" if name == "nakedeye" else "version"])[1].strip(), "| file", os.path.getsize(binary), "bytes", flush=True)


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


chrome, used = start_chrome(), 0  # before the others start, on an idle machine
pool = concurrent.futures.ThreadPoolExecutor(2)
jobs = [pool.submit(both, i, u) for i, u in enumerate(sites)]
for i, url in enumerate(sites):
    if used >= 25:
        chrome.close()
        chrome, used = start_chrome(), 0
    used += 1
    try:
        c_status, _, c_text = chrome.read(url)
    except Exception as e:
        c_status, c_text, used = 0, "ERROR: %r" % e, 25
    got = jobs[i].result()
    row = {"url": url}
    slug = "%03d-" % i + re.sub(r"\W+", "-", url.split("//")[1])[:50]
    for name in NAMES:
        n = got[name]
        v, cover, unseen = judge(c_status, c_text, n)
        row[name] = {"verdict": v, "cover": round(cover, 3), "unseen": round(unseen, 3), "rc": n["rc"], "chars": n["chars"],
                     "seconds": round(n["seconds"], 2), "mb": round(n["mb"], 1), "warned": n["warned"]}
        open(os.path.join(out, "pages", slug + "." + name + ".txt"), "w").write(n["raw"])
    open(os.path.join(out, "pages", slug + ".chrome.txt"), "w").write(c_text)
    rows.append(row)
    print("[%d/%d] %-52s " % (i + 1, len(sites), url[:52]) + "  ".join("%s %s %.0f%% %.1fs %.0fMB" % (
        k, row[k]["verdict"], 100 * row[k]["cover"], row[k]["seconds"], row[k]["mb"]) for k in NAMES), flush=True)
chrome.close()
json.dump(rows, open(os.path.join(out, "results.json"), "w"), indent=1)

ref = [r for r in rows if r["nakedeye"]["verdict"] != "no-reference"]
print("\nSUMMARY: %d of %d sites had a Chrome reference" % (len(ref), len(rows)))
for k in NAMES:
    v = [r[k] for r in ref]
    count = {x: sum(y["verdict"] == x for y in v) for x in ("good", "partial", "broken", "blocked", "failed")}
    med = lambda key: statistics.median(y[key] for y in v)
    print("%-9s good %d of %d | %s | median covered %.0f%% | mean covered %.0f%% | median seconds %.1f | median peak MB %.0f | max MB %.0f | median output chars %d | words not on screen (median) %.0f%% | pages warned %d" % (
        k, count["good"], len(v), " ".join("%s %d" % kv for kv in count.items()), 100 * med("cover"),
        100 * statistics.mean(y["cover"] for y in v), med("seconds"), med("mb"), max(y["mb"] for y in v), med("chars"), 100 * med("unseen"),
        sum(y["warned"] for y in v)))
for a, b in (NAMES, NAMES[::-1]):
    wins = [r for r in ref if r[a]["cover"] - r[b]["cover"] >= 0.2]
    print("\n%s reads clearly more (20+ points) on %d:" % (a, len(wins)))
    for r in sorted(wins, key=lambda r: r[b]["cover"] - r[a]["cover"]):
        print("   %3.0f%% vs %3.0f%%  %s  (%s: %s)" % (100 * r[a]["cover"], 100 * r[b]["cover"], r["url"][:70], b, r[b]["verdict"]))
