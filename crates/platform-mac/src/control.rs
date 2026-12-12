//! The one way settings change, from the menu or from Home: what runs, the saved file, the menu's
//! ticks and what Home shows change together, on the main thread.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::time::Duration;

use dispatch2::{DispatchQueue, DispatchTime};
use effects_core::ipc::server::{Client, Event, Server};
use effects_core::ipc::{self, Command, DockSupport, Message, State};
use effects_core::{DEFAULT_DENSITY, DEFAULT_WIND, DENSITIES, Settings, WINDS};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSScreen, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{NSArray, NSBundle, NSString, NSURL};

/// Indices into `DENSITIES` and `WINDS` of the presets on screen, and whether windows are kept
/// clean; the render thread applies them.
pub(crate) static DENSITY: AtomicUsize = AtomicUsize::new(DEFAULT_DENSITY);
pub(crate) static WIND: AtomicUsize = AtomicUsize::new(DEFAULT_WIND);
pub(crate) static CLEAN: AtomicBool = AtomicBool::new(false);

/// How often, and how many times, to look whether Accessibility was granted after asking.
const TRUST_CHECK: Duration = Duration::from_secs(2);
const TRUST_CHECKS: u32 = 300;

struct Control {
    /// As the agent runs them: command-line choices may differ from the saved file.
    settings: Settings,
    /// Where changes are saved; `None` while measuring.
    path: Option<PathBuf>,
    server: Option<Server>,
    /// Presets a client shows without saving them.
    preview: Option<(Client, Option<usize>, Option<usize>)>,
    status: &'static str,
}

thread_local! {
    static CONTROL: RefCell<Option<Control>> = const { RefCell::new(None) };
}

fn with<T>(f: impl FnOnce(&mut Control) -> T) -> Option<T> {
    CONTROL.with(|c| c.borrow_mut().as_mut().map(f))
}

/// Starts from `settings`. With a `path`, saves changes there and listens beside it for Home.
pub(crate) fn install(settings: Settings, path: Option<PathBuf>) {
    let server = path.as_deref().and_then(|path| {
        let socket = path.with_file_name("agent.sock");
        let heard = |_: &Server, event| DispatchQueue::main().exec_async(move || heard(event));
        crate::ipc::listen(&socket, heard)
            .inspect_err(|e| eprintln!("not listening at {}: {e}", socket.display()))
            .ok()
    });
    CONTROL.with(|c| {
        *c.borrow_mut() = Some(Control {
            settings,
            path,
            server,
            preview: None,
            status: "Starting",
        })
    });
    show();
}

/// The settings as the agent runs them.
pub(crate) fn settings() -> Settings {
    with(|c| c.settings.clone()).unwrap_or_default()
}

/// Carries out `command`, from the menu or from Home's client `from`.
pub(crate) fn apply(command: Command, from: Option<Client>) -> Result<(), String> {
    let mtm = MainThreadMarker::new().expect("main thread");
    if command == (Command::SetWallpaper { on: true }) && crate::wallpaper::folder().is_none() {
        return Err("no wallpapers in this build".to_owned());
    }
    let settings = with(|c| -> Result<Settings, String> {
        c.settings.apply(&command)?;
        match &command {
            Command::Preview { density, wind } => {
                let index = |name: &Option<String>, names: Vec<String>| {
                    name.as_ref()
                        .and_then(|n| names.iter().position(|p| p == n))
                };
                c.preview = from.map(|from| {
                    (
                        from,
                        index(density, ipc::names(&DENSITIES)),
                        index(wind, ipc::names(&WINDS)),
                    )
                });
            }
            Command::EndPreview => c.preview = None,
            _ => {}
        }
        Ok(c.settings.clone())
    })
    .ok_or_else(|| "not running".to_owned())??;
    match &command {
        Command::SetPaused { paused } => crate::pause::set_by_user(*paused),
        Command::SetDockSupport { on } => {
            crate::dock::support(mtm, *on, *on);
            if *on && !crate::ax::on() {
                wait_for_trust(TRUST_CHECKS);
            }
        }
        Command::SetScreen { .. } => crate::pause::set_off(&settings.screens_off),
        Command::SetWallpaper { on } => wallpaper(mtm, *on),
        _ => {}
    }
    if !matches!(command, Command::Preview { .. } | Command::EndPreview) {
        save(|saved| {
            let _ = saved.apply(&command);
        });
    }
    show();
    publish();
    Ok(())
}

/// Puts our wallpaper on every screen, or what they showed before back, and keeps what they showed.
fn wallpaper(mtm: MainThreadMarker, on: bool) {
    let Some(mut before) = with(|c| std::mem::take(&mut c.settings.wallpaper_before)) else {
        return;
    };
    let done = match crate::wallpaper::folder() {
        Some(folder) if on => crate::wallpaper::apply(mtm, &folder, &mut before),
        _ => crate::wallpaper::restore(mtm, &mut before),
    };
    if let Err(e) = done {
        eprintln!("wallpaper: {e}");
    }
    with(|c| c.settings.wallpaper_before = before.clone());
    save(|saved| saved.wallpaper_before = before);
}

