#!/usr/bin/env bash
# Regenerates src-tauri/icons/ from design/assets: app-icon.svg for 32 px and up, app-icon-16.svg for the
# 16/24 px ICO layers (DESIGN). Runs in the toolchain container: scripts/tc.sh scripts/make-icons.sh
set -euo pipefail
cd "$(dirname "$0")/.."

readonly OUT="src-tauri/icons"
readonly MASTER="design/assets/app-icon.svg"
readonly SMALL="design/assets/app-icon-16.svg"
readonly ICO_SIZES="16 24 32 48 64 256"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
pnpm tauri icon "$MASTER" -o "$tmp/big" -p 32,48,64,128,256,512
pnpm tauri icon "$SMALL" -o "$tmp/small" -p 16,24
cp "$tmp"/small/*.png "$tmp/big/"

# ICO with PNG-compressed layers (Vista+); width/height byte 0 means 256.
python3 -I - "$tmp/big" "$OUT/icon.ico" $ICO_SIZES <<'EOF'
import struct, sys
src, out, sizes = sys.argv[1], sys.argv[2], [int(s) for s in sys.argv[3:]]
blobs = [open(f"{src}/{s}x{s}.png", "rb").read() for s in sizes]
header = struct.pack("<HHH", 0, 1, len(sizes))
offset = len(header) + 16 * len(sizes)
entries = b""
for size, blob in zip(sizes, blobs):
    dim = 0 if size >= 256 else size
    entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(blob), offset)
    offset += len(blob)
open(out, "wb").write(header + entries + b"".join(blobs))
EOF

cp "$tmp/big/32x32.png" "$OUT/32x32.png"
cp "$tmp/big/64x64.png" "$OUT/64x64.png"
cp "$tmp/big/128x128.png" "$OUT/128x128.png"
cp "$tmp/big/256x256.png" "$OUT/128x128@2x.png"
cp "$tmp/big/512x512.png" "$OUT/icon.png"
rm -f "$OUT/placeholder.svg"
echo "icons: $(ls "$OUT" | tr '\n' ' ')"
