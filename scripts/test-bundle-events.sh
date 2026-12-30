#!/bin/bash
# Run only on a Mac with a desktop session. The temporary agent stays paused.
set -euo pipefail
if [[ $# != 1 || ! -x "$1/Contents/MacOS/Mistle" ]]; then
    echo "Usage: scripts/test-bundle-events.sh <path>/Mistle.app" >&2
    exit 1
fi
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d /tmp/mistle-events.XXXXXX)
profile="$work/Library/Application Support/Mistle"
agent_pid=
stop_agent() {
    if [[ -n "$agent_pid" ]]; then
        kill -TERM "$agent_pid" 2>/dev/null || true
        wait "$agent_pid" 2>/dev/null || true
        agent_pid=
    fi
}
trap 'stop_agent; rm -rf "$work"' EXIT
mkdir -p "$profile"
swiftc -swift-version 6 -parse-as-library "$root"/apps/home/Sources/HomeCore/{Agent,Protocol,RemovalFlow,TreeDesign,TreeGifts,Words}.swift \
    "$root/scripts/test-bundle-events.swift" -o "$work/client"
hasCat=0
if [[ -d "$1/Contents/Resources/Cat3D" ]]; then hasCat=1; fi
cat > "$profile/settings.json" <<'JSON'
{"paused":true,"toured":true,"wallpaper":false,"fps":20,"wallpaper_scene":"pine-valley","wallpaper_motion_level":"vivid"}
JSON
cat > "$profile/objects.json" <<'JSON'
{"screens":{"a":[{"x":212,"radii":[18,12]}]},"tree_x":{"a":192.5,"b":511.5},"tree_y":{"b":438.75}}
JSON
cp "$profile/objects.json" "$work/objects.before"
for pass in initial restart; do
    HOME="$work" CFFIXED_USER_HOME="$work" "$1/Contents/MacOS/Mistle" >"$work/agent.log" 2>&1 &
    agent_pid=$!
    if ! MISTLE_EXPECT_CAT="$hasCat" "$work/client" "$profile" "$pass"; then
        cat "$work/agent.log" >&2
        exit 1
    fi
    stop_agent
    cmp "$work/objects.before" "$profile/objects.json"
done
