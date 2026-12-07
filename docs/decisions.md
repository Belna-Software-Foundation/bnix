# bnix design decisions

The record of what has been decided and why. Locked decisions are not
reopened without a concrete reason. Add new entries at the bottom of the
relevant section with a date.

This file replaces the decision record of the earlier from-scratch
kernel project of the same name. Nothing from that record carries over.

## Locked

### D1. bnix is a Linux-based desktop OS (2026-12-06)
A cohesive, macOS-style operating system for ordinary PCs on the Linux
kernel: `.app` bundles, a `/System` / `/Applications` / `/Users`
hierarchy, one native IPC, BeOS-class responsiveness. It is a platform
with its own app model and APIs, not a distribution.
- Why Linux: driver and software coverage. Effort goes into the layers
  above the base, where distributions are weakest.
- The reasons to choose bnix: it stays smooth, apps just work, the
  system cannot rot, everything is findable, there is one of
  everything, and nothing is lost by switching.

### D2. Stock kernel (2026-12-06)
Stock Linux source with our own configuration. No patches and no
out-of-tree modules. BPF programs loaded at runtime are allowed.
- Why: every patch is a tax on each kernel bump and a risk to the
  driver story, which is the reason for using Linux at all.
- M1 uses the Arch kernel package unchanged. Our own configuration
  lands when the first change is needed, M10 at the latest.

### D3. GNU components allowed; glibc is the libc (2026-12-06)
- Why: binary compatibility with existing drivers, libraries and
  applications, including proprietary GPU drivers and games.
- Rejected: a non-GNU stack (musl, LLVM-only). It would have required a
  glibc container for most third-party software.

### D4. Base: pinned Arch snapshot, built with mkosi (2026-12-06)
The base is binary packages from a frozen Arch Linux snapshot,
assembled into the system image. No package manager ships in the image.
- Why Arch: near-vanilla upstream packages, current kernel and Mesa.
- Why not our own source bootstrap: none of the differentiating work is
  in the base, and it would add a permanent update burden. This can be
  revisited if the project grows.
- Rule: the base is an implementation detail. Nothing above it may
  depend on Arch specifics, so the base stays swappable.
- Only glibc, the kernel syscall interface and the bnix IPC protocol
  are public ABI.

### D5. systemd underneath; the launcher is the session root (2026-12-06)
systemd handles boot, hardware, mounts and base daemons. The bnix
launcher runs at the root of each user session in a delegated cgroup
subtree and owns everything in it.
- Why: the base daemons expect systemd, and the cohesion users feel
  comes from the session layer.
- Rejected: our own PID 1. Large effort for nothing a user would
  notice. Nothing above the launcher sees systemd, so this can change.

### D6. All bnix code is Rust (2026-12-06)
- Why: memory safety in daemons that parse input from less-trusted
  processes; a proven all-Rust desktop stack exists (COSMIC on
  Smithay); the compiler is a strict reviewer for machine-written code.
- Cost accepted: no stable Rust ABI and no implementation inheritance.
  See D7.

### D7. The IPC protocol is the ABI (2026-12-06)
The stable binary interface is the IPC protocol, plus a C ABI on any
shared library. A Rust API is never a stable binary interface. Apps
link the SDK and toolkit statically. A C-ABI client library serves
other languages.
- Why: Rust cannot offer ABI-stable dynamic libraries, and a protocol
  boundary has no class layout to break. This is the Fuchsia model.
- Cost accepted: each app carries a private copy of the toolkit (no
  shared text pages), and a system update does not change the toolkit
  inside existing apps.
- Rule that follows: anything that must look or behave the same in
  every app lives in the window server or a service.

### D8. IPC model and transport (2026-12-06)
- The launcher is the name server and does on-demand activation. It is
  never in the data path. Connections are peer to peer.
- Transport: `SOCK_SEQPACKET` Unix sockets with `SCM_RIGHTS`, behind a
  narrow transport trait.
- Handles are file descriptors. Objects are multiplexed by ID over one
  connection; an fd is spent only when a capability is transferred.
- Bulk data goes by sealed memfd or dmabuf. Messages are capped at
  64 KiB.
- Rejected: Binder. Its one-copy and priority-inheritance advantages
  are mostly cancelled by out-of-band bulk data and the rule that UI
  never blocks on IPC; its synchronous thread-pool model fights async
  Rust; it requires a Rust-enabled kernel build.
- Rejected: bus1 (not merged). Rejected: D-Bus as the system bus (a
  broker in the data path).
- Known gap: no priority inheritance. The launcher raises a service's
  cgroup weight while it has foreground clients.
- Known cost: two copies per small message.

### D9. IDL and wire format (2026-12-06)
Our own IDL, modeled on Fuchsia's FIDL.
- Wire format: little-endian, 8-byte aligned, fixed layout with
  out-of-line data, fds out of band and referenced by index.
