#!/usr/bin/env bash
# Screenshot the running widget with its real transparency (rounded corners,
# translucent background). X11 only: Wayland doesn't expose a window's pixels.
# Usage: scripts/screenshot-linux.sh [output dir]   (default: current dir)
# Saves cracker-YYYYMMDD-HHMMSS.png; never overwrites an existing file.
# Needs: xwd, xwininfo (x11-apps / x11-utils), python3.
set -euo pipefail

DIR="${1:-.}"
TITLE="cracker" # widget window title (tauri.conf.json)

die() { echo "error: $*" >&2; exit 1; }

[[ "${XDG_SESSION_TYPE:-x11}" == "wayland" ]] && die "needs an X11 session"
for cmd in xwd xwininfo python3; do
  command -v "$cmd" >/dev/null || die "$cmd not found"
done

# GTK also creates a hidden 10x10 window with the same title, so take the
# matching window that has an alpha channel (depth 32).
id=""
for cand in $(xwininfo -root -tree | awk -v t="\"$TITLE\":" '$2 == t {print $1}'); do
  if [[ "$(xwininfo -id "$cand" | awk '/Depth:/ {print $2}')" == 32 ]]; then
    id="$cand"
    break
  fi
done
[[ -n "$id" ]] || die "no transparent window titled '$TITLE'; is the widget shown?"

[[ -d "$DIR" ]] || die "not a directory: $DIR"
base="$DIR/cracker-$(date +%Y%m%d-%H%M%S)"
OUT="$base.png"
n=2
while [[ -e "$OUT" ]]; do
  OUT="$base-$n.png"
  n=$((n + 1))
done

tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT
xwd -id "$id" -silent >"$tmp"

# Convert the raw 32-bit ARGB dump to PNG. X stores premultiplied colours, so
# divide by alpha first (otherwise translucent edges come out too dark).
python3 -I - "$tmp" "$OUT" <<'EOF'
import struct, sys, zlib

src, out = sys.argv[1], sys.argv[2]
d = open(src, "rb").read()
h = struct.unpack(">25I", d[:100])
header, width, height, byte_order, bpp, bpl, ncolors = h[0], h[4], h[5], h[7], h[11], h[12], h[19]
if bpp != 32:
    sys.exit(f"error: expected 32 bits per pixel, got {bpp}")
off = header + ncolors * 12

rows = bytearray()
for y in range(height):
    rows.append(0)  # PNG filter: none
    line = d[off + y * bpl : off + y * bpl + width * 4]
    for x in range(0, width * 4, 4):
        p = line[x : x + 4]
        b, g, r, a = p if byte_order == 0 else p[::-1]
        if a:
            r, g, b = (min(255, round(c * 255 / a)) for c in (r, g, b))
        else:
            r = g = b = 0
        rows += bytes((r, g, b, a))

def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

with open(out, "wb") as f:
    f.write(b"\x89PNG\r\n\x1a\n")
    f.write(chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)))
    f.write(chunk(b"IDAT", zlib.compress(bytes(rows), 9)))
    f.write(chunk(b"IEND", b""))
print(f"saved {out} ({width}x{height})")
EOF
