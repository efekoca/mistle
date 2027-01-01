//! Win32 overlapped named pipe server and concurrent reader/writer adapters.

use std::io::{self, Read, Write};
use std::mem::size_of;
use std::sync::Arc;
#[cfg(test)]
use std::sync::Mutex;
use std::sync::atomic::{
    AtomicU8, AtomicU64,
    Ordering::{Relaxed, Release},
};
use std::thread;

use effects_core::ipc::MAX_LINE;
use effects_core::ipc::server::{Event, Server};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED,
    GetLastError, HANDLE, HLOCAL, LocalFree, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT, WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::PCWSTR;

use super::{
    ExtensionReader, ExtensionWriter, IpcEvent, is_valid_pipe_name, owner_only_sddl, pipe_name,
};
use crate::instance::{current_user_sid, win32_to_io};
use crate::wallpaper::WallpaperTime;

const PIPE_BUFFER_SIZE: u32 = MAX_LINE as u32;
const RETRY_DELAY_MS: u32 = 100;
const WRITE_TIMEOUT_MS: u32 = 5_000;

struct EventHandle(HANDLE);
// Win32 event handles can be waited on and signaled concurrently from any thread.
unsafe impl Send for EventHandle {}
unsafe impl Sync for EventHandle {}

impl EventHandle {
    fn new_manual_reset() -> io::Result<Self> {
        Ok(Self(
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(win32_to_io)?,
        ))
    }

    fn signal(&self) {
        if let Err(e) = unsafe { SetEvent(self.0) } {
            eprintln!("SetEvent failed: {e}");
        }
    }

    fn reset(&self) -> io::Result<()> {
        unsafe { ResetEvent(self.0) }.map_err(win32_to_io)
    }

    fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for EventHandle {
    fn drop(&mut self) {
        if let Err(e) = unsafe { CloseHandle(self.0) } {
            eprintln!("CloseHandle on IPC event failed: {e}");
        }
    }
}

struct PipeHandle(HANDLE);
// Overlapped named pipe handles allow one concurrent reader and writer when each uses its own
// `OVERLAPPED` and manual-reset event.
unsafe impl Send for PipeHandle {}
unsafe impl Sync for PipeHandle {}

impl Drop for PipeHandle {
    fn drop(&mut self) {
        // Close without `DisconnectNamedPipe` so unread bytes buffered for the client (such as an
        // error reply before hang-up) stay readable until EOF.
        if let Err(e) = unsafe { CloseHandle(self.0) } {
            eprintln!("CloseHandle on named pipe failed: {e}");
        }
    }
}

struct SecurityDescriptor(PSECURITY_DESCRIPTOR);
// Self-relative security descriptors are immutable after creation until freed on drop.
unsafe impl Send for SecurityDescriptor {}
unsafe impl Sync for SecurityDescriptor {}

impl SecurityDescriptor {
    fn owner_only(user_sid: &str) -> io::Result<Self> {
        let sddl = owner_only_sddl(user_sid).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid user SID for SDDL")
        })?;
        let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(wide.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
        }
        .map_err(win32_to_io)?;
        Ok(Self(sd))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !unsafe { LocalFree(Some(HLOCAL(self.0.0))) }.0.is_null() {
            eprintln!("LocalFree on pipe security descriptor failed");
        }
    }
}

