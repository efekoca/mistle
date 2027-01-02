#!/bin/bash
# real.sh deb|image: as root on a stock Ubuntu machine, or on Debian in a virtual one (vm.sh). The system's own desktop with its login screen, on a screen that the kernel or the machine makes:
# a first start from the app grid, the log-out it asks for, the login after it, the lock screen, Launch at Login, the package's removal.
set -uo pipefail
export DEBIAN_FRONTEND=noninteractive OUT=/w/out; HOW=$1
sed -i '/^XDG_\|^PATH/d' /etc/environment  # the runner's own folders, forced on everybody
. /etc/os-release; echo "$PRETTY_NAME $(uname -r)"
touch $OUT/steps.txt; chmod 666 $OUT/steps.txt
# GNOME leaves out this very screen, and its login screen may leave out Wayland. A tag stays for good, so this comes before the screen.
mkdir -p /etc/udev/rules.d; for r in 61-mutter 61-gdm; do ln -sf /dev/null /etc/udev/rules.d/$r.rules; done; udevadm control --reload
# The desktop's own network service would take the machine off the net on 24.04, and its results with it.
systemctl mask NetworkManager NetworkManager-wait-online > /dev/null 2>&1
[ ! -d /etc/netplan ] || { printf 'network:\n  version: 2\n  renderer: networkd\n' > /etc/netplan/00-network-manager-all.yaml; chmod 600 /etc/netplan/00-network-manager-all.yaml; }
DESKTOP=ubuntu-desktop-minimal; [ $ID = debian ] && DESKTOP="gnome-core gdm3 xdg-desktop-portal-gnome"
{ apt-get update -q; apt-get install -y -q $DESKTOP gnome-text-editor python3-gi python3-pil gir1.2-gst-plugins-base-1.0 mesa-vulkan-drivers gdb procps
  [ $ID = debian ] || modprobe vkms || { apt-get install -y -q "linux-modules-extra-$(uname -r)"; modprobe vkms; }
  [ $HOW != image ] && apt-get install -y -q /w/stage/mistle_*.deb; } > $OUT/install.log 2>&1 || tail -20 $OUT/install.log
