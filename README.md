# lamboot-reader

[![CI](https://github.com/lamco-admin/lamboot-reader/actions/workflows/ci.yml/badge.svg)](https://github.com/lamco-admin/lamboot-reader/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

A reader and resolver for **GRUB** boot configuration on Linux hosts:
`grub.cfg`, `/etc/default/grub`, and `grubenv`. It answers "which entry would
GRUB boot, with what cmdline?" and detects drift between the generated menu and
the operator config.

**Status:** Proxmox-focused today. It was checked against the `grub-mkconfig`
output of Debian 13, Ubuntu, Arch Linux, openSUSE Tumbleweed and Fedora (classic,
non-BLS style), by comparing its answers with GRUB 2.12's own (`grub-emu`) on the
default-entry selectors of each file (see [`scripts/audit`](scripts/audit)). It
was also run on a hand-written Proxmox-shaped fixture. It was not run against a real
Proxmox VE `grub.cfg`, a Fedora or openSUSE install that uses BLS entries
(`blscfg`), `os-prober` entries or BIOS boot. See [`ROADMAP.md`](ROADMAP.md) for
the path to a universal, cross-distro boot-entry reader (grub.cfg + BLS +
systemd-boot).

## What it parses

| File | Module | Public entry |
|---|---|---|
| `/boot/grub/grub.cfg` | `parser` | `parse_grub_cfg` |
| `/etc/default/grub` | `default_grub` | `parse_default_grub` |
| `/boot/grub/grubenv` | `grubenv` | `parse_grubenv` |

## What it answers

- **"Which menuentry would GRUB boot right now?"** `resolve_default` ties
  all three inputs together and follows GRUB's selection rules for the
  cases it models: `next_entry` one-shot wins; then `GRUB_DEFAULT=saved` routes
  through grubenv's `saved_entry`; then `GRUB_DEFAULT` is read as a `>` path of
  indexes, ids or titles (a submenu counts as one numbered item); else entry 0.
  A selector that matches nothing (a removed kernel's saved id, a number past the
  last item, an id that exists only inside a submenu) boots the first item of the
  menu level it was searching, as GRUB does. The tool says so on stderr, in the
  text output (`unmatched:`) and in the JSON (`unmatched`). A selector that names
  a submenu is an error, because GRUB opens the submenu instead of booting an
  entry.
  The tool is not yet used by LamBoot's installer or kernel hook.
- **"Is the kernel cmdline in grub.cfg consistent with what
  `/etc/default/grub` declares?"** `compare_cmdline` reports drift
  in both directions, ignoring `root=` and `ro`/`rw` which `update-grub`
  injects from the live mount table rather than `GRUB_CMDLINE_*`.
- **"What kernels does GRUB know about?"** `GrubCfg::kernel_versions`
  and `GrubCfg::entry_by_kernel_version` give the install tool a stable
  view of the boot menu independent of menu numbering.

## CLI

`lamboot-reader` ships with the crate. Subcommands all accept
`--json` for machine-readable output. They read `/etc/default/grub`, and
`/boot/grub/grub.cfg` (Debian, Ubuntu, Arch, Proxmox) or, when that file isn't
there, `/boot/grub2/grub.cfg` (Fedora, RHEL, openSUSE), with the `grubenv`
beside the `grub.cfg` that was found. `--grub-cfg` and `--grubenv` name other
files; with `--grub-cfg` and no `--grubenv`, `grubenv` is looked for in
`/boot/grub`, then in `/boot/grub2`:

```
lamboot-reader list-kernels        # one line per menuentry (--json has titles)
lamboot-reader default             # show the entry GRUB would boot
lamboot-reader cmdline             # cmdline of the default entry
lamboot-reader cmdline --kernel 6.17.13-11-pve
lamboot-reader compare-cmdline     # drift detection; exits 2 on drift
lamboot-reader parse-default-grub  # GRUB_CMDLINE_*, GRUB_DEFAULT, ...
lamboot-reader grubenv             # saved_entry, next_entry, recordfail (--json: all keys)
```

Each input file must be a regular file of at most 64 MiB. A FIFO, a device
such as `/dev/zero`, a directory or a larger file is refused with an error
instead of being read.

Exit codes: `0` success, `1` any error (an unreadable or unparsable file, an
unresolvable default, a command-line usage error), `2` drift found by
`compare-cmdline`. Nothing else exits 2, so a script can trust it.

## Scope

Proxmox-focused. The parser handles the `grub-mkconfig` output shape of a
Proxmox VE host (one top-level menuentry, one "Advanced options" submenu of
per-kernel and recovery entries, plus the `20_memtest86+` and
`30_uefi-firmware` entries) and the same shape from Debian, Ubuntu, Arch Linux,
openSUSE and Fedora's classic non-BLS layout. It doesn't implement GRUB's script
language:

- `linux` / `linuxefi` and `initrd` / `initrdefi` are accepted as
  synonyms. `linux16` and `initrd16` entries show no kernel.
- `submenu` blocks recurse, to 64 levels.
- `set <var>=<value>` populates `GrubCfg::variables`.
- `configfile`, `multiboot{,2}`, `module{,2}`, `devicetree` directives
  surface as `GrubCfgError::Unsupported`. They signal a config shape
  the parser doesn't handle yet, and the operator should know.
- Unknown directives (`load_video`, `insmod`, `search`, `echo`, …) are
  silently skipped.

## What it doesn't model

GRUB builds its menu by running `grub.cfg`. This tool reads the file and picks
out the `menuentry`, `submenu`, `set`, `linux` and `initrd` lines, so a
hand-written file that relies on the script language can be misread. Where the
tool can tell, it prints `unsupported construct` and the line number on stderr
and leaves stdout and the JSON alone:

- **`if`, `elif`, `else`.** Nothing is evaluated, so every entry in the file is
  counted. The tool warns when entries sit in more than one branch of one `if`.
  An entry in a single branch (the firmware entry in stock files) isn't flagged,
  because the tool can't tell which stock conditions hold.
- **`function`.** The body is skipped. The tool warns when it defines entries.
- **`source` (and `.`).** The file isn't followed, and the tool warns. The
  `custom.cfg` hook that `grub-mkconfig` writes into every file is the one
  exception, so entries added in a real `custom.cfg` aren't counted and aren't
  flagged.
- **`blscfg`.** Fedora and openSUSE can build entries from
  `/boot/loader/entries`, which the tool doesn't read. When no entry written in
  `grub.cfg` boots Linux, `list-kernels`, `default`, `cmdline` and
  `compare-cmdline` exit 1 with a message starting `[blscfg-unread]`. When
  `grub.cfg` has Linux entries of its own too, `default`, `cmdline` and
  `compare-cmdline` answer only if the chosen entry stands above the `blscfg`
  line and the selector matched it, and give the same refusal otherwise.
  `list-kernels` then lists the entries it can see, `cmdline --kernel` answers
  for those and refuses any other version, and both warn. `grubenv` and
  `parse-default-grub` don't depend on the menu. A script can match exit status
  1 with a stderr line starting `lamboot-reader: [blscfg-unread]`; nothing is
  printed on stdout, with `--json` too.
- **`set default=` and `set fallback=` in `grub.cfg`.** Not resolved. GRUB
  follows the file's own `default`, while the tool answers from `GRUB_DEFAULT`
  in `/etc/default/grub` and from grubenv, which is what the next `update-grub`
  writes. When the file carries a literal `default` that disagrees (a file
  generated before `/etc/default/grub` was edited), the tool warns. A default
  that refers to a variable, such as `${saved_entry}`, can't be compared.
  `fallback` and `timeout` are recorded and not used.
- **Number syntax.** A numeric `GRUB_DEFAULT` is decimal digits only. GRUB reads
  C's base-0 numbers, so `0x1` and `010` mean something else there.
- **Variables.** `$var` and `${var}` in titles and kernel arguments are kept as
  written, not expanded.

The fixtures in `tests/fixtures/` are written for the tests, in the
shape of a Proxmox VE host's files, and they're the canonical statement
of what's supported. To cover another distribution, write a fixture in
the shape of its grub.cfg and add a test case to `src/parser.rs`. Don't
copy a generated grub.cfg or a stock `/etc/default/grub`: Both carry
GNU GRUB's text, which is GPL-3.0-or-later, and this crate is MIT OR
Apache-2.0.

## License

Licensed under either of MIT ([LICENSE-MIT](LICENSE-MIT)) or Apache-2.0
([LICENSE-APACHE](LICENSE-APACHE)) at your option.
