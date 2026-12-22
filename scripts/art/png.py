#!/usr/bin/env python3
"""The two things the art scripts need from 8-bit RGBA PNGs: compare pixels and scale alpha.

    png.py same <a.png> <b.png>
    png.py dim <factor> <in.png> <out.png>
"""
import struct, sys, zlib


def read(path):
    data = open(path, "rb").read()
    at, packed = 8, b""
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at : at + 8])
        body = data[at + 8 : at + 8 + size]
        at += 12 + size
        if kind == b"IHDR":
            width, height, *form = struct.unpack(">IIBBBBB", body)
            if form != [8, 6, 0, 0, 0]:
                sys.exit(f"{path} isn't an 8-bit RGBA PNG")
        elif kind == b"IDAT":
            packed += body
    raw, stride = zlib.decompress(packed), width * 4
    pixels, above = bytearray(), bytes(stride)
    for y in range(height):
        start = y * (stride + 1)
        row = bytearray(raw[start + 1 : start + 1 + stride])
        for x in range(stride):
            left, corner = (row[x - 4], above[x - 4]) if x > 3 else (0, 0)
            up = above[x]
            guess = left + up - corner
            paeth = min((left, up, corner), key=lambda v: abs(guess - v))
            row[x] = (row[x] + (0, left, up, (left + up) // 2, paeth)[raw[start]]) & 255
        pixels += row
        above = row
    return width, height, pixels


def write(path, width, height, pixels):
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    stride = width * 4
    rows = b"".join(b"\0" + pixels[y * stride : (y + 1) * stride] for y in range(height))
    with open(path, "wb") as file:
        file.write(b"\x89PNG\r\n\x1a\n")
        file.write(chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)))
        file.write(chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b""))


if sys.argv[1] == "same":
    if read(sys.argv[2]) != read(sys.argv[3]):
        sys.exit(f"{sys.argv[2]} doesn't match its source")
else:
    factor, source, target = sys.argv[2:]
    width, height, pixels = read(source)
    pixels[3::4] = bytes(round(alpha * float(factor)) for alpha in pixels[3::4])
    write(target, width, height, pixels)
