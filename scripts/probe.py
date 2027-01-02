#!/usr/bin/env python3
"""Temporary: where nakedeye's time goes on the site-check list, and why some pages come out short."""
import collections, concurrent.futures, os, re, statistics, subprocess, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sitecheck as s

nake = os.path.abspath(sys.argv[1])
MISSED = [u for u in s.SITES if any(k in u for k in (
    "stackoverflow.com", "duckduckgo.com/?q", "search.brave", "atlassian.com/software/jira", "zoom.us", "docs.docker", "deepmind",
    "nike.com", "figma.com", "npr.org", "ndtv", "ycombinator.com/jobs", "nytimes", "cnn.com", "docs.aws", "bing.com", "pypi.org"))]


def run(url):
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        t0 = time.time()
        p = subprocess.Popen([nake], stdin=subprocess.PIPE, stdout=out, stderr=err, env=dict(os.environ, NAKEDEYE_DEBUG="1"))
        try:
            p.communicate(("open %s\n" % url + "more\n" * 40 + "quit\n").encode(), timeout=90)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()
        sec = time.time() - t0
        out.seek(0), err.seek(0)
        return url, sec, out.read().decode("utf-8", "replace"), err.read().decode("utf-8", "replace")


num = lambda pat, text: sum(int(x) for x in re.findall(pat, text))
rows, kept = [], {}
with concurrent.futures.ThreadPoolExecutor(2) as pool:
    for url, sec, out, err in pool.map(run, s.SITES):
        files_ms, asks_ms = num(r"of it (\d+) ms on files", err), num(r"ms on files and (\d+) ms", err)
        r = dict(url=url, all=sec * 1000, page=num(r"time: page (\d+)", err), scripts=num(r"time: scripts (\d+)", err), files=files_ms, asks=asks_ms,
                 nasks=num(r"on (\d+) requests", err), styles=num(r"styles (\d+) ms", err), reading=num(r"reading (\d+) ms", err),
                 failed=len(re.findall(r"net: .*file failed", err)), loads=len(re.findall(r"time: page", err)))
        r["cpu"] = r["scripts"] - files_ms - asks_ms
        rows.append(r)
        if url in MISSED:
            kept[url] = (out, err)
        print("%-46s all %6.0f  page %5d  files %5d (%d failed)  asks %5d (%d)  js %5d  styles %4d  reading %4d  loads %d" % (
            url.split("//")[1][:46], r["all"], r["page"], r["files"], r["failed"], r["asks"], r["nasks"], r["cpu"], r["styles"], r["reading"], r["loads"]), flush=True)
print("\nTOTALS over %d sites (ms)" % len(rows))
for k in ("all", "page", "files", "asks", "cpu", "styles", "reading"):
    v = [r[k] for r in rows]
    print("  %-8s sum %7.0f  median %6.0f  90th %6.0f" % (k, sum(v), statistics.median(v), sorted(v)[int(len(v) * .9)]))

chrome = s.Chrome(s.find_chrome(None), tempfile.mkdtemp())
for url, (out, err) in kept.items():
    try:
        status, _, text = chrome.read(url)
    except Exception as e:
        status, text = 0, "ERROR %r" % e
    cw, nw = collections.Counter(s.WORD.findall(text.lower())), set(s.WORD.findall(out.lower()))
    miss = [w for w, _ in cw.most_common() if w not in nw]
    print("\n" + "=" * 20, url, "| chrome status", status, "chars", len(text), "| ours chars", len(out), "| covered %.0f%%" % (100 * (1 - len(miss) / max(1, len(cw)))))
    print("missing:", " ".join(miss[:60]))
    print("chrome:", re.sub(r"\s+", " ", text)[:700])
    print("ours  :", re.sub(r"\s+", " ", out)[:900])
    seen = collections.Counter()
    lines = []
    for l in err.split("\n"):
        key = re.sub(r"\d+", "#", l)[:90]
        seen[key] += 1
        if l.strip() and seen[key] <= 2 and not l.startswith(("js: done ok=true",)):
            lines.append(l[:260])
    print("\n".join("   " + l for l in (lines if len(lines) < 90 else lines[:60] + ["   ..."] + lines[-30:])), flush=True)
chrome.close()
