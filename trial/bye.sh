# Sourced by real.sh: does GNOME's shell crash as the session ends, and with whom? Log-outs soon after the login, without any extension, with Mistle's
# alone, and with Mistle. A crash in the first minute has GNOME turn off all of the user's extensions.
apt-get install -y -q systemd-coredump > /dev/null 2>&1; sleep 1
plain() { sudo -u probe env -i HOME=/home/probe USER=probe LANG=C.UTF-8 PATH=/usr/bin:/bin XDG_RUNTIME_DIR=/run/user/$U DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$U/bus "$@"; }
next() { local was; was=$(shell); plain gdbus call --session --dest org.gnome.SessionManager --object-path /org/gnome/SessionManager --method org.gnome.SessionManager.Logout 1 > /dev/null 2>&1
  for _ in $(seq 60); do sleep 0.5; [ -n "$(shell)" ] && [ "$(shell)" != "$was" ] && break; done; sleep ${1:-10}; }
crashes() { coredumpctl --no-legend --no-pager 2>/dev/null | grep -c gnome-shell; }
say() { echo "$(date +%T) $*" | tee -a $OUT/steps.txt; }
rounds() { local before n=0; for _ in 1 2 3 4 5 6; do before=$(crashes); next; sleep 2; [ "$(crashes)" = "$before" ] || n=$((n + 1)); plain gsettings set org.gnome.shell disable-user-extensions false; done; say "$1: $n of 6 log-outs crash the shell; extensions $(plain gsettings get org.gnome.shell enabled-extensions), Mistle $(pgrep -x mistle | wc -l), $(gnome-shell --version)"; }
plain dbus-run-session gsettings set org.gnome.shell enabled-extensions "[]"
systemctl restart gdm3; sleep 14; rounds "no extension"
sudo -u probe env -i HOME=/home/probe USER=probe PATH=/usr/bin:/bin XDG_RUNTIME_DIR=/run/user/$U DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$U/bus WAYLAND_DISPLAY=wayland-0 XDG_CURRENT_DESKTOP=GNOME mistle > $OUT/first.log 2>&1 & sleep 5; pkill -x mistle
rm -f /home/probe/.config/mistle/to-start; next; rounds "Mistle's extension alone"
mkdir -p /home/probe/.config/autostart; cp /usr/share/applications/app.getmistle.mistle.desktop /home/probe/.config/autostart/; chown -R probe: /home/probe/.config/autostart; next; rounds "with Mistle"
rm -rf /home/probe/.config/autostart; plain gsettings set org.gnome.shell enabled-extensions "[]"; next; rounds "no extension again"
coredumpctl --no-pager > $OUT/coredumps.txt 2>&1
for p in $(coredumpctl --no-legend --no-pager 2>/dev/null | grep gnome-shell | awk '{ print $5 }' | tail -4); do echo "== $p" >> $OUT/crashes.txt; DEBUGINFOD_URLS="https://debuginfod.debian.net https://debuginfod.ubuntu.com" timeout 200 coredumpctl debug "$p" --debugger-arguments='-batch -ex "set debuginfod enabled on" -ex "bt 40"' >> $OUT/crashes.txt 2>&1; done
