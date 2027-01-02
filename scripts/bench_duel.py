#!/usr/bin/env python3
"""Temporary: nakedeye and Blood Browser on the site-check list, one at a time, three visits each, against the same Chrome.

    python3 scripts/bench_duel.py BLOOD_BIN NAKEDEYE_BIN SHARE SHARES [ROUNDS]
"""
import json, os, re, signal, statistics, subprocess, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sitecheck as s

blood, nake, share, shares = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
rounds = int(sys.argv[5]) if len(sys.argv) > 5 else 3
HOME = tempfile.mkdtemp()
ENV = {"PATH": "/usr/bin:/bin", "HOME": HOME, "LANG": "C.UTF-8"}  # neither browser sees anything of the job
LINK = re.compile(r"\]\((?:[^()\s]|\([^()\s]*\))*(?:\s+\"[^\"]*\")?\)")  # addresses are not page words


def run(args, stdin=b""):
    with tempfile.TemporaryFile() as fin, tempfile.TemporaryFile() as fout, tempfile.NamedTemporaryFile("r") as peak:
        fin.write(stdin)
        fin.seek(0)
        t0 = time.time()
        p = subprocess.Popen(["/usr/bin/time", "-f", "%M %U %S", "-o", peak.name] + args, stdin=fin, stdout=fout,
                             stderr=subprocess.DEVNULL, env=ENV, cwd=HOME, start_new_session=True)
        try:
            p.wait(timeout=60)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()
        sec = time.time() - t0
        fout.seek(0)
        try:
            kb, user, system = peak.read().split("\n")[-2].split()[-3:]
            kb, cpu = int(kb), float(user) + float(system)
        except Exception:
            kb, cpu = 0, 0.0
        return p.returncode, fout.read().decode("utf-8", "replace"), sec, kb / 1024, cpu


def load(name, url):
    if name == "nakedeye":
        rc, raw, sec, mb, cpu = run([nake], ("open %s\n" % url + "more\n" * 60 + "quit\n").encode())
        text = "\n".join(l[2:] if l.startswith("> ") else l for l in raw.split("\n"))
        text = "\n".join(l for l in text.split("\n") if not l.startswith(s.NOISE + ("\u26a0 [nakedeye",)))
        return {"rc": rc, "text": text, "raw": raw, "chars": len(text), "s": round(sec, 2), "mb": round(mb), "cpu": round(cpu, 2)}
    rc, raw, sec, mb, cpu = run([blood, "markdown", url])
    return {"rc": rc, "text": LINK.sub("]", raw), "raw": raw, "chars": len(raw), "s": round(sec, 2), "mb": round(mb), "cpu": round(cpu, 2)}


def words(t):
    return set(s.WORD.findall(t.lower()))


def judge(c_status, c_text, n):
    cw, nw = words(c_text), words(n["text"])
    cover = len(cw & nw) / len(cw) if cw else 0.0
    if c_status >= 400 or c_text.startswith("ERROR") or len(cw) < 25 or (s.WALL.search(c_text[:2000]) and len(cw) < 150):
        v = "no-reference"
    elif n["rc"] != 0:
        v = "failed"
    elif s.WALL.search(n["text"][:3000]) and cover < 0.5:
        v = "blocked"
    else:
        v = "good" if cover >= 0.8 else "partial" if cover >= 0.5 else "broken"
    return v, round(cover, 3)


NAMES = ("nakedeye", "blood")
rows = []
for name, binary in (("nakedeye", nake), ("blood", blood)):
    print(name, run([binary, "--version" if name == "nakedeye" else "version"])[1].strip(), "| file", os.path.getsize(binary), "bytes", flush=True)
chrome = None
for i, url in enumerate(s.SITES):
    if i % shares != share:
        continue
    got = {n: [] for n in NAMES}
    for r in range(rounds):
        for name in NAMES if (i + r) % 2 == 0 else NAMES[::-1]:
            got[name].append(load(name, url))
    for _ in range(4):
        try:
            if chrome is None:
                scratch = os.path.abspath(".chrome")
                os.makedirs(scratch, exist_ok=True)
                chrome = s.Chrome(s.find_chrome(None), scratch)
            c_status, _, c_text = chrome.read(url)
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
        judged = sorted((judge(c_status, c_text, n) + (k,) for k, n in enumerate(got[name])), key=lambda j: j[1])
        v, cover, k = judged[len(judged) // 2]
        g = got[name]
        row[name] = {"v": v, "c": cover, "cs": [j[1] for j in judged], "s": [x["s"] for x in g], "cpu": [x["cpu"] for x in g],
                     "mb": max(x["mb"] for x in g), "chars": g[k]["chars"]}
        if name == "nakedeye" and v not in ("good",):
            cw, nw = words(c_text), words(g[k]["text"])
            row["missing"] = sorted(cw - nw)[:60]
            row["got"] = g[k]["text"][:700]
            row["chrome"] = c_text[:500]
    rows.append(row)
    print("[%d] %-50s " % (i, url[:50]) + "  ".join("%s %s %.0f%% %.1fs cpu %.1f %.0fMB" % (
        k, row[k]["v"], 100 * row[k]["c"], statistics.median(row[k]["s"]), statistics.median(row[k]["cpu"]), row[k]["mb"]) for k in NAMES), flush=True)
if chrome:
    chrome.close()
for r in rows:
    print("Z ROW " + json.dumps(r), flush=True)
