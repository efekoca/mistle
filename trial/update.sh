#!/bin/bash
# An update to a new AppImage from a server of ours, as the user does it from the menu. Before GNOME 49 the extension has to start the new one.
source /w/trial/common.sh
IMAGE=Mistle-x86_64.AppImage; SITE=/tmp/site; mkdir -p "$SITE/v1.9.0" "$HOME/My Apps"
MISTLE="$HOME/My Apps/Mistle.AppImage"; cp "/w/update/old/$IMAGE" "$MISTLE"; chmod +x "$MISTLE"
cp /w/update/linux-update.txt $SITE/; cp /w/update/new/$IMAGE /w/update/new/$IMAGE.blocks $SITE/v1.9.0/
python3 -I /w/trial/serve.py $SITE "$OUT/server.log" &
settings; login 1600x1000; say "GNOME $VERSION, $("$MISTLE" --version)"
("$MISTLE" > "$OUT/first-start.log" 2>&1 &); until_true 15 noted || say "FAIL  no note: $(tail -3 "$OUT/first-start.log")"
pkill -x mistle; logout; : > "$OUT/shell.log"; login 1600x1000
check "it snows" until_true 15 snows; was=$(pgrep -x mistle); OLD=$(grep -o '/tmp/.mount_[^/]*' /proc/$(head -1 <<< "$was")/maps | head -1); say "old: $was from $OLD"
edit first.txt "first note"; sleep 3; place first 300 300 700 420 > /dev/null; sleep 8; shot 1-old
ask '{"type":"check_for_updates"}' > /dev/null; there() { has "$(menu 'return all(b.menu).map(i => i.label?.text ?? "-").join(", ")')" "Install Update"; }
check "the menu offers it" until_true 20 there; shot 2-offered
check "Install Update…" has "$(choose 'Install Update…')" chosen
renewed() { [ "$("$MISTLE" --version)" = "Mistle 1.9.0" ]; }; check "the new one is in place" until_true 40 renewed
sleep 6; check "it snows again" until_true 20 snows
say "now $(pgrep -x mistle | tr '\n' ' ') from $(grep -o '/tmp/.mount_[^/]*' /proc/$(pgrep -x mistle | head -1)/maps | head -1)"
check "from the new image" test "$(grep -o '/tmp/.mount_[^/]*' /proc/$(pgrep -x mistle | head -1)/maps | head -1)" != "$OLD"
check "one agent" test "$(pgrep -x mistle | wc -l)" = 1; check "with its menu" lacks "$(menu 'return 1')" none; check "which offers nothing more" lacks "$(menu 'return all(b.menu).map(i => i.label?.text ?? "-").join(", ")')" "Install Update"
say "$(js 'global.display.get_tab_list(0, null).map(w => w.get_title()).join("|")')"; check "and no layer in it" lacks "$(js 'global.display.get_tab_list(0, null).map(w => w.get_title()).join("|")')" "front"
check "and out of the overview" lacks "$(js 'Main.overview.show(); 1' > /dev/null; sleep 1.5; js 'JSON.stringify(Main.overview._overview.controls._workspacesDisplay._workspacesViews.map(v => v._workspaces.map(w => w._windows.map(p => p.metaWindow.get_title()))))')" front; shot 3-overview; js 'Main.overview.hide()' > /dev/null; sleep 5; shot 4-new
say "mounts: $(mount | grep -c mistle -i)"; cat "$OUT/server.log" | awk '{ n += $4 } END { printf "%d answers, %.1f MB\n", NR, n / 1e6 }' | tee -a "$OUT/steps.txt"
check "Quit" has "$(choose Quit)" chosen; sleep 2; check "ends it" test "$(pgrep -x mistle | wc -l)" = 0; errors
