#!/bin/sh
# Seeds the corpora from the test fixtures. Safe to rerun.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
fixtures="$here/../tests/fixtures"
for target in grub_cfg grubenv default_grub resolve; do mkdir -p "$here/corpus/$target"; done
cp -n "$fixtures/pve2-grub.cfg" "$here/corpus/grub_cfg/"
cp -n "$fixtures/pve2-grubenv" "$here/corpus/grubenv/"
cp -n "$fixtures/pve2-default-grub" "$here/corpus/default_grub/"
{ cat "$fixtures/pve2-grub.cfg"; printf '\0'; cat "$fixtures/pve2-grubenv"; printf '\0'; cat "$fixtures/pve2-default-grub"; } \
    > "$here/corpus/resolve/pve2"
for dir in "$here"/regression/*/; do
    [ -d "$dir" ] || continue
    target=$(basename "$dir")
    mkdir -p "$here/corpus/$target"
    cp -n "$dir"* "$here/corpus/$target/" || true
done
