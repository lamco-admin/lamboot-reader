# Roadmap

`lamboot-reader` is, today, a Proxmox-focused reader for **GRUB** boot
configuration. The long-term goal is a **universal boot-entry reader**: a single
library that can answer "what would this machine boot, and with what cmdline?"
across the major Linux boot-configuration formats — regardless of distro or
bootloader.

This file records that trajectory so the scope stays honest at each stage. It is
**not publishable as a general-purpose crate today** — the parser is validated
only against Proxmox's `grub.cfg` layout and degrades to best-effort elsewhere.

## Where it is now (v0.1.x)

- **grub.cfg**: real lexer + parser + resolver. Flattens `menuentry`/`submenu`,
  models `--class`/recovery, extracts kernel/initrd/cmdline, and resolves the
  default entry via `grubenv` + numeric/saved-entry semantics.
- **/etc/default/grub**: shell-syntax operator config (the keys that affect
  bootability).
- **grubenv**: the persistent `saved_entry`/`next_entry`/`recordfail` store.
- Validated against Proxmox VE's `10_linux` layout (linear partition + LVM root).

## Phase 1 — make the GRUB reader genuinely distro-general

- Stop hard-erroring on unmodeled directives (`configfile`, `multiboot2`/
  `module2` for Xen/Hurd, `devicetree` for ARM): skip-and-continue, and model
  multiboot entries as a first-class variant.
- Cross-distro fixtures: Fedora (legacy non-BLS), Arch, Ubuntu, Debian,
  openSUSE (including `grub-btrfs` snapshot submenus), plus `os-prober`
  dual-boot entries. Fix the edge cases each surfaces.
- Decouple the Lamco-specific drift logic (`compare_cmdline` against
  `/etc/default/grub` for the `cmdline-sync` workflow) from the general
  parse → model → resolve core (feature-gate or move to the binary).
- Curate a crate-root API (re-export the entry points) instead of exposing
  every module.

## Phase 2 — BootLoaderSpec (BLS)

The pivotal coverage gap. Fedora 30+, RHEL/CentOS 8+, and openSUSE (grub2-bls)
ship a `grub.cfg` that is a thin `blscfg` shim; the real entries live in
`/boot/loader/entries/*.conf`. Add a BLS reader (a simple key=value format) and
merge those entries into the unified entry model. This single phase unlocks the
entire Red Hat and SUSE families.

## Phase 3 — systemd-boot, and the unified model

- Read systemd-boot's `loader/entries/*.conf` and `loader.conf`.
- Present one entry model and one "what would boot by default" resolver across
  grub.cfg + BLS + systemd-boot.

## Distribution / attribution

Binary releases and distro packages must carry a `THIRD_PARTY_NOTICES.md`
aggregating dependency license texts (MIT and Apache-2.0 both require it in
binary distributions — a hard packaging requirement on most distros). Generated
from the lockfile by `cargo-about` (`about.toml` + `about.hbs`) and refreshed in
`publish/build-binary.sh`. lamboot-reader's own code needs no upstream
attribution — it is original work, not a fork.

## Why this is worth doing

The niche is empty. On crates.io today: `grub_mkconfig_lib` generates config,
`grub-bootimage` builds images, `blctl` manages BLS + grubenv, `systemd-boot-gen`
generates systemd-boot config — but **nothing reads an existing grub.cfg as a
library**, and nothing presents a unified view across formats. A universal
boot-entry reader is on-brand for a bootloader project and fills a real gap.
