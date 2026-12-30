//! What the page asks for and what it is told, without the window itself.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::{fs, io};

use effects_core::ipc::Command;
use effects_core::{tr, tr_with, word};
use home_win::bridge::{
    MAX_CRASH_REPORT_BYTES, MAX_PNG_BYTES, decode_base64_bounded, sanitize_suggested_filename,
    validate_png_bytes,
};
use home_win::client::ClientState;
use home_win::paths::{load_tour_completed, save_tour_completed};
use home_win::protocol::{
    HostToUi, LineError, PreviewMode, UiToHost, WallpaperPreviewInfo, format_command_line,
    format_set_wallpaper_time_line, parse_ui_message,
};
use home_win::video::{Destination, Mp4ExportParams, NAME_TAKEN};
use home_win::webview::{NavigationAction, classify_navigation};
use home_win::words::speak_as;
use serde::Deserialize;

use crate::agent::Heard;
use crate::movie::{Colours, Movie};
use crate::single::Wish;

/// What the window and the desktop around it can do.
pub trait Shell {
    fn post(&self, message: &HostToUi);
    fn close(&self);
    fn raise(&self, token: &str);
    fn preview(&self, mode: PreviewMode);
    fn copy(&self, text: &str);
    fn copy_picture(&self, png: &[u8]) -> bool;
    fn paste(&self) -> String;
    /// Asks where to save; the answer comes back as [`Event::Picked`].
    fn pick(&self, title: &str, filter: &str, name: &str);
    /// Opens an address, or the file at a path, with the program the user has for it.
    fn open(&self, what: &str) -> bool;
    fn reveal(&self, file: &Path) -> bool;
    /// To the agent.
    fn send(&self, line: &[u8]);
    fn redial(&self);
}

#[derive(Debug)]
pub enum Event {
    /// A line from the page.
    Page(String),
    Agent(Heard),
    /// A link the page wants to follow.
    Link(String),
    /// Where to save; nowhere when the user thought better of it.
    Picked(Option<PathBuf>),
    Seen(bool),
    Looks {
        dark: bool,
        still: bool,
    },
    /// The program was started again.
    Again(Wish),
}

/// A clip, from the page's wish on.
enum Clip {
    /// Until the user says where to; `true` once the page has given up.
    Asked(u64, Mp4ExportParams, bool),
    Made(u64, Box<Movie>),
}

/// A picture of a clip, as the web engine encoded it for `clips.js`.
#[derive(Deserialize)]
struct Picture {
    job_id: u64,
    key: bool,
    data: String,
    /// What a decoder has to know first, with the first picture.
    format: Option<String>,
    colours: Option<Colours>,
}

/// What the page needs to know from the start.
pub struct Start {
    /// The user's Mistle folder.
    pub folder: PathBuf,
    pub tour: bool,
    /// The program to start when no agent runs.
    pub agent: Option<PathBuf>,
    pub wallpapers: Vec<WallpaperPreviewInfo>,
}

pub struct Host<S> {
    shell: S,
    folder: PathBuf,
    program: Option<PathBuf>,
    wallpapers: Vec<WallpaperPreviewInfo>,
    agent: ClientState,
    ready: bool,
    visible: bool,
    dark: bool,
    still: bool,
    toured: bool,
    /// The page has yet to be told to show the tour.
    tour: Cell<bool>,
    /// A picture that waits for its place.
    saving: Option<(u64, Vec<u8>)>,
    clip: Option<Clip>,
    saved: Option<PathBuf>,
}

impl<S: Shell> Host<S> {
    pub fn new(shell: S, start: Start) -> Self {
        let toured = load_tour_completed(&tour_file(&start.folder));
        Self {
            shell,
            program: start.agent,
            wallpapers: start.wallpapers,
            agent: ClientState::new(),
            ready: false,
            visible: true,
            dark: false,
            still: false,
            toured,
            tour: Cell::new(start.tour || !toured),
            saving: None,
            clip: None,
            saved: None,
            folder: start.folder,
        }
    }