[ $ID = debian ] || for c in /sys/class/drm/card[0-9]; do echo "$c $(readlink -f $c)"; readlink -f $c | grep -q vkms || echo "SUBSYSTEM==\"drm\", KERNEL==\"$(basename $c)\", TAG+=\"mutter-device-ignore\"" >> /etc/udev/rules.d/99-trial.rules; done
udevadm control --reload; udevadm trigger -s drm; udevadm settle
useradd -m -G video,input,render -s /bin/bash probe; echo 'probe:mistle' | chpasswd; U=$(id -u probe); chmod 755 /home/probe
printf '[daemon]\nWaylandEnable=true\nAutomaticLoginEnable=true\nAutomaticLogin=probe\nTimedLoginEnable=true\nTimedLogin=probe\nTimedLoginDelay=2\n' > /etc/gdm3/$([ $ID = debian ] && echo daemon || echo custom).conf
# Opens the shell for the questions of the trial.
e=/home/probe/.local/share/gnome-shell/extensions/probe@trial; mkdir -p $e /home/probe/.config
if [ "$(gnome-shell --version | grep -o '[0-9]*' | head -1)" -lt 45 ]; then echo 'function init() { return { enable() { global.context.unsafe_mode = true; }, disable() {} }; }'
else echo 'export default class { enable() { global.context.unsafe_mode = true; } disable() {} }'; fi > $e/extension.js
echo '{"uuid": "probe@trial", "name": "Probe", "description": "Opens the shell to the trial.", "shell-version": ["43", "44", "45", "46", "47", "48", "49", "50", "51"]}' > $e/metadata.json
echo yes > /home/probe/.config/gnome-initial-setup-done; apt-get purge -y -q gnome-initial-setup > /dev/null 2>&1; rm -f /etc/xdg/autostart/gnome-initial-setup*
if [ $HOW = image ]; then install -m 755 /w/stage/Mistle-x86_64.AppImage /home/probe/Mistle.AppImage; START="GLib.spawn_command_line_async('/home/probe/Mistle.AppImage')"
else START="Shell.AppSystem.get_default().lookup_app('app.getmistle.mistle.desktop').activate()"; fi
chown -R probe: /home/probe
as() { sudo -u probe env -i HOME=/home/probe USER=probe LANG=C.UTF-8 PATH=/usr/bin:/bin OUT=$OUT T=/w/trial XDG_RUNTIME_DIR=/run/user/$U DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$U/bus bash -c "rm -f /tmp/hand; source /w/trial/common.sh; $1"; }
sudo -u probe env -i HOME=/home/probe PATH=/usr/bin:/bin dbus-run-session bash -c "gsettings set org.gnome.shell enabled-extensions \"['probe@trial', 'ubuntu-dock@ubuntu.com']\"; gsettings set org.gnome.shell welcome-dialog-last-shown-version 999; gsettings set org.gnome.desktop.screensaver lock-delay 0; gsettings set org.gnome.desktop.interface enable-hot-corners false"
up() { for _ in $(seq 60); do as 'js 1' 2>/dev/null | grep -q "^(true" && { sleep 4; return; }; sleep 1; done; echo "FAIL  no desktop" >> $OUT/steps.txt; logs; exit 0; }
logs() { journalctl -b --no-pager -o short-precise > /tmp/j.txt; gzip -c /tmp/j.txt > $OUT/all.gz; grep -i "mistle\|drawing on" /tmp/j.txt | grep -v "sudo\|COMMAND\|apparmor" | tail -120 > $OUT/journal.txt; grep -i "JS ERROR" -A4 /tmp/j.txt | tail -60 > $OUT/js-errors.txt
  for c in /var/crash/*.crash; do [ -e "$c" ] || continue; d=/tmp/crash-$(basename "$c"); apport-unpack "$c" "$d" > /dev/null 2>&1; { echo "== $c"; head -c 300 "$d/Date" "$d/ProcCmdline" "$d/Signal" 2>/dev/null; DEBUGINFOD_URLS=https://debuginfod.ubuntu.com timeout 150 gdb -batch -ex "set debuginfod enabled on" -ex "bt 30" "$(cat "$d/ExecutablePath")" "$d/CoreDump"; } 2>&1 | tail -70 >> $OUT/crashes.txt; done; }
# What an agent does that shows nothing.
stuck() { local p; p=$(pgrep -x mistle | head -1); { echo "== $(date +%T) $p"; tr '\0' '\n' < /proc/$p/environ | grep "WAYLAND\|XDG_\|MISTLE"; ls -l /proc/$p/fd; timeout 60 gdb -batch -p "$p" -ex "thread apply all bt 25"; } >> $OUT/stuck.txt 2>&1; }
snowing() { as "check '$1: it snows' until_true 25 snows; check 'one agent' test \"\$(pgrep -x mistle | wc -l)\" = 1"; as snows || stuck; }
shell() { pgrep -u probe -x gnome-shell | head -1; }
again() { local was=$1; for _ in $(seq 40); do [ -n "$(shell)" ] && [ "$(shell)" != "$was" ] && break; sleep 1; done; up; }  # after a log-out
session() { loginctl list-sessions --no-legend | awk '$3 == "probe" && /seat0/ { print $1; exit }'; }
# GNOME 43 crashes in this machine as a session ends (bye.sh), and would turn all extensions off for it.
[ $HOW = bye ] || systemctl --global mask org.gnome.Shell-disable-extensions.service > /dev/null 2>&1
[ $HOW != bye ] || { . /w/trial/bye.sh; logs; exit 0; }
systemctl restart gdm3; up
as "say \"GNOME \$VERSION, $(loginctl show-session "$(session)" -p Type -p Desktop -p Class | tr '\n' ' '), screens \$(js 'JSON.stringify(Main.layoutManager.monitors.map(m => [m.width, m.height, m.geometry_scale]))')\"; js 'Main.overview.hide(); Main.messageTray.getSources().forEach(s => s.destroy())' > /dev/null; sleep 1; shot 0-desktop
js \"$START\" > /dev/null; check 'it leaves its note' until_true 15 noted; sleep 1.5; shot 1-asks"
was=$(shell)
as "js \"Main.messageTray.getSources().flatMap(s => s.notifications).find(n => n.title.startsWith('Log out')).actions.slice(0, 1).forEach(a => a.activate ? a.activate() : a.callback())\" | tee -a $OUT/steps.txt; sleep 2; shot 2-dialog; hand key 65289; sleep 0.3; hand key 65293; sleep 1"
again "$was"
as "check 'it logged out and in' test '$was' != '$(shell)'; check 'Mistle starts by itself' until_true 20 runs; check 'it snows' until_true 20 snows; check 'the note is gone' test ! -e ~/.config/mistle/to-start; js 'Main.overview.hide()' > /dev/null; sleep 5; shot 3-snow
notes() { js 'Main.messageTray.getSources().flatMap(s => s.notifications).map(n => n.title).join(\" | \")'; }; say \"notes: \$(notes)\"; [ $HOW = deb ] || check 'without Qt WebEngine it says so' has \"\$(notes)\" 'Settings need Qt WebEngine'
say \"\$(windows)\"; say \"\$(gsettings get org.gnome.shell enabled-extensions)\"; edit first.txt 'first note'; sleep 6; shot 4-window; say \"\$(focus)\"; menu 'b.menu.open(false); return 1' > /dev/null; sleep 1; shot 5-menu; say \"menu \$(menu 'return b.menu.actor.height')\"; menu 'b.menu.close(false); return 1' > /dev/null"
loginctl lock-session "$(session)"; sleep 5
as "check 'locked, the layers are gone' lacks \"\$(windows)\" 'front 0'; shot 6-locked"
loginctl unlock-session "$(session)"; sleep 5
as "check 'unlocked, it snows again' until_true 8 snows; check 'with the menu' lacks \"\$(menu 'return 1')\" none; shot 7-unlocked; check 'one agent' test \"\$(pgrep -x mistle | wc -l)\" = 1
ask '{\"type\":\"set_launch_at_login\",\"on\":true}' > /dev/null; sleep 1; cat ~/.config/autostart/*.desktop | tee -a $OUT/steps.txt
pkill gnome-text-edit; sleep 1  # it would hold the log-out up over its unsaved text
gdbus call --session --dest org.gnome.SessionManager --object-path /org/gnome/SessionManager --method org.gnome.SessionManager.Logout 1 > /dev/null" & was=$(shell); wait; again "$was"
snowing "Launch at Login"
as "js 'Main.overview.hide()' > /dev/null; sleep 4; shot 8-autostart; say \"\$(pgrep -a mistle)\""
as "say \"top bar: \$(js 'Object.keys(Main.panel.statusArea).join(\" \")')\"; check 'one icon in the top bar' has \"\$(js 'Object.keys(Main.panel.statusArea).filter(k => /mistle|StatusNotifierItem/i.test(k)).length')\" \"'1'\""
# The desktop's own icons, the wallpaper with its light, everything else hidden, and what it takes.
as "touch ~/Desktop/a.txt ~/Desktop/b.txt; edit first.txt 'first note'; sleep 4; js 'imports.gi.St.Settings.get().uninhibit_animations()' > /dev/null
order() { js 'global.get_window_actors().map(a => a.meta_window).map(w => (w.get_title() ?? \"\") + \" \" + w.get_layer()).join(\" | \")' 600; }
lit() { has \"\$(js 'global.get_window_actors().filter(a => a.mapped && a.width > 1000).map(a => a.meta_window.get_title() ?? \"\").join(\"|\")')\" 'back 0'; }
ask '{\"type\":\"set_wallpaper\",\"on\":true}' > /dev/null; check 'the wallpaper has its light' until_true 25 lit; sleep 3; shot 8-wallpaper
a=\$(order); same=yes; for _ in 1 2 3 4 5 6 7 8; do sleep 0.4; [ \"\$(order)\" = \"\$a\" ] || same=no; done; say \"\$a\"; check 'the order stays' test \$same = yes
js \"global.stacked = 0; global.display.connect('restacked', () => global.stacked++); 0\" > /dev/null; sleep 5; say \"stacked anew in 5 s: \$(js global.stacked)\"
used() { awk '{ print \$14 + \$15 }' /proc/\$1/stat; }; M=\$(pgrep -x mistle | head -1); G=\$(pgrep -u probe -x gnome-shell | head -1)
m=\$(used \$M); g=\$(used \$G); sleep 10; say \"with the wallpaper: agent \$(( (\$(used \$M) - m) )) ms/s, shell \$(( (\$(used \$G) - g) )) ms/s\"
check 'Hide Everything Else' has \"\$(choose 'Hide Everything Else')\" chosen; sleep 3; shot 8-hidden; say \"\$(order)\"
hand key 65307; sleep 3; shot 8-back; say \"\$(order)\"
check 'Esc brings all back' has \"\$(js 'global.get_window_actors().map(a => a.meta_window).some(w => w.minimized) + \" \" + Main.layoutManager.panelBox.visible')\" 'false true'
ask '{\"type\":\"set_wallpaper\",\"on\":false}' > /dev/null; sleep 2
m=\$(used \$M); g=\$(used \$G); sleep 10; say \"snow alone: agent \$(( (\$(used \$M) - m) )) ms/s, shell \$(( (\$(used \$G) - g) )) ms/s\"
ask '{\"type\":\"set_paused\",\"paused\":true}' > /dev/null; sleep 2; g=\$(used \$G); m=\$(used \$M); sleep 10; say \"paused: agent \$(( (\$(used \$M) - m) )) ms/s, shell \$(( (\$(used \$G) - g) )) ms/s\"; ask '{\"type\":\"set_paused\",\"paused\":false}' > /dev/null; pkill gnome-text-edit; sleep 1"
for n in 2 3 4; do
  as 'gdbus call --session --dest org.gnome.SessionManager --object-path /org/gnome/SessionManager --method org.gnome.SessionManager.Logout 1 > /dev/null' & was=$(shell); wait; again "$was"; snowing "login $n"
done
if [ $HOW = deb ]; then
  apt-get remove -y -q mistle > /dev/null 2>&1; as 'choose Quit > /dev/null; sleep 2; gdbus call --session --dest org.gnome.SessionManager --object-path /org/gnome/SessionManager --method org.gnome.SessionManager.Logout 1 > /dev/null' & was=$(shell); wait; again "$was"
  as "check 'removed, the desktop is as it was' lacks \"\$(windows)\" 'front 0'; say \"extension: \$(state)\"; shot 9-removed"
fi
logs
getent hosts github.com > /dev/null || { systemctl restart systemd-networkd systemd-resolved; sleep 3; getent hosts github.com > /dev/null || { rm -f /etc/resolv.conf; printf 'nameserver 168.63.129.16\nnameserver 1.1.1.1\n' > /etc/resolv.conf; }; }
exit 0
