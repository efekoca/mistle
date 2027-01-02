#!/bin/bash
# When the wallpaper's light comes, and that it moves: its window's size and layer every half second, then two pictures of it alone.
source /w/trial/common.sh
python3 -c "from PIL import Image; Image.new('RGB', (1600, 1000), (150, 90, 60)).save('$OUT/mine.png')"
gsettings set org.gnome.desktop.background picture-options scaled; gsettings set org.gnome.desktop.background picture-uri "file://$OUT/mine.png"; gsettings set org.gnome.desktop.background picture-uri-dark "file://$OUT/mine.png"
begin 1600x1000; js 'imports.gi.St.Settings.get().uninhibit_animations()' > /dev/null
ask '{"type":"set_paused","paused":false}' > /dev/null
back() { js '(() => { const a = global.get_window_actors().find(a => (a.meta_window.get_title() ?? "").startsWith("back")); if (!a) return "none"; const w = a.meta_window, f = w.get_frame_rect(); return [f.x, f.y, f.width, f.height, "layer", w.get_layer(), "seen", a.visible, a.mapped, a.opacity, Math.round(a.width)].join(" "); })()'; }
start=$(date +%s%N); ask '{"type":"set_wallpaper","on":true}' > /dev/null; last=
for _ in $(seq 60); do now=$(back); [ "$now" = "$last" ] || say "$(( ($(date +%s%N) - start) / 1000000 )) ms: $now"; last=$now; sleep 0.5; done
check "the light has its size" has "$now" "1600 1000"
only() { js "global.get_window_actors().filter(a => (a.meta_window.get_title() ?? '').startsWith('front')).forEach(a => a.opacity = $1)" > /dev/null; }
only 0; sleep 0.5; shot 1-light; sleep 3; shot 2-light; only 255
python3 - <<'PY' | tee -a $OUT/steps.txt
from PIL import Image, ImageChops
a, b = (Image.open(f"/w/out/{n}-light.png").convert("RGB").crop((0, 40, 1600, 1000)) for n in (1, 2))
d = ImageChops.difference(a, b).convert("L"); n = sum(d.histogram()[4:]); print("moved:", n, "pixels, by up to", d.getextrema()[1])
PY
errors
