#!/bin/bash
# As root in a container: what a GNOME session needs, then the session as an ordinary user.
set -eo pipefail
SESSION=${1%+image}
[ "$SESSION" != dock ] || case $(. /etc/os-release; echo $ID) in
  debian) EXTRA=gnome-shell-extension-dashtodock;; ubuntu) EXTRA=gnome-shell-extension-ubuntu-dock;; fedora) EXTRA=gnome-shell-extension-dash-to-dock;;
esac
[ "$SESSION" != film ] || case $(. /etc/os-release; echo $ID) in debian) EXTRA="desktop-base gnome-backgrounds webp-pixbuf-loader";; ubuntu) EXTRA="ubuntu-wallpapers webp-pixbuf-loader yaru-theme-gnome-shell";; esac
[ "$SESSION" != update ] || EXTRA="curl ca-certificates"
[[ $SESSION != @(home|turkish) ]] || { EXTRA="xdg-desktop-portal xdg-desktop-portal-gtk xdg-desktop-portal-gnome"
  if command -v dnf > /dev/null; then EXTRA+=" qt6-qtwebengine"; elif command -v pacman > /dev/null; then EXTRA+=" qt6-webengine"; else EXTRA+=" qt6-wayland"; fi; } # apt brings it to a user as a recommendation
{ if command -v apt-get; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -q; apt-get install -y -q --no-install-recommends gnome-shell gnome-text-editor dbus dbus-user-session dbus-bin libglib2.0-bin \
    dconf-gsettings-backend dconf-cli gsettings-desktop-schemas adwaita-icon-theme libgl1-mesa-dri libegl-mesa0 mesa-vulkan-drivers libvulkan1 \
    fonts-cantarell fonts-dejavu-core librsvg2-common python3-gi python3-pil python3-dbus wayland-utils procps ffmpeg xwayland python3-dbusmock python3-websocket pipewire wireplumber \
    gstreamer1.0-pipewire gstreamer1.0-plugins-good gstreamer1.0-plugins-base gir1.2-gst-plugins-base-1.0 gir1.2-gstreamer-1.0 gjs fuse3 $EXTRA
elif command -v dnf; then
  dnf install -y -q --setopt=install_weak_deps=False gnome-shell gnome-text-editor dbus-daemon dbus-tools glib2 dconf gsettings-desktop-schemas adwaita-icon-theme \
    adwaita-cursor-theme mesa-dri-drivers mesa-libEGL mesa-vulkan-drivers vulkan-loader google-noto-sans-fonts python3-gobject python3-pillow python3-dbus procps-ng xorg-x11-server-Xwayland \
    python3-dbusmock python3-websocket-client pipewire wireplumber gjs util-linux hostname which pulseaudio-libs fuse3 $EXTRA
else
  pacman -Syu --noconfirm --needed gnome-shell gnome-text-editor dbus glib2 dconf gsettings-desktop-schemas adwaita-icon-theme adwaita-cursors mesa vulkan-swrast vulkan-icd-loader \
    cantarell-fonts python-gobject python-pillow python-dbus python-dbusmock python-websocket-client procps-ng xorg-xwayland pipewire wireplumber gjs which libpulse fuse3 $EXTRA
fi; } > /w/out/install.log 2>&1 || { tail -20 /w/out/install.log; exit 1; }
# The packages instead of the bare agent: the .deb where it installs, else or with "+image" the AppImage.
export MISTLE=/w/stage/bin/mistle
if [ $SESSION != update ] && ls /w/stage/mistle_*.deb > /dev/null 2>&1; then
  rm -rf /w/stage/share
  if command -v apt-get > /dev/null && [[ $1 != *+image ]]; then apt-get install -y -q --no-install-recommends /w/stage/mistle_*.deb >> /w/out/install.log 2>&1 || { tail -20 /w/out/install.log; exit 1; }; MISTLE=/usr/bin/mistle
  else MISTLE=/opt/Mistle-$(uname -m).AppImage; install -m 755 /w/stage/Mistle-$(uname -m).AppImage $MISTLE; fi
fi
{ . /etc/os-release; echo "$PRETTY_NAME"; echo "$MISTLE"; gnome-shell --version; ldd --version | sed -n 1p; } 2>&1 | tee /w/out/versions.txt || true
dbus-uuidgen --ensure=/etc/machine-id; mkdir -p /run/dbus; dbus-daemon --system --fork; mkdir -p -m 1777 /tmp/.X11-unix
# GNOME Shell asks for a login service, and a container has none.
python3 -m dbusmock --system --template logind > /w/out/logind.log 2>&1 &
sleep 1
useradd -m probe; chmod a+rw /dev/dri/* 2>/dev/null || true
timeout -k 10 ${LIMIT:-600} runuser -u probe -- env -u XDG_CONFIG_HOME -u XDG_DATA_HOME HOME=/home/probe XDG_RUNTIME_DIR=/tmp/xdg-probe MISTLE=$MISTLE PATH=/usr/bin:/bin:/usr/sbin:/usr/local/bin bash -c \
  "mkdir -p -m 700 /tmp/xdg-probe && exec dbus-run-session -- bash /w/trial/$SESSION.sh"
