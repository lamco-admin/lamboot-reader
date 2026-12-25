# Changelog

All notable changes to lamboot-reader are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.1] - 2026-12-25

### Behavior change
- Where `grub.cfg` runs `blscfg`, the tool doesn't read the entries it loads from
  `/boot/loader/entries`, and in 0.2.0 it answered from what was left with exit 0
  or 2: "UEFI Firmware Settings" as the default, an empty command line, drift
  that wasn't there. A wrong answer is worse than a failure, so it now exits 1
  with a message starting `[blscfg-unread]`, also for a file named with
  `--grub-cfg`:
  - when no entry in the file boots Linux: `list-kernels`, `default`, `cmdline`
    and `compare-cmdline`;
  - when there are Linux entries too: `default`, `cmdline` and
    `compare-cmdline`, unless the chosen entry stands above the `blscfg` line
    and the selector matched it; `cmdline --kernel` for a version that isn't
    listed.
- The library's `resolve_default` returns `ResolveError::BlscfgUnread` in the
  same cases.

### Added
- `GrubCfg::blscfg_line`.

### Fixed
- On Fedora, RHEL and openSUSE, which keep GRUB's files in `/boot/grub2`, every
  command that reads `grub.cfg` or `grubenv` without being told where failed with
  "could not read grub.cfg at /boot/grub/grub.cfg". Without `--grub-cfg`,
  `list-kernels`, `default`, `cmdline` and `compare-cmdline` now read
  `/boot/grub2/grub.cfg` when `/boot/grub/grub.cfg` isn't there. Without
  `--grubenv`, the `grubenv` beside the `grub.cfg` that was found is read, and
  with `--grub-cfg` or when no `grub.cfg` is found, `/boot/grub/grubenv` and then
  `/boot/grub2/grubenv`. A path given with either option is used as before.
- When no `grub.cfg` is at either path, the error names both and `--grub-cfg`.
  A missing `grubenv` names the paths looked at.

## [0.2.0] - 2026-12-24

This release changes answers that scripts may rely on, and the library's public
types, so it's a minor version bump under 0.x. Nothing on crates.io depends on
`lamboot-reader` and 0.1.4 had 19 downloads when the changes were measured.

The behavior was checked against GRUB 2.12's own `grub-emu` on 288 default
selectors (numbers, `>` paths, ids, titles, saved and one-shot entries) over
`grub-mkconfig` output from Debian 13, Ubuntu, Arch Linux, openSUSE Tumbleweed,
classic-style Fedora and a Proxmox-shaped fixture. The 0.1.4 binary agreed with
GRUB on 78 of them. This release agrees on 277, and the other 11 select a
submenu, which GRUB opens instead of booting an entry, so the tool answers with
an error on purpose. The harness is in `scripts/audit`.

### Behavior changes

Each row is the answer before this release, then after it.

- **A selector that matches nothing** (a removed kernel's saved id, an unknown id
  or title, an empty `saved_entry`, a number past the last item): exit 1 with
  "did not match any menuentry id or numeric index" (60 of the 288), then the
  first item of the menu level being searched, exit 0, reason `fallback`. A
  warning on stderr, an `unmatched:` line in the text of `default`, and an
  `unmatched` field in the JSON say so. A path that stops matching inside a
  submenu lands on that submenu's first entry, as GRUB does.
- **A bare id that exists only inside a submenu** (`saved_entry`, `next_entry` or
  `GRUB_DEFAULT`): that entry, exit 0 (26 of 26 measured cases), then the first
  item, as above, because GRUB looks for a lone id among the top-level items.
- **A numeric default** (changed earlier in this series, listed because the
  answer differs from 0.1.4): `GRUB_DEFAULT=2` named the older kernel on every
  stock Debian, Ubuntu, Arch, openSUSE and Proxmox-shaped file, then names
  `UEFI Firmware Settings`, as GRUB does. GRUB numbers the items of the menu and
  counts a submenu as one (35 wrong answers on 0.1.4, none now). `GRUB_DEFAULT=3`
  went from a kernel to the first item, as it's past the last one.
- **A default that names a submenu** (`GRUB_DEFAULT=1`, or the submenu's id or
  title): the submenu's first entry, exit 0, then exit 1 with "selects a
  submenu". GRUB opens the submenu and waits for a choice, so no single entry is
  the answer (11 of the 288). The error now names the variable it came from
  (`GRUB_DEFAULT`, `saved_entry` or `next_entry`).
- **A missing grubenv**: `default`, `cmdline` and `compare-cmdline` exited 1,
  then they treat it as empty, so a numeric or id default resolves. With
  `GRUB_DEFAULT=saved` it's still an error, and the message now says that
  `saved_entry` lives in grubenv. The `grubenv` command still needs the file.
