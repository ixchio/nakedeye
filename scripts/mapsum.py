# what takes the room in a Windows build: by library, and the biggest pieces
import re, sys, collections
rows, secs = [], []
for l in open(sys.argv[1], errors="replace"):
    m = re.match(r"\s*([0-9a-f]{4}):([0-9a-f]{8})\s+(\S+)\s+([0-9a-f]{16})\s+(?:f\s+)?(?:i\s+)?(\S.*)$", l)
    if m: rows.append((int(m[1], 16), int(m[2], 16), m[3], m[5].strip()))
    m = re.match(r"\s*([0-9a-f]{4}):([0-9a-f]{8}) ([0-9a-f]{8})H (\S+)\s+(\S+)", l)
    if m: secs.append((int(m[1], 16), int(m[2], 16), int(m[3], 16), m[4]))
for s in secs: print("section %d %s %d" % (s[0], s[3], s[2]))
end = {}
for s in secs: end[s[0]] = max(end.get(s[0], 0), s[1] + s[2])
rows.sort()
lib, big = collections.Counter(), []
for a, b in zip(rows, rows[1:] + [None]):
    n = (b[1] if b and b[0] == a[0] else end.get(a[0], a[1])) - a[1]
    if n <= 0: continue
    o = a[3].split(":")[0] if ":" in a[3] else re.sub(r"\.[0-9a-f]{8,}.*", "", a[3])[:60]
    lib[(a[0], o)] += n; big.append((n, a[0], a[2], a[3]))
print("\nby library"); [print(n, s, o) for (s, o), n in lib.most_common(40)]
print("\nbiggest"); [print(n, s, name[:90], "|", o[-40:]) for n, s, name, o in sorted(big, reverse=True)[:110]]
