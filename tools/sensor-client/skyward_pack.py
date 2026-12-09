#!/usr/bin/env python3
"""A host-side reimplementation of skyward-pack (crates/skyward-pack, skyward 0.3.1).

It builds a Skyward recovery image on top of a device's stock recovery image:

  * the stock recovery's RAMDISK is unpacked (LZ4 legacy framing + newc cpio),
  * the recovery service binary, skyward/system-init, the device configuration,
    the typefaces, the MTP init rules and the scheduling profiles are put in,
  * the stock commands install scripts expect (7za, avbctl, resetprop, unzip,
    zstd) are pointed at the recovery binary,
  * prop.default loses the build version properties and gains ro.secure=0 etc.,
  * the cpio archive is re-packed and compressed in LZ4 legacy framing,
  * the boot image is written back (header v3/v4, 4096-byte pages) and filled
    to the size of the partition with an unsigned AVB footer of its own.

The AVB footer, the cpio encoder and the LZ4 legacy framing follow the Rust
source byte for byte; the AVB layout is checked against the crate's own test
vectors (tests/avb-footer-*.bin).

Usage:
  python skyward_pack.py list    <image>
  python skyward_pack.py cat     <image> <ramdisk-path>
  python skyward_pack.py repack  <image> <out>
  python skyward_pack.py verify  <image>
  python skyward_pack.py recovery --stock S --binary B --system-init I \
        --config C --font F --mono M --mono-license L [--extra HOST:GUEST[:MODE]] --out O
"""

import argparse
import hashlib
import os
import struct
import sys

PAGE = 4096
BLOCK = 4096
LZ4_LEGACY_MAGIC = 0x184C2102
LZ4_LEGACY_BLOCK = 1 << 20

# ---------------------------------------------------------------- boot image

HDR_MAGIC = b"ANDROID!"


def parse_boot(data):
    """Split a v3/v4 boot image into (header bytes, kernel, ramdisk)."""
    if data[:8] != HDR_MAGIC:
        raise SystemExit("not an Android boot image (magic %r)" % data[:8])
    version = struct.unpack_from("<I", data, 40)[0]
    if version not in (3, 4):
        raise SystemExit("boot header version %d predates the ramdisk-only layout" % version)
    kernel_size, ramdisk_size = struct.unpack_from("<2I", data, 8)
    kernel_at = PAGE
    ramdisk_at = PAGE + align(kernel_size, PAGE)
    kernel = data[kernel_at:kernel_at + kernel_size]
    if len(kernel) != kernel_size:
        raise SystemExit("kernel runs past the end of the image")
    ramdisk = data[ramdisk_at:ramdisk_at + ramdisk_size]
    if len(ramdisk) != ramdisk_size:
        raise SystemExit("ramdisk runs past the end of the image")
    return bytearray(data[:1584]), kernel, ramdisk


def build_boot(header, kernel, ramdisk):
    """The header with sizes taken from its parts, then kernel and ramdisk
    page-aligned, as BootImage::to_bytes writes them."""
    h = bytearray(header)
    struct.pack_into("<2I", h, 8, len(kernel), len(ramdisk))
    if len(h) >= 1584:
        struct.pack_into("<I", h, 1580, 0)  # v4 boot signature: none
    out = bytearray(h)
    out += b"\x00" * (align(len(out), PAGE) - len(out))
    out += kernel
    out += b"\x00" * (align(len(out), PAGE) - len(out))
    out += ramdisk
    out += b"\x00" * (align(len(out), PAGE) - len(out))
    return bytes(out)


def align(n, unit):
    return (n + unit - 1) // unit * unit


# --------------------------------------------------------------- lz4 legacy


