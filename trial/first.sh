#!/bin/bash
# As a user meets it: the first start, the login after it, the menu, new windows, Hide Everything Else and Esc, the end.
source /w/trial/common.sh
settings; login 1600x1000; say "GNOME $VERSION"
edit first.txt "first note"; sleep 3; place first 150 260 620 420 > /dev/null
($MISTLE > "$OUT/first-start.log" 2>&1 &); until_true 12 noted; sleep 1; shot 1-first-start
check "no layer without the extension" lacks "$(windows)" "front 0"
check "it is written" test -e ~/.local/share/gnome-shell/extensions/$UUID/metadata.json; check "and turned on" has "$(gsettings get org.gnome.shell enabled-extensions)" "$UUID"
say "$(gsettings get org.gnome.shell enabled-extensions) $(cat ~/.config/mistle/to-start)"
pkill -x mistle; logout; : > "$OUT/shell.log"; login 1600x1000
check "the extension runs" has "$(state)" '"1"'
check "Mistle starts by itself" until_true 10 runs
check "it snows" until_true 10 snows
check "the note is gone" test ! -e ~/.config/mistle/to-start
edit first.txt "first note"; sleep 3; place first 150 260 620 420 > /dev/null; sleep 1
check "a window that opens while it snows has the keyboard" has "$(focus)" first
edit second.txt "second note"; sleep 3; place second 640 420 640 440 > /dev/null; sleep 1
check "and so has the next one" has "$(focus)" second
order=$(windows); check "which lies over the first, and the snow over both" has "$(js 'global.get_window_actors().map(a => a.meta_window.get_title() ?? "").join("|")')" "second.txt (/tmp) - Text Editor|front"
say "$order"
for at in "200 640 first" "1200 800 second" "200 640 first" "1200 800 second"; do set -- $at; hand click $1 $2; sleep 0.7; check "a click at $1 $2 goes to the $3" has "$(focus)" "$3"; done
check "only the two in Alt+Tab" has "$(js 'global.display.get_tab_list(0, null).filter(w => w.get_title() !== "Mistle").length')" "'2'"
sleep 6; shot 2-snow
say "menu: $(menu 'return all(b.menu).map(i => (i.label?.text ?? "-") + (i.sensitive ? "" : " (off)") + (i._ornament ? " *" + i._ornament : "")).join(", ")')"
menu 'b.menu.open(false); return 1' > /dev/null; sleep 0.8; shot 3-menu; say "menu height: $(menu 'return b.menu.actor.height')"
menu 'const s = all(b.menu).find(i => i.menu && i.label.text.startsWith("Density")); s.menu.open(false); return 1' > /dev/null; sleep 0.8; shot 4-submenu; menu 'b.menu.close(false); return 1' > /dev/null
say "choosing: $(choose Heavy) $(choose Light)"; sleep 1; ask
check "Make a Snowball" has "$(choose 'Make a Snowball')" chosen; sleep 4; shot 5-ball; ask
hand key 65307; sleep 0.3
check "Hide Everything Else" has "$(choose 'Hide Everything Else')" chosen; sleep 2.5; shot 6-hidden
check "the windows are away" has "$(js 'global.get_window_actors().map(a => a.meta_window).filter(w => (w.get_title() ?? "").includes("Editor")).every(w => w.minimized)')" true
notes() { js 'Main.messageTray.getSources().flatMap(s => s.notifications).map(n => n.title).join(" | ")'; }; check "it says so" has "$(notes)" "Everything else is hidden"
check "so is the top bar" has "$(js 'Main.layoutManager.panelBox.visible')" false
hand key 65307; sleep 2; shot 7-back
check "Esc brings them back" has "$(js 'global.get_window_actors().map(a => a.meta_window).filter(w => (w.get_title() ?? "").includes("Editor")).some(w => w.minimized) + " " + Main.layoutManager.panelBox.visible')" "false true"
check "and take the notification away" lacks "$(notes)" "Everything else is hidden"
js 'global.workspace_manager.get_active_workspace(); Main.screenShield ? 1 : 0' > /dev/null
js "Main.extensionManager.disableExtension('$UUID')" > /dev/null; sleep 1.5; check "turned off, nothing is left" lacks "$(windows)" "front 0"; check "but Mistle waits" runs
js "Main.extensionManager.enableExtension('$UUID')" > /dev/null; sleep 2.5; check "turned on, it snows again" snows; check "and has its menu" lacks "$(menu 'return 1')" none
js 'global.display.focus_window.make_fullscreen()' > /dev/null; sleep 1.2; check "no snow over full screen" lacks "$(windows)" "front 0"; js 'global.display.focus_window.unmake_fullscreen()' > /dev/null; sleep 1
PID=$(pgrep -x mistle | head -1); a=$(awk '{print $14 + $15}' /proc/$PID/stat); sleep 3; b=$(awk '{print $14 + $15}' /proc/$PID/stat); say "agent: $(( (b - a) * 10 / 3 )) ms/s"
$MISTLE > "$OUT/second-start.log" 2>&1; sleep 1; check "one agent" test "$(pgrep -x mistle | wc -l)" = 1
check "Quit" has "$(choose Quit)" chosen; sleep 2; check "ends it" test "$(pgrep -x mistle | wc -l)" = 0; check "and takes the menu away" has "$(menu 'return 1')" none
errors
cp ~/.local/share/gnome-shell/extensions/$UUID/* "$OUT/"
