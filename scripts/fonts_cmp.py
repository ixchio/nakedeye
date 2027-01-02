import re, json, urllib.parse
seen = json.load(open('/tmp/seen.json'))
def rd(p):
    o = {}
    for l in open(p):
        m = re.match(r'(.*\.woff2) (.*)$', l.rstrip('\n')); o[m[1]] = m[2].split(' ')
    return o
a, b = rd('/tmp/old.txt'), rd('/tmp/new.txt'); same = 0
for f, r in a.items():
    q = b[f]; u, n = seen[f.rsplit('/', 1)[1][:-6]]; n = urllib.parse.urlsplit(u).netloc + ' ' + n.rsplit('/', 1)[1][:50]; cff = open(f, 'rb').read(2000)[4:8] == b'OTTO'
    if r[0] == 'none': print('RESULT neither', cff, n)
    elif q[0] == 'none': print('RESULT lost', cff, n, f)
    elif r[:2] == q[:2]: same += 1; print('RESULT same', cff)
    else: print('RESULT differs', cff, n, sum(i != j for i, j in zip(r[2].split(','), q[2].split(','))), f)
