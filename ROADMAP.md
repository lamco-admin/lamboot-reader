# Roadmap

`lamboot-reader` is, today, a Proxmox-focused reader for **GRUB** boot
configuration. The long-term goal is a **universal boot-entry reader**: a single
library that can answer "what would this machine boot, and with what cmdline?"
across the major Linux boot-configuration formats, whatever the distro or
bootloader.

This file records that path. Today the parser is checked against the
`grub-mkconfig` output of Debian, Ubuntu, Arch, openSUSE and Fedora (classic
style) and a hand-written Proxmox-shaped fixture, and not against a real Proxmox
file or BLS entries, so treat it as a GRUB reader for Debian-family hosts.

## Where it is now (v0.1.x)

- **grub.cfg**: real lexer + parser + resolver. Flattens `menuentry`/`submenu`,
  models `--class`/recovery, extracts kernel/initrd/cmdline, and resolves the
  default entry via `grubenv` + numeric/saved-entry semantics.
- **/etc/default/grub**: shell-syntax operator config (the keys that affect
  bootability).
- **grubenv**: the persistent `saved_entry`/`next_entry`/`recordfail` store.
- Checked against `10_linux` output (linear partition + LVM root) from five
  distributions, and a Proxmox-shaped fixture.

## First: A GRUB reader for every distro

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

## Then: Boot Loader Specification (BLS) entries

The largest coverage gap. Fedora 30+, RHEL/CentOS 8+, and openSUSE (grub2-bls)
ship a `grub.cfg` that is a thin `blscfg` shim; the real entries live in
`/boot/loader/entries/*.conf`. Add a BLS reader (a simple key=value format) and
merge those entries into the unified entry model. That covers the Red Hat and SUSE families.

## Then: systemd-boot, and one model

- Read systemd-boot's `loader/entries/*.conf` and `loader.conf`.
- Present one entry model and one "what would boot by default" resolver across
  grub.cfg + BLS + systemd-boot.

## Distribution / attribution

Binary releases and distro packages must carry a `THIRD_PARTY_NOTICES.md`
aggregating dependency license texts (MIT and Apache-2.0 both require it in
binary distributions, and most distros require it of a package). Generated
from the lockfile by `cargo-about` (`about.toml` + `about.hbs`) and refreshed in
`publish/build-binary.sh`. lamboot-reader's own code needs no upstream
attribution. It's original work.

## Why this is worth doing

The niche is empty. On crates.io today: `grub_mkconfig_lib` generates config,
`grub-bootimage` builds images, `blctl` manages BLS + grubenv, `systemd-boot-gen`
generates systemd-boot config. Nothing reads an existing grub.cfg as a
library, and nothing presents one view across formats.
