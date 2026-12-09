# skyward-root

The root managers' payloads the recovery carries: every aarch64 LKM from one
KernelSU release, `ksud`, and the licence they are distributed under, and
FolkPatch's KernelPatch image (`kpimg`) with `kptools`, the program that
patches a boot image's kernel with it.

The KernelSU modules are KernelSU's own, taken from
[`tiann/KernelSU`](https://github.com/tiann/KernelSU) release `v3.3.1`.
KernelSU is GPL-3.0-or-later; the `LICENSE` beside them is its licence.

The FolkPatch payloads are from release `115404` of
[`LyraVoid/FolkPatch`](https://github.com/LyraVoid/FolkPatch): `kpimg` is the
KernelPatch image the release patches a kernel with, and `kpimg.version`
holds its layout version (`0.13.3`). `libkptools.so` is the release's aarch64
`kptools`; on the phone it is written out as `kptools`, the name it answers
to. Skyward calls `kptools unpack`, then
`kptools -p -i kernel.ori -k kpimg -o kernel` with no `-S`, which patches in
root-key mode with the superkey zeroed, and then `kptools repack`. FolkPatch's
app sets the SuperKey on its first start; the recovery neither makes one up
nor keeps one. The staged release carried no licence file; add the one the
release publishes before redistributing these payloads.

`scripts/fetch-kernelsu.sh` refreshes the KernelSU folder from the newest
release, or from `SKYWARD_KSU_TAG`. A build uses the files committed here
unless `SKYWARD_KSU_LATEST=1` asks `build.sh` to fetch first, which keeps
ordinary builds reproducible and offline. The FolkPatch payloads are updated
by hand from its releases.

The KMI names are `android<release>-<kernel>`. A phone's own Android release
and kernel release pick the default; the KernelSU page lets another be
chosen.
