"""Temporary: what nakedeye fetches for some sites, printed into the log so that it can be looked at later."""
import base64, json, lzma, os, subprocess, sys, tempfile, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sitecheck as s
nake, share, shares = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
SITES = [l.strip() for l in open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'rec_list.txt')) if l.strip()]
HOME = tempfile.mkdtemp()
chrome = None
for i, url in enumerate(SITES):
    if i % shares != share: continue
    f = os.path.join(HOME, 'rec')
    if os.path.exists(f): os.remove(f)
    env = {"PATH": "/usr/bin:/bin", "HOME": HOME, "LANG": "C.UTF-8", "NE_RECORD": f, "NAKEDEYE_DEBUG": "1"}
    t = time.time()
    try:
        p = subprocess.run([nake], input=("open %s\nview\n" % url + "more\n" * 60 + "quit\n").encode(), capture_output=True, env=env, cwd=HOME, timeout=60)
        text, err, rc = p.stdout.decode('utf8', 'replace'), p.stderr.decode('utf8', 'replace'), p.returncode
    except subprocess.TimeoutExpired:
        text, err, rc = '', 'timeout', -1
    sec = time.time() - t
    for _ in range(3):
        try:
            if chrome is None:
                scratch = os.path.abspath(".chrome"); os.makedirs(scratch, exist_ok=True)
                chrome = s.Chrome(s.find_chrome(None), scratch)
            c_status, _, c_text = chrome.read(url)
            break
        except Exception as e:
            c_status, c_text = 0, "ERROR: %r" % e
            try: chrome.close()
            except Exception: pass
            chrome = None
    meta = json.dumps({"url": url, "sec": sec, "rc": rc, "text": text, "err": err, "chrome": c_text, "chrome_status": c_status}).encode()
    rec = open(f, 'rb').read() if os.path.exists(f) else b''
    packed = lzma.compress(len(meta).to_bytes(4, 'big') + meta + rec, preset=6)
    b = base64.b64encode(packed).decode()
    print("SITE %d %s %.1fs rc %d recorded %d packed %d text %d chrome %d" % (i, url, sec, rc, len(rec), len(packed), len(text), len(c_text)), flush=True)
    for k in range(0, len(b), 8000): print("R%d %s" % (i, b[k:k + 8000]))
    sys.stdout.flush()
if chrome: chrome.close()