def lz4_legacy_decode(src):
    """Decode the legacy LZ4 framing the kernel's initramfs unpacker reads."""
    if src[:4] != struct.pack("<I", LZ4_LEGACY_MAGIC):
        raise SystemExit("not an lz4 legacy stream (magic %s)" % src[:4].hex())
    pos = 4
    out = bytearray()
    while pos + 4 <= len(src):
        (csize,) = struct.unpack_from("<I", src, pos)
        pos += 4
        if csize == 0:
            break
        end_in = pos + csize
        if end_in > len(src):
            raise SystemExit("lz4 block runs past the end of the stream")
        while pos < end_in:
            token = src[pos]
            pos += 1
            lit = token >> 4
            if lit == 15:
                while True:
                    b = src[pos]
                    pos += 1
                    lit += b
                    if b != 255:
                        break
            out += src[pos:pos + lit]
            pos += lit
            if pos >= end_in:
                break
            offset = src[pos] | (src[pos + 1] << 8)
            pos += 2
            mlen = (token & 0xF) + 4
            if (token & 0xF) == 15:
                while True:
                    b = src[pos]
                    pos += 1
                    mlen += b
                    if b != 255:
                        break
            start = len(out) - offset
            if start < 0:
                raise SystemExit("lz4 match points before the start of the output")
            if offset >= mlen:
                out += out[start:start + mlen]
            else:
                for i in range(mlen):
                    out.append(out[start + i])
    return bytes(out)


def _hash4(x):
    return ((x * 2654435761) & 0xFFFFFFFF) >> 8


def lz4_block_compress(src):
    """Greedy LZ4 block compression, valid for the legacy framing."""
    n = len(src)
    out = bytearray()
    if n == 0:
        return bytes(out)
    table = {}
    anchor = 0
    i = 0
    limit = n - 12  # a match starts at least this far from the end
    while i < limit:
        seq = src[i:i + 4]
        cand = table.get(seq)
        table[seq] = i
        if cand is not None and i - cand <= 65535 and src[cand:cand + 4] == seq:
            mlen = 4
            maxlen = n - 5 - i
            while mlen < maxlen and src[cand + mlen] == src[i + mlen]:
                mlen += 1
            litlen = i - anchor
            tok_lit = 15 if litlen >= 15 else litlen
            tok_match = 15 if mlen - 4 >= 15 else mlen - 4
            out.append((tok_lit << 4) | tok_match)
            if litlen >= 15:
                rem = litlen - 15
                while rem >= 255:
                    out.append(255)
                    rem -= 255
                out.append(rem)
            out += src[anchor:i]
            offset = i - cand
            out.append(offset & 0xFF)
            out.append(offset >> 8)
            if mlen - 4 >= 15:
                rem = mlen - 4 - 15
                while rem >= 255:
                    out.append(255)
                    rem -= 255
                out.append(rem)
            i += mlen
            anchor = i
        else:
            i += 1
    litlen = n - anchor
    out.append((15 if litlen >= 15 else litlen) << 4)
    if litlen >= 15:
        rem = litlen - 15
        while rem >= 255:
            out.append(255)
            rem -= 255
        out.append(rem)
    out += src[anchor:]
    return bytes(out)


def lz4_legacy_encode(src):
    out = bytearray(struct.pack("<I", LZ4_LEGACY_MAGIC))
    for at in range(0, len(src), LZ4_LEGACY_BLOCK):
        chunk = src[at:at + LZ4_LEGACY_BLOCK]
        block = lz4_block_compress(chunk)
        out += struct.pack("<I", len(block))
        out += block
    return bytes(out)


# --------------------------------------------------------------------- cpio

S_IFMT = 0o170000


class Entry:
    __slots__ = ("name", "mode", "uid", "gid", "mtime", "nlink", "dev", "rdev", "data")

    def __init__(self, name, mode, uid=0, gid=0, mtime=0, nlink=1, dev=(0, 0), rdev=(0, 0), data=b""):
        self.name = name
        self.mode = mode
        self.uid = uid
        self.gid = gid
        self.mtime = mtime
        self.nlink = nlink
        self.dev = dev
        self.rdev = rdev
        self.data = data

    @property
    def is_dir(self):
        return self.mode & S_IFMT == 0o040000

    @property
    def is_link(self):
        return self.mode & S_IFMT == 0o120000