- **A command-line usage error** (`lamboot-reader bogus`): exit 2, the same code
  `compare-cmdline` uses for drift, then exit 1. Exit code 3 ("internal error")
  was documented and never produced; the claim is gone. Exit 2 now means only
  drift.
- **An input that isn't a regular file, or is over 64 MiB**: read until memory
  ran out (`/dev/zero`) or blocked forever (a FIFO), then refused with an error,
  exit 1.
- **Entry headers**: `--id=NAME` set no id, an option before the title became
  the title, and a title such as `'It'"'"'s'` came out as `It`. They now read as
  GRUB reads them.

### Changed
- `GrubCfg` gains `menu` (the menu as GRUB numbers it, with `MenuItem` and
  `Submenu`) and `unsupported` (the constructs listed below), and
  `ResolvedDefault` gains `unmatched`. `ResolveError` gains `SelectsSubmenu`,
  drops `IndexOutOfRange`, and `NotFound` and `SelectsSubmenu` carry the
  `variable` they came from. `ResolveError`, `ResolveReason` and `MenuEntryKind`
  are now `#[non_exhaustive]`, so adding a variant later isn't a breaking change.
  The command-line JSON adds no field except `unmatched`, and only when a
  selector matched nothing.
- `--help`, the manual page and the library docs no longer say that LamBoot's host
  install and kernel hook use `lamboot-reader`. Nothing in LamBoot calls it today.
- The README, the roadmap, the library docs, `--help` and the manual now say what
  was checked (the `grub-mkconfig` output of five distributions and a
  Proxmox-shaped fixture, not a real Proxmox file) instead of "validated against
  PVE". They no longer promise `${var}` substitution, which never happened, call
  `grubenv` JSON-only, or say `default` answers "right now".
- `--help`, the README and the manual list what the tool doesn't evaluate: `if`,
  `function`, `source`, `blscfg`, a `set default=` in `grub.cfg`, base-0 number
  syntax and variable expansion.
- `Cargo.toml` excludes `scripts/`, so the audit harness doesn't ship in the crate.

### Added
- Warnings on stderr, leaving stdout and the JSON alone, for the constructs the
  parser reads but doesn't evaluate. `unsupported construct` names a `function`
  that defines entries, a `source` (except the `custom.cfg` hook that
  grub-mkconfig writes into every file), `blscfg`, and an `if` with entries in
  more than one branch. `stale_cfg_default` and a warning report a literal
  `set default=` in `grub.cfg` that disagrees with `GRUB_DEFAULT`, which means
  the file was generated from older settings. The answer is still for
  `/etc/default/grub`, never resolved from `grub.cfg`.
- `scripts/audit`, the harness that compares the tool with `grub-emu` 2.12. It
  needs podman and network access, and holds no generated GRUB text.

### Fixed
- Variable expansion in `/etc/default/grub` is bounded. A line such as
  `A="$A$A"` repeated doubled a value each time, so a 1.3 KB file asked for
  2.9 GB (found by the `default_grub` fuzz target). Expansion may now add at most
  16 MiB to the values of one file, and a reference past that is left as written.
- A `then` followed by an entry on the same line (`then menuentry 'x' { ... }`)
  swallowed the entry.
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
  title (`\>` writes a literal `>`).
- A `${name}` reference in an unquoted word on a `linux` or `initrd` line no longer
  fails the whole file with "stray closing brace at top level". The lexer took the
  `{` for a block opener. Hand-written loopback ISO entries
  (`iso-scan/filename=${isofile}`) hit it. A `#` inside a word (`a#b`) no longer
  starts a comment, and `menuentry --id NAME` now sets the entry's id instead of
  being ignored.
- Non-ASCII text is no longer corrupted. Menu titles and kernel arguments came out
  with each byte of a multi-byte character read as its own character, so
  "Options avancées" became "Options avancÃ©es" in every localized menu.

### Security
- The lock file now pins serde_json 1.0.157 (was 1.0.154, which `cargo audit` and
  `cargo deny` flag as RUSTSEC-2026-0649, -0650 and -0659) and replaces the yanked
  serde 1.0.229 entry. `cargo install --locked` builds from this lock file.

### Known gaps
- `grubenv` values: a backslash isn't decoded (`grub-editenv` writes `\\` for one)
  and a `#` at the end of a value is dropped as padding.
- Entries from `blscfg` (Fedora and openSUSE with BLS) aren't listed. The tool
  warns, and `default` answers with the first item it can see.
- A numeric default is decimal only; GRUB reads C's base-0 numbers.
- A path that continues past a plain entry (`0>1` where item 0 isn't a submenu)
  stays an error, because GRUB's rule for it wasn't measured.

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
