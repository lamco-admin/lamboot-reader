#!/bin/bash
# Copies the emulator scripts to $AUDIT_DIR/emu (the containers mount that folder) and adds the
# repository's own Proxmox-shaped fixture as the file `pve2-stock`.
set -eu
: "${AUDIT_DIR:?set AUDIT_DIR to a scratch folder}"
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
mkdir -p "$AUDIT_DIR/emu/out/pve2-stock" "$AUDIT_DIR/emu/res" "$AUDIT_DIR/emu/cases"
cp -r "$here/emu/." "$AUDIT_DIR/emu/"
# The fixture uses $menuentry_id_option without defining it, so in GRUB its ids wouldn't exist.
{ printf '%s\n' 'menuentry_id_option="--id"' 'export menuentry_id_option'; cat "$repo/tests/fixtures/pve2-grub.cfg"; } > "$AUDIT_DIR/emu/out/pve2-stock/grub.cfg"
cp "$repo/tests/fixtures/pve2-default-grub" "$AUDIT_DIR/emu/out/pve2-stock/default-grub"
