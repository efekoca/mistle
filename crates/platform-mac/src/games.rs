use std::cell::RefCell;
use std::fs::File;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::ptr::{NonNull, null_mut};
use std::time::Duration;

use dispatch2::{DispatchQoS, DispatchQueue, DispatchTime, GlobalQueueIdentifier};
use effects_core::power::{is_game, is_steam_launcher_process};
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceDidActivateApplicationNotification,
    NSWorkspaceDidLaunchApplicationNotification, NSWorkspaceDidTerminateApplicationNotification,
};
use objc2_core_foundation::{
    CFData, CFDictionary, CFPropertyListCreateWithData, CFRetained, CFString, CFType,
};
use objc2_foundation::NSURL;

fn process(pid: i32) -> Option<libc::proc_bsdinfo> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    let read =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    (read == size).then_some(info)
}

/// When the process started, in microseconds. No other one with its number has the same.
pub(crate) fn started(pid: i32) -> Option<u64> {
    let info = process(pid)?;
    Some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

fn parent(pid: i32) -> Option<i32> {
    let parent = process(pid)?.pbi_ppid;
    (parent > 1 && parent != pid as u32).then_some(parent as i32)
}

fn steam_child(mut pid: i32) -> bool {
    for _ in 0..4 {
        let Some(next) = parent(pid) else {
            break;
        };
        if crate::windows::process_name(next)
            .as_deref()
            .is_some_and(is_steam_launcher_process)
        {
            return true;
        }
        pid = next;
    }
    false
}

// Never ask CFBundle to probe a URL: it can try to open an executable or pipe.
fn category(bundle: &Path) -> Option<String> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW_ANY)
        .open(bundle.join("Contents/Info.plist"))
        .ok()?;
    let meta = file.metadata().ok()?;
    let mut fs = unsafe { std::mem::zeroed::<libc::statfs>() };
    if !meta.is_file()
        || meta.len() > LIMIT
        || unsafe { libc::fstatfs(file.as_raw_fd(), &mut fs) } != 0
        || fs.f_flags & libc::MNT_LOCAL as u32 == 0
    {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    let data = CFData::from_bytes(&bytes);
    let plist =
        unsafe { CFPropertyListCreateWithData(None, Some(&data), 0, null_mut(), null_mut()) }?;
    let dict = plist.downcast_ref::<CFDictionary>()?;
    let key = CFString::from_str("LSApplicationCategoryType");
    let value = unsafe { dict.value(CFRetained::as_ptr(&key).as_ptr().cast()) };
    let value = NonNull::new(value as *mut CFType)?;
    unsafe { value.as_ref() }
        .downcast_ref::<CFString>()
        .map(ToString::to_string)
}

fn game_path(bundle: Option<String>, executable: Option<String>) -> Option<String> {
    if bundle
        .as_ref()
        .is_some_and(|p| p.to_ascii_lowercase().contains("/steamapps/common/"))
    {
        bundle
    } else {
        executable.or(bundle)
    }
}

enum Verdict {
    Known(bool),
    Check(PathBuf),
}

fn classify(
    id: Option<&str>,
    bundle: Option<String>,
    executable: Option<String>,
    steam: impl FnOnce() -> bool,
) -> Verdict {
    let path = game_path(bundle.clone(), executable);
    let game = |child| is_game(None, path.as_deref(), id, child);
    if game(false) {
        return Verdict::Known(true);
    }
    // Excluded helpers cannot become games even with a matching category.
    if !game(true) {
        return Verdict::Known(false);
    }
    if steam() {
        return Verdict::Known(true);
    }
    match bundle.map(PathBuf::from) {
        Some(p)
            if p.is_absolute() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")) =>
        {
            Verdict::Check(p)
        }
        _ => Verdict::Known(false),
    }
}

fn active_for(app: &objc2_app_kit::NSRunningApplication, pid: i32) -> Verdict {
    if pid <= 0 || pid == std::process::id() as i32 {
        return Verdict::Known(false);
    }
    let id = app.bundleIdentifier().map(|s| s.to_string());
    let path = |url: &NSURL| {
        if !url.isFileURL()
            || url
                .host()
                .is_some_and(|h| !matches!(h.to_string().as_str(), "" | "localhost"))
        {
            return None;
        }
        url.path().map(|p| p.to_string())
    };
    classify(
        id.as_deref(),
        app.bundleURL().as_deref().and_then(path),
        app.executableURL().as_deref().and_then(path),
        || steam_child(pid),
    )
}

