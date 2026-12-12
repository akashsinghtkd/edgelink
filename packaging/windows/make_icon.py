"""Draws the EdgeLink logo (two linked screens on a blue rounded square) into edgelink.ico.
Pure Python, no image libraries: 4x4 supersampling for smooth edges."""
import struct, zlib, os

BLUE_TOP, BLUE_BOT = (79, 124, 255), (37, 87, 230)

def inside_round_rect(x, y, x0, y0, x1, y1, r):
    cx, cy = min(max(x, x0 + r), x1 - r), min(max(y, y0 + r), y1 - r)
    return x0 <= x <= x1 and y0 <= y <= y1 and (x - cx) ** 2 + (y - cy) ** 2 <= r * r

def sample(u, v):
    """Colour at (u, v) in a 64-unit square, or None if transparent."""
    if not inside_round_rect(u, v, 0, 0, 64, 64, 15):
        return None
    t = v / 64
    bg = tuple(round(a + (b - a) * t) for a, b in zip(BLUE_TOP, BLUE_BOT))
    white = (255, 255, 255)
    # front screen (filled)
    if inside_round_rect(u, v, 30, 29, 55, 47, 3.5):
        return white
    # back screen (outline 3.6 wide), hidden behind the front one
    outer = inside_round_rect(u, v, 9, 17, 34, 35, 3.5)
    inner = inside_round_rect(u, v, 12.6, 20.6, 30.4, 31.4, 1.5)
    if outer and not inner:
        return white
    return bg

def render(size):
    ss = 4
    rows = []
    for y in range(size):
        row = bytearray([0])
        for x in range(size):
            acc = [0, 0, 0]; n = 0
            for sy in range(ss):
                for sx in range(ss):
                    c = sample((x + (sx + .5) / ss) * 64 / size, (y + (sy + .5) / ss) * 64 / size)
                    if c:
                        n += 1
                        for i in range(3): acc[i] += c[i]
            if n:
                row += bytes([acc[0] // n, acc[1] // n, acc[2] // n, round(255 * n / ss / ss)])
            else:
                row += bytes(4)
        rows.append(bytes(row))
    raw = b"".join(rows)
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))

def png(width, height, logo, ss=4):
    """A width x height PNG with the logo (logo x logo pixels) centred on transparency."""
    ox, oy = (width - logo) / 2, (height - logo) / 2
    rows = []
    for y in range(height):
        row = bytearray([0])
        for x in range(width):
            acc = [0, 0, 0]; n = 0
            for sy in range(ss):
                for sx in range(ss):
                    u = (x + (sx + .5) / ss - ox) * 64 / logo
                    v = (y + (sy + .5) / ss - oy) * 64 / logo
                    c = sample(u, v) if 0 <= u <= 64 and 0 <= v <= 64 else None
                    if c:
                        n += 1
                        for i in range(3): acc[i] += c[i]
            row += bytes([acc[0] // n, acc[1] // n, acc[2] // n, round(255 * n / ss / ss)]) if n else bytes(4)
        rows.append(bytes(row))
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b""))

def main():
    sizes = [16, 24, 32, 48, 64, 256]
    pngs = [render(s) for s in sizes]
    out = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    for s, p in zip(sizes, pngs):
        out += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(p), offset)
        offset += len(p)
    out += b"".join(pngs)
    here = os.path.dirname(os.path.abspath(__file__))
    open(os.path.join(here, "edgelink.ico"), "wb").write(out)
    open(os.path.join(here, "icon-256.png"), "wb").write(pngs[-1])
    print("wrote edgelink.ico", len(out), "bytes")

if __name__ == "__main__":
    main()
