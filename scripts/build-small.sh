#!/usr/bin/env bash
# Builds the smallest nakedeye for one target and checks it stays under 2 MB.
# Usage: scripts/build-small.sh <rust-target> [output-file]
# Needs the pinned nightly (rust-src) for -Z build-std: std is rebuilt for size and
# panics abort on the spot, which drops ~600 KB of unwinding and formatting code.
set -euo pipefail
target="$1"; out="${2:-}"
nightly="${NAKEDEYE_NIGHTLY:-nightly-2026-12-08}"
limit=2000000
# fmt-debug=shallow: error debug text keeps variant names only, which is ~20 KB of code less
flags="-Zunstable-options -Cpanic=immediate-abort -Zfmt-debug=shallow"
case "$target" in
  *linux-musl)
    flags="$flags -C relocation-model=static -C target-feature=+crt-static -C force-unwind-tables=no -C link-arg=-Wl,--no-eh-frame-hdr"
    tv=$(echo "$target" | tr '-' '_')
    export "CC_${tv}=${CC_MUSL:-gcc}"
    export "CFLAGS_${tv}=-Oz -U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=0 -fno-asynchronous-unwind-tables -fno-stack-protector -ffunction-sections -fdata-sections"
    ;;
  *windows-msvc) flags="$flags -C target-feature=+crt-static" ;;
esac
RUSTFLAGS="$flags" cargo "+$nightly" build --release --locked --target "$target" -Z build-std=std,panic_abort
bin="target/$target/release/nakedeye"; [[ "$target" == *windows* ]] && bin="$bin.exe"
size=$(wc -c < "$bin" | tr -d ' ')
echo "nakedeye for $target: $size bytes"
if [ "$size" -gt "$limit" ]; then echo "too big: over $limit bytes" >&2; exit 1; fi
if [ -n "$out" ]; then mkdir -p "$(dirname "$out")"; cp "$bin" "$out"; fi
