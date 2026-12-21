//! Win32 overlapped named-pipe IPC client for `\\.\pipe\Mistle-<SID>`.

use std::collections::VecDeque;
use std::io;
use std::mem::size_of;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use effects_core::ipc::Command;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_IO_PENDING, ERROR_PIPE_BUSY, GENERIC_READ,
    GENERIC_WRITE, HANDLE, HLOCAL, LocalFree, WAIT_EVENT, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, OPEN_EXISTING, ReadFile,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::WaitNamedPipeW;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, ResetEvent, SetEvent,
    WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use crate::client::{LineBuffer, RECONNECT_DELAY, is_valid_pipe_name};
use crate::protocol::{
    LineError, TreeGifts, WallpaperTime, format_command_line, format_set_tree_gifts_line,
    format_set_wallpaper_time_line,
};

const READ_CHUNK_BYTES: usize = 8 * 1024;
const PIPE_BUSY_WAIT_MS: u32 = 200;
const MAX_OUTBOUND_QUEUE: usize = 256;
const STARTUP_GRACE_DURATION: Duration = Duration::from_secs(2);
const STARTUP_POLL_MS: u32 = 100;

/// Events delivered from the background pipe thread to the UI thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipeEvent {
    Opened,
    Line(Vec<u8>),
    Disconnected,
}

enum PipeAction {
    SendLine(Vec<u8>),
    Reconnect { grace: Duration },
}

pub(crate) fn win32_to_io(err: windows::core::Error) -> io::Error {
    let hr = err.code().0 as u32;
    if (hr & 0xFFFF_0000) == 0x8007_0000 {
        io::Error::from_raw_os_error((hr & 0x0000_FFFF) as i32)
    } else {
        io::Error::other(err.to_string())
    }
}

