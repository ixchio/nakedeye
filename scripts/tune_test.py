#!/usr/bin/env python3
"""The release build's own copy of ring against the original: for the same few thousand private keys both
have to give the same public keys, shared secrets and signatures, and refuse the same numbers.

Usage: tune_test.py [folder to work in]
"""
import os, re, shutil, subprocess, sys

here = os.path.dirname(os.path.abspath(__file__))
root = os.path.dirname(here)
work = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else os.path.join(root, "target", "tune_test"))


def output(*command, **more):
    return subprocess.run(command, check=True, stdout=subprocess.PIPE, **more).stdout


target = re.search(r"^host: (\S+)", output("rustc", "-vV").decode(), re.M)[1]
tuned = output(sys.executable, os.path.join(here, "tune.py"), target, os.path.join(work, "tuned"), cwd=root).decode().strip()
crate = os.path.join(work, "crate")
os.makedirs(os.path.join(crate, "src"), exist_ok=True)
shutil.copy(os.path.join(here, "tune_test.rs"), os.path.join(crate, "src", "main.rs"))
shutil.copy(os.path.join(root, "Cargo.lock"), crate)
version = re.search(r'name = "ring"\nversion = "([^"]+)"', open(os.path.join(crate, "Cargo.lock")).read())[1]
with open(os.path.join(crate, "Cargo.toml"), "w") as f:
    f.write('[package]\nname = "tune_test"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\nring = { version = "=%s", features = ["std"] }\n[workspace]\n' % version)

results, sizes = [], []
for name, more in (("original", []), ("ours", ["--config", tuned])):
    subprocess.run(["cargo", "build", "--release", "--quiet", "--target-dir", os.path.join(work, name), *more], cwd=crate, check=True)
    binary = os.path.join(work, name, "release", "tune_test" + (".exe" if os.name == "nt" else ""))
    sizes.append(os.path.getsize(binary))
    results.append(output(binary, "2000").decode().splitlines())
for n, (a, b) in enumerate(zip(*results)):
    if a != b:
        sys.exit("line %d differs\noriginal: %s\nours:     %s" % (n + 1, a, b))
if len(results[0]) != len(results[1]) or len(results[0]) < 5000:
    sys.exit("%d results from the original, %d from ours" % tuple(map(len, results)))
if sizes[1] > sizes[0] - 100_000:
    sys.exit("ours is not smaller (%d bytes, the original %d): was the right one built?" % (sizes[1], sizes[0]))
print("the same %d results from ours (%d bytes) and the original (%d bytes)" % (len(results[0]), sizes[1], sizes[0]))
