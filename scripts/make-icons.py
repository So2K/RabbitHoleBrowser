#!/usr/bin/env python3
"""Regenerate the application icon containers from the per-size PNGs.

The per-size PNGs in assets/icon (rabbithole-16 ... rabbithole-512 and
rabbithole.png = 1024) come from the brand kit and already use the right
symbol variant for each size: tiny for 16 and 24, small for 32 to 64 and the
full mesh from 128 up (see assets/brand/README.md). This script only packs
them; it never resamples.

Writes into assets/icon:
  rabbithole.ico   16, 24, 32, 48, 64, 128, 256
  rabbithole.res   the same images as a Windows resource (icon group id 1),
                   linked by app/build.rs
  rabbithole.icns  built with macOS iconutil when it is available; elsewhere
                   the existing file is kept. The iconset is laid out as:
                     icon_16x16=16  icon_16x16@2x=32  icon_32x32=32
                     icon_32x32@2x=64  icon_128x128=128  icon_128x128@2x=256
                     icon_256x256=256  icon_256x256@2x=512
                     icon_512x512=512  icon_512x512@2x=1024
                   and converted with: iconutil -c icns NAME.iconset

Usage: python3 -B scripts/make-icons.py   (pure standard library)
"""
import os
import shutil
import struct
import subprocess
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ICON = os.path.join(ROOT, "assets", "icon")
ICO_SIZES = (16, 24, 32, 48, 64, 128, 256)
ICNS_SETS = (
    ("icon_16x16", 16), ("icon_16x16@2x", 32), ("icon_32x32", 32), ("icon_32x32@2x", 64),
    ("icon_128x128", 128), ("icon_128x128@2x", 256), ("icon_256x256", 256),
    ("icon_256x256@2x", 512), ("icon_512x512", 512), ("icon_512x512@2x", 1024),
)


def src(size):
    name = "rabbithole.png" if size == 1024 else "rabbithole-%d.png" % size
    path = os.path.join(ICON, name)
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", path
    w, h = struct.unpack(">II", data[16:24])
    assert (w, h) == (size, size), "%s is %dx%d, expected %d" % (path, w, h, size)
    return data


def make_res(images, group_entries):
    def entry(typ, name, flags, data):
        # DataSize, HeaderSize, TYPE, NAME, DataVersion, MemFlags, Language, Version, Characteristics
        hdr = (struct.pack("<II", len(data), 32) + struct.pack("<HH", 0xFFFF, typ)
               + struct.pack("<HH", 0xFFFF, name) + struct.pack("<I", 0)
               + struct.pack("<HH", flags, 0x0409) + struct.pack("<II", 0, 0))
        assert len(hdr) == 32
        pad = (-len(data)) % 4
        return hdr + data + b"\0" * pad

    out = struct.pack("<II", 0, 32) + struct.pack("<HHHH", 0xFFFF, 0, 0xFFFF, 0) + struct.pack("<IHHII", 0, 0, 0, 0, 0)
    assert len(out) == 32
    for i, (_, png) in enumerate(images):
        out += entry(3, i + 1, 0x1010, png)
    grp = struct.pack("<HHH", 0, 1, len(images))
    for i, (size, png) in enumerate(images):
        b = 0 if size >= 256 else size
        grp += struct.pack("<BBBBHHIH", b, b, 0, 0, 1, 32, len(png), i + 1)
    out += entry(14, 1, 0x1030, grp)
    return out


def make_ico(images):
    out = struct.pack("<HHH", 0, 1, len(images))
    off = 6 + 16 * len(images)
    body = b""
    for size, png in images:
        b = 0 if size >= 256 else size
        out += struct.pack("<BBBBHHII", b, b, 0, 0, 1, 32, len(png), off + len(body))
        body += png
    return out + body


def make_icns():
    tool = shutil.which("iconutil")
    if not tool:
        print("iconutil not found: keeping the existing rabbithole.icns "
              "(run this script on macOS to rebuild it)")
        return
    with tempfile.TemporaryDirectory() as tmp:
        iconset = os.path.join(tmp, "rabbithole.iconset")
        os.mkdir(iconset)
        for name, size in ICNS_SETS:
            with open(os.path.join(iconset, name + ".png"), "wb") as f:
                f.write(src(size))
        out = os.path.join(ICON, "rabbithole.icns")
        subprocess.run([tool, "-c", "icns", iconset, "-o", out], check=True)
        print("%8d  %s" % (os.path.getsize(out), os.path.relpath(out, ROOT)))


def main():
    images = [(s, src(s)) for s in ICO_SIZES]
    outputs = {
        os.path.join(ICON, "rabbithole.ico"): make_ico(images),
        os.path.join(ICON, "rabbithole.res"): make_res(images, None),
    }
    for path, data in outputs.items():
        open(path, "wb").write(data)
        print("%8d  %s" % (len(data), os.path.relpath(path, ROOT)))
    make_icns()


if __name__ == "__main__":
    main()