def cpio_decode(archive):
    entries = []
    off = 0
    while True:
        if archive[off:off + 6] != b"070701":
            raise SystemExit("bad cpio magic at %d" % off)
        fields = []
        for n in range(13):
            fields.append(int(archive[off + 6 + 8 * n:off + 6 + 8 * n + 8], 16))
        (ino, mode, uid, gid, nlink, mtime, filesize, devmaj, devmin,
         rdevmaj, rdevmin, namesize, _check) = fields
        name = archive[off + 110:off + 110 + namesize - 1].decode("utf-8")
        header_len = align(110 + namesize, 4)
        data_at = off + header_len
        data = archive[data_at:data_at + filesize]
        off = align(data_at + filesize, 4)
        if name == "TRAILER!!!":
            break
        entries.append(Entry(name, mode, uid, gid, mtime, nlink,
                             (devmaj, devmin), (rdevmaj, rdevmin), data))
    return entries


def _newc_header(ino, mode, uid, gid, nlink, mtime, filesize, dev, rdev, namesize):
    return (b"070701" + b"".join(b"%08x" % v for v in (
        ino, mode, uid, gid, nlink, mtime, filesize, dev[0], dev[1],
        rdev[0], rdev[1], namesize, 0)))


def cpio_encode(entries):
    out = bytearray()
    for index, e in enumerate(entries):
        name = e.name.encode("utf-8") + b"\x00"
        out += _newc_header(300_000 + index, e.mode, e.uid, e.gid, e.nlink,
                            e.mtime, len(e.data), e.dev, e.rdev, len(name))
        out += name
        out += b"\x00" * (align(len(out), 4) - len(out))
        out += e.data
        out += b"\x00" * (align(len(out), 4) - len(out))
    name = b"TRAILER!!!\x00"
    out += _newc_header(0, 0, 0, 0, 1, 0, 0, (0, 0), (0, 0), len(name))
    out += name
    out += b"\x00" * (align(len(out), 4) - len(out))
    return bytes(out)


class Ramdisk:
    def __init__(self, entries):
        self.entries = entries

    @classmethod
    def decode(cls, compressed):
        return cls(cpio_decode(lz4_legacy_decode(compressed)))

    def encode(self):
        return lz4_legacy_encode(cpio_encode(self.entries))

    def archive(self):
        return cpio_encode(self.entries)

    def find(self, name):
        for e in self.entries:
            if e.name == name:
                return e
        return None

    def replace(self, name, data):
        e = self.find(name)
        if e is None:
            raise SystemExit("%s is not in the ramdisk" % name)
        if e.mode & S_IFMT != 0o100000:
            raise SystemExit("%s is not a regular file" % name)
        e.data = data

    def add(self, name, mode, data):
        self._insert(name, 0o100000 | mode, data)

    def link(self, name, target):
        e = self.find(name)
        if e is not None:
            if e.mode & S_IFMT != 0o120000:
                raise SystemExit("%s is in the ramdisk and is not a link" % name)
            e.data = target.encode()
            return
        self._insert(name, 0o120000 | 0o755, target.encode())

    def _insert(self, name, mode, data):
        if self.find(name) is not None:
            raise SystemExit("%s is already in the ramdisk" % name)
        parts = name.split("/")
        parent = ""
        for part in parts[:-1]:
            parent = part if not parent else parent + "/" + part
            e = self.find(parent)
            if e is None:
                self.entries.append(Entry(parent, 0o040000 | 0o755, nlink=2))
            elif not e.is_dir:
                raise SystemExit("%s is not a directory" % parent)
        self.entries.append(Entry(name, mode, nlink=2 if mode & S_IFMT == 0o040000 else 1, data=data))


# ---------------------------------------------------------------------- avb

AVB_BLOCK = 4096
AVB_FOOTER_LEN = 64
AVB_HEADER_LEN = 256
AVB_TAG_HASH = 2
AVB_RELEASE = b"skyward-pack"


