"""Draws the app icon, without needing any extra packages. Usage: python make_icon.py"""
import os, struct, zlib

def draw(n):
    """A small dome camera on an amber rounded square, n pixels wide. The same shape is in the phone app's camera.xml."""
    amber, ink, white, k = (245, 184, 61), (21, 23, 26), (255, 255, 255), 4
    def at(x, y):  # x and y from 0 to 1
        cx, cy, r = abs(x - .5) - .25, abs(y - .5) - .25, .23
        if (max(cx, 0) ** 2 + max(cy, 0) ** 2) ** .5 > r: return None
        x, y = 54 + (x - .5) * 64, 51.2 + (y - .5) * 64  # the grid of the phone icon, a bit closer
        near = lambda a, b, q: (x - a) ** 2 + (y - b) ** 2 < q * q
        if near(55.4, 53.6, 1.1): return white
        if near(54, 55, 3.3): return ink
        if near(54, 55, 7.2): return amber
        if near(min(max(x, 35.25), 72.75), 40.25, 4.25) or (y >= 47.5 and near(54, 47.5, 19)): return ink
        return amber
    rows = b''
    for j in range(n):
        rows += b'\0'
        for i in range(n):
            c = [at((i + (a + .5) / k) / n, (j + (b + .5) / k) / n) for a in range(k) for b in range(k)]
            on = [q for q in c if q]
            rows += bytes([*(sum(q[m] for q in on) // len(on) for m in range(3)), 255 * len(on) // len(c)]) if on else bytes(4)
    part = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
    return b'\x89PNG\r\n\x1a\n' + part(b'IHDR', struct.pack('>IIBBBBB', n, n, 8, 6, 0, 0, 0)) + part(b'IDAT', zlib.compress(rows, 9)) + part(b'IEND', b'')

here = os.path.dirname(os.path.abspath(__file__))
sizes = {n: draw(n) for n in (16, 24, 32, 48, 64, 256)}
open(os.path.join(here, 'icon.png'), 'wb').write(sizes[256])
head, body = struct.pack('<HHH', 0, 1, len(sizes)), b''
for n, d in sizes.items():
    head += struct.pack('<BBBBHHII', n % 256, n % 256, 0, 0, 1, 32, len(d), 6 + 16 * len(sizes) + len(body)); body += d
open(os.path.join(here, 'icon.ico'), 'wb').write(head + body)
