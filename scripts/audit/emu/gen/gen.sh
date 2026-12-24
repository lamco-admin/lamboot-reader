#!/bin/bash
# runs inside a distro container: gen.sh NAME  -> /out/NAME-<variant>/{grub.cfg,default-grub,grubenv}
name=$1
set +e
MK=$(command -v grub-mkconfig || command -v grub2-mkconfig)
PROBE=$(command -v grub-probe || command -v grub2-probe)
mv "$PROBE" "$PROBE.real" 2>/dev/null
cat > "$PROBE" <<'P'
#!/bin/bash
t=""; for a in "$@"; do case $a in --target=*) t=${a#--target=};; esac; done
case $t in
 device) echo /dev/vda2;; fs_uuid) echo 11111111-2222-3333-4444-555555555555;; fs) echo ext2;;
 partmap) echo msdos;; abstraction) ;; drive) echo "(hd0,msdos2)";; hints_string) echo "--hint-bios=hd0,msdos2 --hint-efi=hd0,msdos2 --hint-baremetal=ahci0,msdos2";;
 bios_hints|efi_hints|baremetal_hints) echo "--hint-bios=hd0,msdos2";; compatibility_hint) echo "(hd0,msdos2)";; *) echo ext2;;
esac
P
chmod +x "$PROBE"
mkdir -p /boot/grub /etc/default
[ -f /etc/default/grub ] || printf '%s\n' 'GRUB_TIMEOUT=5' 'GRUB_DISTRIBUTOR="$(sed "s, release .*$,," /etc/system-release 2>/dev/null || . /etc/os-release; echo ${NAME:-linux})"' 'GRUB_DEFAULT=saved' 'GRUB_DISABLE_SUBMENU=true' 'GRUB_TERMINAL_OUTPUT="console"' 'GRUB_CMDLINE_LINUX="rhgb quiet"' 'GRUB_DISABLE_RECOVERY="true"' > /etc/default/grub
for v in 6.8.0-9 6.11.0-2 6.12.0-1; do
  : > /boot/vmlinuz-$v; : > /boot/initrd.img-$v; : > /boot/initramfs-$v.img; : > /boot/config-$v
done
variant() { # NAME  "extra lines for /etc/default/grub"
  v=$1; shift
  d=/out/$name-$v; mkdir -p $d
  base=/etc/default/grub; [ -f /etc/default/grub.orig ] || cp -f $base /etc/default/grub.orig 2>/dev/null || : > /etc/default/grub.orig
  { cat /etc/default/grub.orig; printf '%s\n' "$@"; } > $base
  GRUB_DEVICE=/dev/vda2 $MK -o $d/grub.cfg >$d/mkconfig.log 2>&1
  echo "$name-$v: rc=$? lines=$(wc -l < $d/grub.cfg)"
  cp $base $d/default-grub
}
variant stock
variant saved 'GRUB_DEFAULT=saved' 'GRUB_SAVEDEFAULT=true'
variant nosub 'GRUB_DISABLE_SUBMENU=y'
variant num2 'GRUB_DEFAULT=2' 'GRUB_TIMEOUT=7'
[ -n "$BLS" ] && variant classic 'GRUB_ENABLE_BLSCFG=false'
variant title 'GRUB_DEFAULT="Advanced options for $(. /etc/os-release; echo "$NAME")>$(. /etc/os-release; echo "$NAME") GNU/Linux, with Linux 6.8.0-9"'
ls /etc/grub.d > /out/$name-stock/grub.d.list 2>/dev/null
cp /etc/os-release /out/$name-stock/os-release