struct OwnedHandle(HANDLE);
// Win32 file/event/token handles used by this client are closed once on drop and never aliased.
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` is an owned valid Win32 handle.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct LocalMem(HLOCAL);
impl Drop for LocalMem {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: `self.0` was allocated by `ConvertSidToStringSidW`.
            let _ = unsafe { LocalFree(Some(self.0)) };
        }
    }
}

struct EventHandle(OwnedHandle);

impl EventHandle {
    fn new_manual_reset() -> io::Result<Self> {
        // SAFETY: Valid parameters for an unnamed manual-reset Win32 event.
        let handle =
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(win32_to_io)?;
        Ok(Self(OwnedHandle(handle)))
    }

    fn raw(&self) -> HANDLE {
        self.0.0
    }

    fn signal(&self) {
        // SAFETY: `self.raw()` is a live event handle.
        let _ = unsafe { SetEvent(self.raw()) };
    }

    fn reset(&self) -> io::Result<()> {
        // SAFETY: `self.raw()` is a live event handle.
        unsafe { ResetEvent(self.raw()) }.map_err(win32_to_io)
    }

    fn is_signaled(&self) -> bool {
        // SAFETY: `self.raw()` is a live event handle.
        unsafe { WaitForSingleObject(self.raw(), 0) == WAIT_OBJECT_0 }
    }
}

/// Resolves the current Windows user's string SID (`S-1-5-...`), matching `platform-win`.
pub fn current_user_sid() -> io::Result<String> {
    let mut raw_token = HANDLE::default();
    // SAFETY: Queries the current process token with read-only `TOKEN_QUERY`.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token) }
        .map_err(win32_to_io)?;
    let token = OwnedHandle(raw_token);

    let mut needed = 0u32;
    // SAFETY: Size query with null output buffer.
    match unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut needed) } {
        Ok(()) => {}
        Err(e) if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {}
        Err(e) => return Err(win32_to_io(e)),
    }
    if (needed as usize) < size_of::<TOKEN_USER>() {
        return Err(io::Error::other(
            "GetTokenInformation returned too few bytes",
        ));
    }

    let mut buf = vec![0u64; (needed as usize).div_ceil(size_of::<u64>())];
    // SAFETY: `buf` is 8-byte aligned and at least `needed` bytes long.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
    }
    .map_err(win32_to_io)?;

    // SAFETY: `GetTokenInformation` populated `TOKEN_USER` at the start of `buf`.
    let sid = unsafe { &*(buf.as_ptr().cast::<TOKEN_USER>()) }.User.Sid;
    let mut wide = PWSTR::null();
    // SAFETY: `sid` points into `buf` which stays live through conversion.
    unsafe { ConvertSidToStringSidW(sid, &mut wide) }.map_err(win32_to_io)?;
    let _free = LocalMem(HLOCAL(wide.0.cast()));
    // SAFETY: `wide` is a NUL-terminated UTF-16 string returned by `ConvertSidToStringSidW`.
    unsafe { wide.to_string() }.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Non-blocking named-pipe client running overlapped duplex I/O on a background thread.
pub struct PipeClient {
    outbound: Arc<Mutex<VecDeque<PipeAction>>>,
    wake: Arc<EventHandle>,
    shutdown: Arc<EventHandle>,
    thread: Option<thread::JoinHandle<()>>,
}

impl PipeClient {
    /// Spawns the background named-pipe client targeting `pipe_name`.
    pub fn start(
        pipe_name: String,
        on_event: impl Fn(PipeEvent) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        if !is_valid_pipe_name(&pipe_name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid named pipe path",
            ));
        }
        let outbound = Arc::new(Mutex::new(VecDeque::new()));
        let wake = Arc::new(EventHandle::new_manual_reset()?);
        let shutdown = Arc::new(EventHandle::new_manual_reset()?);

        let worker_outbound = outbound.clone();
        let worker_wake = wake.clone();
        let worker_shutdown = shutdown.clone();
        let on_event: Arc<dyn Fn(PipeEvent) + Send + Sync> = Arc::new(on_event);

        let thread = thread::Builder::new()
            .name("home-ipc".into())
            .spawn(move || {
                run_worker(
                    &pipe_name,
                    &worker_outbound,
                    &worker_wake,
                    &worker_shutdown,
                    &on_event,
                );
            })?;

        Ok(Self {
            outbound,
            wake,
            shutdown,
            thread: Some(thread),
        })
    }

    /// Queues one `Command` for asynchronous delivery to the agent without blocking the UI thread.
    pub fn send_command(&self, command: &Command) -> Result<(), LineError> {
        let bytes = format_command_line(command)?;
        self.enqueue_line(bytes);
        Ok(())
    }

    /// Queues the Windows-only `set_wallpaper_time` command for asynchronous delivery to the agent.
    pub fn send_wallpaper_time(&self, time: WallpaperTime) -> Result<(), LineError> {
        let bytes = format_set_wallpaper_time_line(time)?;
        self.enqueue_line(bytes);
        Ok(())
    }

    /// Queues the Windows-only `set_tree_gifts` command for asynchronous delivery to the agent.
    pub fn send_tree_gifts(&self, gifts: &TreeGifts) -> Result<(), LineError> {
        let bytes = format_set_tree_gifts_line(gifts)?;
        self.enqueue_line(bytes);
        Ok(())
    }

    fn enqueue_line(&self, bytes: Vec<u8>) {
        if let Ok(mut queue) = self.outbound.lock() {
            if queue.len() >= MAX_OUTBOUND_QUEUE {
                queue.pop_front();
            }
            queue.push_back(PipeAction::SendLine(bytes));
        }
        self.wake.signal();
    }

    /// Drops any current pipe handle or retry wait and reconnects immediately.
    pub fn reconnect(&self) {
        self.reconnect_with_grace(Duration::ZERO);
    }

    /// Drops any current pipe handle or retry wait and polls every ~100 ms for ~2 s after
    /// spawning `Mistle.exe` before emitting `Disconnected`.
    pub fn reconnect_after_agent_start(&self) {
        self.reconnect_with_grace(STARTUP_GRACE_DURATION);
    }

    fn reconnect_with_grace(&self, grace: Duration) {
        if let Ok(mut queue) = self.outbound.lock() {
            queue.clear();
            queue.push_back(PipeAction::Reconnect { grace });
        }
        self.wake.signal();
    }

    /// Stops the background worker thread and waits for it to exit cleanly.
    pub fn shutdown(&mut self) {
        self.shutdown.signal();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for PipeClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_worker(
    pipe_name: &str,
    outbound: &Mutex<VecDeque<PipeAction>>,
    wake: &EventHandle,
    shutdown: &EventHandle,
    on_event: &Arc<dyn Fn(PipeEvent) + Send + Sync>,
) {
    let wide_name: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let Ok(read_event) = EventHandle::new_manual_reset() else {
        on_event(PipeEvent::Disconnected);
        return;
    };
    let Ok(write_event) = EventHandle::new_manual_reset() else {
        on_event(PipeEvent::Disconnected);
        return;
    };

    let retry_ms = RECONNECT_DELAY.as_millis() as u32;
    let mut read_buf = vec![0u8; READ_CHUNK_BYTES];
    let mut line_buf = LineBuffer::new();
    let mut grace_deadline: Option<Instant> = None;

    while !shutdown.is_signaled() {
        apply_pending_wake(wake, outbound, &mut grace_deadline);

        let Some(pipe) = open_pipe(&wide_name, shutdown) else {
            apply_pending_wake(wake, outbound, &mut grace_deadline);
            let now = Instant::now();
            let wait_ms = match grace_deadline {
                Some(deadline) if now < deadline => {
                    let remaining_ms = deadline.saturating_duration_since(now).as_millis();
                    (remaining_ms.min(u128::from(STARTUP_POLL_MS)) as u32).max(1)
                }
                _ => {
                    grace_deadline = None;
                    on_event(PipeEvent::Disconnected);
                    retry_ms
                }
            };
            match wait_reconnect(shutdown, wake, outbound, wait_ms) {
                WaitOutcome::Shutdown => break,
                WaitOutcome::Timeout => {}
                WaitOutcome::Wake(requested_grace) => {
                    if let Some(grace) = requested_grace {
                        grace_deadline = (!grace.is_zero()).then(|| Instant::now() + grace);
                    }
                }
            }
            continue;
        };

        grace_deadline = None;
        on_event(PipeEvent::Opened);
        line_buf.clear();
        let reconnect_grace = run_session(
            &pipe,
            &mut read_buf,
            &mut line_buf,
            &read_event,
            &write_event,
            outbound,
            wake,
            shutdown,
            on_event,
        );
        drop(pipe);
        line_buf.clear();

        if shutdown.is_signaled() {
            break;
        }
        match reconnect_grace {
            Some(grace) => {
                grace_deadline = (!grace.is_zero()).then(|| Instant::now() + grace);
            }
            None => {
                on_event(PipeEvent::Disconnected);
                match wait_reconnect(shutdown, wake, outbound, retry_ms) {
                    WaitOutcome::Shutdown => break,
                    WaitOutcome::Timeout => {}
                    WaitOutcome::Wake(requested_grace) => {
                        if let Some(grace) = requested_grace {
                            grace_deadline = (!grace.is_zero()).then(|| Instant::now() + grace);
                        }
                    }
                }
            }
        }
    }
}

fn open_pipe(wide_name: &[u16], shutdown: &EventHandle) -> Option<OwnedHandle> {
    for _ in 0..3 {
        if shutdown.is_signaled() {
            return None;
        }
        // SAFETY: `wide_name` is a NUL-terminated UTF-16 pipe path.
        match unsafe {
            CreateFileW(
                PCWSTR(wide_name.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        } {
            Ok(handle) if !handle.is_invalid() => return Some(OwnedHandle(handle)),
            Ok(_) => return None,
            Err(err) if err.code() == ERROR_PIPE_BUSY.to_hresult() => {
                // SAFETY: `wide_name` is NUL-terminated; waits briefly for a free server instance.
                let _ = unsafe { WaitNamedPipeW(PCWSTR(wide_name.as_ptr()), PIPE_BUSY_WAIT_MS) };
            }
            Err(_) => return None,
        }
    }
    None
}

enum WaitOutcome {
    Shutdown,
    Timeout,
    Wake(Option<Duration>),
}

fn take_reconnect_grace(outbound: &Mutex<VecDeque<PipeAction>>) -> Option<Duration> {
    let mut queue = outbound.lock().ok()?;
    let mut requested: Option<Duration> = None;
    for action in queue.drain(..) {
        if let PipeAction::Reconnect { grace } = action {
            requested = Some(requested.map_or(grace, |prev| prev.max(grace)));
        }
    }
    requested
}

fn apply_pending_wake(
    wake: &EventHandle,
    outbound: &Mutex<VecDeque<PipeAction>>,
    grace_deadline: &mut Option<Instant>,
) {
    if wake.is_signaled() {
        let _ = wake.reset();
        if let Some(grace) = take_reconnect_grace(outbound) {
            *grace_deadline = (!grace.is_zero()).then(|| Instant::now() + grace);
        }
    }
}

/// Waits up to `retry_ms` unless `shutdown` or a `Reconnect` wake fires early.
fn wait_reconnect(
    shutdown: &EventHandle,
    wake: &EventHandle,
    outbound: &Mutex<VecDeque<PipeAction>>,
    retry_ms: u32,
) -> WaitOutcome {
    let handles = [shutdown.raw(), wake.raw()];
    // SAFETY: Both event handles remain live for the duration of the wait.
    let waited = unsafe { WaitForMultipleObjects(&handles, false, retry_ms) };
    if waited == WAIT_OBJECT_0 || shutdown.is_signaled() {
        return WaitOutcome::Shutdown;
    }
    if waited == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
        let _ = wake.reset();
        return WaitOutcome::Wake(take_reconnect_grace(outbound));
    }
    WaitOutcome::Timeout
}

/// Runs one connected duplex session, returning `Some(grace)` if the caller requested an immediate
/// reconnect rather than waiting for the retry timer.
#[allow(clippy::too_many_arguments)]
fn run_session(
    pipe: &OwnedHandle,
    read_buf: &mut [u8],
    line_buf: &mut LineBuffer,
    read_event: &EventHandle,
    write_event: &EventHandle,
    outbound: &Mutex<VecDeque<PipeAction>>,
    wake: &EventHandle,
    shutdown: &EventHandle,
    on_event: &Arc<dyn Fn(PipeEvent) + Send + Sync>,
) -> Option<Duration> {
    let mut read_ov = OVERLAPPED {
        hEvent: read_event.raw(),
        ..Default::default()
    };
    let mut read_pending = false;
    let mut reconnect_grace: Option<Duration> = None;

    'session: loop {
        // Flush any queued writes before blocking if wake is already signaled.
        if wake.is_signaled() {
            let _ = wake.reset();
            match drain_outbound(pipe.0, outbound, write_event, shutdown) {
                DrainOutcome::Ok => {}
                DrainOutcome::Reconnect(grace) => {
                    reconnect_grace = Some(grace);
                    break 'session;
                }
                DrainOutcome::Broken => break 'session,
            }
        }

        if !read_pending {
            if read_event.reset().is_err() {
                break 'session;
            }
            read_ov = OVERLAPPED {
                hEvent: read_event.raw(),
                ..Default::default()
            };
            // SAFETY: `read_buf` and `read_ov` remain alive and unaliased until `GetOverlappedResult`
            // completes or is canceled before leaving this function.
            match unsafe { ReadFile(pipe.0, Some(read_buf), None, Some(&mut read_ov)) } {
                Ok(()) => {
                    let mut n = 0u32;
                    // SAFETY: `read_ov` matches the just-started overlapped `ReadFile`.
                    if unsafe { GetOverlappedResult(pipe.0, &read_ov, &mut n, true) }.is_err()
                        || n == 0
                    {
                        break 'session;
                    }
                    if !emit_chunk(line_buf, &read_buf[..n as usize], on_event) {
                        break 'session;
                    }
                    continue 'session;
                }
                Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => {
                    read_pending = true;
                }
                Err(_) => break 'session,
            }
        }

        let handles = [read_event.raw(), wake.raw(), shutdown.raw()];
        // SAFETY: All three event handles remain live for the wait.
        let waited = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if waited == WAIT_OBJECT_0 {
            read_pending = false;
            let mut n = 0u32;
            // SAFETY: `read_event` signaled completion of `read_ov`.
            if unsafe { GetOverlappedResult(pipe.0, &read_ov, &mut n, true) }.is_err() || n == 0 {
                break 'session;
            }
            if !emit_chunk(line_buf, &read_buf[..n as usize], on_event) {
                break 'session;
            }
        } else if waited == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
            let _ = wake.reset();
            match drain_outbound(pipe.0, outbound, write_event, shutdown) {
                DrainOutcome::Ok => {}
                DrainOutcome::Reconnect(grace) => {
                    reconnect_grace = Some(grace);
                    break 'session;
                }
                DrainOutcome::Broken => break 'session,
            }
        } else {
            break 'session;
        }
    }

    if read_pending {
        // Cancel and block until the kernel stops referencing `read_ov` and `read_buf`.
        // SAFETY: `pipe.0` and `read_ov` are live until `GetOverlappedResult` returns.
        let _ = unsafe { CancelIoEx(pipe.0, Some(&read_ov)) };
        let mut ignored = 0u32;
        let _ = unsafe { GetOverlappedResult(pipe.0, &read_ov, &mut ignored, true) };
    }

    reconnect_grace
}

fn emit_chunk(
    line_buf: &mut LineBuffer,
    chunk: &[u8],
    on_event: &Arc<dyn Fn(PipeEvent) + Send + Sync>,
) -> bool {
    match line_buf.push(chunk) {
        Ok(lines) => {
            for line in lines {
                on_event(PipeEvent::Line(line));
            }
            true
        }
        Err(LineError::TooLong) => false,
        Err(_) => true,
    }
}

enum DrainOutcome {
    Ok,
    Reconnect(Duration),
    Broken,
}

fn drain_outbound(
    pipe: HANDLE,
    outbound: &Mutex<VecDeque<PipeAction>>,
    write_event: &EventHandle,
    shutdown: &EventHandle,
) -> DrainOutcome {
    let actions: Vec<PipeAction> = match outbound.lock() {
        Ok(mut queue) => queue.drain(..).collect(),
        Err(_) => return DrainOutcome::Broken,
    };
    for action in actions {
        match action {
            PipeAction::Reconnect { grace } => return DrainOutcome::Reconnect(grace),
            PipeAction::SendLine(bytes) => {
                if !write_all_overlapped(pipe, &bytes, write_event, shutdown) {
                    return DrainOutcome::Broken;
                }
            }
        }
    }
    DrainOutcome::Ok
}

fn write_all_overlapped(
    pipe: HANDLE,
    mut remaining: &[u8],
    write_event: &EventHandle,
    shutdown: &EventHandle,
) -> bool {
    while !remaining.is_empty() {
        if shutdown.is_signaled() || write_event.reset().is_err() {
            return false;
        }
        let mut ov = OVERLAPPED {
            hEvent: write_event.raw(),
            ..Default::default()
        };
        let written = match unsafe { WriteFile(pipe, Some(remaining), None, Some(&mut ov)) } {
            Ok(()) => {
                let mut n = 0u32;
                // SAFETY: `ov` matches the just-started overlapped `WriteFile`.
                if unsafe { GetOverlappedResult(pipe, &ov, &mut n, true) }.is_err() {
                    return false;
                }
                n as usize
            }
            Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => {
                let handles = [write_event.raw(), shutdown.raw()];
                // SAFETY: Both event handles remain live for the wait.
                let waited = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
                if waited == WAIT_OBJECT_0 {
                    let mut n = 0u32;
                    // SAFETY: `write_event` signaled completion of `ov`.
                    if unsafe { GetOverlappedResult(pipe, &ov, &mut n, true) }.is_err() {
                        return false;
                    }
                    n as usize
                } else {
                    // Cancel before returning so the kernel stops referencing stack `ov` and `remaining`.
                    // SAFETY: `pipe` and `ov` stay live through `GetOverlappedResult`.
                    let _ = unsafe { CancelIoEx(pipe, Some(&ov)) };
                    let mut ignored = 0u32;
                    let _ = unsafe { GetOverlappedResult(pipe, &ov, &mut ignored, true) };
                    return false;
                }
            }
            Err(_) => return false,
        };
        if written == 0 || written > remaining.len() {
            return false;
        }
        remaining = &remaining[written..];
    }
    true
}