/// The screens changed: new ones get our wallpaper too, if it is on.
pub(crate) fn screens_changed(mtm: MainThreadMarker) {
    if settings().wallpaper {
        wallpaper(mtm, true);
    }
    publish();
}

/// Changes the saved file, unless measuring: only what `edit` changes, so command-line choices
/// stay out of it.
fn save(edit: impl FnOnce(&mut Settings)) {
    if let Some(path) = with(|c| c.path.clone()).flatten() {
        let mut saved = Settings::load(&path);
        edit(&mut saved);
        if let Err(e) = saved.save(&path) {
            eprintln!("saving settings to {}: {e}", path.display());
        }
    }
}

/// Puts the settings, or a preview, on screen and in the menu.
fn show() {
    let Some((settings, preview)) = with(|c| (c.settings.clone(), c.preview)) else {
        return;
    };
    let (_, density, wind) = preview.unwrap_or_default();
    DENSITY.store(density.unwrap_or(settings.density()), Relaxed);
    WIND.store(wind.unwrap_or(settings.wind()), Relaxed);
    CLEAN.store(settings.keep_windows_clean, Relaxed);
    crate::menu::refresh(&settings);
}

/// The menu's status line changed.
pub(crate) fn show_status(status: &'static str) {
    if with(|c| std::mem::replace(&mut c.status, status)) != Some(status) {
        crate::menu::show_status(status);
        publish();
    }
}

/// Tells every client of Home how things stand.
pub(crate) fn publish() {
    if let Some((server, state)) = with(|c| Some((c.server.clone()?, state(c)))).flatten() {
        server.broadcast(&Message::State(state));
    }
}

fn state(c: &Control) -> State {
    let mtm = MainThreadMarker::new().expect("main thread");
    let s = &c.settings;
    State {
        version: ipc::VERSION,
        densities: ipc::names(&DENSITIES),
        winds: ipc::names(&WINDS),
        density: DENSITIES[s.density()].0.into(),
        wind: WINDS[s.wind()].0.into(),
        paused: s.paused,
        status: c.status.into(),
        dock_support: if !crate::dock::supported() {
            DockSupport::Off
        } else if crate::ax::on() {
            DockSupport::Exact
        } else {
            DockSupport::Estimated
        },
        keep_windows_clean: s.keep_windows_clean,
        screens: NSScreen::screens(mtm)
            .iter()
            .map(|screen| {
                let key = crate::screen_key(&screen);
                ipc::Screen {
                    on: !s.screens_off.contains(&key),
                    name: screen.localizedName().to_string(),
                    key,
                }
            })
            .collect(),
        previewing: c.preview.is_some(),
        wallpaper: s.wallpaper,
        wallpaper_available: crate::wallpaper::folder().is_some(),
    }
}

fn heard(event: Event) {
    let Some(server) = with(|c| c.server.clone()).flatten() else {
        return;
    };
    match event {
        Event::Joined(client) => {
            if let Some(state) = with(|c| state(c)) {
                server.send(client, &Message::State(state));
            }
        }
        Event::Said(client, command) => {
            if let Err(message) = apply(command, Some(client)) {
                server.send(client, &Message::Error { message });
            }
        }
        Event::Left(client) => {
            let ended = with(|c| c.preview.take_if(|p| p.0 == client).is_some());
            if ended == Some(true) {
                show();
                publish();
            }
        }
    }
}

/// After asking for Accessibility, takes up the exact Dock once it is granted.
fn wait_for_trust(checks: u32) {
    let when = DispatchTime::try_from(TRUST_CHECK).expect("short delay");
    let _ = DispatchQueue::main().after(when, move || {
        if !crate::dock::supported() || crate::ax::on() {
            return;
        }
        if crate::ax::trusted() {
            let mtm = MainThreadMarker::new().expect("main queue");
            crate::dock::support(mtm, true, false);
            publish();
        } else if checks > 1 {
            wait_for_trust(checks - 1);
        }
    });
}

/// Home, inside the agent's bundle; none when the agent runs on its own, as from `cargo run`.
fn home() -> Option<Retained<NSURL>> {
    let path = format!(
        "{}/Contents/Helpers/Home.app",
        NSBundle::mainBundle().bundlePath()
    );
    std::path::Path::new(&path)
        .exists()
        .then(|| NSURL::fileURLWithPath(&NSString::from_str(&path)))
}

pub(crate) fn has_home() -> bool {
    home().is_some()
}

/// Opens Home, on its first-run tour if `tour`.
pub(crate) fn open_home(tour: bool) -> bool {
    let Some(url) = home() else {
        return false;
    };
    let config = NSWorkspaceOpenConfiguration::configuration();
    config.setActivates(true);
    if tour {
        config.setArguments(&NSArray::from_retained_slice(&[NSString::from_str(
            "--tour",
        )]));
    }
    NSWorkspace::sharedWorkspace()
        .openApplicationAtURL_configuration_completionHandler(&url, &config, None);
    true
}

/// Shows the first-run tour, once, when there is a Home to show it in.
pub(crate) fn tour_once() {
    let due = with(|c| c.path.is_some() && !c.settings.toured) == Some(true);
    if due && open_home(true) {
        with(|c| c.settings.toured = true);
        save(|saved| saved.toured = true);
    }
}
