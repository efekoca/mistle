#!/bin/bash
# Winter Wallpaper: on, with its light, another picture by the user, off, and the user's own back.
source /w/trial/common.sh
gsettings set org.gnome.desktop.background picture-options scaled; gsettings set org.gnome.desktop.background picture-options "scaled"
python3 -c "from PIL import Image; Image.new('RGB', (1600, 1000), (150, 90, 60)).save('$OUT/mine.png'); Image.new('RGB', (1600, 1000), (40, 30, 60)).save('$OUT/dark.png')"
gsettings set org.gnome.desktop.background picture-uri "file://$OUT/mine.png"; gsettings set org.gnome.desktop.background picture-uri-dark "file://$OUT/dark.png"
look() { for k in picture-uri picture-uri-dark picture-options; do gsettings get org.gnome.desktop.background $k; done | tr '\n' ' '; }
own=$(look); say "own: $own"
begin 1600x1000
# GNOME itself wants no animations where nothing but the processor draws, and tells programs so where it has its portal.
say "animations: $(js 'imports.gi.St.Settings.get().enable_animations') portal: $(gdbus call --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop --method org.freedesktop.portal.Settings.Read org.gnome.desktop.interface enable-animations 2>&1 | cut -c1-90)"
js 'imports.gi.St.Settings.get().uninhibit_animations()' > /dev/null
edit first.txt "first note"; sleep 3; place first 300 300 700 420 > /dev/null
ask '{"type":"set_wallpaper","on":true}'; sleep 4; say "on: $(look)"; check "ours is up" has "$(look)" "mistle/wallpapers"; check "in both styles" test "$(gsettings get org.gnome.desktop.background picture-uri)" = "$(gsettings get org.gnome.desktop.background picture-uri-dark)"
say "$(windows)"; shot 1-on
say "layers: $(js 'global.get_window_actors().map(a => a.meta_window).map(w => [w.get_title(), w.get_window_type(), w.get_layer()].join(" ")).join(" | ")')"
lit() { has "$(js 'global.get_window_actors().filter(a => a.mapped && a.width > 1000).map(a => a.meta_window.get_title() ?? "").join("|")')" "back 0"; }; check "the light lies under the windows" until_true 25 lit
gsettings set org.gnome.desktop.background picture-uri "file://$OUT/dark.png"; sleep 3; check "the user's choice stays" has "$(look)" dark.png
gsettings set org.gnome.desktop.background picture-uri-dark "file://$OUT/dark.png"; sleep 2
ask '{"type":"set_wallpaper","on":true}'; sleep 3; say "on again: $(look)"
ask '{"type":"set_wallpaper","on":false}'; sleep 3; say "off: $(look)"; shot 2-off
ask '{"type":"set_wallpaper","on":true}'; sleep 3; check "up again" has "$(look)" "mistle/wallpapers"
choose Quit > /dev/null; sleep 3; say "after Quit: $(look)"; check "leaving brings the user's own back" lacks "$(look)" "mistle/wallpapers"
errors
