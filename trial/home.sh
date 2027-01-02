#!/bin/bash
# The settings window on GNOME: the tour after the first login, every tab, choices that arrive, opened from the menu with the keyboard, the dark style.
export QTWEBENGINE_REMOTE_DEBUGGING=9222 QTWEBENGINE_DISABLE_SANDBOX=1 QT_FORCE_STDERR_LOGGING=1
source /w/trial/common.sh
page() { timeout 25 python3 $T/page.py "$@" 2>&1 | cut -c1-900 | tee -a "$OUT/steps.txt"; }
home() { js 'global.get_window_actors().map(a => a.meta_window).filter(w => (w.get_wm_class() ?? "").match(/mistle/i) && !w.get_wm_class().endsWith("layer")).map(w => [w.get_wm_class(), w.get_title(), w.has_focus(), w.get_frame_rect().width, w.get_frame_rect().height].join(" ")).join(",")'; }
opened() { [[ $(home) == *istle* ]]; }
begin 1600x1000; tail -3 "$OUT/first-start.log"
check "the window comes" until_true 15 opened; sleep 3; say "$(home)"; shot 1-tour
page 'document.title + " " + document.readyState + " " + navigator.userAgent' 'JSON.stringify([innerWidth, innerHeight, devicePixelRatio, CSS.supports("selector(:has(a))")])'
for n in 2 3 4; do page "click:Continue"; sleep 0.6; done; shot 2-tour-end; page "click:Done" "click:Finish" "click:Skip Tour"
ask '{"type":"set_tree","tree":{"enabled":true,"star":true,"snow":true,"lights":"color","light_mode":"steady","ornaments":[1,7,11,2,5,6,9,4,1,8,3,12,10]}}' > /dev/null
for tab in Snow Objects Wallpaper General; do page "click:$tab" "tall:3-$tab:3400"; done; shot 4-window
page "click:Snow" "click:Light"; ask; page "click:General" "click:Launch at Login"; sleep 1; say "autostart: $(ls ~/.config/autostart 2>&1)"
page 'JSON.stringify([...document.images].filter(i => i.complete && !i.naturalWidth).map(i => i.src))'
pkill -TERM -x mistle-home; sleep 1.5; check "it closes" test -z "$(pgrep -x mistle-home)"
edit first.txt "first note"; sleep 3; say "$(choose "Settings…")"
check "the menu opens it" until_true 10 opened; sleep 2; say "$(home)"; check "over the others and with the keyboard" has "$(home)" " true "; shot 5-from-menu
gsettings set org.gnome.desktop.interface color-scheme prefer-dark; sleep 2.5; say "dark: $(page 'matchMedia("(prefers-color-scheme: dark)").matches')"; shot 6-dark; page "click:Objects" "tall:5-dark-objects:3400"
gsettings set org.gnome.desktop.interface color-scheme default; sleep 2; say "and back: $(page 'matchMedia("(prefers-color-scheme: dark)").matches')"
$MISTLE > /dev/null 2>&1; sleep 1.5; say "a second start: $(home)"
grep "js:\|qt.webengine\|mistle-home" "$OUT/shell.log" | sort | uniq -c | head -20 | cut -c1-300 | tee -a "$OUT/steps.txt"; errors
