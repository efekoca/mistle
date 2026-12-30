//! The window itself, in `window.cpp`, and the one loop that serves it.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::{env, slice};

use effects_core::profile;
use home_win::paths::discover_wallpaper_previews;
use home_win::protocol::{HostToUi, PreviewMode, serialize_host_message};
use home_win::words::speak_saved;

use crate::agent::Agent;
use crate::host::{Event, Host, Shell, Start};
use crate::page::{Folders, URL, shim};
use crate::single::{self, Wish};

/// Bytes that only last for the call they are passed to.
#[repr(C)]
#[derive(Clone, Copy)]
struct Text {
    at: *const c_char,
    length: usize,
}

impl Text {
    fn of(text: &(impl AsRef<[u8]> + ?Sized)) -> Self {
        let text = text.as_ref();
        Self {
            at: text.as_ptr().cast(),
            length: text.len(),
        }
    }

    /// # Safety
    /// `at` must be readable for `length` bytes, or `length` be zero.
    unsafe fn read(self) -> String {
        if self.length == 0 {
            return String::new();
        }
        // SAFETY: the caller's promise.
        let bytes = unsafe { slice::from_raw_parts(self.at.cast(), self.length) };
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[repr(C)]
struct Hooks {
    context: *mut c_void,
    said: extern "C" fn(*mut c_void, Text),
    asked: extern "C" fn(*mut c_void, Text, *mut c_void),
    link: extern "C" fn(*mut c_void, Text),
    picked: extern "C" fn(*mut c_void, Text),
    seen: extern "C" fn(*mut c_void, bool),
    looks: extern "C" fn(*mut c_void, bool, bool),
    woken: extern "C" fn(*mut c_void),
}

#[repr(C)]
struct Opening {
    url: Text,
    shim: Text,
}

unsafe extern "C" {
    fn home_run(hooks: *const Hooks, opening: *const Opening) -> c_int;
    /// Any thread, at any time.
    fn home_wake();
    fn home_reply(job: *mut c_void, kind: *const c_char, body: Text);
    fn home_post(json: Text);
    fn home_close();
    fn home_raise(token: Text);
    fn home_preview(mode: c_int);
    fn home_copy(text: Text);
    fn home_copy_picture(png: Text) -> bool;
    fn home_paste(context: *mut c_void, got: extern "C" fn(*mut c_void, Text));
    fn home_pick(title: Text, filter: Text, name: Text);
    fn home_open(url: Text) -> bool;
    fn home_reveal(path: Text) -> bool;
}

/// The window's hooks only leave an event here, so nothing is ever entered twice.
struct Room {
    folders: Folders,
    events: Sender<Event>,
    inbox: Receiver<Event>,
    host: Option<Host<Window>>,
}

impl Room {
    /// # Safety
    /// `context` must be the one given to `home_run`, on its thread.
    unsafe fn post(context: *mut c_void, event: Event) {
        // SAFETY: the caller's promise; `events` is only ever read.
        let events = unsafe { &(*context.cast::<Self>()).events };
        let _ = events.send(event);
        // SAFETY: it may be called at any time.
        unsafe { home_wake() };
    }
}

// SAFETY, for every hook: the window passes back the context it was given, on its own thread, and
// texts that last for the call.
extern "C" fn said(context: *mut c_void, line: Text) {
    unsafe { Room::post(context, Event::Page(line.read())) };
}

extern "C" fn link(context: *mut c_void, url: Text) {
    unsafe { Room::post(context, Event::Link(url.read())) };
}

extern "C" fn picked(context: *mut c_void, path: Text) {
    let path = Some(unsafe { path.read() }).filter(|path| !path.is_empty());
    unsafe { Room::post(context, Event::Picked(path.map(PathBuf::from))) };
}

extern "C" fn seen(context: *mut c_void, visible: bool) {
    unsafe { Room::post(context, Event::Seen(visible)) };
}

extern "C" fn looks(context: *mut c_void, dark: bool, still: bool) {
    unsafe { Room::post(context, Event::Looks { dark, still }) };
}

extern "C" fn asked(context: *mut c_void, path: Text, job: *mut c_void) {
    let folders = unsafe { &(*context.cast::<Room>()).folders };
    let file = folders.file(&unsafe { path.read() });
    let kind = file
        .as_ref()
        .map(|(kind, _)| CString::new(*kind).expect("no zero in a kind"));
    let body = file
        .as_ref()
        .map_or(Text::of(""), |(_, bytes)| Text::of(bytes));
    let kind = kind.as_ref().map_or(std::ptr::null(), |kind| kind.as_ptr());
    unsafe { home_reply(job, kind, body) };
}

extern "C" fn woken(context: *mut c_void) {
    let room = context.cast::<Room>();
    // SAFETY: as above. A dialog's own loop may wake us while an event is being dealt with; then
    // the host is out, and whoever has it goes on with the rest.
    let Some(mut host) = (unsafe { (*room).host.take() }) else {
        return;
    };
    while let Ok(event) = unsafe { (*room).inbox.try_recv() } {
        host.hear(event);
    }
    unsafe { (*room).host = Some(host) };
}

struct Window {
    agent: Agent,
}

// SAFETY, for every call: the host only runs inside `woken`, on the window's thread.
impl Shell for Window {
    fn post(&self, message: &HostToUi) {
        match serialize_host_message(message) {
            Ok(json) => unsafe { home_post(Text::of(&json)) },
            Err(e) => eprintln!("{e}"),
        }
    }

    fn close(&self) {
        unsafe { home_close() };
    }

    fn raise(&self, token: &str) {
        unsafe { home_raise(Text::of(token)) };
    }

    fn preview(&self, mode: PreviewMode) {
        let mode = match mode {
            PreviewMode::Normal => 0,
            PreviewMode::Expanded => 1,
            PreviewMode::Fullscreen => 2,
        };
        unsafe { home_preview(mode) };
    }

    fn copy(&self, text: &str) {
        unsafe { home_copy(Text::of(text)) };
    }

    fn copy_picture(&self, png: &[u8]) -> bool {
        unsafe { home_copy_picture(Text::of(png)) }
    }

    fn paste(&self) -> String {
        extern "C" fn got(context: *mut c_void, text: Text) {
            // SAFETY: `context` is the string below, which outlives the call.
            unsafe { *context.cast::<String>() = text.read() };
        }
        let mut text = String::new();
        unsafe { home_paste((&raw mut text).cast(), got) };
        text
    }

    fn pick(&self, title: &str, filter: &str, name: &str) {
        unsafe { home_pick(Text::of(title), Text::of(filter), Text::of(name)) };
    }

    fn open(&self, url: &str) -> bool {
        unsafe { home_open(Text::of(url)) }
    }

    fn reveal(&self, file: &Path) -> bool {
        unsafe { home_reveal(Text::of(file.as_os_str().as_encoded_bytes())) }
    }

    fn send(&self, line: &[u8]) {
        self.agent.send(line);
    }

    fn redial(&self) {
        self.agent.redial();
    }
}

/// Shows the window until it is closed; returns the program's exit code.
pub fn run(tour: bool) -> i32 {
    let folder = profile::folder();
    let (events, inbox) = mpsc::channel();
    let wish = Wish {
        tour,
        token: env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default(),
    };
    let to = events.clone();
    let socket = folder.join("home.sock");
    let first = single::first(&socket, &wish, move |wish| {
        let _ = to.send(Event::Again(wish));
        // SAFETY: it may be called at any time.
        unsafe { home_wake() };
    });
    match first {
        Ok(true) => {}
        Ok(false) => return 0,
        Err(e) => eprintln!("another window may open beside this one: {e}"),
    }
    speak_saved(&folder);
    let folders = Folders::here();
    let to = events.clone();
    let agent = Agent::call(folder.join("agent.sock"), move |heard| {
        let _ = to.send(Event::Agent(heard));
        // SAFETY: it may be called at any time.
        unsafe { home_wake() };
    });
    let start = Start {
        folder,
        tour,
        agent: env::current_exe()
            .ok()
            .map(|here| here.with_file_name("mistle"))
            .filter(|agent| agent.is_file()),
        wallpapers: discover_wallpaper_previews(&folders.wallpapers),
    };
    let room = Box::into_raw(Box::new(Room {
        folders,
        events,
        inbox,
        host: Some(Host::new(Window { agent }, start)),
    }));
    let hooks = Hooks {
        context: room.cast(),
        said,
        asked,
        link,
        picked,
        seen,
        looks,
        woken,
    };
    let shim = shim();
    let opening = Opening {
        url: Text::of(URL),
        shim: Text::of(&shim),
    };
    // SAFETY: both outlive the call, and `room` is never freed: the other threads may still wake
    // the window while the process ends.
    let code = unsafe { home_run(&hooks, &opening) };
    // A clip that isn't whole goes with the host. No hook is called any more.
    drop(unsafe { (*room).host.take() });
    let _ = std::fs::remove_file(socket);
    code
}
