//! Media Foundation H.264 `.mp4` postcard exporter with pure parameter validation and
//! RGBA-to-bottom-up-BGRA conversion tested on all hosts.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use effects_core::{tr, tr_with, word};

use crate::bridge::decode_base64_bounded;

/// Maximum video width/height in pixels (4K UHD ceiling).
pub const MAX_VIDEO_DIMENSION: u32 = 4096;
/// Maximum supported frames per second.
pub const MAX_VIDEO_FPS: u32 = 120;
/// Maximum frames per exported clip (e.g. 60 s at 60 fps).
pub const MAX_TOTAL_FRAMES: u32 = 3600;
/// 100-nanosecond Media Foundation clock ticks per second.
pub const HNS_PER_SECOND: u64 = 10_000_000;

/// Validated parameters for an H.264 `.mp4` clip export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mp4ExportParams {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub total_frames: u32,
}

impl Mp4ExportParams {
    /// Validates video geometry, frame rate, and frame count for H.264 encoding.
    pub fn validate(width: u32, height: u32, fps: u32, total_frames: u32) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err("Video dimensions must be positive.".into());
        }
        if width % 2 != 0 || height % 2 != 0 {
            return Err("H.264 requires even video width and height.".into());
        }
        if width > MAX_VIDEO_DIMENSION || height > MAX_VIDEO_DIMENSION {
            return Err(format!(
                "Video dimensions {width}x{height} exceed maximum {MAX_VIDEO_DIMENSION}x{MAX_VIDEO_DIMENSION}."
            ));
        }
        if !(1..=MAX_VIDEO_FPS).contains(&fps) {
            return Err(format!(
                "Frame rate {fps} must be between 1 and {MAX_VIDEO_FPS}."
            ));
        }
        if !(1..=MAX_TOTAL_FRAMES).contains(&total_frames) {
            return Err(format!(
                "Total frames {total_frames} must be between 1 and {MAX_TOTAL_FRAMES}."
            ));
        }
        let _ = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "Video frame buffer size overflow.".to_owned())?;
        Ok(Self {
            width,
            height,
            fps,
            total_frames,
        })
    }

    /// Exact byte length of one tightly-packed 32-bit RGBA or RGB32 frame.
    pub fn frame_byte_len(&self) -> usize {
        (self.width as usize) * (self.height as usize) * 4
    }

    /// Exact byte stride of one row (`width * 4`).
    pub fn row_stride(&self) -> usize {
        (self.width as usize) * 4
    }

    /// Two's-complement negative stride (`-(width * 4)`) for Media Foundation's
    /// `MF_MT_DEFAULT_STRIDE` attribute, declaring bottom-up `MFVideoFormat_RGB32` frames.
    pub fn bottom_up_default_stride_u32(&self) -> u32 {
        (-(self.row_stride() as i32)) as u32
    }

    /// Exact presentation timestamp for `frame_index` in Media Foundation 100-ns units without
    /// cumulative rounding drift.
    pub fn frame_timestamp_100ns(&self, frame_index: u32) -> i64 {
        ((u64::from(frame_index) * HNS_PER_SECOND) / u64::from(self.fps)) as i64
    }

    /// Exact sample duration for `frame_index` in Media Foundation 100-ns units.
    pub fn frame_duration_100ns(&self, frame_index: u32) -> i64 {
        self.frame_timestamp_100ns(frame_index + 1) - self.frame_timestamp_100ns(frame_index)
    }

    /// Target H.264 average bitrate (bits/sec), calibrated to ~24 Mbps at 2560×1440@30fps.
    pub fn target_bitrate(&self) -> u32 {
        let pixels_per_sec = u64::from(self.width) * u64::from(self.height) * u64::from(self.fps);
        let ref_pps = 2560u64 * 1440 * 30;
        let scaled = (24_000_000u64.saturating_mul(pixels_per_sec)) / ref_pps;
        scaled.clamp(4_000_000, 30_000_000) as u32
    }

    /// Export progress fraction in `0.0..=1.0`.
    pub fn progress_fraction(&self, completed_frames: u32) -> f32 {
        (completed_frames as f32 / self.total_frames as f32).clamp(0.0, 1.0)
    }
}

/// Packs a `(hi, lo)` pair of `u32` values into a `u64` matching Media Foundation's
/// `MFSetAttributeSize` and `MFSetAttributeRatio`.
pub const fn pack_u64_pair(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}

/// Decodes a base64-encoded RGBA frame and verifies it matches `params.frame_byte_len()` exactly.
pub fn decode_rgba_frame(rgba_base64: &str, params: &Mp4ExportParams) -> Result<Vec<u8>, String> {
    let expected = params.frame_byte_len();
    let decoded = decode_base64_bounded(rgba_base64, expected)?;
    if decoded.len() != expected {
        return Err(format!(
            "RGBA frame length mismatch: got {} bytes, expected {expected}",
            decoded.len()
        ));
    }
    Ok(decoded)
}

/// Converts a top-down 32-bit RGBA buffer (`<canvas>` `ImageData`) into bottom-up 32-bit BGRA
/// (`MFVideoFormat_RGB32`, opaque alpha `0xFF`) with explicit destination row stride.
pub fn rgba_to_bgra_bottom_up(
    rgba: &[u8],
    width: u32,
    height: u32,
    dst: &mut [u8],
    dst_stride: usize,
) -> Result<(), String> {
    let w = width as usize;
    let h = height as usize;
    let src_stride = w
        .checked_mul(4)
        .ok_or_else(|| "source row stride overflow".to_owned())?;
    let expected_src = src_stride
        .checked_mul(h)
        .ok_or_else(|| "source buffer size overflow".to_owned())?;
    if rgba.len() != expected_src {
        return Err(format!(
            "source RGBA buffer length {} != expected {expected_src}",
            rgba.len()
        ));
    }
    if dst_stride < src_stride {
        return Err(format!(
            "destination stride {dst_stride} smaller than row width {src_stride}"
        ));
    }
    let required_dst = dst_stride
        .checked_mul(h)
        .ok_or_else(|| "destination buffer size overflow".to_owned())?;
    if dst.len() < required_dst {
        return Err(format!(
            "destination buffer length {} < required {required_dst}",
            dst.len()
        ));
    }

    for y in 0..h {
        let src_row = &rgba[y * src_stride..(y + 1) * src_stride];
        let dst_y = h - 1 - y;
        let dst_row = &mut dst[dst_y * dst_stride..dst_y * dst_stride + src_stride];
        assert!(src_row.len() == w * 4 && dst_row.len() == w * 4);
        for x in 0..w {
            let o = x * 4;
            dst_row[o] = src_row[o + 2]; // B
            dst_row[o + 1] = src_row[o + 1]; // G
            dst_row[o + 2] = src_row[o]; // R
            dst_row[o + 3] = 0xFF; // X (opaque RGB32)
        }
    }
    Ok(())
}

