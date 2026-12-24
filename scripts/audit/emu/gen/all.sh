#!/bin/bash
# Generates grub.cfg files with each distribution's own grub-mkconfig, into $AUDIT_DIR/emu/out.
# Needs podman and network access (it pulls images and installs packages).
set -u
: "${AUDIT_DIR:?set AUDIT_DIR to a scratch folder}"
cd "$AUDIT_DIR/emu"
r() { # name image install-command bls
  podman run --rm -e BLS="$4" -v "$AUDIT_DIR/emu:/emu:ro" -v "$AUDIT_DIR/emu/out:/out" "$2" bash -c "$3 && /emu/gen/gen.sh $1" 2>&1 | tail -7
}
# Debian's own settings (submenu and recovery entries) come from grub2-common; without them gen.sh's fallback file turns the submenu off.
r debian13 docker.io/library/debian:13 'apt-get update -qq >/dev/null 2>&1; apt-get install -y -qq grub-common grub2-common >/dev/null 2>&1; cp /usr/share/grub/default/grub /etc/default/grub' ''
r ubuntu docker.io/library/ubuntu:latest 'apt-get update -qq >/dev/null 2>&1; apt-get install -y -qq grub-common >/dev/null 2>&1' ''
r fedora registry.fedoraproject.org/fedora:rawhide 'dnf install -y -q grub2-tools >/dev/null 2>&1' 1
r tumbleweed registry.opensuse.org/opensuse/tumbleweed:latest 'zypper -q --non-interactive install --no-recommends grub2 sed >/dev/null 2>&1' ''
r arch docker.io/library/archlinux:latest 'pacman -Sy --noconfirm grub >/dev/null 2>&1' ''