def avb_hash_descriptor(image_size, partition, salt, digest):
    algorithm = bytearray(32)
    algorithm[:6] = b"sha256"
    d = bytearray()
    d += struct.pack(">Q", AVB_TAG_HASH)
    d += struct.pack(">Q", 0)
    d += struct.pack(">Q", image_size)
    d += algorithm
    for n in (len(partition), len(salt), len(digest), 0):
        d += struct.pack(">I", n)
    d += b"\x00" * 60
    d += partition.encode()
    d += salt
    d += digest
    d += b"\x00" * (align(len(d), 8) - len(d))
    struct.pack_into(">Q", d, 8, len(d) - 16)
    return bytes(d)


def avb_vbmeta(descriptors):
    aux = align(len(descriptors), 64)
    v = bytearray()
    v += b"AVB0"
    v += struct.pack(">II", 1, 0)
    v += struct.pack(">Q", 0)          # auth block size
    v += struct.pack(">Q", aux)        # aux block size
    v += struct.pack(">I", 0)          # algorithm: none
    n = len(descriptors)
    for field in (0, 0, 0, 0, n, 0, n, 0, 0, n, 0):
        v += struct.pack(">Q", field)
    v += struct.pack(">I", 0)          # flags
    v += struct.pack(">I", 0)          # rollback index location
    v += AVB_RELEASE
    v += b"\x00" * (AVB_HEADER_LEN - len(v))
    v += descriptors
    v += b"\x00" * (AVB_HEADER_LEN + aux - len(v))
    return bytes(v)


def avb_footed(image, partition, partition_size, salt):
    digest = hashlib.sha256(salt + image).digest()
    vbmeta = avb_vbmeta(avb_hash_descriptor(len(image), partition, salt, digest))
    offset = align(len(image), AVB_BLOCK)
    end = offset + align(len(vbmeta), AVB_BLOCK)
    if end + AVB_BLOCK > partition_size:
        raise SystemExit("a %d-byte image and its vbmeta image do not fit a %d-byte %s partition"
                         % (len(image), partition_size, partition))
    out = bytearray(image)
    out += b"\x00" * (offset - len(out))
    out += vbmeta
    out += b"\x00" * (partition_size - AVB_FOOTER_LEN - len(out))
    out += b"AVBf"
    out += struct.pack(">II", 1, 0)
    out += struct.pack(">QQQ", len(image), offset, len(vbmeta))
    out += b"\x00" * (partition_size - len(out))
    return bytes(out)


# ---------------------------------------------------------------- pack tools

RECOVERY = "system/bin/recovery"
SYSTEM_INIT = "skyward/system-init"
CONFIG = "skyward/device.toml"
FONT = "skyward/MiSansVF.ttf"
MONO = "skyward/KirkMono-Regular.ttf"
MONO_LICENSE = "skyward/KirkMono-OFL.txt"
COMMANDS = ["system/bin/7za", "system/bin/avbctl", "system/bin/resetprop",
            "system/bin/unzip", "system/bin/zstd"]
PROP_DEFAULT = "prop.default"
TASK_PROFILES = "system/etc/task_profiles.json"
MTP_RC = "system/etc/init/skyward-mtp.rc"

HERE = os.path.dirname(os.path.abspath(__file__))
PACK_SRC = os.path.join(HERE, "skyward-pack-src")


def _read_asset(name, fallback):
    path = os.path.join(HERE, name)
    if os.path.exists(path):
        return open(path, "rb").read()
    return open(fallback, "rb").read()


BUILD_VERSION = ["ro.build.version.release", "ro.build.version.security_patch",
                 "ro.vendor.build.security_patch"]
ADDED_PROPS = b"\nro.secure=0\nro.adb.secure=0\nro.debuggable=1\nro.ota.allow_downgrade=true\n"


def parse_extra(spec):
    """Split host-path:ramdisk-path[:mode]; the host path may carry a Windows
    drive letter, whose colon is not the separator."""
    parts = spec.rsplit(":", 2)
    if len(parts) == 3 and parts[2] and all(c in "01234567" for c in parts[2]) and len(parts[2]) in (3, 4):
        return parts[0], parts[1], int(parts[2], 8)
    host, guest = spec.rsplit(":", 1)
    return host, guest, 0o644