/// The clip while it is encoded, in a new folder of its own beside `target`: a cancelled or failed
/// encode can then remove only what it wrote.
#[derive(Debug)]
pub struct UnfinishedClip {
    folder: PathBuf,
    /// `MFCreateSinkWriterFromURL` takes the container from the extension.
    pub file: PathBuf,
}

impl UnfinishedClip {
    pub fn beside(target: &Path, job_id: u64) -> io::Result<Self> {
        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let stem = target
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Postcard");
        let name = format!(".{stem}.mistle-{}-{job_id}", std::process::id());
        let mut folder = parent.join(&name);
        let mut n = 0;
        loop {
            match fs::create_dir(&folder) {
                Ok(()) => break,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    folder = parent.join(format!("{name}-{n}"));
                    n += 1;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(Self {
            file: folder.join("Postcard.mp4"),
            folder,
        })
    }
}

impl Drop for UnfinishedClip {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
        let _ = fs::remove_dir(&self.folder);
    }
}

pub const NAME_TAKEN: &str =
    word("Another file has taken this name meanwhile. Save the postcard under another name.");

/// Where a postcard goes, and the file the save dialog has asked about replacing there.
#[derive(Clone, Debug)]
pub struct Destination {
    pub path: PathBuf,
    replaces: Option<Standing>,
}

type Standing = (u64, Option<SystemTime>);

impl Destination {
    /// To be made as soon as the save dialog closes: later a file could have arrived unasked.
    pub fn chosen(path: PathBuf) -> Self {
        let replaces = Self::standing(&path);
        Self { path, replaces }
    }

    fn standing(path: &Path) -> Option<Standing> {
        let file = fs::metadata(path).ok()?;
        Some((file.len(), file.modified().ok()))
    }

    /// Fails with `AlreadyExists` rather than replace a file nobody was asked about.
    pub fn receive(&self, file: &Path) -> io::Result<()> {
        if self.replaces.is_some() && self.replaces == Self::standing(&self.path) {
            fs::rename(file, &self.path)
        } else {
            move_to_new(file, &self.path)
        }
    }

    pub fn save_png(&self, bytes: &[u8]) -> Result<(), String> {
        effects_core::write_beside(&self.path, bytes, |file| self.receive(file)).map_err(|err| {
            match err.kind() {
                io::ErrorKind::AlreadyExists => tr(NAME_TAKEN).into(),
                _ => tr_with("Could not save PNG file: {0}", &[&err]),
            }
        })
    }
}

#[cfg(windows)]
fn move_to_new(from: &Path, to: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
    use windows::core::HSTRING;
    // SAFETY: Both names are NUL-terminated and outlive the call.
    unsafe { MoveFileExW(&HSTRING::from(from), &HSTRING::from(to), MOVE_FILE_FLAGS(0)) }
        .map_err(crate::pipe_client::win32_to_io)
}

#[cfg(not(windows))]
fn move_to_new(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        Ok(()) => fs::remove_file(from),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::AlreadyExists | io::ErrorKind::NotFound
            ) =>
        {
            Err(e)
        }
        // Memory sticks and many network folders know no links.
        Err(_) => move_to_claimed(from, to),
    }
}

/// Takes the name first, which fails where somebody has it.
#[cfg(not(windows))]
fn move_to_claimed(from: &Path, to: &Path) -> io::Result<()> {
    fs::File::create_new(to)?;
    fs::rename(from, to).inspect_err(|_| {
        let _ = fs::remove_file(to);
    })
}

/// Events emitted by the MP4 exporter back to the UI thread.
#[derive(Clone, Debug, PartialEq)]
pub enum VideoEvent {
    Progress {
        job_id: u64,
        fraction: f32,
    },
    Done {
        job_id: u64,
        ok: bool,
        cancelled: bool,
        error: Option<String>,
    },
}

