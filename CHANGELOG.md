# Changelog

All notable changes to lamboot-reader are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed
- `--help`, the manual page and the library docs no longer say that LamBoot's host
  install and kernel hook use `lamboot-reader`. Nothing in LamBoot calls it today.
  The README no longer claims it applies "GRUB's own selection rules" without
  saying which ones.

### Fixed
- Two crashes. Writing to a closed pipe (`lamboot-reader list-kernels | head`)
  exited 101 with a panic message, because `println!` panicked before the
  program's own broken-pipe handling ran. Output now stops quietly, and any other
  write error exits 1. A file of deeply nested `submenu` blocks overflowed the
  stack and aborted the process (exit 134); nesting beyond 64 levels is now an
  "unsupported" parse error.
- `compare-cmdline` no longer reports false drift. A GRUB variable on an entry's
  `linux` line (Ubuntu's `$vt_handoff`) was listed as an extra argument and made
  the command exit 2. `/etc/default/grub.d/*.cfg` was never read, a value such as
  `"$GRUB_CMDLINE_LINUX boot=zfs"` was not expanded, and a comment after a quoted
  value (`GRUB_TIMEOUT="5" # wait`) made the whole file "malformed". The drop-in
  files are now read in name order after `/etc/default/grub`, an earlier
  assignment is expanded in a later one, and a trailing comment is ignored.
- Saved, titled and submenu defaults resolve. With `GRUB_SAVEDEFAULT=true`,
  choosing an older kernel under "Advanced options" stores
  `saved_entry=<submenu id>><entry id>`, and `GRUB_DEFAULT="1>1"` or
  `GRUB_DEFAULT="<title>"` name entries the same way. The resolver only matched a
  single id against the flattened list, so each of these failed with "did not
  match any menuentry id" and exit 1. `GRUB_DEFAULT`, `saved_entry` and
  `next_entry` now take a `>` separated path whose parts are an index, an id or a
  title (`\>` writes a literal `>`), and a bare id that exists only inside a
  submenu still resolves.
- A numeric `GRUB_DEFAULT` now names the item GRUB would pick. The resolver
  indexed a flattened list of every entry, but GRUB numbers the items of the menu
  and counts a submenu as one, so with a normal entry, a submenu of two kernels
  and "UEFI Firmware Settings", `GRUB_DEFAULT=2` returned the older kernel and
  exited 0. `GrubCfg` gains a `menu` tree (`MenuItem`, `Submenu`) that records
  the real structure, and an index that lands on a submenu is the new
  `ResolveError::SelectsSubmenu`.
- A `${name}` reference in an unquoted word on a `linux` or `initrd` line no longer
  fails the whole file with "stray closing brace at top level". The lexer took the
  `{` for a block opener. Hand-written loopback ISO entries
  (`iso-scan/filename=${isofile}`) hit it. A `#` inside a word (`a#b`) no longer
  starts a comment, and `menuentry --id NAME` now sets the entry's id instead of
  being ignored.

### Fixed
- Non-ASCII text is no longer corrupted. Menu titles and kernel arguments came out
  with each byte of a multi-byte character read as its own character, so
  "Options avancées" became "Options avancÃ©es" in every localized menu.

### Security
- The lock file now pins serde_json 1.0.157 (was 1.0.154, which `cargo audit` and
  `cargo deny` flag as RUSTSEC-2026-0649, -0650 and -0659) and replaces the yanked
  serde 1.0.229 entry. `cargo install --locked` builds from this lock file.

## [0.1.4]

### Changed
- The test fixtures are now written for the tests. Those in 0.1.0 to 0.1.3
  were copied from a Proxmox VE host: `pve2-default-grub` was GNU GRUB's
  `/etc/default/grub` template with two settings changed, and the two
  `.cfg` files were grub-mkconfig output, which reproduces code from GRUB's
  scripts. That material is GNU GRUB's, under GPL-3.0-or-later, not this
  crate's MIT OR Apache-2.0. The new fixtures keep the shape the tests
  need (a top-level entry, a submenu with recovery entries, a function, if
  blocks) with none of GRUB's text. `pve2-grub-with-lamboot.cfg`, which no
  test used, is removed. No change in behaviour.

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