    pub fn hear(&mut self, event: Event) {
        match event {
            Event::Page(line) => match parse_ui_message(&line) {
                Ok(message) => self.answer(message),
                Err(e) => match serde_json::from_str(&line) {
                    Ok(picture) => self.picture(picture),
                    Err(_) => eprintln!("the page: {e}"),
                },
            },
            Event::Agent(Heard::Opened) => self.agent.on_pipe_opened(),
            Event::Agent(Heard::Line(line)) => {
                let outcome = self.agent.on_agent_line(&line);
                speak_as(&self.agent);
                self.post(&outcome.messages);
                if outcome.drop_connection {
                    self.shell.redial();
                }
            }
            Event::Agent(Heard::Lost) => {
                let news = self.agent.on_disconnected();
                self.post(&news);
            }
            Event::Link(url) => {
                if classify_navigation(&url) == NavigationAction::OpenExternalBrowser {
                    self.shell.open(&url);
                }
            }
            Event::Picked(place) if self.saving.is_some() => self.save(place),
            Event::Picked(place) => self.start_clip(place),
            Event::Seen(visible) => {
                if self.visible != visible {
                    self.visible = visible;
                    self.post(&[HostToUi::WindowVisibility { visible }]);
                }
            }
            Event::Looks { dark, still } => {
                if (self.dark, self.still) != (dark, still) {
                    (self.dark, self.still) = (dark, still);
                    self.post(&[self.info()]);
                }
            }
            Event::Again(wish) => {
                self.shell.raise(&wish.token);
                if wish.tour {
                    self.tour.set(true);
                    if self.ready {
                        self.post(&[self.info()]);
                    }
                }
            }
        }
    }

    /// The page drops what it is told before it is ready; it is told everything then.
    fn post(&self, messages: &[HostToUi]) {
        if self.ready {
            for message in messages {
                self.shell.post(message);
            }
        }
    }

    fn info(&self) -> HostToUi {
        HostToUi::HostInfo {
            app_version: env!("CARGO_PKG_VERSION").into(),
            tour_completed: self.toured,
            start_tour: self.ready && self.tour.take(),
            dark_mode: self.dark,
            // The page sees the desktop's own contrast without us.
            high_contrast: false,
            reduce_motion: self.still,
            can_start_agent: self.program.is_some(),
            wallpapers_available: self.wallpapers.clone(),
        }
    }

    fn result(&self, request_id: u64, result: Result<(), String>) {
        self.post(&[HostToUi::ActionResult {
            request_id,
            ok: result.is_ok(),
            error: result.err(),
        }]);
    }

    fn send(&self, line: Result<Vec<u8>, LineError>) {
        match line {
            Ok(line) if self.agent.can_send_command() => self.shell.send(&line),
            Ok(_) => {}
            Err(e) => eprintln!("a command that can't be sent: {e:?}"),
        }
    }

