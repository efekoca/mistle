#!/bin/bash
# Turkish on GNOME: chosen in the settings window, in the top bar's menu, in what Mistle says, and after a restart.
export QTWEBENGINE_REMOTE_DEBUGGING=9222 QTWEBENGINE_DISABLE_SANDBOX=1 QT_FORCE_STDERR_LOGGING=1
source /w/trial/common.sh
export LC_ALL=C.UTF-8 # Without it the answers of gdbus lose their Turkish letters.
page() { timeout 25 python3 $T/page.py "$@" 2>&1 | cut -c1-900 | tee -a "$OUT/steps.txt"; }
home() { js 'global.get_window_actors().map(a => a.meta_window).filter(w => (w.get_wm_class() ?? "").match(/mistle/i) && !w.get_wm_class().endsWith("layer")).map(w => w.get_wm_class()).join(",")'; }
opened() { [[ $(home) == *istle* ]]; }
words() { menu "return all(b.menu).map(i => i.label?.text).filter(t => t).join(' | ');"; }
begin 1600x1000
check "the window comes" until_true 15 opened; sleep 3
check "it starts in English" has "$(page 'document.documentElement.lang')" en; say "menu: $(words)"
page "click:Skip Tour" "click:General" "click:Türkçe"; sleep 1
check "the window turns" has "$(page 'document.documentElement.lang')" tr
check "the menu turns" has "$(words)" "Diğer Her Şeyi Gizle"; say "menü: $(words)"
for tab in Kar Nesneler "Duvar Kâğıdı" Genel; do page "click:$tab" "tall:1-$tab:3600"; done; shot 2-window
js 'Main.panel.statusArea["app.getmistle.mistle"].menu.open()' > /dev/null; sleep 1; shot 3-menu; js 'Main.panel.statusArea["app.getmistle.mistle"].menu.close()' > /dev/null
say "hide: $(choose "Diğer Her Şeyi Gizle")"; sleep 2; shot 4-hidden; hand key 65307; sleep 2; shot 4-shown
pkill -TERM -x mistle-home; ask '{"type":"quit"}' > /dev/null; check "it quits" until_true 10 bash -c '! pgrep -x mistle'
(DISPLAY=:0 $MISTLE > "$OUT/second-start.log" 2>&1 &); check "it snows again" until_true 15 snows; sleep 2
check "the menu is still Turkish" has "$(words)" "Diğer Her Şeyi Gizle"
say "$(choose "Ayarlar…")"; check "the window opens" until_true 10 opened; sleep 3
check "and is still Turkish" has "$(page 'document.documentElement.lang')" tr; shot 5-again
page "click:Genel" "click:English"; sleep 1; check "and back" has "$(words)" "Hide Everything Else"; errors
