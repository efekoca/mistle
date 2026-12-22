#!/bin/bash
# Exercise updater preferences without contacting the release server or touching a real profile.
set -euo pipefail
[[ $# == 1 && -x "$1/Contents/MacOS/Mistle" ]] || {
    echo "Usage: scripts/test-bundle-updates.sh <path>/Mistle.app" >&2
    exit 1
}
work=$(mktemp -d /private/tmp/mistle-updates.XXXXXX)
id="test.mistle.updates.$(uuidgen)"
trap 'defaults delete "$id" 2>/dev/null || true; rm -rf "$work" "$HOME/Library/Preferences/$id.plist"' EXIT
app="$work/Mistle.app"
ditto "$1" "$app"
plist="$app/Contents/Info.plist"
get() { plutil -extract "$1" raw "$plist"; }
# The bash that macOS ships doesn't stop at a failed [[ ]], even with set -e.
expect() { # <Info.plist key> <value>
    [[ "$(get "$1")" == "$2" ]] || { echo "$1 is $(get "$1"), expected $2" >&2; exit 1; }
}
expect SUFeedURL https://getmistle.app/appcast.xml
expect SUPublicEDKey /h+VMSULFs8YJ3bVWrTW7hEMEbFd2Jg9P3jdt1MPtKg=
if get SUSignedFeedFailureExpirationInterval >/dev/null 2>&1; then
    echo "Keep Sparkle's default signed feed failure expiration interval" >&2
    exit 1
fi
expect SUScheduledCheckInterval 86400
for key in SUEnableAutomaticChecks SURequireSignedFeed SURequireFeedBundleIdentifier SUVerifyUpdateBeforeExtraction; do
    expect "$key" true
done
for key in SUEnableJavaScript SUEnableSystemProfiling SUAllowsPackageUpdates SUAllowsAutomaticUpdates SUAutomaticallyUpdate; do
    expect "$key" false
done

framework="$app/Contents/Frameworks/Sparkle.framework"
for part in XPCServices Headers PrivateHeaders Modules; do
    [[ ! -e "$framework/Versions/B/$part" && ! -L "$framework/$part" ]] \
        || { echo "Sparkle still has its $part" >&2; exit 1; }
done
for part in Sparkle Autoupdate Updater.app/Contents/MacOS/Updater; do
    for arch in arm64 x86_64; do
        lipo "$framework/Versions/B/$part" -verify_arch "$arch"
    done
done
if otool -L "$app/Contents/MacOS/Mistle" | grep -F 'Sparkle.framework/'; then
    echo "Sparkle must be loaded dynamically" >&2
    exit 1
fi
codesign --verify --deep --strict "$app"
plutil -replace CFBundleIdentifier -string "$id" "$plist"
plutil -replace CFBundleIdentifier -string "$id.home" "$app/Contents/Helpers/Home.app/Contents/Info.plist"
plutil -replace SUFeedURL -string "http://127.0.0.1:9/appcast.xml" "$plist"
codesign -f -s - "$app/Contents/Helpers/Home.app"
defaults write "$id" SULastCheckTime -date "$(date -u '+%Y-%m-%d %H:%M:%S +0000')"

python3 - "$work" <<'PY'
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import time

home = Path(sys.argv[1])
profile = home / "Library/Application Support/Mistle"
profile.mkdir(parents=True)
(profile / "settings.json").write_text('{"paused":true,"toured":true,"wallpaper":false}')
app = home / "Mistle.app"
for phase in ["initial", "restart", "without framework"]:
    if phase == "without framework":
        shutil.rmtree(app / "Contents/Frameworks/Sparkle.framework")
    subprocess.run(["codesign", "-f", "-s", "-", app], check=True)
    agent = subprocess.Popen([app / "Contents/MacOS/Mistle"], env=dict(os.environ, HOME=str(home), CFFIXED_USER_HOME=str(home)))
    try:
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(8)
            deadline = time.monotonic() + 8
            while True:
                try:
                    client.connect(str(profile / "agent.sock"))
                    break
                except (FileNotFoundError, ConnectionRefusedError):
                    if time.monotonic() > deadline or agent.poll() is not None:
                        raise
                    time.sleep(.05)
            stream = client.makefile("rb")
            state = json.loads(stream.readline())
            assert "crash_report_ms" not in state
            if phase == "initial":
                assert state["updates"]["automatic"]
                client.sendall(b'{"type":"set_automatic_checks","on":false}\n')
                while json.loads(stream.readline())["updates"]["automatic"]:
                    assert time.monotonic() < deadline
            elif phase == "restart":
                assert not state["updates"]["automatic"]
            else:
                assert "updates" not in state
            client.sendall(b'{"type":"quit"}\n')
            assert agent.wait(timeout=8) == 0
            assert not (profile / "Crashes/running").exists()
            print("Verified updater on launch:", phase)
    finally:
        if agent.poll() is None:
            agent.kill()
            agent.wait()
PY
