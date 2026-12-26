#!/bin/bash
# Puts the app built from the branch and Kiri's frames together, installs it and opens it with motion on.
set -euo pipefail
cd "$(dirname "$0")/.."; T=/tmp/disp; mkdir -p "$T" out
swiftc -O trial/poke.swift -o "$T/poke" & swiftc -O trial/ui.swift -o "$T/ui" & swiftc -O trial/sound.swift -o "$T/sound" 2>&1 | grep error: || true; wait
sw_vers | tr '\n' ' '; echo; "$T/sound" size; "$T/sound" devices | tee out/devices.txt
if ! grep -q 'default output' out/devices.txt; then
    brew install --cask blackhole-2ch > /dev/null; sudo launchctl kickstart -kp system/com.apple.audio.coreaudiod || sudo killall coreaudiod; sleep 4; "$T/sound" devices
fi
ditto -x -k dl/live-app/Mistle.zip /Applications
res=/Applications/Mistle.app/Contents/Resources; mkdir -p "$res/Cat3D"; cp dl/live-art/cat-3d/*.mcat "$res/Cat3D/"; ls -la "$res/Cat3D"
codesign -s - -f --deep /Applications/Mistle.app; xattr -dr com.apple.quarantine /Applications/Mistle.app || true
defaults write com.apple.universalaccess reduceMotion -bool false || sudo defaults write com.apple.universalaccess reduceMotion -bool false || true
open -g /Applications/Mistle.app; sleep 14; pkill -x Home || true; pgrep -x Mistle
