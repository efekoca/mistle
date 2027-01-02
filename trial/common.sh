# Sourced by the sessions: starts GNOME Shell without a screen and gives them ways to drive it.
OUT=/w/out; T=/w/trial; UUID=mistle@getmistle.app; MISTLE=${MISTLE:-/w/stage/bin/mistle}
export XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_TYPE=wayland GALLIUM_DRIVER=llvmpipe LIBGL_ALWAYS_SOFTWARE=1 XDG_SESSION_CLASS=user
VERSION=$(gnome-shell --version | grep -o '[0-9]*' | head -1)
say() { echo "$(date +%T) $*" | tee -a "$OUT/steps.txt"; }
check() { local what=$1; shift; if "$@"; then say "ok    $what"; else say "FAIL  $what"; fi; }
has() { [[ $1 == *"$2"* ]]; }
lacks() { [[ $1 != *"$2"* ]]; }
js() { timeout 8 gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell --method org.gnome.Shell.Eval "$1" 2>&1 | cut -c1-${2:-900}; }
shot() { timeout 20 gdbus call --session --dest org.gnome.Shell.Screenshot --object-path /org/gnome/Shell/Screenshot --method org.gnome.Shell.Screenshot.Screenshot ${2:-true} false "$OUT/$1.png" > /dev/null 2>> "$OUT/shot.log"; }
hand() { [ -p /tmp/hand ] || { mkfifo /tmp/hand; python3 $T/hand.py < /tmp/hand >> "$OUT/hand.log" 2>&1 & exec 7> /tmp/hand; sleep 1; }; echo "$*" >&7; }
ask() { timeout 8 python3 $T/ask.py "$HOME/.config/mistle/agent.sock" "$@" 2>&1 | tee -a "$OUT/steps.txt"; }
settings() { # as a user has them, before the first login
  gsettings set org.gnome.shell welcome-dialog-last-shown-version 999
  gsettings set org.gnome.desktop.interface enable-hot-corners false
}
login() { # monitors...
  local monitors=(); for m in "$@"; do monitors+=(--virtual-monitor "$m"); done
  G_MESSAGES_DEBUG= gnome-shell --headless --unsafe-mode --wayland --wayland-display=wayland-probe "${monitors[@]}" >> "$OUT/shell.log" 2>&1 &
  SHELL_PID=$!
  export WAYLAND_DISPLAY=wayland-probe
  dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE
  for _ in $(seq 100); do js 1 | grep -q "true" && break; sleep 0.3; done
  sleep 2; js 'Main.overview.hide()' > /dev/null; sleep 1
}
logout() { kill $SHELL_PID; wait $SHELL_PID 2>/dev/null; exec 7>&- 2>/dev/null; rm -f /tmp/hand; sleep 1; }
windows() { js 'global.get_window_actors().map(a => a.meta_window).map(w => { const f = w.get_frame_rect(); return [w.get_title(), w.get_window_type(), w.is_skip_taskbar(), w.is_above(), w.has_focus(), f.x, f.y, f.width, f.height].join(" ") }).join(" | ")' 1500; }
state() { js "JSON.stringify(Main.extensionManager.lookup('$UUID')?.state ?? 0)"; }
place() { # title part, x, y, width, height
  js "(() => { const w = global.get_window_actors().map(a => a.meta_window).find(w => (w.get_title() ?? '').includes('$1')); w.unmaximize(3); w.move_resize_frame(true, $2, $3, $4, $5); return w.get_title(); })()"; }
focus() { js 'global.display.focus_window?.get_title()' | cut -c8-40; }
edit() { echo "$2" > "/tmp/$1"; gnome-text-editor --standalone "/tmp/$1" > /dev/null 2>&1 & }
runs() { pgrep -x mistle > /dev/null; }
until_true() { local n=$1; shift; for _ in $(seq $((n * 4))); do "$@" && return 0; sleep 0.25; done; return 1; }
snows() { windows | grep -q "front 0 "; }
menu() { js "(() => { const b = Main.panel.statusArea['app.getmistle.mistle']; if (!b) return 'none'; const all = m => m._getMenuItems().flatMap(i => i.menu ? [i, ...all(i.menu)] : [i]); $1 })()" 1800; }
choose() { menu "const i = all(b.menu).find(i => i.label?.text === '$1'); i?.activate(null); return i ? 'chosen' : 'missing';"; }
cast() { # name, seconds: a video of the screen
  if ! pgrep -x pipewire > /dev/null; then pipewire > /dev/null 2>&1 & sleep 1; wireplumber > /dev/null 2>&1 & sleep 2; fi
  timeout $(($2 + 40)) python3 $T/cast.py "$OUT/$1.webm" "$2" 2>&1 | tee -a "$OUT/steps.txt"; }
errors() { grep -i "JS ERROR\|mistle@\|Mistle:" -A4 "$OUT/shell.log" | head -${1:-30} | tee -a "$OUT/steps.txt"; }
noted() { [ -e ~/.config/mistle/to-start ] || [ -e ~/.config/mistle/after-login ]; }
begin() { # monitors...: a first start and the login after it
  settings; login "$@"; ($MISTLE > "$OUT/first-start.log" 2>&1 &); until_true 12 noted || say "FAIL  the first start leaves no note: $(tail -3 "$OUT/first-start.log")"
  pkill -x mistle; logout; : > "$OUT/shell.log"; login "$@"
  check "it snows" until_true 12 snows
}
