#!/usr/bin/env python3
"""Temporary: how long each script of a page keeps the engine busy. bench_hosts.py BIN SHARE SHARES"""
import collections, json, os, re, subprocess, sys, tempfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sitecheck as s
BIN, share, shares = os.path.abspath(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3])
HOME = tempfile.mkdtemp()
ENV = {"PATH": "/usr/bin:/bin", "HOME": HOME, "LANG": "C.UTF-8", "NE_PROF": "1", "NAKEDEYE_DEBUG": "1"}
rows = []
for url in s.SITES[share::shares]:
    try:
        r = subprocess.run([BIN, url], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=60, cwd=HOME, env=ENV)
        err = r.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired as e:
        err = (e.stderr or b"").decode("utf-8", "replace")
    head = re.search(r"^prof: .*", err, re.M)
    n = list(map(int, re.findall(r"\d+", head[0]))) if head else []
    c = collections.Counter()
    for ms, name, file, line, key in re.findall(r"^prof2: (\d+) (\S+) (.*):(\d+) (\S+)$", err, re.M):
        c[file] += int(ms)
    size = dict((f, int(b)) for f, b in re.findall(r"^js: run (\S+) \((\d+) bytes\)", err, re.M))
    print("\n=== %s %s" % (url, n), flush=True)
    for f, ms in c.most_common(12):
        if ms >= 15:
            print("  %5d ms %6d KB %s" % (ms, size.get(f, 0) // 1024, f[:150]))
    rows.append({"url": url, "n": n, "files": c.most_common(60), "size": size})
print("JSON " + json.dumps(rows, separators=(",", ":")))
