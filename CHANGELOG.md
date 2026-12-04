# Changelog

All notable changes to lamboot-reader are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.3]

### Added
- A manual page, `man/lamboot-reader.1`, shipped in the crate. It documents
  every command and option, including `cmdline --kernel`, and the exit codes.
  It was kept in lamboot-tools before and had fallen out of date. No change
  in behaviour.

## [0.1.2]

### Changed
- thiserror moved to version 2, the one distributions carry. No change in
  behaviour.

## [0.1.1]

First release on crates.io. No change to the parser or the command.

### Changed
- The test fixtures carry made-up filesystem and LVM identifiers.
- The roadmap says what 0.1.x is for and what comes next.

## [0.1.0]

Initial standalone release, extracted from the `lamboot-tools` workspace (where
it was `lamboot-grub-cfg`) into its own repository and renamed.

### Added
- `grub.cfg` reader: lexer + parser + resolver. Flattens `menuentry`/`submenu`,
  models `--class`/recovery, extracts kernel/initrd/effective cmdline.
- `/etc/default/grub` reader for the keys that affect bootability.
- `grubenv` reader (`saved_entry`, `next_entry`, `recordfail`).
- `resolve_default` (which entry GRUB would boot) and `compare_cmdline` (drift
  between the generated menu and the operator config).
- `lamboot-reader` CLI with `--json` output.

### Scope
- Validated against Proxmox VE's `grub-mkconfig` output; best-effort elsewhere.
  See `ROADMAP.md` for the path to a universal cross-distro boot-entry reader.