#[derive(Default)]
struct Tracker {
    pid: Option<i32>,
    generation: u64,
    active: bool,
    running: Vec<(u64, PathBuf)>,
    queued: Option<PathBuf>,
}

impl Tracker {
    fn change(&mut self, pid: Option<i32>, identify: impl FnOnce() -> Verdict) {
        if self.pid == pid {
            return;
        }
        self.pid = pid;
        self.generation += 1;
        self.queued = None;
        match identify() {
            Verdict::Known(game) => self.active = game,
            Verdict::Check(path) => self.queued = Some(path),
        }
    }

    // Keep a second slot for a new app if one read stalls. Only the latest
    // request waits, and revisiting a stalled bundle cannot occupy both slots.
    fn next(&mut self) -> Option<(u64, PathBuf)> {
        let path = self.queued.as_ref()?;
        if self.running.len() >= 2 || self.running.iter().any(|(_, p)| p == path) {
            return None;
        }
        let job = (self.generation, self.queued.take()?);
        self.running.push(job.clone());
        Some(job)
    }

    fn finish(&mut self, generation: u64, game: bool) {
        self.running.retain(|(g, _)| *g != generation);
        if self.generation == generation {
            self.active = game;
        }
    }

    fn timeout(&mut self, generation: u64) {
        if self.generation == generation
            && (self.queued.is_some() || self.running.iter().any(|(g, _)| *g == generation))
        {
            self.active = false;
        }
    }
}

fn update(change: impl FnOnce(&mut Tracker)) {
    thread_local! { static STATE: RefCell<Tracker> = RefCell::default(); }
    let (changed, job, timeout) = STATE.with_borrow_mut(|state| {
        let active = state.active;
        let previous = state.generation;
        change(state);
        let timeout = (state.active && previous != state.generation && state.queued.is_some())
            .then_some(state.generation);
        (
            (active != state.active).then_some(state.active),
            state.next(),
            timeout,
        )
    });
    if let Some(active) = changed {
        crate::stats::event(format!("game active: {active}"));
        crate::pause::set_game(active);
    }
    schedule(job, timeout);
}

fn schedule(job: Option<(u64, PathBuf)>, timeout: Option<u64>) {
    if let Some(generation) = timeout {
        // Bound the inherited pause without freeing a still-busy reader.
        let deadline = DispatchTime::try_from(Duration::from_secs(2)).unwrap();
        if DispatchQueue::main()
            .after(deadline, move || update(|s| s.timeout(generation)))
            .is_err()
        {
            update(|s| s.timeout(generation));
        }
    }
    if let Some((generation, path)) = job {
        DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
            DispatchQoS::Default,
        ))
        .exec_async(move || {
            let game = is_game(category(&path).as_deref(), None, None, false);
            DispatchQueue::main().exec_async(move || update(|s| s.finish(generation, game)));
        });
    }
}

fn refresh() {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication();
    let pid = app.as_ref().map(|a| a.processIdentifier());
    update(|s| {
        s.change(pid, || match app.zip(pid) {
            Some((app, pid)) => active_for(&app, pid),
            None => Verdict::Known(false),
        })
    });
}

