#!/bin/bash
d=$1; ov=$2
w=$(mktemp -d); cp -r "$d"/. "$w"/
{ cat /emu/prelude.cfg; perl -pe 's/(^|[;{]\s*|^\s+)(linux|linuxefi|linux16)(\s)/$1bootmark$3/g; s/\bloadfont\b/false/g; s/^(\s*)(search|initrd|initrdefi|initrd16)\b/$1true/; s/\b(terminal_output|terminal_input|background_image)\b/true/g' "$d/grub.cfg"; echo; echo 'set timeout=-1'
  [ -n "$ov" ] && echo "set default=\"$ov\""; } > "$w/grub.cfg"
python3 /emu/drive.py "$w"
rm -rf "$w"