- Methods are identified by a hash of their fully qualified name, so
  adding a method never breaks an old client.
- Extensible tables for data that will evolve; fixed structs for data
  that will not.
- Rejected: Cap'n Proto. fd passing is not first-class, and this format
  is the ABI, so we need full control of it.
- Concrete syntax is settled in M2.

### D10. Filesystem layout and volumes (2026-12-06)
- The root filesystem is one sealed, read-only erofs image, with
  dm-verity and A/B slots for atomic updates and rollback.
- `/System` is bnix's own tree. `/Applications`, `/Library`,
  `/Users/<name>` and `/Volumes` are writable and live on a btrfs data
  volume (snapshots, reflinks).
- `/usr`, `/bin`, `/lib`, `/etc` and `/var` are the base's Unix tree:
  real directories on the sealed image, hidden by the file manager.
- Rejected: moving `/usr` behind a symlink into `/System`. macOS keeps
  `/usr` real too, and a symlinked `/usr` risks breaking systemd's
  mount sandboxing.
- Rejected: hiding paths at the kernel level (needs a kernel patch).
- Rejected: btrfs snapshots for the system volume. A sealed image gives
  verification and trivially atomic updates.

### D11. Layer-tree window server (2026-12-06)
The window server is a scene graph of layers. Native apps submit a
layer tree and property animations over bnix IPC, and the server runs
the animations at display refresh. Foreign apps use Wayland; a Wayland
surface is a leaf layer holding one buffer.
- Why: Wayland is buffer-per-surface, so every frame of an animation
  needs the app to render and commit. A stalled app means a stalled
  animation. Server-side animation removes that failure.
- Built on Smithay. We do not go below it.
- Desktop policy (global menu, window levels, spaces, dock) is part of
  the native protocol, not a private Wayland extension.

### D12. Our own toolkit (2026-12-06)
Designed around layers. One event loop per window, on its own thread.
Layer contents are drawn by a CPU rasterizer behind a painter trait; a
GPU backend can replace it later.
- Why our own: no existing Rust toolkit is built around server-side
  layers.
- Why CPU first: correct and deterministic in headless tests; GPU
  compositing still happens in the server.
- Text shaping and font rasterization come from existing crates.

### D13. App bundles (2026-12-06)
`Name.app/Contents/` holds `Info.toml` (manifest), `x86_64/`
(executables), `Resources/` and `Libraries/`. Bundles are relocatable.
Launch services indexes them and keeps a compiled index, so nothing
parses TOML on the launch path. Installation is copying the bundle.

### D14. Responsiveness policy (2026-12-06)
- Every app and service runs in its own cgroup v2 node, created by the
  launcher.
- Foreground apps get CPU and I/O weight; background apps get memory
  limits; apps that are not visible are frozen.
- PSI drives the response to pressure, through `rgd`.
- A foreground-aware scheduler may be loaded through sched_ext, only
  where it measurably beats the stock scheduler.
- UI code never blocks on synchronous IPC.

### D15. Async runtimes (2026-12-06)
The IPC core is runtime-agnostic. Services use tokio. The window server
uses calloop, because Smithay is built on it. The toolkit has its own
loop per window.

### D16. Build or borrow (2026-12-06)
Build what is above the launcher, user-visible, or an interface apps
program against. Borrow what is below the launcher and invisible, and
wrap it in a native service.
- Built: launcher, IPC, app model, SDK, window server, toolkit, shell,
  attributes and queries, resource policy and scheduler, configuration
  store, native network/power/media services, permissions, scripting,
  format translators, updater, backup, portal bridge.
- Borrowed: kernel, glibc, systemd, Mesa, Smithay's hardware layer, the
  PipeWire engine, iwd, BlueZ, CUPS.

### D17. License: MPL-2.0 (2026-12-06)
Everything in the repository is MPL-2.0.
- Why: file-level copyleft keeps changes to bnix open, while apps that
  statically link the SDK and toolkit can use any license.
- Rejected: GPL-2.0. With a statically linked SDK it would force every
  app to be GPL-compatible.
- Dependencies must be MIT, Apache-2.0, BSD, ISC, Zlib, Unicode or
  MPL-2.0. No GPL or LGPL crates are linked into bnix binaries.
- Exception: BPF programs are dual MPL/GPL, because the kernel requires
  a GPL-compatible license for them. Verify the accepted license
  strings in the kernel's `include/linux/license.h`.

### D18. Platform and environment (2026-12-06)
- amd64 only. arm64 is out of scope.
- UEFI only.
- Targets: QEMU/KVM with virtio first, real PCs in M14.
- Dev host: Kubuntu on amd64.

### D19. Image build tooling (2026-12-07, M1)
- mkosi is pinned by tag and commit (v27.1) in the Makefile, which
  clones it into `build/tools/`. It is never installed on the host.