pub(crate) fn follow() -> crate::Observers {
    let names = unsafe {
        [
            NSWorkspaceDidActivateApplicationNotification,
            NSWorkspaceDidLaunchApplicationNotification,
            NSWorkspaceDidTerminateApplicationNotification,
        ]
    };
    let observers = crate::observe(
        NSWorkspace::sharedWorkspace().notificationCenter(),
        &names,
        refresh,
    );
    refresh();
    observers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parent_pid_matches_the_running_process() {
        let pid = std::process::id() as i32;
        let ppid = unsafe { libc::getppid() };
        assert_eq!(parent(pid), (ppid > 1).then_some(ppid));
    }

    #[test]
    fn either_path_can_locate_a_steam_game() {
        let game = "/SteamApps/Common/Game";
        for (bundle, executable) in [
            (Some(game), Some("/bin/other")),
            (Some("/Other.app"), Some(game)),
            (None, Some(game)),
            (Some(game), None),
        ] {
            let path = game_path(bundle.map(str::to_owned), executable.map(str::to_owned));
            assert_eq!(path.as_deref(), Some(game));
        }
    }

    #[test]
    fn immediate_signals_and_non_bundles_need_no_reader() {
        for verdict in [
            classify(Some("steam_app_42"), None, None, || unreachable!()),
            classify(
                None,
                None,
                Some("/SteamApps/Common/Game".into()),
                || unreachable!(),
            ),
            classify(None, Some("/Game.app".into()), None, || true),
        ] {
            assert!(matches!(verdict, Verdict::Known(true)));
        }
        for path in [
            "relative.app",
            "/bin/tool",
            "/A.app/Contents/MacOS/A",
            "/tmp/pipe",
        ] {
            assert!(matches!(
                classify(None, Some(path.into()), None, || false),
                Verdict::Known(false)
            ));
        }
        assert!(matches!(
            classify(
                Some("com.valvesoftware.steam"),
                Some("/Steam.app".into()),
                None,
                || unreachable!()
            ),
            Verdict::Known(false)
        ));
    }

    fn switch(state: &mut Tracker, pid: i32) -> Option<(u64, PathBuf)> {
        state.change(Some(pid), || {
            classify(None, Some(format!("/{pid}.app")), None, || false)
        });
        state.next()
    }

    #[test]
    fn slow_read_does_not_block_newer_apps_or_accumulate_work() {
        let mut state = Tracker::default();
        let (slow, _) = switch(&mut state, 1).unwrap();
        state.change(Some(1), || unreachable!());
        let (second, _) = switch(&mut state, 2).unwrap();
        for pid in 3..100 {
            assert!(switch(&mut state, pid).is_none());
        }
        state.finish(second, true);
        assert!(!state.active);
        let (latest, path) = state.next().unwrap();
        assert_eq!(path, Path::new("/99.app"));
        state.finish(latest, true);
        state.finish(slow, false);
        assert!(state.active);
        assert!(state.next().is_none());
    }

    #[test]
    fn returning_to_same_pid_requires_a_fresh_result() {
        let mut state = Tracker::default();
        let (first, _) = switch(&mut state, 1).unwrap();
        state.change(Some(2), || Verdict::Known(true));
        assert!(switch(&mut state, 1).is_none());
        state.finish(first, false);
        assert!(state.active);
        let (fresh, _) = state.next().unwrap();
        state.timeout(first);
        assert!(state.active);
        state.finish(fresh, false);
        assert!(!state.active);
    }

    #[test]
    fn inherited_pause_expires_only_for_an_unresolved_check() {
        let mut state = Tracker::default();
        state.change(Some(1), || Verdict::Known(true));
        let (game, _) = switch(&mut state, 2).unwrap();
        assert!(state.active);
        state.finish(game, true);
        state.timeout(game);
        assert!(state.active);
        let (slow, _) = switch(&mut state, 3).unwrap();
        state.timeout(slow);
        assert!(!state.active);
        assert_eq!(state.running.len(), 1);
        state.change(None, || Verdict::Known(false));
        state.finish(slow, true);
        assert!(!state.active);
    }

    #[test]
    fn only_regular_plists_with_string_categories_are_used() {
        use std::fs;
        let app = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("mistle-test-{}.app", std::process::id()));
        fs::create_dir(&app).unwrap();
        fs::create_dir(app.join("Contents")).unwrap();
        let info = app.join("Contents/Info.plist");
        assert_eq!(category(&app), None);
        for value in [
            "<integer>1</integer>",
            "<string>public.app-category.games</string>",
        ] {
            fs::write(&info, format!(r#"<plist version="1.0"><dict><key>LSApplicationCategoryType</key>{value}</dict></plist>"#)).unwrap();
            assert_eq!(
                category(&app).as_deref(),
                value
                    .starts_with("<string>")
                    .then_some("public.app-category.games")
            );
        }
        fs::rename(&info, app.join("other")).unwrap();
        std::os::unix::fs::symlink("../other", &info).unwrap();
        assert_eq!(category(&app), None);
        fs::remove_file(&info).unwrap();
        let name = std::ffi::CString::new(info.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert_eq!(category(&app), None);
        fs::remove_dir_all(app).unwrap();
    }
}