    fn answer(&mut self, message: UiToHost) {
        match message {
            UiToHost::Ready => {
                self.ready = true;
                let mut news = vec![self.info()];
                news.extend(self.agent.snapshot_for_ready());
                news.push(HostToUi::WindowVisibility {
                    visible: self.visible,
                });
                self.post(&news);
            }
            UiToHost::CloseWindow => self.shell.close(),
            UiToHost::SendCommand { command } => self.send(format_command_line(&command)),
            UiToHost::SetTreeGifts { gifts } => {
                self.send(format_command_line(&Command::SetTreeGifts { gifts }));
            }
            UiToHost::SetWallpaperTime { time } => self.send(format_set_wallpaper_time_line(time)),
            UiToHost::Reconnect => self.redial(),
            UiToHost::StartAgent { request_id } => {
                let started = self.start_agent();
                if started.is_ok() {
                    self.redial();
                }
                if let Some(id) = request_id {
                    self.result(id, started);
                }
            }
            UiToHost::SetTourCompleted { completed } => {
                self.toured = completed;
                if let Err(e) = save_tour_completed(&tour_file(&self.folder), completed) {
                    eprintln!("the tour wasn't noted: {e}");
                }
            }
            UiToHost::SetPreviewMode { mode } => self.shell.preview(mode),
            UiToHost::OpenStartupSettings { request_id } => {
                let opened = self.shell.open("systemsettings://kcm_autostart");
                let missing = tr("Couldn’t open System Settings. Open Autostart there yourself.");
                if let Some(id) = request_id {
                    self.result(id, opened.then_some(()).ok_or(missing.into()));
                }
            }
            UiToHost::ShowCrashReport {
                request_id,
                report_ms,
            } => {
                let report = self.report(report_ms);
                let shown = report.is_file() && self.shell.reveal(&report);
                if let Some(id) = request_id {
                    self.result(id, shown.then_some(()).ok_or(tr(GONE).into()));
                }
            }
            UiToHost::CopyCrashReport {
                request_id,
                report_ms,
            } => {
                let text = read_report(&self.report(report_ms));
                self.result(request_id, text.map(|text| self.shell.copy(&text)));
            }
            UiToHost::CopyText { request_id, text } => {
                self.shell.copy(&text);
                self.result(request_id, Ok(()));
            }
            UiToHost::ReadClipboardText { request_id } => {
                let text = Some(self.shell.paste()).filter(|text| !text.is_empty());
                self.post(&[HostToUi::ClipboardText { request_id, text }]);
            }
            UiToHost::CopyPng {
                request_id,
                png_base64,
            } => {
                let copied = picture(&png_base64).and_then(|png| {
                    let copied = self.shell.copy_picture(&png);
                    copied
                        .then_some(())
                        .ok_or(tr("Couldn’t copy it.").to_owned())
                });
                self.result(request_id, copied);
            }
            UiToHost::SavePng {
                request_id,
                suggested_name,
                png_base64,
            } => {
                if self.asks() {
                    return self.result(request_id, Err(tr(ASKING).into()));
                }
                match picture(&png_base64) {
                    Ok(png) => {
                        self.saving = Some((request_id, png));
                        let name =
                            sanitize_suggested_filename(&suggested_name, ".png", "Postcard.png");
                        self.shell.pick(
                            tr("Save Postcard"),
                            &format!("{} (*.png)", tr("PNG Image")),
                            &name,
                        );
                    }
                    Err(e) => self.result(request_id, Err(e)),
                }
            }
            UiToHost::OpenLastSavedPostcard { request_id } => {
                let saved = self.saved.as_ref();
                let opened = saved
                    .is_some_and(|file| file.is_file() && self.shell.open(&file.to_string_lossy()));
                self.result(request_id, opened.then_some(()).ok_or(tr(NO_CARD).into()));
            }
            UiToHost::ShowLastSavedPostcard { request_id } => {
                let saved = self.saved.as_ref();
                let shown = saved.is_some_and(|file| file.is_file() && self.shell.reveal(file));
                self.result(request_id, shown.then_some(()).ok_or(tr(NO_CARD).into()));
            }
            UiToHost::BeginMp4Export {
                job_id,
                width,
                height,
                fps,
                total_frames,
                suggested_name,
            } => {
                let params = Mp4ExportParams::validate(width, height, fps, total_frames);
                let params = params.and_then(|params| match self.clip {
                    _ if self.asks() => Err(tr(ASKING).into()),
                    Some(_) => Err(tr("Another clip export is already in progress.").into()),
                    None => Ok(params),
                });
                match params {
                    Ok(params) => {
                        self.clip = Some(Clip::Asked(job_id, params, false));
                        let name =
                            sanitize_suggested_filename(&suggested_name, ".mp4", "Postcard.mp4");
                        let title = tr("Save Postcard Clip");
                        self.shell
                            .pick(title, &format!("{} (*.mp4)", tr("MP4 Video")), &name);
                    }
                    Err(e) => self.clip_done(job_id, Err(Some(e))),
                }
            }
            UiToHost::FinishMp4Export { job_id } => {
                let done = match self.clip.take_if(|clip| clip.job() == job_id) {
                    Some(Clip::Made(_, movie)) => movie.finish(),
                    _ => return,
                };
                let done = done.map(|place| self.saved = Some(place));
                self.clip_done(job_id, done.map_err(|e| Some(unsaved(&e))));
            }
            UiToHost::CancelMp4Export { job_id } => match &mut self.clip {
                Some(Clip::Asked(job, _, given_up)) if *job == job_id => *given_up = true,
                Some(Clip::Made(job, _)) if *job == job_id => {
                    self.clip = None;
                    self.clip_done(job_id, Err(None));
                }
                _ => {}
            },
            // `clips.js` keeps these to itself.
            UiToHost::PushMp4Frame { .. } | UiToHost::PushMp4FrameSlot { .. } => {}
        }
    }

    /// Whether a save dialog is open.
    fn asks(&self) -> bool {
        self.saving.is_some() || matches!(self.clip, Some(Clip::Asked(..)))
    }

    /// Without an error it was the user who ended it.
    fn clip_done(&self, job_id: u64, result: Result<(), Option<String>>) {
        self.post(&[HostToUi::ExportDone {
            job_id,
            ok: result.is_ok(),
            cancelled: result == Err(None),
            error: result.err().flatten(),
        }]);
    }

