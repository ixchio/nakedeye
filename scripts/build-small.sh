#!/usr/bin/env bash
# Builds the smallest nakedeye for one target and checks it stays under 2 MB.
# Usage: scripts/build-small.sh <rust-target> [output-file]
# Needs the pinned nightly (rust-src) for -Z build-std: std is rebuilt for size and
# panics abort on the spot, which drops ~600 KB of unwinding and formatting code.
set -euo pipefail
target="$1"; out="${2:-}"
nightly="${NAKEDEYE_NIGHTLY:-nightly-2026-12-08}"
limit=2000000
# fmt-debug=none: nothing can be printed with {:?}, which is ~35 KB of names and code less
# location-detail=none: no source file names in the binary (panics abort without printing them anyway)
# fast: a handful of functions that touch every pixel or byte are built for speed, the rest for size
flags="-Zunstable-options -Cpanic=immediate-abort -Zfmt-debug=none -Zlocation-detail=none --cfg fast"
# what several functions have in common is moved into one of its own (Windows can't unwind those)
[[ "$target" == *windows* ]] || flags="$flags -C llvm-args=-enable-machine-outliner=always"
case "$target" in
  *linux-musl)
    flags="$flags -C linker-features=+lld -C link-arg=-Wl,--icf=all -C relocation-model=static -C target-feature=+crt-static -C force-unwind-tables=no -C link-arg=-Wl,--no-eh-frame-hdr"
    tv=$(echo "$target" | tr '-' '_')
    export "CC_${tv}=${CC_MUSL:-gcc}"
    export "CFLAGS_${tv}=-Oz -U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=0 -fno-asynchronous-unwind-tables -fno-stack-protector -ffunction-sections -fdata-sections"
    ;;
  # the C library is part of Windows (10 and later), so only what starts a program is put in: 200 KB less
  *windows-msvc) flags="$flags -C target-feature=+crt-static -C link-arg=/NODEFAULTLIB:libucrt.lib -C link-arg=/DEFAULTLIB:ucrt.lib" ;;
esac
# the script engine and the encryption library, each with what nakedeye never uses taken out
tuned=$("$(command -v python3 || command -v python)" scripts/tune.py "$target" target/tuned)
# its internal self-checks cost 45 KB; tests and debug builds keep them
RUSTFLAGS="$flags" cargo "+$nightly" build --release --locked --target "$target" --features rquickjs/disable-assertions --config "$tuned" \
  -Z build-std=std,panic_abort -Z build-std-features=optimize_for_size
bin="target/$target/release/nakedeye"; [[ "$target" == *windows* ]] && bin="$bin.exe"
size=$(wc -c < "$bin" | tr -d ' ')
echo "nakedeye for $target: $size bytes"
if [ "$size" -gt "$limit" ]; then echo "too big: over $limit bytes" >&2; exit 1; fi
if [ -n "$out" ]; then mkdir -p "$(dirname "$out")"; cp "$bin" "$out"; fi
