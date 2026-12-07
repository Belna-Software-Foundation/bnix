# bnix status

Last updated: 2026-12-07

## Current state

M1 (image pipeline) is done: `make test` passes headless from a clean
checkout. The next milestone is M2 (IPC and launcher); its spec file,
`docs/milestones/M2.md`, has to be written before work starts.

## Next up

1. Write `docs/milestones/M2.md`.
2. M2: IDL compiler, wire format, runtime, name service, echo service,
   CLI client. Settle the IDL syntax and the job manifest format.

## Roadmap

A milestone is done when its acceptance test passes headless and this
file is updated. M1 to M4 are a walking skeleton through every layer.

- [x] M1. Image pipeline: build the image, boot it in QEMU, verify the
      layout
- [ ] M2. IPC and launcher: IDL compiler, wire format, runtime, name
      service, echo service, CLI client
- [ ] M3. Compositor as the session: layer scene graph, Wayland
      surfaces as leaf layers, a stock Wayland terminal
- [ ] M4. First app bundle: indexed from `/Applications`, launched by
      name into its own cgroup
- [ ] M5. Native display protocol: layer trees and server-side
      animations
- [ ] M6. Toolkit v0: layers, text, input, a minimal widget set
- [ ] M7. Shell: data volume, login, menu bar, dock, settings,
      configuration store
- [ ] M8. App model: sandbox, permissions, out-of-process file dialogs,
      signing
- [ ] M9. Attributes and queries
- [ ] M10. Responsiveness: app freezing, `rgd`, scheduler work,
      measured against a stock desktop
- [ ] M11. System services: network, power, Bluetooth, media, printing
- [ ] M12. Image hardening: verity, A/B updates, rollback, installer,
      backup
- [ ] M13. Foreign apps: Xwayland, Flatpak portal bridge
- [ ] M14. Real hardware
- [ ] Later: scripting, format translators

## Works

- `make image` builds the `test` and `dev` images from the pinned Arch
  snapshot (`image/mkosi.conf.d/snapshot.conf`, 2026/12/07) with a
  pinned mkosi (v27.1) and its own Ubuntu 26.04 tools tree. Nothing is
  installed on the host.
- The image: GPT, ESP with one UKI at `EFI/BOOT/BOOTX64.EFI`
  (automounted at `/boot`), erofs root found by partition type, `/var`
  on tmpfs, no pacman, bnix os-release (initrd included).
- `/` holds only the bnix tree, the base's Unix tree, API mount points,
  `/boot`, and the links `home -> Users` and `mnt -> Volumes` (D22).
- `bootcheck` is built in the image chroot against the image's glibc
  with the toolchain from `rust-toolchain.toml`, and installed at
  `/System/Library/Tests/bootcheck`. All eight checks pass: the seven
  from the M1 spec plus `root-entries`, which pins what is at `/`.
- `make test`: `cargo test --workspace` (11 parser tests) and a
  headless KVM boot that ends in `BNIX-BOOT-OK` and a clean power-off.
- `make run`: the dev image with root logged in automatically on the
  serial console (Ctrl-a x quits QEMU; `systemctl poweroff` shuts down).
- `make bump-base`: moved the pin 2026/12/06 to 2026/12/07 and
  reported no package changes, which was checked against the two
  snapshots' repository databases.
- Reproducibility: three builds from the 2026/12/07 pin (two clean, one
  incremental) produced byte-identical package lists.

## Measurements

M1, 2026-12-07. Host: Kubuntu 26.04, 32 threads, 14 GiB RAM, NVMe.
Guest: QEMU 10.2.1, KVM, q35, 2 vCPUs, 2 GiB, virtio-blk, OVMF 4M.

| What | Value |
|---|---|
| Disk image (`bnix-test.raw`) | 564.7 MiB apparent, 397 MiB allocated |
| Root partition (erofs, lz4hc) | 303.7 MiB |
| ESP | 260 MiB, holding a 92.0 MiB UKI |
| UKI: kernel / generic initrd | 16.6 MiB / 61.6 MiB (zstd) + module initrd |
| Packages in the image | 84 (kernel 7.3.7-arch1-1, glibc 2.44) |
| Boot to `BNIX-BOOT-OK`, QEMU start (5 runs) | median 6.95 s, range 6.82–7.94 s |
| Same, guest time since kernel start | median 5.83 s, range 5.73–6.34 s |
| `systemd-analyze` (dev image) | kernel 0.65 s + initrd 2.62 s + userspace 2.50 s |
| Clean `make image`, both profiles | 6 m 45 s (network-bound; see below) |
| Clean `make test` (test profile only) | 2 m 10 s |
| Incremental `make image`, both profiles | 48 s |

Clean builds download the tools tree (2.7 GiB unpacked) and the Arch
packages; the two clean runs differ by mirror throughput, not by work.

## Known problems

- The initrd is mkosi's generic one: 61.6 MiB, 94 packages (cryptsetup,
  LVM, network bits) and 2.6 s of the boot. A purpose-built initrd is
  the biggest boot-time win available. Revisit in M10 or earlier if it
  gets in the way.
- `systemd-journal-catalog-update` and `systemd-update-done` run on
  every boot: `/var` is a fresh tmpfs, so `ConditionNeedsUpdate=/var`
  always holds. Goes away with the persistent data volume (M7), or
  stamp it at build time.
- The ESP is 256 MiB for a 92 MiB UKI; it stays generous until A/B
  slots (M12) settle how many UKIs it holds.
- The dev image has no `poweroff`/`reboot` shims (they are in Arch's
  `systemd-sysvcompat`, left out to keep the package set minimal). Use
  `systemctl poweroff`.
- mkosi warns that systemd-nsresourced is unavailable on the host and
  falls back to a plain unprivileged user namespace. Harmless.