def without(props, names):
    out = bytearray()
    for line in props.splitlines(keepends=True):
        key = line.split(b"=", 1)[0]
        if key.decode("utf-8", "replace") in names:
            continue
        out += line
    return bytes(out)


def vendor_sdk(rd):
    e = rd.find(PROP_DEFAULT)
    if e is None:
        raise SystemExit("%s is not in the ramdisk" % PROP_DEFAULT)
    for line in e.data.decode("utf-8", "replace").splitlines():
        if line.startswith("ro.vendor.build.version.sdk="):
            try:
                return int(line.split("=", 1)[1].strip())
            except ValueError:
                return None
    return None


def partition_size(stock):
    size = os.path.getsize(stock)
    with open(stock, "rb") as f:
        f.seek(size - 64)
        if f.read(4) != b"AVBf":
            raise SystemExit("%s does not end in an AVB footer; give the whole recovery partition" % stock)
    return size


def cmd_list(args):
    header, kernel, ramdisk = parse_boot(open(args.image, "rb").read())
    print("header v%d  kernel %d bytes  ramdisk %d bytes"
          % (struct.unpack_from("<I", header, 40)[0], len(kernel), len(ramdisk)))
    rd = Ramdisk.decode(ramdisk)
    for e in rd.entries:
        print("%06o %5d:%-5d %10d  %s" % (e.mode, e.uid, e.gid, len(e.data), e.name))
    print("%d entries" % len(rd.entries))


def cmd_cat(args):
    header, kernel, ramdisk = parse_boot(open(args.image, "rb").read())
    e = Ramdisk.decode(ramdisk).find(args.path)
    if e is None:
        raise SystemExit("%s is not in the ramdisk" % args.path)
    sys.stdout.buffer.write(e.data)


def cmd_repack(args):
    data = open(args.image, "rb").read()
    header, kernel, ramdisk = parse_boot(data)
    rd = Ramdisk.decode(ramdisk)
    image = build_boot(header, kernel, rd.encode())
    open(args.out, "wb").write(image)
    print("wrote %s (%d bytes)" % (args.out, len(image)))


def cmd_recovery(args):
    size = partition_size(args.stock)
    header, kernel, ramdisk = parse_boot(open(args.stock, "rb").read())
    rd = Ramdisk.decode(ramdisk)
    # A stock recovery ramdisk has no third-party tree.
    for e in rd.entries:
        if e.name == "FFiles" or e.name.startswith("twres"):
            raise SystemExit("%s holds %s, which is not a stock recovery" % (args.stock, e.name))

    config = open(args.config, "rb").read()
    sdk = vendor_sdk(rd)
    if sdk is not None and b"{sdk}" in config:
        config = config.replace(b"{sdk}", str(sdk).encode())

    rd.replace(RECOVERY, open(args.binary, "rb").read())
    for command in COMMANDS:
        rd.link(command, "recovery")
    rd.add(SYSTEM_INIT, 0o755, open(args.system_init, "rb").read())
    rd.add(CONFIG, 0o644, config)
    rd.add(FONT, 0o644, open(args.font, "rb").read())
    rd.add(MONO, 0o644, open(args.mono, "rb").read())
    rd.add(MONO_LICENSE, 0o644, open(args.mono_license, "rb").read())
    if rd.find(TASK_PROFILES) is None:
        rd.add(TASK_PROFILES, 0o644, open(os.path.join(HERE, "task_profiles.json"), "rb").read())
    rd.add(MTP_RC, 0o644, open(os.path.join(HERE, "mtp.rc"), "rb").read())
    for spec in args.extra:
        host, guest, mode = parse_extra(spec)
        rd.add(guest, mode, open(host, "rb").read())

    props = rd.find(PROP_DEFAULT).data
    rd.replace(PROP_DEFAULT, without(props, BUILD_VERSION) + ADDED_PROPS)

    print("compressing %d bytes of cpio ..." % len(rd.archive()), file=sys.stderr)
    image = build_boot(header, kernel, rd.encode())
    salt = hashlib.sha256(image).digest()
    whole = avb_footed(image, "recovery", size, salt)
    open(args.out, "wb").write(whole)
    print("wrote %s (%d bytes kernel, %d bytes ramdisk, %d bytes in all)"
          % (args.out, len(kernel), len(image), len(whole)))