/// Waits for an in-flight overlapped operation on `pipe`, returning `Ok(None)` on `shutdown` or
/// per-client `close`.
///
/// # Safety
/// `ov` and any I/O buffer referenced by the pending operation must remain live until this returns.
unsafe fn wait_overlapped(
    pipe: HANDLE,
    ov: &OVERLAPPED,
    event: HANDLE,
    shutdown: HANDLE,
    close: Option<HANDLE>,
    timeout_ms: u32,
) -> io::Result<Option<u32>> {
    let handles = [event, shutdown, close.unwrap_or(shutdown)];
    let slice = if close.is_some() {
        &handles[..]
    } else {
        &handles[..2]
    };
    let waited = unsafe { WaitForMultipleObjects(slice, false, timeout_ms) };
    if waited == WAIT_OBJECT_0 {
        let mut n = 0u32;
        unsafe { GetOverlappedResult(pipe, ov, &mut n, true) }.map_err(win32_to_io)?;
        return Ok(Some(n));
    }
    let err = if waited == WAIT_EVENT(WAIT_OBJECT_0.0 + 1)
        || (close.is_some() && waited == WAIT_EVENT(WAIT_OBJECT_0.0 + 2))
    {
        None
    } else if waited == WAIT_EVENT(WAIT_TIMEOUT.0) {
        Some(io::Error::new(
            io::ErrorKind::TimedOut,
            "pipe I/O timed out",
        ))
    } else {
        Some(io::Error::from_raw_os_error(
            unsafe { GetLastError() }.0 as i32,
        ))
    };
    // Cancel and block until the kernel stops referencing `ov` and the caller's stack buffer.
    let _ = unsafe { CancelIoEx(pipe, Some(ov)) };
    let mut n = 0u32;
    let _ = unsafe { GetOverlappedResult(pipe, ov, &mut n, true) };
    err.map_or(Ok(None), Err)
}

fn is_disconnect(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error().map(|c| WIN32_ERROR(c as u32)),
        Some(
            ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED | ERROR_OPERATION_ABORTED
        )
    )
}

struct PipeEnd {
    pipe: Arc<PipeHandle>,
    event: EventHandle,
    shutdown: Arc<EventHandle>,
    close: Arc<EventHandle>,
}

impl PipeEnd {
    fn new(
        pipe: Arc<PipeHandle>,
        shutdown: Arc<EventHandle>,
        close: Arc<EventHandle>,
    ) -> io::Result<Self> {
        Ok(Self {
            pipe,
            event: EventHandle::new_manual_reset()?,
            shutdown,
            close,
        })
    }

    fn is_closed(&self) -> bool {
        self.shutdown.wait(0) || self.close.wait(0)
    }

    fn do_io(
        &self,
        timeout_ms: u32,
        start: impl FnOnce(&mut OVERLAPPED) -> windows::core::Result<()>,
    ) -> io::Result<Option<usize>> {
        self.event.reset()?;
        let mut ov = OVERLAPPED {
            hEvent: self.event.0,
            ..Default::default()
        };
        match start(&mut ov) {
            Ok(()) => {
                let mut n = 0u32;
                unsafe { GetOverlappedResult(self.pipe.0, &ov, &mut n, true) }
                    .map_err(win32_to_io)?;
                Ok(Some(n as usize))
            }
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => Ok(unsafe {
                wait_overlapped(
                    self.pipe.0,
                    &ov,
                    self.event.0,
                    self.shutdown.0,
                    Some(self.close.0),
                    timeout_ms,
                )
            }?
            .map(|n| n as usize)),
            Err(e) => Err(win32_to_io(e)),
        }
    }
}

impl Read for PipeEnd {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.is_closed() {
            return Ok(0);
        }
        let len = buf.len().min(u32::MAX as usize);
        let chunk = &mut buf[..len];
        match self.do_io(INFINITE, |ov| unsafe {
            ReadFile(self.pipe.0, Some(chunk), None, Some(ov))
        }) {
            Ok(Some(n)) => Ok(n),
            Ok(None) => Ok(0),
            Err(e) if is_disconnect(&e) => Ok(0),
            Err(e) => Err(e),
        }
    }
}

impl Write for PipeEnd {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let broken = |e: io::Error| io::Error::new(io::ErrorKind::BrokenPipe, e);
        let shutting_down =
            || io::Error::new(io::ErrorKind::BrokenPipe, "pipe listener shutting down");
        if self.is_closed() {
            return Err(shutting_down());
        }
        let chunk = &buf[..buf.len().min(u32::MAX as usize)];
        match self.do_io(WRITE_TIMEOUT_MS, |ov| unsafe {
            WriteFile(self.pipe.0, Some(chunk), None, Some(ov))
        }) {
            Ok(Some(n)) => Ok(n),
            Ok(None) => Err(shutting_down()),
            Err(e) if is_disconnect(&e) => Err(broken(e)),
            Err(e) => Err(e),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn create_instance(
    wide_name: &[u16],
    security: &SecurityDescriptor,
    first_instance: bool,
) -> io::Result<PipeHandle> {
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first_instance {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    let sa = security.attributes();
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide_name.as_ptr()),
            open_mode,
            pipe_mode,
            PIPE_UNLIMITED_INSTANCES,
            PIPE_BUFFER_SIZE,
            PIPE_BUFFER_SIZE,
            0,
            Some(&sa),
        )
    };
    if handle.is_invalid() {
        let err = unsafe { GetLastError() };
        if first_instance && matches!(err, ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY) {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "another agent is listening",
            ));
        }
        return Err(io::Error::from_raw_os_error(err.0 as i32));
    }
    Ok(PipeHandle(handle))
}