#[cfg(any(windows, test))]
mod job_sync {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Condvar, Mutex};

    use effects_core::{tr, tr_with};

    use super::NAME_TAKEN;

    pub(crate) const MAX_IN_FLIGHT_FRAMES: usize = 8;

    pub(crate) enum NextWork {
        Frame { frame_index: u32, rgba: Vec<u8> },
        Finish,
        Cancel,
    }

    pub(crate) enum PushResult {
        Queued,
        Ignored,
        Full { should_emit_done: bool },
    }

    #[derive(Default)]
    struct JobQueue {
        frames: VecDeque<(u32, Vec<u8>)>,
        free_buffers: Vec<Vec<u8>>,
        finished: bool,
        cancelled: bool,
    }

    pub(crate) struct JobShared {
        queue: Mutex<JobQueue>,
        wake: Condvar,
        done_emitted: AtomicBool,
        worker_done: AtomicBool,
    }

    impl JobShared {
        pub(crate) fn new() -> Self {
            Self {
                queue: Mutex::new(JobQueue::default()),
                wake: Condvar::new(),
                done_emitted: AtomicBool::new(false),
                worker_done: AtomicBool::new(false),
            }
        }

        pub(crate) fn claim_done(&self) -> bool {
            !self.done_emitted.swap(true, Ordering::AcqRel)
        }

        pub(crate) fn done_already_emitted(&self) -> bool {
            self.done_emitted.load(Ordering::Acquire)
        }

        pub(crate) fn mark_worker_done(&self) {
            self.worker_done.store(true, Ordering::Release);
            let dropped = self.queue.lock().ok().map(|mut q| {
                (
                    std::mem::take(&mut q.frames),
                    std::mem::take(&mut q.free_buffers),
                )
            });
            drop(dropped);
        }

        pub(crate) fn is_cancelled(&self) -> bool {
            self.queue.lock().map(|q| q.cancelled).unwrap_or(true)
        }

        pub(super) fn save_finalized(
            &self,
            mut rename: impl FnMut() -> std::io::Result<()>,
            mut wait: impl FnMut(),
        ) -> Result<(), (bool, String)> {
            let mut retries = 4;
            loop {
                // A cancellation can arrive during Finalize or a retry delay.
                if self.done_already_emitted() || self.is_cancelled() {
                    return Err((true, String::new()));
                }
                let Err(err) = rename() else { return Ok(()) };
                if err.kind() == std::io::ErrorKind::AlreadyExists {
                    return Err((false, tr(NAME_TAKEN).into()));
                }
                if retries == 0 {
                    return Err((
                        false,
                        tr_with("Could not save finalized clip: {0}", &[&err]),
                    ));
                }
                retries -= 1;
                wait();
            }
        }

        pub(crate) fn is_inactive(&self) -> bool {
            self.worker_done.load(Ordering::Acquire)
                || self.done_emitted.load(Ordering::Acquire)
                || self.is_cancelled()
        }

        /// Takes a recycled frame buffer resized to `len`, or allocates a fresh buffer if empty.
        pub(crate) fn take_buffer(&self, len: usize) -> Vec<u8> {
            if let Some(mut buf) = self
                .queue
                .lock()
                .ok()
                .and_then(|mut q| q.free_buffers.pop())
            {
                buf.resize(len, 0);
                return buf;
            }
            vec![0u8; len]
        }

        /// Returns an encoded frame buffer to the pool while the job is still accepting frames.
        pub(crate) fn return_buffer(&self, buf: Vec<u8>) {
            if self.worker_done.load(Ordering::Acquire) {
                return;
            }
            if let Ok(mut q) = self.queue.lock()
                && !q.cancelled
                && !q.finished
                && !self.worker_done.load(Ordering::Acquire)
                && q.free_buffers.len() < MAX_IN_FLIGHT_FRAMES
            {
                q.free_buffers.push(buf);
            }
        }

        #[cfg(test)]
        pub(crate) fn free_buffer_count(&self) -> usize {
            self.queue.lock().map(|q| q.free_buffers.len()).unwrap_or(0)
        }

        /// Enqueues one frame without blocking; if full, silently claims `done_emitted` and
        /// cancels the worker before waking it so only one error `VideoEvent::Done` is emitted.
        pub(crate) fn try_push_frame(&self, frame_index: u32, rgba: Vec<u8>) -> PushResult {
            let Ok(mut q) = self.queue.lock() else {
                return PushResult::Ignored;
            };
            if q.cancelled || q.finished || self.worker_done.load(Ordering::Acquire) {
                return PushResult::Ignored;
            }
            if q.frames.len() >= MAX_IN_FLIGHT_FRAMES {
                let should_emit_done = self.claim_done();
                q.cancelled = true;
                let dropped_frames = std::mem::take(&mut q.frames);
                let dropped_free = std::mem::take(&mut q.free_buffers);
                drop(q);
                drop(dropped_frames);
                drop(dropped_free);
                self.wake.notify_all();
                return PushResult::Full { should_emit_done };
            }
            q.frames.push_back((frame_index, rgba));
            drop(q);
            self.wake.notify_one();
            PushResult::Queued
        }

        /// Non-blocking finish signal: worker drains any already-queued frames first, then finalizes.
        pub(crate) fn mark_finished(&self) {
            let dropped_free = self.queue.lock().ok().map(|mut q| {
                q.finished = true;
                std::mem::take(&mut q.free_buffers)
            });
            drop(dropped_free);
            self.wake.notify_one();
        }

        /// Non-blocking cancel signal: clears queued frames and wakes the worker immediately.
        pub(crate) fn mark_cancelled(&self) {
            let dropped = self.queue.lock().ok().map(|mut q| {
                q.cancelled = true;
                (
                    std::mem::take(&mut q.frames),
                    std::mem::take(&mut q.free_buffers),
                )
            });
            drop(dropped);
            self.wake.notify_all();
        }

        /// Claims `done_emitted` before cancelling so the worker never emits a duplicate `Done`.
        pub(crate) fn cancel_silent(&self) -> bool {
            let should_emit_done = self.claim_done();
            self.mark_cancelled();
            should_emit_done
        }

        pub(crate) fn notify_all(&self) {
            self.wake.notify_all();
        }

        pub(crate) fn next_work(&self) -> NextWork {
            let mut q = match self.queue.lock() {
                Ok(g) => g,
                Err(_) => return NextWork::Cancel,
            };
            loop {
                if q.cancelled {
                    let dropped_free = std::mem::take(&mut q.free_buffers);
                    drop(q);
                    drop(dropped_free);
                    return NextWork::Cancel;
                }
                if let Some((frame_index, rgba)) = q.frames.pop_front() {
                    return NextWork::Frame { frame_index, rgba };
                }
                if q.finished {
                    let dropped_free = std::mem::take(&mut q.free_buffers);
                    drop(q);
                    drop(dropped_free);
                    return NextWork::Finish;
                }
                q = match self.wake.wait(q) {
                    Ok(g) => g,
                    Err(_) => return NextWork::Cancel,
                };
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use std::fs;
    use std::path::Path;
    use std::sync::{Arc, OnceLock};
    use std::thread;

    use effects_core::{tr, tr_with};
    use windows::Win32::Media::MediaFoundation::{
        IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSinkWriter, MF_MT_AVG_BITRATE,
        MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
        MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_MT_TRANSFER_FUNCTION,
        MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
        MF_VERSION, MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
        MFCreateSinkWriterFromURL, MFMediaType_Video, MFSTARTUP_NOSOCKET, MFShutdown, MFStartup,
        MFVideoFormat_H264, MFVideoFormat_RGB32, MFVideoInterlace_Progressive,
        MFVideoPrimaries_BT709, MFVideoTransFunc_709, MFVideoTransferMatrix_BT709,
    };
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    use windows::core::{PCWSTR, w};

    use super::job_sync::{JobShared, NextWork, PushResult};
    use super::{
        Destination, Mp4ExportParams, UnfinishedClip, VideoEvent, decode_rgba_frame, pack_u64_pair,
        rgba_to_bgra_bottom_up,
    };

    struct ActiveJob {
        job_id: u64,
        params: Mp4ExportParams,
        shared: Arc<JobShared>,
        worker: Option<thread::JoinHandle<()>>,
    }

    /// Background Media Foundation H.264 `.mp4` exporter managing one active clip job at a time.
    #[derive(Default)]
    pub struct Mp4Exporter {
        active: Option<ActiveJob>,
    }

    impl Mp4Exporter {
        pub fn new() -> Self {
            Self { active: None }
        }

        fn reap_finished_nonblocking(&mut self) {
            if let Some(job) = &self.active
                && job
                    .worker
                    .as_ref()
                    .is_some_and(|handle| handle.is_finished())
                && let Some(mut finished) = self.active.take()
                && let Some(handle) = finished.worker.take()
            {
                let _ = handle.join();
            }
        }

        /// Reaps any finished, done, or cancelling job handle by joining it cleanly before
        /// checking availability for a new export.
        fn reap_inactive(&mut self) {
            let inactive = self.active.as_ref().is_some_and(|job| {
                job.worker
                    .as_ref()
                    .is_some_and(|handle| handle.is_finished())
                    || job.shared.is_inactive()
            });
            if inactive && let Some(mut job) = self.active.take() {
                job.shared.notify_all();
                if let Some(handle) = job.worker.take() {
                    let _ = handle.join();
                }
            }
        }

        /// Returns `true` when an export job is actively encoding (not finished or cancelling).
        pub fn has_active_job(&mut self) -> bool {
            self.reap_inactive();
            self.active.is_some()
        }

        /// Launches the Media Foundation writer thread for an already-chosen `.mp4` file.
        ///
        /// The caller must prompt via `pick_save_path` outside any `RefCell` borrow on
        /// `Mp4Exporter` before calling this method.
        pub fn start(
            &mut self,
            job_id: u64,
            params: Mp4ExportParams,
            target: Destination,
            on_event: Arc<dyn Fn(VideoEvent) + Send + Sync>,
        ) {
            self.reap_inactive();
            if self.active.is_some() {
                on_event(VideoEvent::Done {
                    job_id,
                    ok: false,
                    cancelled: false,
                    error: Some(tr("Another clip export is already in progress.").into()),
                });
                return;
            }

            let shared = Arc::new(JobShared::new());
            let worker_shared = shared.clone();
            let worker_events = on_event.clone();

            match thread::Builder::new()
                .name("home-mp4".into())
                .spawn(move || {
                    run_encoder_worker(job_id, params, target, worker_shared, worker_events);
                }) {
                Ok(handle) => {
                    self.active = Some(ActiveJob {
                        job_id,
                        params,
                        shared,
                        worker: Some(handle),
                    });
                }
                Err(err) => {
                    on_event(VideoEvent::Done {
                        job_id,
                        ok: false,
                        cancelled: false,
                        error: Some(tr_with(
                            "Could not start video encoder thread: {0}",
                            &[&err],
                        )),
                    });
                }
            }
        }

        /// Decodes and enqueues one top-down RGBA frame without blocking the UI thread.
        pub fn push_frame(
            &mut self,
            job_id: u64,
            frame_index: u32,
            rgba_base64: &str,
            on_event: &Arc<dyn Fn(VideoEvent) + Send + Sync>,
        ) {
            self.reap_finished_nonblocking();
            let Some(job) = self.active.as_ref().filter(|j| j.job_id == job_id) else {
                return;
            };
            let rgba = match decode_rgba_frame(rgba_base64, &job.params) {
                Ok(bytes) => bytes,
                Err(err) => {
                    let should_emit = job.shared.cancel_silent();
                    if should_emit {
                        on_event(VideoEvent::Done {
                            job_id,
                            ok: false,
                            cancelled: false,
                            error: Some(err),
                        });
                    }
                    return;
                }
            };
            match job.shared.try_push_frame(frame_index, rgba) {
                PushResult::Queued | PushResult::Ignored => {}
                PushResult::Full { should_emit_done } => {
                    if should_emit_done {
                        on_event(VideoEvent::Done {
                            job_id,
                            ok: false,
                            cancelled: false,
                            error: Some(
                                "Export frame queue is full; wait for export_progress before pushing more frames."
                                    .into(),
                            ),
                        });
                    }
                }
            }
        }

        /// Copies one raw top-down RGBA frame slice into a recycled buffer and enqueues it
        /// without blocking the UI thread.
        pub fn push_frame_bytes(
            &mut self,
            job_id: u64,
            frame_index: u32,
            rgba_slice: &[u8],
            on_event: &Arc<dyn Fn(VideoEvent) + Send + Sync>,
        ) {
            self.reap_finished_nonblocking();
            let Some(job) = self.active.as_ref().filter(|j| j.job_id == job_id) else {
                return;
            };
            let expected = job.params.frame_byte_len();
            if rgba_slice.len() != expected {
                let should_emit = job.shared.cancel_silent();
                if should_emit {
                    on_event(VideoEvent::Done {
                        job_id,
                        ok: false,
                        cancelled: false,
                        error: Some(format!(
                            "RGBA frame length mismatch: got {} bytes, expected {expected}",
                            rgba_slice.len()
                        )),
                    });
                }
                return;
            }
            if job.shared.is_inactive() {
                return;
            }
            let mut buf = job.shared.take_buffer(expected);
            buf.copy_from_slice(rgba_slice);
            match job.shared.try_push_frame(frame_index, buf) {
                PushResult::Queued | PushResult::Ignored => {}
                PushResult::Full { should_emit_done } => {
                    if should_emit_done {
                        on_event(VideoEvent::Done {
                            job_id,
                            ok: false,
                            cancelled: false,
                            error: Some(
                                "Export frame queue is full; wait for export_progress before pushing more frames."
                                    .into(),
                            ),
                        });
                    }
                }
            }
        }

        /// Non-blocking signal telling the encoder worker to finalize the MP4 once queued frames
        /// are encoded and atomically move it into place.
        pub fn finish(&mut self, job_id: u64) {
            self.reap_finished_nonblocking();
            if let Some(job) = self.active.as_ref().filter(|j| j.job_id == job_id) {
                job.shared.mark_finished();
            }
        }

        /// Non-blocking cancellation of the active export if it matches `job_id`, deleting any
        /// partial file.
        pub fn cancel(&mut self, job_id: u64) {
            self.reap_finished_nonblocking();
            if let Some(job) = self.active.as_ref().filter(|j| j.job_id == job_id) {
                job.shared.mark_cancelled();
            }
        }

        /// Cancels any active export silently and joins its worker thread (used during window
        /// shutdown).
        pub fn shutdown(&mut self) {
            if let Some(mut job) = self.active.take() {
                let _ = job.shared.cancel_silent();
                if let Some(handle) = job.worker.take() {
                    let _ = handle.join();
                }
            }
        }
    }

    impl Drop for Mp4Exporter {
        fn drop(&mut self) {
            self.shutdown();
        }
    }

    struct ComGuard;
    impl ComGuard {
        fn init() -> Result<Self, String> {
            // SAFETY: Initializes MTA COM on this dedicated encoder worker thread.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_err() {
                return Err(format!("CoInitializeEx failed: {hr:?}"));
            }
            Ok(Self)
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            // SAFETY: Balances `CoInitializeEx` on this worker thread.
            unsafe { CoUninitialize() };
        }
    }

    struct MfGuard;
    impl MfGuard {
        fn init() -> Result<Self, String> {
            // Both load on first use (see build.rs), and a call into a missing one would crash.
            // They stay loaded, so later exports only ask again for one that was missing.
            static LOADED: [OnceLock<()>; 2] = [const { OnceLock::new() }; 2];
            for (dll, loaded) in [w!("mfplat.dll"), w!("mfreadwrite.dll")]
                .into_iter()
                .zip(&LOADED)
                .filter(|(_, loaded)| loaded.get().is_none())
            {
                // SAFETY: A static name, looked up in the system folder only.
                unsafe { LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.map_err(
                    |_| {
                        "Videos need the Media Feature Pack. Add it under Optional features in \
                         Windows Settings and try again."
                    },
                )?;
                let _ = loaded.set(());
            }
            // SAFETY: Initializes Media Foundation on this worker thread.
            unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }
                .map_err(|e| format!("MFStartup failed: {e}"))?;
            Ok(Self)
        }
    }
    impl Drop for MfGuard {
        fn drop(&mut self) {
            // SAFETY: Balances `MFStartup`.
            let _ = unsafe { MFShutdown() };
        }
    }

    fn create_sink_writer(
        temp_path: &Path,
        params: Mp4ExportParams,
        enable_hardware: bool,
    ) -> Result<(IMFSinkWriter, u32), String> {
        let wide_path: Vec<u16> = temp_path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        // SAFETY: Media Foundation is initialized by `MfGuard` on this thread.
        unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 1)
                .map_err(|e| format!("MFCreateAttributes failed: {e}"))?;
            let attrs = attrs.ok_or_else(|| "MFCreateAttributes returned null".to_owned())?;
            attrs
                .SetUINT32(
                    &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                    u32::from(enable_hardware),
                )
                .map_err(|e| format!("SetUINT32(HARDWARE_TRANSFORMS) failed: {e}"))?;

            let writer = MFCreateSinkWriterFromURL(PCWSTR(wide_path.as_ptr()), None, &attrs)
                .map_err(|e| format!("MFCreateSinkWriterFromURL failed: {e}"))?;

            let out_type: IMFMediaType =
                MFCreateMediaType().map_err(|e| format!("MFCreateMediaType(out) failed: {e}"))?;
            out_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| format!("out major type: {e}"))?;
            out_type
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(|e| format!("out H264 subtype: {e}"))?;
            out_type
                .SetUINT32(&MF_MT_AVG_BITRATE, params.target_bitrate())
                .map_err(|e| format!("out bitrate: {e}"))?;
            out_type
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| format!("out interlace: {e}"))?;
            out_type
                .SetUINT64(
                    &MF_MT_FRAME_SIZE,
                    pack_u64_pair(params.width, params.height),
                )
                .map_err(|e| format!("out frame size: {e}"))?;
            out_type
                .SetUINT64(&MF_MT_FRAME_RATE, pack_u64_pair(params.fps, 1))
                .map_err(|e| format!("out frame rate: {e}"))?;
            out_type
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64_pair(1, 1))
                .map_err(|e| format!("out pixel aspect ratio: {e}"))?;
            // Best-effort Rec.709 color tagging matching sRGB canvas output.
            let _ = out_type.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32);
            let _ = out_type.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32);
            let _ = out_type.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32);

            let stream_index = writer
                .AddStream(&out_type)
                .map_err(|e| format!("IMFSinkWriter::AddStream failed: {e}"))?;

            let in_type: IMFMediaType =
                MFCreateMediaType().map_err(|e| format!("MFCreateMediaType(in) failed: {e}"))?;
            in_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| format!("in major type: {e}"))?;
            in_type
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(|e| format!("in RGB32 subtype: {e}"))?;
            in_type
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| format!("in interlace: {e}"))?;
            in_type
                .SetUINT64(
                    &MF_MT_FRAME_SIZE,
                    pack_u64_pair(params.width, params.height),
                )
                .map_err(|e| format!("in frame size: {e}"))?;
            in_type
                .SetUINT64(&MF_MT_FRAME_RATE, pack_u64_pair(params.fps, 1))
                .map_err(|e| format!("in frame rate: {e}"))?;
            in_type
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64_pair(1, 1))
                .map_err(|e| format!("in pixel aspect ratio: {e}"))?;
            // Explicitly declare negative stride for bottom-up RGB32 so hardware MFTs never flip vertically.
            in_type
                .SetUINT32(&MF_MT_DEFAULT_STRIDE, params.bottom_up_default_stride_u32())
                .map_err(|e| format!("in default stride: {e}"))?;

            writer
                .SetInputMediaType(stream_index, &in_type, None)
                .map_err(|e| format!("IMFSinkWriter::SetInputMediaType failed: {e}"))?;
            writer
                .BeginWriting()
                .map_err(|e| format!("IMFSinkWriter::BeginWriting failed: {e}"))?;

            Ok((writer, stream_index))
        }
    }

    fn write_sample(
        writer: &IMFSinkWriter,
        stream_index: u32,
        params: Mp4ExportParams,
        frame_index: u32,
        rgba: &[u8],
    ) -> Result<(), String> {
        let byte_len = params.frame_byte_len();
        // SAFETY: Media Foundation is active; buffer stays locked strictly within this block.
        unsafe {
            let buffer: IMFMediaBuffer = MFCreateMemoryBuffer(byte_len as u32)
                .map_err(|e| format!("MFCreateMemoryBuffer failed: {e}"))?;
            let mut dst_ptr = std::ptr::null_mut();
            let mut max_len = 0u32;
            buffer
                .Lock(&mut dst_ptr, Some(&mut max_len), None)
                .map_err(|e| format!("IMFMediaBuffer::Lock failed: {e}"))?;
            let convert_res = if dst_ptr.is_null() || (max_len as usize) < byte_len {
                Err("Media Foundation buffer smaller than frame size".to_owned())
            } else {
                let dst_slice = std::slice::from_raw_parts_mut(dst_ptr, byte_len);
                rgba_to_bgra_bottom_up(
                    rgba,
                    params.width,
                    params.height,
                    dst_slice,
                    params.row_stride(),
                )
            };
            let unlock_res = buffer
                .Unlock()
                .map_err(|e| format!("IMFMediaBuffer::Unlock failed: {e}"));
            convert_res?;
            unlock_res?;
            buffer
                .SetCurrentLength(byte_len as u32)
                .map_err(|e| format!("SetCurrentLength failed: {e}"))?;

            let sample: IMFSample =
                MFCreateSample().map_err(|e| format!("MFCreateSample failed: {e}"))?;
            sample
                .AddBuffer(&buffer)
                .map_err(|e| format!("IMFSample::AddBuffer failed: {e}"))?;
            sample
                .SetSampleTime(params.frame_timestamp_100ns(frame_index))
                .map_err(|e| format!("SetSampleTime failed: {e}"))?;
            sample
                .SetSampleDuration(params.frame_duration_100ns(frame_index))
                .map_err(|e| format!("SetSampleDuration failed: {e}"))?;
            writer
                .WriteSample(stream_index, &sample)
                .map_err(|e| format!("IMFSinkWriter::WriteSample failed: {e}"))?;
            Ok(())
        }
    }

    fn run_mf_encode(
        job_id: u64,
        params: Mp4ExportParams,
        target: &Destination,
        shared: &JobShared,
        on_event: &Arc<dyn Fn(VideoEvent) + Send + Sync>,
    ) -> Result<(), (bool, String)> {
        let _com = ComGuard::init().map_err(|err| (false, err))?;
        let _mf = MfGuard::init().map_err(|err| (false, err))?;
        // Goes after the writer, which holds the file open.
        let clip = UnfinishedClip::beside(&target.path, job_id).map_err(|err| {
            (
                false,
                tr_with("Could not save a clip in this folder: {0}", &[&err]),
            )
        })?;

        // Prefer hardware H.264 transforms; automatically fall back to inbox software H.264 MFT.
        let (writer, stream_index) = match create_sink_writer(&clip.file, params, true) {
            Ok(pair) => pair,
            Err(_) => {
                let _ = fs::remove_file(&clip.file);
                create_sink_writer(&clip.file, params, false).map_err(|err| (false, err))?
            }
        };

        if shared.is_cancelled() {
            return Err((true, String::new()));
        }

        // Signal to the UI that the Save dialog succeeded and the encoder is ready for frames.
        if !shared.done_already_emitted() {
            on_event(VideoEvent::Progress {
                job_id,
                fraction: 0.0,
            });
        }

        let mut expected_index = 0u32;
        let outcome: Result<(), (bool, String)> = loop {
            match shared.next_work() {
                NextWork::Frame { frame_index, rgba } => {
                    if frame_index != expected_index || frame_index >= params.total_frames {
                        break Err((
                            false,
                            format!(
                                "Unexpected frame index {frame_index} (expected {expected_index} of {}).",
                                params.total_frames
                            ),
                        ));
                    }
                    if let Err(err) =
                        write_sample(&writer, stream_index, params, frame_index, &rgba)
                    {
                        break Err((false, err));
                    }
                    shared.return_buffer(rgba);
                    expected_index += 1;
                    if !shared.is_cancelled() && !shared.done_already_emitted() {
                        // Keep progress below 1.0 until Finalize + file move succeed.
                        let frac = (params.progress_fraction(expected_index) * 0.99).min(0.99);
                        on_event(VideoEvent::Progress {
                            job_id,
                            fraction: frac,
                        });
                    }
                }
                NextWork::Finish => {
                    if expected_index == 0 {
                        break Err((
                            false,
                            "Cannot finalize an MP4 clip with zero frames.".into(),
                        ));
                    }
                    // SAFETY: All frames have been written on this thread.
                    match unsafe { writer.Finalize() } {
                        Ok(()) => break Ok(()),
                        Err(e) => {
                            break Err((false, format!("IMFSinkWriter::Finalize failed: {e}")));
                        }
                    }
                }
                NextWork::Cancel => {
                    break Err((true, String::new()));
                }
            }
        };

        // Release `IMFSinkWriter` so Windows closes the temp file handle before rename/delete
        // and before `_mf` (`MFShutdown`) / `_com` (`CoUninitialize`) drop.
        drop(writer);

        outcome.and_then(|()| {
            shared.save_finalized(
                || target.receive(&clip.file),
                || thread::sleep(std::time::Duration::from_millis(50)),
            )
        })
    }

    fn run_encoder_worker(
        job_id: u64,
        params: Mp4ExportParams,
        target: Destination,
        shared: Arc<JobShared>,
        on_event: Arc<dyn Fn(VideoEvent) + Send + Sync>,
    ) {
        let outcome = run_mf_encode(job_id, params, &target, &shared, &on_event);
        // `_mf` (`MFShutdown`) and `_com` (`CoUninitialize`) have already dropped inside
        // `run_mf_encode`, so emitting `Done` happens after full teardown.
        shared.mark_worker_done();
        if shared.claim_done() {
            match outcome {
                Ok(()) => {
                    on_event(VideoEvent::Progress {
                        job_id,
                        fraction: 1.0,
                    });
                    on_event(VideoEvent::Done {
                        job_id,
                        ok: true,
                        cancelled: false,
                        error: None,
                    });
                }
                Err((was_cancelled, err)) => {
                    on_event(VideoEvent::Done {
                        job_id,
                        ok: false,
                        cancelled: was_cancelled,
                        error: (!was_cancelled && !err.is_empty()).then_some(err),
                    });
                }
            }
        }
    }
}

