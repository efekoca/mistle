#!/bin/bash
# GNOME's own views: the overview with two windows, the app grid, another workspace and the way there, a maximised window, and a window that is always on top.
source /w/trial/common.sh
begin 1600x1000
edit first.txt "first note"; sleep 3; place first 150 200 620 420 > /dev/null; edit second.txt "second note"; sleep 3; place second 640 420 640 440 > /dev/null; sleep 12; shot 1-before
js 'Main.overview.show()' > /dev/null; sleep 1.8; shot 2-overview
say "in the overview: $(js 'JSON.stringify(Main.overview._overview.controls._workspacesDisplay._workspacesViews.map(v => v._workspaces.map(w => w._windows.map(p => p.metaWindow.get_title()))))')"
js 'Main.overview.showApps()' > /dev/null; sleep 1.8; shot 3-apps; js 'Main.overview.hide()' > /dev/null; sleep 1.5; shot 4-after
check "it snows after it" snows; check "over the windows" has "$(js 'global.get_window_actors().map(a => a.meta_window.get_title() ?? "").filter(t => t !== "gnome-shell").join("|")')" "second.txt (/tmp) - Text Editor|front"
js 'const m = global.workspace_manager; if (m.n_workspaces < 2) m.append_new_workspace(false, 0); m.get_workspace_by_index(1).activate(global.get_current_time())' > /dev/null
js 'global.workspace_manager.get_workspace_by_index(1).activate(global.get_current_time())' > /dev/null; sleep 1.5; say "workspace $(js 'global.workspace_manager.get_active_workspace_index()')"; check "it snows on the other workspace" snows; shot 5-workspace
hand click 800 500; sleep 0.5; check "where nobody of ours has the keyboard" lacks "$(focus)" front
js 'Main.wm.actionMoveWorkspace(global.workspace_manager.get_workspace_by_index(0))' > /dev/null; sleep 0.12; shot 6-on-the-way; sleep 1.5; shot 7-back
js "global.get_window_actors().map(a => a.meta_window).find(w => (w.get_title() ?? '').includes('first')).maximize(3)" > /dev/null; sleep 4; shot 8-maximised; check "over a maximised one" snows
js "(() => { const w = global.get_window_actors().map(a => a.meta_window); w.find(w => (w.get_title() ?? '').includes('first')).unmaximize(3); w.find(w => (w.get_title() ?? '').includes('second')).make_above(); })()" > /dev/null; sleep 5; shot 9-above; say "$(windows)"; errors
