"""Build an MSIX package without the Windows SDK (MakeAppx isn't available on macOS).

An MSIX is a ZIP holding the app files plus:
  AppxManifest.xml     what the app is (written by package-msix.sh)
  AppxBlockMap.xml     a SHA-256 hash of every 64 KiB block of every file, which
                       Windows checks on install
  [Content_Types].xml  the MIME type of each file extension

App files are stored uncompressed (as `makeappx /nc` does), so each block map entry
is just the hash of the raw block. AppxBlockMap.xml and [Content_Types].xml (which
aren't in the block map) are deflated, as MakeAppx does; osslsigncode relies on that
when it adds the signature. The ZIP ends with Zip64 records like MakeAppx writes.

usage: pack_msix.py OUT.msix ROOT_DIR
  ROOT_DIR holds AppxManifest.xml and the payload (edgelink.exe, Assets/...).
"""
import base64, hashlib, os, struct, sys, zlib
from xml.sax.saxutils import quoteattr

BLOCK = 64 * 1024
CONTENT_TYPES = {
    "exe": "application/x-msdownload",
    "dll": "application/x-msdownload",
    "png": "image/png",
    "xml": "application/vnd.ms-appx.manifest+xml",
}


def payload_files(root):
    """Relative paths ('/' separated), payload first and AppxManifest.xml last, like MakeAppx."""
    found = []
    for d, _, names in os.walk(root):
        for n in names:
            if n.startswith(".") or n in ("AppxBlockMap.xml", "[Content_Types].xml", "AppxSignature.p7x"):
                continue
            found.append(os.path.relpath(os.path.join(d, n), root).replace(os.sep, "/"))
    found.sort(key=lambda p: (p == "AppxManifest.xml", p.lower()))
    if "AppxManifest.xml" not in found:
        sys.exit("AppxManifest.xml is missing from " + root)
    return found


class ZipWriter:
    def __init__(self, path):
        self.f = open(path, "wb")
        self.entries = []  # (name bytes, crc, size, offset)

    def add(self, name, data, deflate=False):
        name_b = name.encode("utf-8")
        crc = zlib.crc32(data) & 0xFFFFFFFF
        offset = self.f.tell()
        flags = 0x0800 if any(c > 127 for c in name_b) else 0  # UTF-8 names
        method, body = 0, data
        if deflate:
            c = zlib.compressobj(9, zlib.DEFLATED, -15)
            method, body = 8, c.compress(data) + c.flush()
        # Local file header: version 20, fixed DOS time (1 Jan 2020) for reproducible builds.
        self.f.write(struct.pack("<IHHHHHIIIHH", 0x04034B50, 20, flags, method, 0, 0x5021, crc, len(body), len(data), len(name_b), 0))
        self.f.write(name_b)
        self.f.write(body)
        self.entries.append((name_b, crc, len(body), len(data), offset, flags, method))
        return 30 + len(name_b)  # local header size, for the block map

    def close(self):
        cd_start = self.f.tell()
        for name_b, crc, csize, usize, offset, flags, method in self.entries:
            # "Version made by" 45, like MakeAppx.
            self.f.write(struct.pack("<IHHHHHHIIIHHHHHII", 0x02014B50, 45, 20, flags, method, 0, 0x5021, crc, csize, usize,
                                     len(name_b), 0, 0, 0, 0, 0, offset))
            self.f.write(name_b)
        cd_end = self.f.tell()
        n, cd_size = len(self.entries), cd_end - cd_start
        # Zip64 end of central directory record + locator, then the classic record.
        self.f.write(struct.pack("<IQHHIIQQQQ", 0x06064B50, 44, 45, 45, 0, 0, n, n, cd_size, cd_start))
        self.f.write(struct.pack("<IIQI", 0x07064B50, 0, cd_end, 1))
        # Classic record says "see Zip64", exactly as MakeAppx writes it.
        self.f.write(struct.pack("<IHHHHIIH", 0x06054B50, 0, 0, 0xFFFF, 0xFFFF, 0xFFFFFFFF, 0xFFFFFFFF, 0))
        self.f.close()


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    out, root = sys.argv[1], sys.argv[2]
    files = payload_files(root)
    z = ZipWriter(out)
    blockmap = ['<?xml version="1.0" encoding="UTF-8" standalone="no"?>',
                '<BlockMap xmlns="http://schemas.microsoft.com/appx/2010/blockmap" HashMethod="http://www.w3.org/2001/04/xmlenc#sha256">']
    exts = set()
    for rel in files:
        data = open(os.path.join(root, rel), "rb").read()
        lfh = z.add(rel, data)
        win_name = rel.replace("/", "\\")
        blockmap.append(f"<File Name={quoteattr(win_name)} Size=\"{len(data)}\" LfhSize=\"{lfh}\">")
        for i in range(0, len(data), BLOCK):
            h = base64.b64encode(hashlib.sha256(data[i:i + BLOCK]).digest()).decode()
            blockmap.append(f'<Block Hash="{h}"/>')
        blockmap.append("</File>")
        exts.add(rel.rsplit(".", 1)[-1].lower())
    blockmap.append("</BlockMap>")
    z.add("AppxBlockMap.xml", "".join(blockmap).encode("utf-8"), deflate=True)

    types = ['<?xml version="1.0" encoding="UTF-8" standalone="yes"?>',
             '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">']
    for e in sorted(exts - {"xml"}):
        types.append(f'<Default Extension="{e}" ContentType="{CONTENT_TYPES.get(e, "application/octet-stream")}"/>')
    types.append('<Override PartName="/AppxManifest.xml" ContentType="application/vnd.ms-appx.manifest+xml"/>')
    types.append('<Override PartName="/AppxBlockMap.xml" ContentType="application/vnd.ms-appx.blockmap+xml"/>')
    types.append("</Types>")
    z.add("[Content_Types].xml", "".join(types).encode("utf-8"), deflate=True)
    z.close()
    print(f"wrote {out} ({os.path.getsize(out):,} bytes, {len(files)} files)")


if __name__ == "__main__":
    main()
