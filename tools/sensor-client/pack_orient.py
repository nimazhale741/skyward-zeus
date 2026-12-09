#!/usr/bin/env python3
"""Put a new recovery service and the orientation helper into a Skyward image.

The image given is one already built (the one the phone runs); its ramdisk is
taken apart, `system/bin/recovery` is replaced by the binary given, the
helper is added as `system/bin/skyward-orient`, and nothing else changes.
The ramdisk is packed again and the image written with an unsigned AVB
footer of its own, padded to the size of the partition, as skyward_pack does.

  python pack_orient.py --base IMAGE --binary B --helper H --out O
"""
import argparse
import hashlib
import importlib.util
import os
import sys

HELPER = "system/bin/skyward-orient"


def load_pack():
    here = os.path.dirname(os.path.abspath(__file__))
    pack = os.path.join(here, "skyward_pack.py")
    if not os.path.exists(pack):
        raise SystemExit("skyward_pack.py is not beside this script")
    spec = importlib.util.spec_from_file_location("skyward_pack", pack)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", required=True)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--helper", required=True)
    parser.add_argument("--out", required=True)
    args = parser.parse_args()
    pack = load_pack()

    size = os.path.getsize(args.base)
    header, kernel, ramdisk = pack.parse_boot(open(args.base, "rb").read())
    rd = pack.Ramdisk.decode(ramdisk)
    binary = open(args.binary, "rb").read()
    helper = open(args.helper, "rb").read()
    before = len(rd.entries)
    rd.replace(pack.RECOVERY, binary)
    if rd.find(HELPER) is not None:
        rd.replace(HELPER, helper)
    else:
        rd.add(HELPER, 0o755, helper)
    print("compressing %d bytes of cpio ..." % len(rd.archive()), file=sys.stderr)
    image = pack.build_boot(header, kernel, rd.encode())
    whole = pack.avb_footed(image, "recovery", size, hashlib.sha256(image).digest())
    if len(whole) != size:
        raise SystemExit("the image is %d bytes, the partition %d" % (len(whole), size))
    with open(args.out, "wb") as f:
        f.write(whole)

    # Read the image back and make sure it holds what was meant to go in.
    header, kernel, ramdisk = pack.parse_boot(open(args.out, "rb").read())
    back = pack.Ramdisk.decode(ramdisk)
    got_binary = back.find(pack.RECOVERY)
    got_helper = back.find(HELPER)
    print("entries: %d before, %d after" % (before, len(back.entries)))
    print("recovery: %d bytes, %s" % (len(got_binary.data), "same as built" if got_binary.data == binary else "DIFFERENT"))
    print("helper:   %d bytes, mode %o, %s" % (len(got_helper.data), got_helper.mode & 0o777,
                                               "same as built" if got_helper.data == helper else "DIFFERENT"))
    print("wrote %s (%d bytes)" % (args.out, os.path.getsize(args.out)))
    if got_binary.data != binary or got_helper.data != helper:
        raise SystemExit("the image does not hold what was built")


if __name__ == "__main__":
    main()