enum Accept {
    Connected,
    ClientGone,
    Shutdown,
    Failed(io::Error),
}

fn classify_accept(err: io::Error) -> Accept {
    match err.raw_os_error().map(|c| WIN32_ERROR(c as u32)) {
        Some(ERROR_PIPE_CONNECTED) => Accept::Connected,
        Some(ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED) => Accept::ClientGone,
        Some(ERROR_OPERATION_ABORTED) => Accept::Shutdown,
        _ => Accept::Failed(err),
    }
}

fn accept_one(pipe: &PipeHandle, event: &EventHandle, shutdown: &EventHandle) -> Accept {
    if shutdown.wait(0) {
        return Accept::Shutdown;
    }
    if let Err(e) = event.reset() {
        return Accept::Failed(e);
    }
    let mut ov = OVERLAPPED {
        hEvent: event.0,
        ..Default::default()
    };
    match unsafe { ConnectNamedPipe(pipe.0, Some(&mut ov)) } {
        Ok(()) => Accept::Connected,
        Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
            match unsafe { wait_overlapped(pipe.0, &ov, event.0, shutdown.0, None, INFINITE) } {
                Ok(Some(_)) => Accept::Connected,
                Ok(None) => Accept::Shutdown,
                Err(err) => classify_accept(err),
            }
        }
        Err(e) => classify_accept(win32_to_io(e)),
    }
}

