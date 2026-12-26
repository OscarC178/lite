#!/usr/bin/env python3
"""pngtest.py FILE.png: is this the picture of smoke.sh's page (left half red, right half
blue)? Prints size, number of colours and the two halves' middle colours; exit 1 if not.
Reads 8-bit RGB and RGBA pictures, which is what lite writes; needs no library."""
import struct, sys, zlib
b = open(sys.argv[1], 'rb').read()
if b[:8] != b'\x89PNG\r\n\x1a\n':
    sys.exit('not a PNG')
i, data = 8, b''
while i < len(b):
    n, kind = struct.unpack('>I4s', b[i:i + 8])
    if kind == b'IHDR':
        w, h, depth, colour, _, _, lace = struct.unpack('>IIBBBBB', b[i + 8:i + 21])
    elif kind == b'IDAT':
        data += b[i + 8:i + 8 + n]
    i += n + 12
if depth != 8 or colour not in (2, 6) or lace:
    sys.exit(f'a kind of PNG this script does not read: depth {depth}, colour {colour}')
z, raw = 3 if colour == 2 else 4, zlib.decompress(data)
step, last, rows = w * z, bytearray(w * z), []
for y in range(h):
    f, row = raw[y * (step + 1)], bytearray(raw[y * (step + 1) + 1:(y + 1) * (step + 1)])
    for x in range(step):
        l, u, c = (row[x - z] if x >= z else 0), last[x], (last[x - z] if x >= z else 0)
        if f == 1: row[x] = (row[x] + l) & 255
        elif f == 2: row[x] = (row[x] + u) & 255
        elif f == 3: row[x] = (row[x] + (l + u) // 2) & 255
        elif f == 4:
            p = l + u - c
            pa, pb, pc = abs(p - l), abs(p - u), abs(p - c)
            row[x] = (row[x] + (l if pa <= pb and pa <= pc else u if pb <= pc else c)) & 255
    rows.append(row); last = row
at = lambda x, y: tuple(rows[y][x * z:x * z + 3])
colours = {at(x, y) for y in range(0, h, 4) for x in range(0, w, 4)}
left, right = at(w // 4, h // 2), at(w * 3 // 4, h // 2)
print(f'{w}x{h}, {len(colours)} colours, left {left}, right {right}')
# Loose limits: a screen's colour profile shifts the numbers.
ok = len(colours) > 1 and left[0] > 180 and left[2] < 100 and right[2] > 180 and right[0] < 100
sys.exit(0 if ok else 1)