    fn start_clip(&mut self, place: Option<PathBuf>) {
        let Some(Clip::Asked(job_id, params, given_up)) = self.clip.take() else {
            return;
        };
        let Some(place) = place.filter(|_| !given_up) else {
            return self.clip_done(job_id, Err(None));
        };
        match Movie::create(Destination::chosen(place), job_id, params) {
            Ok(movie) => {
                self.clip = Some(Clip::Made(job_id, Box::new(movie)));
                self.post(&[HostToUi::ExportProgress {
                    job_id,
                    fraction: 0.0,
                }]);
            }
            Err(e) => self.clip_done(job_id, Err(Some(unsaved(&e)))),
        }
    }

    fn picture(&mut self, picture: Picture) {
        let Some(Clip::Made(job_id, movie)) = &mut self.clip else {
            return;
        };
        if *job_id != picture.job_id {
            return;
        }
        let add = || {
            if let Some(format) = &picture.format {
                let format = decode_base64_bounded(format, 1024)?;
                movie.describe(format, picture.colours.unwrap_or_default());
            }
            let data = decode_base64_bounded(&picture.data, MAX_PICTURE_BYTES)?;
            movie.push(&data, picture.key).map_err(|e| unsaved(&e))
        };
        if let Err(e) = add() {
            self.clip = None;
            self.clip_done(picture.job_id, Err(Some(e)));
        }
    }

    fn redial(&mut self) {
        let news = self.agent.on_manual_reconnect();
        self.post(&news);
        self.shell.redial();
    }

    fn start_agent(&self) -> Result<(), String> {
        let program = self.program.as_ref();
        let program = program.ok_or(tr("Couldn’t find Mistle beside its settings."))?;
        let mut agent = std::process::Command::new(program)
            .spawn()
            .map_err(|e| tr_with("Couldn’t start Mistle: {0}", &[&e]))?;
        // Until somebody waits for it, one that quit stays in the list of processes.
        std::thread::spawn(move || agent.wait());
        Ok(())
    }

    fn save(&mut self, place: Option<PathBuf>) {
        let Some((request_id, png)) = self.saving.take() else {
            return;
        };
        let saved = match place.map(Destination::chosen) {
            Some(place) => place.save_png(&png).map(|()| place.path).map_err(Some),
            None => Err(None),
        };
        let saved = saved.map(|place| self.saved = Some(place));
        self.post(&[HostToUi::ActionResult {
            request_id,
            ok: saved.is_ok(),
            error: saved.err().flatten(),
        }]);
    }

    fn report(&self, ms: u64) -> PathBuf {
        self.folder.join("Crashes").join(format!("mistle-{ms}.txt"))
    }
}

impl Clip {
    fn job(&self) -> u64 {
        let (Self::Asked(job, ..) | Self::Made(job, _)) = self;
        *job
    }
}

/// Far more than one encoded picture takes.
const MAX_PICTURE_BYTES: usize = 32 << 20;
const ASKING: &str = word("A save dialog is already open.");
const GONE: &str = word("The report is no longer available.");
const NO_CARD: &str = word("The saved postcard is no longer there.");

fn tour_file(folder: &Path) -> PathBuf {
    folder.join("home-tour.json")
}

fn unsaved(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::AlreadyExists => tr(NAME_TAKEN).into(),
        _ => tr_with("Couldn’t save the clip: {0}", &[&e]),
    }
}

fn picture(base64: &str) -> Result<Vec<u8>, String> {
    let png = decode_base64_bounded(base64, MAX_PNG_BYTES)?;
    validate_png_bytes(&png)?;
    Ok(png)
}

