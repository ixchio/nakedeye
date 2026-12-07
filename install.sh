#!/bin/sh
# nakedeye installer: picks the right download for your computer.
# curl -fsSL https://raw.githubusercontent.com/ixchio/nakedeye/main/install.sh | sh
set -e
REPO="ixchio/nakedeye"
os=$(uname -s); arch=$(uname -m)
case "$os" in
  Linux) os=linux ;;
  Darwin) os=macos ;;
  *) echo "Unsupported system: $os. On Windows, download nakedeye-windows-x86_64.exe from https://github.com/$REPO/releases"; exit 1 ;;
esac
case "$arch" in
  x86_64|amd64) arch=x86_64 ;;
  arm64|aarch64) arch=arm64 ;;
  *) echo "Unsupported CPU: $arch"; exit 1 ;;
esac
url="https://github.com/$REPO/releases/latest/download/nakedeye-$os-$arch"
dir="${NAKEDEYE_DIR:-$HOME/.local/bin}"
mkdir -p "$dir"
echo "Downloading $url"
curl -fsSL "$url" -o "$dir/nakedeye"
chmod +x "$dir/nakedeye"
if [ "$os" = macos ]; then xattr -d com.apple.quarantine "$dir/nakedeye" 2>/dev/null || true; fi
echo "Installed nakedeye to $dir/nakedeye ($(wc -c < "$dir/nakedeye" | tr -d ' ') bytes)"
case ":$PATH:" in *":$dir:"*) ;; *) echo "Add it to your PATH:  export PATH=\"$dir:\$PATH\"" ;; esac
echo "Try it:  nakedeye https://pypi.org/project/requests/"
echo "Give it to Claude Code:  claude mcp add nakedeye -- $dir/nakedeye mcp"