#[cfg(windows)]
pub use win::Mp4Exporter;

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64;

    #[test]
    fn validates_mp4_export_parameters() {
        let ok = Mp4ExportParams::validate(2560, 1440, 30, 180).unwrap();
        assert_eq!(ok.frame_byte_len(), 2560 * 1440 * 4);
        assert_eq!(ok.target_bitrate(), 24_000_000);
        // 180 frames at 30 fps spans exactly 6.0 seconds without drift.
        assert_eq!(ok.frame_timestamp_100ns(0), 0);
        assert_eq!(ok.frame_timestamp_100ns(180), 6 * HNS_PER_SECOND as i64);
        let summed: i64 = (0..180).map(|i| ok.frame_duration_100ns(i)).sum();
        assert_eq!(summed, 6 * HNS_PER_SECOND as i64);

        // Odd, zero, oversized, or out-of-range parameters are rejected.
        for bad in [
            (0, 1080, 30, 180),
            (1920, 0, 30, 180),
            (1921, 1080, 30, 180),
            (1920, 1081, 30, 180),
            (MAX_VIDEO_DIMENSION + 2, 1080, 30, 180),
            (1920, 1080, 0, 180),
            (1920, 1080, MAX_VIDEO_FPS + 1, 180),
            (1920, 1080, 30, 0),
            (1920, 1080, 30, MAX_TOTAL_FRAMES + 1),
        ] {
            assert!(
                Mp4ExportParams::validate(bad.0, bad.1, bad.2, bad.3).is_err(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn converts_rgba_to_bottom_up_bgra_with_stride_padding() {
        // 2x2 RGBA frame.
        let rgba = [
            10, 20, 30, 40, 50, 60, 70, 80, // top row
            90, 100, 110, 120, 130, 140, 150, 160, // bottom row
        ];
        // Stride 12 bytes (> 8 bytes) tests non-packed row alignment.
        let mut dst = vec![0xAAu8; 24];
        rgba_to_bgra_bottom_up(&rgba, 2, 2, &mut dst, 12).unwrap();

        // Bottom row lands at offset 0..8, BGRA with opaque 0xFF alpha, padding untouched.
        assert_eq!(&dst[0..8], &[110, 100, 90, 0xFF, 150, 140, 130, 0xFF]);
        assert_eq!(&dst[8..12], &[0xAA; 4]);
        // Top row lands at offset 12..20.
        assert_eq!(&dst[12..20], &[30, 20, 10, 0xFF, 70, 60, 50, 0xFF]);
        assert_eq!(&dst[20..24], &[0xAA; 4]);

        // Mismatched sizes fail cleanly.
        assert!(rgba_to_bgra_bottom_up(&rgba[..8], 2, 2, &mut dst, 12).is_err());
        assert!(rgba_to_bgra_bottom_up(&rgba, 2, 2, &mut dst, 4).is_err());
        assert!(rgba_to_bgra_bottom_up(&rgba, 2, 2, &mut dst[..16], 12).is_err());
    }

    #[test]
    fn decodes_exact_rgba_frame() {
        let params = Mp4ExportParams::validate(2, 2, 30, 10).unwrap();
        let raw = vec![1u8; 16];
        let b64 = BASE64.encode(&raw);
        assert_eq!(decode_rgba_frame(&b64, &params).unwrap(), raw);
        assert!(decode_rgba_frame(&BASE64.encode([1u8; 12]), &params).is_err());
        assert_eq!(pack_u64_pair(2560, 1440), (2560u64 << 32) | 1440);
        assert_eq!(
            Mp4ExportParams::validate(2560, 1440, 30, 180)
                .unwrap()
                .bottom_up_default_stride_u32() as i32,
            -(2560 * 4)
        );
    }

    #[test]
    fn an_unfinished_clip_leaves_nothing_behind_and_takes_nothing_else_with_it() {
        let dir = std::env::temp_dir().join(format!("mistle-clip-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let target = dir.join("Winter.mp4");
        let [ours, theirs] = [0, 1].map(|_| UnfinishedClip::beside(&target, 42).unwrap());
        assert_ne!(ours.file, theirs.file);
        assert!(ours.file.extension().is_some_and(|e| e == "mp4"));
        for clip in [&ours, &theirs] {
            fs::write(&clip.file, b"clip").unwrap();
        }
        drop(ours);
        assert!(theirs.file.is_file());
        Destination::chosen(target.clone())
            .receive(&theirs.file)
            .unwrap();
        drop(theirs);
        let left: Vec<_> = fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].path(), target);
        assert!(UnfinishedClip::beside(&dir.join("gone").join("a.mp4"), 1).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_picture_replaces_only_the_file_the_save_dialog_asked_about() {
        let dir = std::env::temp_dir().join(format!("mistle-picture-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let (card, beside) = (dir.join("Winter.png"), dir.join("Winter.partial"));
        fs::write(&beside, b"not ours").unwrap();

        let free = Destination::chosen(card.clone());
        fs::write(&card, b"arrived meanwhile").unwrap();
        assert_eq!(free.save_png(b"card"), Err(NAME_TAKEN.to_owned()));
        assert_eq!(fs::read(&card).unwrap(), b"arrived meanwhile");

        let confirmed = Destination::chosen(card.clone());
        assert_eq!(confirmed.save_png(b"card"), Ok(()));
        fs::remove_file(&card).unwrap();
        assert_eq!(free.save_png(b"card"), Ok(()));
        assert_eq!(fs::read(&card).unwrap(), b"card");

        let nowhere = Destination::chosen(dir.join("away").join("Winter.png"));
        let failed = nowhere.save_png(b"card").unwrap_err();
        assert!(failed.starts_with("Could not save PNG file"), "{failed}");

        assert_eq!(fs::read(&beside).unwrap(), b"not ours");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn without_links_a_file_still_takes_only_a_free_name() {
        let dir = std::env::temp_dir().join(format!("mistle-stick-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let (from, to) = (dir.join("part"), dir.join("Winter.png"));
        fs::write(&from, b"card").unwrap();
        super::move_to_claimed(&from, &to).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"card");
        assert!(super::move_to_claimed(&from, &dir.join("Other.png")).is_err());
        fs::write(&from, b"another").unwrap();
        let taken = super::move_to_claimed(&from, &to).unwrap_err();
        assert_eq!(taken.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&to).unwrap(), b"card");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_clip_replaces_only_the_file_the_save_dialog_asked_about() {
        use super::job_sync::JobShared;

        let dir = std::env::temp_dir().join(format!("mistle-place-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let (clip, target) = (dir.join("clip.mp4"), dir.join("Winter.mp4"));
        let save = |target: &Destination| {
            fs::write(&clip, b"clip").unwrap();
            JobShared::new().save_finalized(
                || target.receive(&clip),
                || panic!("waited for a name that is taken"),
            )
        };
        let taken = Err((false, NAME_TAKEN.to_owned()));

        let free = Destination::chosen(target.clone());
        fs::write(&target, b"arrived meanwhile").unwrap();
        assert_eq!(save(&free), taken);
        assert_eq!(fs::read(&target).unwrap(), b"arrived meanwhile");

        let confirmed = Destination::chosen(target.clone());
        fs::write(&target, b"another one, longer than the first").unwrap();
        assert_eq!(save(&confirmed), taken);
        assert_eq!(
            fs::read(&target).unwrap(),
            b"another one, longer than the first"
        );

        let confirmed = Destination::chosen(target.clone());
        assert_eq!(save(&confirmed), Ok(()));
        assert_eq!(fs::read(&target).unwrap(), b"clip");
        assert!(!clip.exists());

        let confirmed = Destination::chosen(target.clone());
        fs::remove_file(&target).unwrap();
        assert_eq!(save(&confirmed), Ok(()));
        assert_eq!(fs::read(&target).unwrap(), b"clip");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mp4_finish_honors_cancel_during_finalize_and_each_retry_delay() {
        use super::job_sync::{JobShared, NextWork};

        for cancel_after in 0..5 {
            let shared = JobShared::new();
            shared.mark_finished();
            assert!(matches!(shared.next_work(), NextWork::Finish));
            if cancel_after == 0 {
                shared.mark_cancelled();
            }
            let mut attempts = 0;
            let mut waits = 0;
            let result = shared.save_finalized(
                || {
                    attempts += 1;
                    if attempts > cancel_after {
                        return Ok(()); // This attempt would replace the user's file.
                    }
                    Err(std::io::Error::other("busy"))
                },
                || {
                    waits += 1;
                    if waits == cancel_after {
                        shared.mark_cancelled();
                    }
                },
            );
            assert_eq!(result, Err((true, String::new())));
            assert_eq!(attempts, cancel_after);
        }
    }

    #[test]
    fn mp4_finish_retries_a_busy_destination_up_to_five_attempts() {
        use super::job_sync::JobShared;

        for ready in [1, 5, 6] {
            let mut attempts = 0;
            let result = JobShared::new().save_finalized(
                || {
                    attempts += 1;
                    if attempts == ready {
                        Ok(())
                    } else {
                        Err(std::io::Error::other("busy"))
                    }
                },
                || {},
            );
            assert_eq!(attempts, ready.min(5));
            assert_eq!(result.is_ok(), ready <= 5);
        }
    }

    #[test]
    fn job_sync_finish_is_non_blocking_when_queue_full_and_drains_all_frames() {
        use super::job_sync::{JobShared, MAX_IN_FLIGHT_FRAMES, NextWork, PushResult};

        let shared = JobShared::new();
        for idx in 0..MAX_IN_FLIGHT_FRAMES {
            assert!(matches!(
                shared.try_push_frame(idx as u32, vec![idx as u8; 4]),
                PushResult::Queued
            ));
        }
        // Must not block even when MAX_IN_FLIGHT_FRAMES are already buffered.
        shared.mark_finished();

        for idx in 0..MAX_IN_FLIGHT_FRAMES {
            match shared.next_work() {
                NextWork::Frame { frame_index, rgba } => {
                    assert_eq!(frame_index, idx as u32);
                    assert_eq!(rgba, vec![idx as u8; 4]);
                }
                _ => panic!("expected queued frame {idx}"),
            }
        }
        assert!(matches!(shared.next_work(), NextWork::Finish));
        shared.notify_all();
    }

    #[test]
    fn job_sync_queue_full_and_silent_cancel_suppress_duplicate_done() {
        use super::job_sync::{JobShared, MAX_IN_FLIGHT_FRAMES, NextWork, PushResult};

        // 1. Queue overflow cancels worker silently and claims Done exactly once.
        let shared = JobShared::new();
        for idx in 0..MAX_IN_FLIGHT_FRAMES {
            assert!(matches!(
                shared.try_push_frame(idx as u32, vec![0; 4]),
                PushResult::Queued
            ));
        }
        assert!(matches!(
            shared.try_push_frame(MAX_IN_FLIGHT_FRAMES as u32, vec![0; 4]),
            PushResult::Full {
                should_emit_done: true
            }
        ));
        assert!(shared.is_inactive());
        assert!(matches!(shared.next_work(), NextWork::Cancel));
        // Worker's claim_done returns false so it never emits a second Done event.
        assert!(!shared.claim_done());

        // 2. Decode failure silent cancel claims Done once and wakes worker with Cancel.
        let shared2 = JobShared::new();
        assert!(shared2.cancel_silent());
        assert!(shared2.is_inactive());
        assert!(matches!(shared2.next_work(), NextWork::Cancel));
        assert!(!shared2.claim_done());
        assert!(shared2.done_already_emitted());
        shared2.mark_worker_done();
        assert!(shared2.is_inactive());
    }

    #[test]
    fn job_sync_recycles_frame_buffers_and_clears_on_cancel_finish_and_done() {
        use super::job_sync::{JobShared, MAX_IN_FLIGHT_FRAMES};

        let shared = JobShared::new();
        assert_eq!(shared.free_buffer_count(), 0);

        let mut buf = shared.take_buffer(16);
        assert_eq!(buf.len(), 16);
        buf.fill(0x5A);
        let original_ptr = buf.as_ptr();
        shared.return_buffer(buf);
        assert_eq!(shared.free_buffer_count(), 1);

        // Next take reuses the same allocation without allocating a fresh Vec.
        let reused = shared.take_buffer(16);
        assert_eq!(reused.len(), 16);
        assert_eq!(reused.as_ptr(), original_ptr);
        assert_eq!(shared.free_buffer_count(), 0);

        // Resizes cleanly if requested length differs.
        shared.return_buffer(reused);
        let resized = shared.take_buffer(24);
        assert_eq!(resized.len(), 24);
        assert_eq!(&resized[16..24], &[0u8; 8]);

        // Pool stays bounded at MAX_IN_FLIGHT_FRAMES.
        for _ in 0..(MAX_IN_FLIGHT_FRAMES + 4) {
            shared.return_buffer(vec![0u8; 16]);
        }
        assert_eq!(shared.free_buffer_count(), MAX_IN_FLIGHT_FRAMES);

        // Cancelling immediately drops pooled buffers and refuses future returns.
        shared.mark_cancelled();
        assert_eq!(shared.free_buffer_count(), 0);
        shared.return_buffer(vec![0u8; 16]);
        assert_eq!(shared.free_buffer_count(), 0);

        // Finish clears pooled buffers and refuses future returns.
        let shared_finish = JobShared::new();
        shared_finish.return_buffer(vec![0u8; 16]);
        assert_eq!(shared_finish.free_buffer_count(), 1);
        shared_finish.mark_finished();
        assert_eq!(shared_finish.free_buffer_count(), 0);
        shared_finish.return_buffer(vec![0u8; 16]);
        assert_eq!(shared_finish.free_buffer_count(), 0);

        // Worker teardown clears pooled buffers and refuses future returns.
        let shared_done = JobShared::new();
        shared_done.return_buffer(vec![0u8; 16]);
        assert_eq!(shared_done.free_buffer_count(), 1);
        shared_done.mark_worker_done();
        assert_eq!(shared_done.free_buffer_count(), 0);
        shared_done.return_buffer(vec![0u8; 16]);
        assert_eq!(shared_done.free_buffer_count(), 0);
    }
}