def cmd_verify(args):
    data = open(args.image, "rb").read()
    print("size %d (0x%x)" % (len(data), len(data)))
    header, kernel, ramdisk = parse_boot(data)
    print("magic %r  header v%d  kernel %d  ramdisk %d  os_version %#x  header_size %d"
          % (header[:8], struct.unpack_from("<I", header, 40)[0], len(kernel), len(ramdisk),
             struct.unpack_from("<I", header, 16)[0], struct.unpack_from("<I", header, 20)[0]))
    print("cmdline %r" % header[44:1580].split(b"\x00")[0])
    print("ramdisk lz4 legacy: %s" % (ramdisk[:4].hex(),))
    rd = Ramdisk.decode(ramdisk)
    print("cpio entries %d" % len(rd.entries))
    body = PAGE + align(len(kernel), PAGE) + align(len(ramdisk), PAGE)
    print("image body %d (0x%x); bytes between body and vbmeta are zero: %s"
          % (body, body, not any(data[body:struct.unpack(">Q", data[-44:-36])[0]])))
    footer = data[-64:]
    magic, maj, minr = footer[:4], *struct.unpack(">II", footer[4:12])
    osize, voff, vsize = struct.unpack(">QQQ", footer[12:36])
    print("footer %r v%d.%d  image %d (0x%x)  vbmeta %d (0x%x)  vbmeta size %d"
          % (magic, maj, minr, osize, osize, voff, voff, vsize))
    vb = data[voff:voff + vsize]
    print("vbmeta %r  auth %d  aux %d  algorithm %d  release %r"
          % (vb[:4], *struct.unpack(">QQ", vb[12:28]), struct.unpack(">I", vb[28:32])[0],
             vb[128:176].split(b"\x00")[0]))
    # Check the hash descriptor's digest the way libavb would.
    desc_at = AVB_HEADER_LEN
    tag, follow = struct.unpack(">QQ", vb[desc_at:desc_at + 16])
    image_size = struct.unpack(">Q", vb[desc_at + 16:desc_at + 24])[0]
    name_len, salt_len, digest_len, _flags = struct.unpack(">IIII", vb[desc_at + 56:desc_at + 72])
    name = vb[desc_at + 132:desc_at + 132 + name_len]
    salt = vb[desc_at + 132 + name_len:desc_at + 132 + name_len + salt_len]
    digest = vb[desc_at + 132 + name_len + salt_len:desc_at + 132 + name_len + salt_len + digest_len]
    want = hashlib.sha256(salt + data[:image_size]).digest()
    print("descriptor tag %d  partition %r  salt %d bytes  digest ok: %s"
          % (tag, name, salt_len, want == digest))


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = p.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("list")
    s.add_argument("image")
    s.set_defaults(func=cmd_list)
    s = sub.add_parser("cat")
    s.add_argument("image")
    s.add_argument("path")
    s.set_defaults(func=cmd_cat)
    s = sub.add_parser("repack")
    s.add_argument("image")
    s.add_argument("out")
    s.set_defaults(func=cmd_repack)
    s = sub.add_parser("verify")
    s.add_argument("image")
    s.set_defaults(func=cmd_verify)
    s = sub.add_parser("recovery")
    s.add_argument("--stock", required=True)
    s.add_argument("--binary", required=True)
    s.add_argument("--system-init", required=True)
    s.add_argument("--config", required=True)
    s.add_argument("--font", required=True)
    s.add_argument("--mono", required=True)
    s.add_argument("--mono-license", required=True)
    s.add_argument("--extra", action="append", default=[])
    s.add_argument("--out", required=True)
    s.set_defaults(func=cmd_recovery)
    args = p.parse_args(argv)
    args.func(args)


if __name__ == "__main__":
    main()