/// Active named pipe listener. Dropping it stops the accept loop and wakes active clients cleanly.
pub struct Listener {
    server: Server,
    shutdown: Arc<EventHandle>,
    wallpaper_time: Arc<AtomicU8>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Listener {
    pub fn server(&self) -> &Server {
        &self.server
    }

    pub fn set_wallpaper_time(&self, mode: WallpaperTime) {
        self.wallpaper_time.store(mode.as_u8(), Release);
    }

    pub fn shutdown(&mut self) {
        self.shutdown.signal();
        if let Some(thread) = self.thread.take()
            && let Err(e) = thread.join()
        {
            eprintln!("ipc accept thread panicked: {e:?}");
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn listen(on: impl Fn(&Server, Event) + Send + Sync + 'static) -> io::Result<Listener> {
    listen_ext(WallpaperTime::Auto, move |server: &Server, event| {
        if let IpcEvent::Core(core) = event {
            on(server, core);
        }
    })
}

pub fn listen_at(
    name: &str,
    user_sid: &str,
    on: impl Fn(&Server, Event) + Send + Sync + 'static,
) -> io::Result<Listener> {
    listen_ext_at(
        name,
        user_sid,
        WallpaperTime::Auto,
        move |server: &Server, event| {
            if let IpcEvent::Core(core) = event {
                on(server, core);
            }
        },
    )
}

pub fn listen_ext(
    initial_time: WallpaperTime,
    on: impl Fn(&Server, IpcEvent) + Send + Sync + 'static,
) -> io::Result<Listener> {
    let sid = current_user_sid()?;
    let name = pipe_name(&sid)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid user SID for pipe"))?;
    listen_ext_at(&name, &sid, initial_time, on)
}

pub fn listen_ext_at(
    name: &str,
    user_sid: &str,
    initial_time: WallpaperTime,
    on: impl Fn(&Server, IpcEvent) + Send + Sync + 'static,
) -> io::Result<Listener> {
    if !is_valid_pipe_name(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid named pipe path",
        ));
    }
    let security = SecurityDescriptor::owner_only(user_sid)?;
    let wide_name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // Create the first instance before spawning so `AddrInUse` fails synchronously and clients can
    // connect as soon as `listen_ext_at` returns.
    let first = create_instance(&wide_name, &security, true)?;
    let shutdown = Arc::new(EventHandle::new_manual_reset()?);
    let connect_event = EventHandle::new_manual_reset()?;
    let server = Server::default();
    let wallpaper_time = Arc::new(AtomicU8::new(initial_time.as_u8()));
    let on = Arc::new(on);

    let (accept_server, accept_shutdown, accept_time) = (
        server.clone(),
        shutdown.clone(),
        Arc::clone(&wallpaper_time),
    );
    let thread = thread::Builder::new().name("ipc".into()).spawn(move || {
        let mut pending = Some(first);
        let next_id = AtomicU64::new(1);
        loop {
            let pipe = match pending.take() {
                Some(pipe) => pipe,
                None => match create_instance(&wide_name, &security, false) {
                    Ok(pipe) => pipe,
                    Err(e) => {
                        eprintln!("ipc create pipe instance: {e}");
                        if accept_shutdown.wait(RETRY_DELAY_MS) {
                            break;
                        }
                        continue;
                    }
                },
            };

            match accept_one(&pipe, &connect_event, &accept_shutdown) {
                Accept::Connected => {
                    // Pre-create the next instance while this one is open so the pipe name never
                    // briefly disappears between clients.
                    match create_instance(&wide_name, &security, false) {
                        Ok(next) => pending = Some(next),
                        Err(e) => eprintln!("ipc create next pipe instance: {e}"),
                    }
                    let id = next_id.fetch_add(1, Relaxed);
                    let shared = Arc::new(pipe);
                    let win_server = accept_server.clone();
                    let win_on = Arc::clone(&on);
                    let core_on = Arc::clone(&on);
                    let writer_time = Arc::clone(&accept_time);
                    let joined = EventHandle::new_manual_reset()
                        .map(Arc::new)
                        .and_then(|close| {
                            let r = PipeEnd::new(
                                shared.clone(),
                                accept_shutdown.clone(),
                                close.clone(),
                            )?;
                            let w = PipeEnd::new(shared, accept_shutdown.clone(), close.clone())?;
                            let reader = ExtensionReader::new(r, move |cmd| {
                                win_on(&win_server, IpcEvent::Win(id, cmd));
                            });
                            let writer = ExtensionWriter::new(w, writer_time);
                            accept_server.join(
                                id,
                                reader,
                                writer,
                                move || close.signal(),
                                Arc::new(move |server: &Server, event| {
                                    core_on(server, IpcEvent::Core(event));
                                }),
                            )
                        });
                    if let Err(e) = joined {
                        eprintln!("ipc client {id}: {e}");
                    }
                }
                Accept::ClientGone => {
                    // Reuse this listening instance after resetting it, or open a replacement
                    // before closing `pipe` so the pipe name never briefly disappears.
                    if unsafe { DisconnectNamedPipe(pipe.0) }.is_ok() {
                        pending = Some(pipe);
                    } else {
                        match create_instance(&wide_name, &security, false) {
                            Ok(next) => pending = Some(next),
                            Err(e) => eprintln!("ipc create replacement pipe instance: {e}"),
                        }
                        drop(pipe);
                    }
                }
                Accept::Shutdown => break,
                Accept::Failed(e) => {
                    eprintln!("ipc connect: {e}");
                    // Open the replacement before closing `pipe` and hold it across the retry
                    // delay so the pipe name never disappears with zero active clients.
                    match create_instance(&wide_name, &security, false) {
                        Ok(next) => pending = Some(next),
                        Err(create_err) => {
                            eprintln!("ipc create replacement pipe instance: {create_err}");
                        }
                    }
                    drop(pipe);
                    if accept_shutdown.wait(RETRY_DELAY_MS) {
                        break;
                    }
                }
            }
        }
    })?;

    Ok(Listener {
        server,
        shutdown,
        wallpaper_time,
        thread: Some(thread),
    })
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::{BufRead, BufReader};
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    use effects_core::ipc::{Command, Message};

    use super::*;

    const WAIT: Duration = Duration::from_secs(2);

    fn read_line(reader: &mut BufReader<std::fs::File>) -> String {
        let mut line = String::new();
        reader.read_line(&mut line).expect("read pipe line");
        line
    }

    #[test]
    fn client_round_trips_json_lines_and_concurrent_writes_over_real_pipe() {
        let sid = current_user_sid().expect("current user SID");
        let name = format!(r"\\.\pipe\Mistle-test-{}-{sid}", std::process::id());
        let (tx, heard) = channel();
        let tx = Mutex::new(tx);
        let listener = listen_at(&name, &sid, move |server, event| {
            if let Event::Said(id, Command::SetPaused { paused: true }) = &event {
                server.send(
                    *id,
                    &Message::Error {
                        message: "paused ack".into(),
                    },
                );
            }
            let _ = tx.lock().unwrap().send(event);
        })
        .expect("listen on named pipe");

        assert_eq!(
            listen_at(&name, &sid, |_, _| {}).err().map(|e| e.kind()),
            Some(io::ErrorKind::AddrInUse)
        );

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&name)
            .expect("connect client");
        let mut client = BufReader::new(file);
        let Event::Joined(id) = heard.recv_timeout(WAIT).expect("join event") else {
            panic!("expected Event::Joined");
        };

        let greeting = Message::Error {
            message: "hello".into(),
        };
        listener.server().send(id, &greeting);
        assert_eq!(read_line(&mut client), greeting.line());

        client
            .get_mut()
            .write_all(b"{\"type\":\"set_paused\",\"paused\":true}\n")
            .expect("write command");
        assert_eq!(
            heard.recv_timeout(WAIT).expect("command event"),
            Event::Said(id, Command::SetPaused { paused: true })
        );
        assert_eq!(
            read_line(&mut client),
            Message::Error {
                message: "paused ack".into()
            }
            .line()
        );

        client
            .get_mut()
            .write_all(b"not json\n")
            .expect("write bad line");
        let err_reply = read_line(&mut client);
        assert!(err_reply.contains("\"type\":\"error\""), "{err_reply:?}");

        drop(client);
        assert_eq!(
            heard.recv_timeout(WAIT).expect("left event"),
            Event::Left(id)
        );

        drop(listener);
        let deadline = Instant::now() + WAIT;
        let relistened = loop {
            match listen_at(&name, &sid, |_, _| {}) {
                Ok(l) => break l,
                Err(e) if e.kind() == io::ErrorKind::AddrInUse && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("re-listen after shutdown failed: {e}"),
            }
        };
        drop(relistened);
    }

    #[test]
    fn ext_pipe_round_trips_set_wallpaper_time_and_injects_state_field() {
        use effects_core::ipc::{DockSupport, State, VERSION};

        use super::super::WinCommand;

        use effects_core::tree::{TreeGift, TreeGifts};
        fn sample_state() -> State {
            State {
                version: VERSION,
                language: None,
                densities: vec!["Light".into()],
                winds: vec!["Breeze".into()],
                frame_rates: vec![30],
                density: "Light".into(),
                wind: "Breeze".into(),
                fps: 30,
                paused: false,
                break_max_minutes: None,
                break_until_ms: None,
                paused_manually: None,
                status: "Snowing".into(),
                settings_error: None,
                dock_support: DockSupport::Exact,
                keep_windows_clean: false,
                window_snow: None,
                tree: None,
                tree_gifts: None,
                tree_size: None,
                object_layer: None,
                snowman_style: None,
                flake_mode: None,
                flake_size: None,
                snowfall: None,
                automatic_weather: None,
                snowplow_auto: None,
                snowplow_running: None,
                snowplow_available: None,
                cat_enabled: None,
                cozy_box: None,
                cat_purr: None,
                cat_size: None,
                cat_coat: None,
                cat_name: None,
                cat_default_name: None,
                cat_name_limit: None,
                hesper_auto: None,
                hesper_running: None,
                hesper_available: None,
                screens: Vec::new(),
                previewing: false,
                wallpaper: true,
                wallpaper_available: true,
                wallpaper_scenes: vec!["aurora-fjord".into()],
                wallpaper_scene: Some("aurora-fjord".into()),
                wallpaper_blocker: None,
                wallpaper_changing: None,
                wallpaper_motion: Some(true),
                wallpaper_motion_level: None,
                wallpaper_motion_details: None,
                wallpaper_motion_scenes: Some(vec!["aurora-fjord".into()]),
                updates: None,
                launch_at_login: false,
                launch_at_login_available: false,
                launch_at_login_requires_approval: None,
                power_saving: false,
                wind_resting: None,
                wind_held: None,
                snowballs: None,
                snowman: None,
                memory: None,
                recipe: None,
                recipe_trial: None,
                objects_error: None,
                undo_snowballs: None,
                restored_snowballs: None,
                crash_report_ms: None,
                wallpaper_restore_keys: None,
                applied: None,
            }
        }

        let sid = current_user_sid().expect("current user SID");
        let name = format!(r"\\.\pipe\Mistle-test-ext-{}-{sid}", std::process::id());
        let (tx, heard) = channel();
        let tx = Mutex::new(tx);
        let listener = listen_ext_at(&name, &sid, WallpaperTime::Auto, move |_, event| {
            let _ = tx.lock().unwrap().send(event);
        })
        .expect("listen_ext on named pipe");

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&name)
            .expect("connect client");
        let mut client = BufReader::new(file);
        let IpcEvent::Core(Event::Joined(id)) = heard.recv_timeout(WAIT).expect("join event")
        else {
            panic!("expected IpcEvent::Core(Event::Joined)");
        };

        client
            .get_mut()
            .write_all(b"{\"type\":\"set_wallpaper_time\",\"time\":\"night\"}\n")
            .expect("write set_wallpaper_time");
        assert_eq!(
            heard.recv_timeout(WAIT).expect("win command event"),
            IpcEvent::Win(id, WinCommand::SetWallpaperTime(WallpaperTime::Night))
        );

        let updated_gifts = TreeGifts::new(true, &[TreeGift { style: 1, x: 42.5 }]);
        client
            .get_mut()
            .write_all(
                b"{\"type\":\"set_tree_gifts\",\"gifts\":{\"enabled\":true,\"items\":[{\"style\":1,\"x\":42.5}]}}\n",
            )
            .expect("write set_tree_gifts");
        assert_eq!(
            heard.recv_timeout(WAIT).expect("win gifts command event"),
            IpcEvent::Core(Event::Said(
                id,
                Command::SetTreeGifts {
                    gifts: updated_gifts
                }
            ))
        );

        listener.set_wallpaper_time(WallpaperTime::Night);
        let mut state = sample_state();
        state.tree_gifts = Some(updated_gifts);
        listener.server().send(id, &Message::State(Box::new(state)));
        let state_line = read_line(&mut client);
        assert!(
            state_line.starts_with("{\"type\":\"state\","),
            "{state_line:?}"
        );
        assert!(
            state_line.contains("\"wallpaper_time\":\"night\""),
            "{state_line:?}"
        );
        assert!(
            state_line
                .contains("\"tree_gifts\":{\"enabled\":true,\"items\":[{\"style\":1,\"x\":42.5}]}"),
            "{state_line:?}"
        );
        assert!(state_line.ends_with("}\n"), "{state_line:?}");

        // Invalid extension payloads fall through to core Server and get Error replies.
        client
            .get_mut()
            .write_all(b"{\"type\":\"set_wallpaper_time\",\"time\":\"dusk\"}\n")
            .expect("write invalid time");
        let err_line = read_line(&mut client);
        assert!(err_line.contains("\"type\":\"error\""), "{err_line:?}");

        client
            .get_mut()
            .write_all(
                b"{\"type\":\"set_tree_gifts\",\"gifts\":{\"enabled\":true,\"items\":[{\"style\":9,\"x\":10}]}}\n",
            )
            .expect("write invalid gifts");
        let gifts_err_line = read_line(&mut client);
        assert!(
            gifts_err_line.contains("\"type\":\"error\""),
            "{gifts_err_line:?}"
        );

        drop(client);
        assert_eq!(
            heard.recv_timeout(WAIT).expect("left event"),
            IpcEvent::Core(Event::Left(id))
        );
        drop(listener);
    }
}
