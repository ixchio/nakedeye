#!/usr/bin/env python3
"""Temporary: which page-model code is slow on script-heavy sites, and what is missing on the sites we read badly."""
import collections, concurrent.futures, os, re, subprocess, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sitecheck as s

nake = os.path.abspath(sys.argv[1])
lean = [l.strip() for l in open("src/dom.js")]
lean = [l for l in lean if l and not l.startswith("//")]
HEAVY = [u for u in s.SITES if any(k in u for k in ("walmart", "wired", "zoom.us", "nytimes", "apnews", "nike.com", "openai.com/", "cnn.com", "weather.com", "gitlab.com",
    "theverge", "mongodb", "medium.com", "atlassian", "theguardian", "dev.to", "www.anthropic", "irs.gov", "flipkart", "fly.io", "kubernetes", "notion", "slack.com",
    "airbnb", "bbc.com", "linear.app", "wikipedia", "hub.docker", "microsoft.com/en-us/", "github.com/micro", "youtube", "imdb"))]
MISSED = [u for u in s.SITES if any(k in u for k in ("search.brave", "atlassian.com/software/jira", "zoom.us", "deepmind", "nike.com", "figma.com", "nytimes", "docs.aws", "pypi.org"))]


def run(url, var, cmds):
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        p = subprocess.Popen([nake], stdin=subprocess.PIPE, stdout=out, stderr=err, env=dict(os.environ, **{var: "1"}))
        try:
            p.communicate(("open %s\n" % url + cmds + "quit\n").encode(), timeout=90)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()
        out.seek(0), err.seek(0)
        return out.read().decode("utf-8", "replace"), err.read().decode("utf-8", "replace")


name = lambda f: re.sub(r"https?://[^ ]*/", "", f)[3:90]


def line(k):
    m = re.search(r"eval_script:(\d+)", k)
    return "   " + lean[int(m.group(1)) - 1][:110] if m and int(m.group(1)) <= len(lean) else ""


def profile(url):
    _, err = run(url, "NAKEDEYE_PROFILE", "")
    top, entry, n, ours = collections.Counter(), collections.Counter(), 0, 0
    for l in err.split("\n"):
        if not l.startswith("STACK "):
            continue
        fr = [f.strip() for f in l[6:].split("|") if f.strip() and "__stackfn" not in f]
        if not fr:
            continue
        n += 1
        top[name(fr[0])] += 1
        dom = [f for f in fr if "eval_script" in f]
        if dom:
            ours += 1
            entry[name(dom[-1])] += 1
    o = ["\n## %s: %d samples, %.0f%% in our page model" % (url, n, 100 * ours / max(1, n))]
    for title, c in (("running", top), ("entered our code at", entry)):
        o.append("  " + title)
        o += ["    %5.1f%% %s%s" % (100 * v / n, k, line(k)) for k, v in c.most_common(9)]
    return url, n, top, entry, "\n".join(o)


T, E, N = collections.Counter(), collections.Counter(), 0
with concurrent.futures.ThreadPoolExecutor(3) as pool:
    for url, n, top, entry, text in pool.map(profile, HEAVY):
        print(text, flush=True)
        N += n
        T.update({k: v for k, v in top.items() if "eval_script" in k})
        E.update(entry)
print("\nALL SITES: %d samples" % N)
for title, c in (("our lines that were running", T), ("where our code was entered", E)):
    print("  " + title)
    for k, v in c.most_common(40):
        print("    %5.1f%% %s%s" % (100 * v / N, k, line(k)))

chrome = s.Chrome(s.find_chrome(None), tempfile.mkdtemp())
for url in MISSED:
    out, err = run(url, "NAKEDEYE_DEBUG", "more\n" * 30 + "hidden\n")
    try:
        status, _, text = chrome.read(url)
    except Exception as e:
        status, text = 0, "ERROR %r" % e
    page, _, hidden = out.partition("removed")
    cw, nw = collections.Counter(s.WORD.findall(text.lower())), set(s.WORD.findall(page.lower()))
    miss = [w for w, _ in cw.most_common() if w not in nw]
    print("\n" + "=" * 20, url, "| chrome", status, len(text), "| ours", len(out), "| covered %.0f%%" % (100 * (1 - len(miss) / max(1, len(cw)))))
    print("missing:", " ".join(miss[:50]))
    gone = set(miss)
    for l in (page.rpartition("> ")[2] + hidden).split("\n"):
        w = set(s.WORD.findall(l.lower())) & gone
        if len(w) >= 3:
            print("   HIDDEN:", l[:400])
    for l in err.split("\n"):
        if l.startswith(("js errors", "js: unhandled", "js: fetch failed")):
            print("  ", l[:9000])
    print(flush=True)
chrome.close()