- mkosi builds its own tools tree from Ubuntu 26.04 (`resolute`), so the
  host needs only Python, apt, QEMU and OVMF. That tree carries pacman;
  mkosi pulls `archlinux-keyring` out of the pinned snapshot itself, so
  the keyring always matches the pin.
- Why Ubuntu, not the Debian default: an Ubuntu host has the Ubuntu
  keyring already, so no host package is needed to bootstrap the tree.
- The tools tree adds `udev`: mkosi compiles the image's hwdb with the
  tools tree's `systemd-hwdb`, which Ubuntu ships in `udev` and mkosi's
  Ubuntu tools tree omits. Without it the image has no `hwdb.bin`.
- Why the tools tree is not pinned to a snapshot: it does not change
  what goes into the image, only the tools that assemble it. The
  package manifest is the reproducibility check.
- Everything generated (mkosi checkout, tools tree, caches, images)
  lives in `build/`; `make clean` removes it.

### D20. Building bnix binaries for the image (2026-12-07, M1)
- `image/mkosi.build.chroot` runs chrooted in the image with `gcc` as a
  build-only package, so every binary links against the image's glibc.
- The Rust toolchain is the host rustup toolchain named in
  `rust-toolchain.toml`, mounted read-only into the build. One pinned
  toolchain serves host `cargo test` and the image build, and the build
  needs no network.
- Builds are `--locked --offline`. When the first crate dependency
  arrives, it is fetched on the host into a cache that the build
  mounts, or vendored. Settle that then.
- Rejected: Arch's `rust` package (version follows the snapshot, not
  the pin); rustup inside the build (needs network in the build).

### D21. Image shape for M1 (2026-12-07, M1)
- GPT disk: a 256 MiB ESP holding one UKI at `EFI/BOOT/BOOTX64.EFI`,
  and an erofs root (lz4hc, GPT read-only flag). No boot loader menu.
- No `root=`: systemd-gpt-auto-generator finds the root partition by
  type on the disk the UKI came from.
- The initrd is mkosi's generic default initrd, built from the same
  pin, with bnix's os-release (`image/mkosi.initrd.conf`). Its module
  initrd carries mkosi-initrd's default module set only
  (`KernelInitrdModules=default`); unset, it carried every module and
  the UKI was 220 MiB instead of 92 MiB. Trimming the initrd further is
  left for later.
- `systemd.volatile=state`: `/var` is a tmpfs, the root stays
  read-only. Replaced by the data volume in M7.
- `/etc/machine-id` is empty in the image: systemd overmounts a
  transient ID, and no boot counts as a first boot (machine-id(5)).
- The base's package list is recorded at
  `/System/Library/Base/packages` (`name version` per line) and next to
  the image as `bnix-<profile>.packages`.
- Two mkosi profiles over one package set: `test` (bootcheck unit,
  power-off) and `dev` (root autologin on the serial console). The
  dev profile must never ship.

### D22. What is at `/` (2026-12-07, M1)
`/` holds the bnix tree, the base's Unix tree, and nothing else:
`Applications Library System Users Volumes`, the usr-merge links
`bin sbin lib lib64`, `etc usr var root`, the API mount points
`dev proc sys run tmp`, `boot`, and the links `home -> Users` and
`mnt -> Volumes`. bootcheck fails on any other entry.
- Removed: `/opt` and `/srv` (nothing can be installed into a sealed
  root; Arch's `ftp`/`http` system users keep a nonexistent home under
  `/srv`, which is harmless for nologin accounts), and `/efi`.
- `/boot` is the ESP mount point: systemd-gpt-auto-generator mounts the
  ESP there by default, on demand. `/efi` would only be used with a
  separate XBOOTLDR partition, so one of the two had to go and `/boot`
  needs no override.
- `/home -> Users` and `/mnt -> Volumes` keep software that assumes
  `/home/$USER` or mounts on `/mnt` working. `/etc/tmpfiles.d/home.conf`
  overrides systemd's, which would create `/home` and `/srv` at boot and
  fail on the read-only root.
- Kept as is: `/root` (root's home until users are settled in M7/M8;
  macOS uses `/var/root`), `/lib64` (the ELF interpreter path in every
  x86-64 binary, System V ABI), and the usr-merge links.
- Hiding: like macOS, the shell shows the full tree. macOS hides the
  Unix tree in Finder with the `UF_HIDDEN` flag, which `ls` ignores; the
  bnix file manager will do the same with an attribute baked into the
  image (erofs carries xattrs). The attribute is chosen in M7 or M9.

## Open questions

Each is settled in the milestone that first needs it.

- Concrete IDL syntax (M2).
- Job manifest format for services (M2).
- Bundle manifest fields (M4).
- Configuration store design and how `/etc` is populated (M7).
- Users, authentication and privilege elevation (M7, M8).
- Entitlement vocabulary and sandbox profile (M8).
- Attribute schema and query language (M9).
- Our own kernel configuration (M10 at the latest).
- Update delivery format and signing chain (M12).
