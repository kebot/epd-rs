#!/system/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# On the tablet, as root: sh try.sh FOLDER   (the two files of build.sh in it)
# Runs this engine from memory only: a restart brings the system's own back.
mkdir -p /dev/epdt; grep -q ' /dev/epdt ' /proc/mounts || mount -t tmpfs -o mode=755 tmpfs /dev/epdt; chcon u:object_r:system_file:s0 /dev/epdt
[ -x $1/epdbridge ] && [ -x $1/epdbridge-c ] || { echo "MISSING FILES: nothing changed"; exit 1; }
setprop ctl.stop go103-epd; for i in 1 2 3 4 5 6 7 8 9 10; do pidof epdbridge epdbridge-c >/dev/null || break; sleep 0.3; done; umount -l /system/bin/epdbridge
rm -f /dev/epdt/*; cp $1/epdbridge $1/epdbridge-c /dev/epdt/; chmod 755 /dev/epdt/*; chcon u:object_r:system_file:s0 /dev/epdt/*
mount --bind /dev/epdt/epdbridge /system/bin/epdbridge; setprop ctl.start go103-epd; sleep 5
[ -z "$(pidof epdbridge)" ] && { umount /system/bin/epdbridge; setprop ctl.start go103-epd; sleep 2; echo "fell back"; }
ps -A -o PID,PPID,RSS,TIME,ARGS | grep '[e]pdbridge'