fn read_report(path: &Path) -> Result<String, String> {
    let plain = fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_CRASH_REPORT_BYTES);
    let text = plain.then(|| fs::read_to_string(path).ok()).flatten();
    text.ok_or(tr(GONE).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    use home_win::protocol::ConnectionStatus;

    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<Vec<String>>>);

    impl Fake {
        fn note(&self, what: impl Into<String>) {
            self.0.borrow_mut().push(what.into());
        }

        fn took(&self) -> Vec<String> {
            self.0.take()
        }
    }

    impl Shell for Fake {
        fn post(&self, message: &HostToUi) {
            self.note(match message {
                HostToUi::HostInfo { start_tour, .. } => format!("info tour={start_tour}"),
                HostToUi::Connection { status, .. } => match status {
                    ConnectionStatus::Connected => "connected".into(),
                    other => format!("{other:?}"),
                },
                HostToUi::AgentMessage { .. } => "state".into(),
                HostToUi::ActionResult { ok, error, .. } => format!("result {ok} {error:?}"),
                HostToUi::ClipboardText { text, .. } => format!("clipboard {text:?}"),
                HostToUi::ExportProgress { fraction, .. } => format!("progress {fraction}"),
                HostToUi::ExportDone {
                    ok,
                    cancelled,
                    error,
                    ..
                } => format!("clip {ok} {cancelled} {error:?}"),
                other => format!("{other:?}"),
            });
        }
        fn close(&self) {
            self.note("close");
        }
        fn raise(&self, token: &str) {
            self.note(format!("raise {token}"));
        }
        fn preview(&self, mode: PreviewMode) {
            self.note(format!("{mode:?}"));
        }
        fn copy(&self, text: &str) {
            self.note(format!("copy {text}"));
        }
        fn copy_picture(&self, png: &[u8]) -> bool {
            self.note(format!("copy {} bytes", png.len()));
            true
        }
        fn paste(&self) -> String {
            String::new()
        }
        fn pick(&self, _: &str, _: &str, name: &str) {
            self.note(format!("pick {name}"));
        }
        fn open(&self, url: &str) -> bool {
            self.note(format!("open {url}"));
            true
        }
        fn reveal(&self, file: &Path) -> bool {
            self.note(format!("reveal {}", file.display()));
            true
        }
        fn send(&self, line: &[u8]) {
            self.note(String::from_utf8_lossy(line).trim_end());
        }
        fn redial(&self) {
            self.note("redial");
        }
    }

    const STATE: &str = r#"{"type":"state","version":3,"densities":["Light"],"winds":["Breeze"],"frame_rates":[30],"density":"Light","wind":"Breeze","fps":30,"paused":false,"status":"Snowing","dock_support":"off","keep_windows_clean":false,"screens":[],"previewing":false,"wallpaper":false,"wallpaper_available":false,"launch_at_login":false,"launch_at_login_available":false,"power_saving":false}"#;

    fn host(name: &str) -> (Fake, Host<Fake>) {
        let folder =
            std::env::temp_dir().join(format!("mistle-host-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let shell = Fake::default();
        let start = Start {
            folder,
            tour: false,
            agent: None,
            wallpapers: Vec::new(),
        };
        (shell.clone(), Host::new(shell, start))
    }

    fn page(json: &str) -> Event {
        Event::Page(json.into())
    }

    #[test]
    fn a_page_that_is_ready_hears_everything_and_its_commands_arrive() {
        let (shell, mut host) = host("ready");
        host.hear(Event::Agent(Heard::Opened));
        host.hear(Event::Agent(Heard::Line(STATE.into())));
        host.hear(page(r#"{"type":"send_command","command":{"type":"quit"}}"#));
        assert_eq!(shell.took(), [r#"{"type":"quit"}"#]);
        host.hear(page(r#"{"type":"ready"}"#));
        assert_eq!(
            shell.took(),
            [
                "info tour=true",
                "connected",
                "state",
                "WindowVisibility { visible: true }"
            ]
        );
        host.hear(Event::Looks {
            dark: true,
            still: false,
        });
        assert_eq!(shell.took(), ["info tour=false"], "the tour starts once");
        host.hear(Event::Agent(Heard::Lost));
        host.hear(page(r#"{"type":"send_command","command":{"type":"quit"}}"#));
        assert_eq!(shell.took(), ["NotRunning"], "nobody is there to hear it");
        fs::remove_dir_all(&host.folder).unwrap_or(());
    }

    #[test]
    fn a_second_start_comes_to_the_front_and_may_ask_for_the_tour() {
        let (shell, mut host) = host("again");
        host.hear(page(r#"{"type":"set_tour_completed","completed":true}"#));
        host.hear(page(r#"{"type":"ready"}"#));
        assert_eq!(shell.took()[0], "info tour=true");
        host.hear(Event::Again(Wish {
            tour: true,
            token: "t".into(),
        }));
        assert_eq!(shell.took(), ["raise t", "info tour=true"]);
        assert!(load_tour_completed(&tour_file(&host.folder)));
        fs::remove_dir_all(&host.folder).unwrap();
    }

    #[test]
    fn a_picture_is_saved_where_the_user_says() {
        const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let (shell, mut host) = host("save");
        host.hear(page(r#"{"type":"ready"}"#));
        shell.took();
        let save = format!(
            r#"{{"type":"save_png","request_id":7,"suggested_name":"Snow: one","png_base64":"{DOT}"}}"#
        );
        host.hear(page(&save));
        host.hear(page(&save));
        host.hear(Event::Picked(None));
        host.hear(page(
            r#"{"type":"show_last_saved_postcard","request_id":8}"#,
        ));
        assert_eq!(
            shell.took(),
            [
                "pick Snow one.png".to_owned(),
                r#"result false Some("A save dialog is already open.")"#.into(),
                "result false None".into(),
                format!("result false {:?}", Some(NO_CARD)),
            ]
        );
        fs::create_dir_all(&host.folder).unwrap();
        let place = host.folder.join("card.png");
        host.hear(page(&save));
        host.hear(Event::Picked(Some(place.clone())));
        host.hear(page(
            r#"{"type":"show_last_saved_postcard","request_id":9}"#,
        ));
        assert_eq!(
            shell.took()[1..],
            [
                "result true None".to_owned(),
                format!("reveal {}", place.display()),
                "result true None".into()
            ]
        );
        assert!(validate_png_bytes(&fs::read(&place).unwrap()).is_ok());
        fs::remove_dir_all(&host.folder).unwrap();
    }

    #[test]
    fn a_clip_is_saved_where_the_user_says_or_leaves_nothing() {
        let (shell, mut host) = host("clip");
        host.hear(page(r#"{"type":"ready"}"#));
        shell.took();
        let files = |host: &Host<Fake>| fs::read_dir(&host.folder).unwrap().count();
        let begin = |job: u64| {
            page(&format!(
                r#"{{"type":"begin_mp4_export","job_id":{job},"width":64,"height":48,"fps":30,"total_frames":2,"suggested_name":"Postcard.mp4"}}"#
            ))
        };
        let picture = |job: u64, format: &str| {
            page(&format!(
                r#"{{"type":"clip_picture","job_id":{job},"key":true,"data":"AAAAAWU=","format":{format},"colours":null}}"#
            ))
        };
        let step = |what: &str, job: u64| {
            page(&format!(r#"{{"type":"{what}_mp4_export","job_id":{job}}}"#))
        };
        fs::create_dir_all(&host.folder).unwrap();
        let place = host.folder.join("Clip.mp4");

        host.hear(begin(1));
        host.hear(begin(2));
        host.hear(Event::Picked(None));
        host.hear(begin(3));
        host.hear(step("cancel", 3));
        host.hear(Event::Picked(Some(place.clone())));
        let asking = format!("clip false false {:?}", Some(ASKING));
        assert_eq!(
            shell.took(),
            [
                "pick Postcard.mp4",
                &asking,
                "clip false true None",
                "pick Postcard.mp4",
                "clip false true None"
            ]
        );

        host.hear(begin(4));
        host.hear(Event::Picked(Some(place.clone())));
        host.hear(picture(4, r#""AWQAMw==""#));
        assert_eq!(files(&host), 1);
        host.hear(step("cancel", 4));
        assert_eq!(files(&host), 0);

        host.hear(begin(5));
        host.hear(Event::Picked(Some(place.clone())));
        host.hear(picture(5, r#""AWQAMw==""#));
        host.hear(picture(4, "null"));
        host.hear(picture(5, "null"));
        host.hear(step("finish", 5));
        host.hear(page(
            r#"{"type":"show_last_saved_postcard","request_id":9}"#,
        ));
        assert_eq!(
            shell.took()[1..],
            [
                "progress 0".to_owned(),
                "clip false true None".into(),
                "pick Postcard.mp4".into(),
                "progress 0".into(),
                "clip true false None".into(),
                format!("reveal {}", place.display()),
                "result true None".into()
            ]
        );
        assert_eq!(files(&host), 1);

        let nowhere = host.folder.join("gone/Clip.mp4");
        host.hear(begin(6));
        host.hear(Event::Picked(Some(nowhere)));
        assert!(shell.took()[1].starts_with("clip false false Some(\"Couldn’t save the clip"));
        fs::remove_dir_all(&host.folder).unwrap();
    }

    #[test]
    fn only_our_own_site_opens_in_the_browser() {
        let (shell, mut host) = host("link");
        for url in [
            "https://getmistle.app/",
            "https://example.com/",
            "file:///etc",
        ] {
            host.hear(Event::Link(url.into()));
        }
        assert_eq!(shell.took(), ["open https://getmistle.app/"]);
    }
}
