#!/usr/bin/env python3
"""Temporary: a few sites that took longer on the new build, old and new built the same way, four rounds each."""
import os, re, signal, statistics, subprocess, sys, tempfile, time

BIN = {"old": os.path.abspath(sys.argv[1]), "new": os.path.abspath(sys.argv[2])}
SITES = ["https://www.britannica.com/biography/Alan-Turing", "https://weather.com/weather/today", "https://www.airbnb.com/",
         "https://www.ikea.com/us/en/cat/desks-20649/", "https://crates.io/crates/serde", "https://search.brave.com/search?q=rust+programming",
         "https://wellfound.com/jobs", "https://linear.app/"]
WORD = re.compile(r"[^\W\d_]{4,}")
HOME = tempfile.mkdtemp()


def run(binary, url, debug=False):
    env = {"PATH": "/usr/bin:/bin", "HOME": HOME, "LANG": "C.UTF-8"}
    if debug:
        env["NAKEDEYE_DEBUG"] = "1"
    with tempfile.TemporaryFile() as fin, tempfile.TemporaryFile() as fout, tempfile.TemporaryFile() as ferr, tempfile.NamedTemporaryFile("r") as peak:
        fin.write(("open %s\nquit\n" % url).encode())
        fin.seek(0)
        t0 = time.time()
        p = subprocess.Popen(["/usr/bin/time", "-f", "%M", "-o", peak.name, binary], stdin=fin, stdout=fout, stderr=ferr,
                             env=env, cwd=HOME, start_new_session=True)
        try:
            p.wait(timeout=90)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()
        sec = time.time() - t0
        fout.seek(0)
        ferr.seek(0)
        kb = (peak.read().split() or ["0"])[-1]
        return sec, int(kb) / 1024 if kb.isdigit() else 0, fout.read().decode("utf-8", "replace"), ferr.read().decode("utf-8", "replace")


for url in SITES:
    got = {"old": [], "new": []}
    for r in range(4):
        for name in (("old", "new") if r % 2 == 0 else ("new", "old")):
            got[name].append(run(BIN[name], url))
    print("\n" + url)
    for name, v in got.items():
        print("  %s  seconds %s | median %.1fs %.0fMB | words %s" % (name, " ".join("%.1f" % x[0] for x in v),
              statistics.median(x[0] for x in v), statistics.median(x[1] for x in v), " ".join(str(len(set(WORD.findall(x[2].lower())))) for x in v)))
    for name in ("old", "new"):
        err = run(BIN[name], url, debug=True)[3]
        moves = [l[:160] for l in err.split("\n") if l.startswith("js: the page sent us on")]
        print("  %s scripts run %d, failed %d, moves %d %s" % (name, err.count("js: run "), err.count("js: done ok=false"), len(moves), moves[:4]))
