#!/usr/bin/env python3
"""Temporary: which functions of the page model and of the page take the time. bench_jsprof.py BIN DOMJS SHARE SHARES"""
import collections, json, os, re, subprocess, sys, tempfile
BIN, share, shares = os.path.abspath(sys.argv[1]), int(sys.argv[3]), int(sys.argv[4])
lines = [l.strip() for l in open(sys.argv[2]) if l.strip() and not l.strip().startswith("//")]
SITES = """https://www.theverge.com/ https://zoom.us/pricing https://www.allbirds.com/collections/mens https://gitlab.com/gitlab-org/gitlab https://www.wired.com/
https://fly.io/docs/ https://www.anthropic.com/ https://edition.cnn.com/ https://dev.to/ https://www.microsoft.com/en-us/ https://www.atlassian.com/software/jira
https://www.nike.com/w/mens-shoes-nik1zy7ok https://weather.com/weather/today https://www.mongodb.com/docs/ https://www.airbnb.com/ https://www.bbc.com/news
https://hub.docker.com/_/nginx https://www.figma.com/ https://www.flipkart.com/search?q=headphones https://www.theguardian.com/international https://github.com/microsoft/playwright
https://slack.com/ https://linear.app/ https://react.dev/learn https://en.wikipedia.org/wiki/Alan_Turing https://www.ikea.com/us/en/cat/desks-20649/
https://timesofindia.indiatimes.com/ https://nextjs.org/docs https://cloud.google.com/run/docs https://www.aljazeera.com/""".split()[share::shares]
HOME = tempfile.mkdtemp()
ENV = {"PATH": "/usr/bin:/bin", "HOME": HOME, "LANG": "C.UTF-8", "NE_PROF": "1"}
sums = [collections.Counter() for _ in range(3)]
tot = collections.Counter()
for url in SITES:
    try:
        r = subprocess.run([BIN, url], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=80, cwd=HOME, env=ENV)
        err = r.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired as e:
        err = (e.stderr or b"").decode("utf-8", "replace")
    head = re.search(r"^prof: .*", err, re.M)
    print("\n=== %s  %s" % (url, head[0] if head else "nothing"), flush=True)
    if head:
        n = list(map(int, re.findall(r"\d+", head[0])))
        tot["all"] += n[0]; tot["dom"] += n[1]; tot["none"] += n[2]; tot["other"] += n[3]
    for t, what in enumerate(["self", "called in dom.js", "page function, all in it"]):
        rows = re.findall(r"^prof%d: (\d+) (\S+) (.*):(\d+) (\S+)$" % t, err, re.M)
        out = []
        for n, name, file, line, key in rows:
            if file.startswith("eval_script"):
                l = int(line)
                sums[t]["%s:%s  %s" % (name, line, lines[l - 1][:90] if 0 < l <= len(lines) else "")] += int(n)
                out.append("%s %s:%s" % (n, name, line))
            else:
                if t != 1:
                    sums[t]["(page) " + file[:60]] += int(n)
                out.append("%s %s@%s:%s" % (n, name, file[-42:], line) if file else "%s native %s" % (n, key))
        print("  %s: %s" % (what, "  ".join(out[:16])), flush=True)
print("\n=== all of %s" % dict(tot))
for t, what in enumerate(["self", "called in dom.js", "page"]):
    print("--- " + what)
    for k, n in sums[t].most_common(70 if t < 2 else 15):
        print("%6d  %s" % (n, k))
