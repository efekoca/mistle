#!/bin/bash
# The same as "scale" at 150 %, which GNOME offers with this feature turned on (Ubuntu's own settings do that).
gsettings set org.gnome.mutter experimental-features "['scale-monitor-framebuffer']"
TO="1.5 1.25"; source /w/trial/scale.sh
