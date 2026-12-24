cd /var/tmp/reader-audit/emu
r() { # name image installcmd
  podman run --rm -e BLS=$4 -v /var/tmp/reader-audit/emu:/emu:ro -v /var/tmp/reader-audit/emu/out:/out $2 bash -c "$3 && /emu/gen/gen.sh $1" 2>&1 | tail -7
}
r ubuntu docker.io/library/ubuntu:latest 'apt-get update -qq >/dev/null 2>&1; apt-get install -y -qq grub-common >/dev/null 2>&1' ''
r fedora registry.fedoraproject.org/fedora:rawhide 'dnf install -y -q grub2-tools >/dev/null 2>&1' 1
r tumbleweed registry.opensuse.org/opensuse/tumbleweed:latest 'zypper -q --non-interactive install --no-recommends grub2 sed >/dev/null 2>&1' ''
r arch docker.io/library/archlinux:latest 'pacman -Sy --noconfirm grub >/dev/null 2>&1' ''
