# Changelog

All notable changes to lamboot-reader are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
