# GRUB comparison harness

Compares what `lamboot-reader` says GRUB would boot with what GRUB 2.12 itself boots. `grub-emu` is GRUB's menu and script engine as a Linux program, so the default-entry rules in the answers are GRUB's, not this crate's reading of the manual. The unit tests can't catch a wrong rule, because their expected values are what the author thought GRUB does. Run this before each release.

Nothing here ships in the crate (`Cargo.toml` excludes `scripts/`). It needs podman and network access, because it pulls distribution images and installs their GRUB packages. The generated `grub.cfg` files are GNU GRUB's text (GPL-3.0-or-later), so they stay in the scratch folder and never go into this repository.

## Setup

```sh
export AUDIT_DIR=/var/tmp/lamboot-reader-audit      # any scratch folder
cargo build --release && export READER_NEW=$PWD/target/release/lamboot-reader
export READER_OLD=/path/to/previous/lamboot-reader    # the release to compare with; any build works if you only want one column
scripts/audit/setup.sh                                # copies emu/ to $AUDIT_DIR/emu, adds the pve2-stock fixture
podman build -t reader-audit-emu -f scripts/audit/emu/Containerfile scripts/audit/emu
```

The host also needs `grub-editenv` (package `grub-common`) and Python 3.

## Run

```sh
$AUDIT_DIR/emu/gen/all.sh                 # grub-mkconfig in Debian, Ubuntu, Fedora, openSUSE and Arch containers
cd $AUDIT_DIR/emu
python3 mkcases.py debian13-stock debian13-saved ubuntu-stock ...   # the selectors to try for each generated folder; names ending in -saved get saved_entry and next_entry cases
for c in cases/*.json; do
  podman run --rm -v $AUDIT_DIR/emu:/emu reader-audit-emu python3 /emu/matrix.py /emu/$c
done                                      # GRUB's answer for every case, into res/
python3 summ.py                           # one line per file: agree, submenu, unresolved, lone id, other (new) and old counts
python3 compare.py FILE...                # every disagreement, with GRUB's answer next to each reader's
python3 argcmp.py                         # kernel path and arguments against what GRUB passed to `linux`
python3 mkconstructs.py && podman run ... matrix.py   # the one-construct files (if, function, source, ...); then cc.py prints them side by side
python3 cli_diff.py                       # old against new on every command, text and JSON
python3 hostile/run.py FILE...            # oversized and malformed inputs under a memory limit and a timeout
scripts/audit/fuzz1.sh TARGET [SECONDS]   # one fuzz target; needs nightly and cargo-fuzz
```

`matrix.py` takes the case file as its argument, copies the fixture folder, sets the grubenv, and has `grub-emu` load the file through a pty. It presses Enter on the highlighted entry (again if a submenu opens) and reads back the entry that ran. To make `grub-emu` run the files, `run1.sh` turns `linux` lines into a function that prints and stops, turns `initrd` and `search` into no-ops and neutralizes the display commands. Everything that decides numbering and default selection is the file's own.

## What counts as agreement

`summ.py` compares by entry id (the title when there's no id). A selector that matches nothing makes GRUB boot the first item of the level it searched, which `lamboot-reader` now does as well, so those cases agree. Cases GRUB itself can't resolve to an entry (a default that names a submenu, where GRUB opens the menu) are counted separately as `submenu`, and the reader's error for them is the expected answer.

Not covered: a real Proxmox VE `grub.cfg`, BLS entries, `os-prober` entries and BIOS (`grub_platform=pc`) behavior. Every run is `efi`.
