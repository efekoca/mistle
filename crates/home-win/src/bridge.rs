//! Native OS bridge actions (clipboard, file dialogs, crash reports, settings links, agent launch)
//! plus pure host-testable validation and PNG-to-CF_DIB conversion helpers.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use png::{ColorType, Decoder, Transformations};

use crate::paths;

/// Maximum decoded PNG payload accepted from WebView2 (32 MiB).
pub const MAX_PNG_BYTES: usize = 32 * 1024 * 1024;
/// Maximum PNG width or height accepted for clipboard/file export.
pub const MAX_PNG_DIMENSION: u32 = 8192;
/// Maximum crash report size read onto the clipboard (1 MiB).
pub const MAX_CRASH_REPORT_BYTES: u64 = 1024 * 1024;

const BITMAPINFOHEADER_SIZE: usize = 40;
const WINDOWS_RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Outcome of a native Save dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved(PathBuf),
    Cancelled,
}

/// Decodes standard Base64 while checking the upper bound on encoded length *before* allocating.
pub fn decode_base64_bounded(encoded: &str, max_decoded_bytes: usize) -> Result<Vec<u8>, String> {
    let max_encoded = max_decoded_bytes.div_ceil(3).saturating_mul(4);
    if encoded.len() > max_encoded {
        return Err(format!(
            "payload exceeds maximum size of {max_decoded_bytes} bytes"
        ));
    }
    let decoded = BASE64
        .decode(encoded.as_bytes())
        .map_err(|e| format!("invalid base64 payload: {e}"))?;
    if decoded.len() > max_decoded_bytes {
        return Err(format!(
            "payload exceeds maximum size of {max_decoded_bytes} bytes"
        ));
    }
    Ok(decoded)
}

/// Sanitizes a UI-supplied suggested filename for a Windows Save dialog, enforcing `required_ext`
/// (e.g. `".png"` or `".mp4"`) and falling back to `fallback` when empty or reserved.
pub fn sanitize_suggested_filename(input: &str, required_ext: &str, fallback: &str) -> String {
    let leaf = input.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = leaf
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        return fallback.to_owned();
    }

    let ext_lower = required_ext.to_ascii_lowercase();
    let with_ext = if trimmed.to_ascii_lowercase().ends_with(&ext_lower) {
        trimmed.to_owned()
    } else {
        format!("{trimmed}{required_ext}")
    };

    let stem = with_ext.split('.').next().unwrap_or("");
    if stem.is_empty()
        || WINDOWS_RESERVED_NAMES
            .iter()
            .any(|reserved| reserved.eq_ignore_ascii_case(stem))
    {
        return fallback.to_owned();
    }
    with_ext
}

/// Validates PNG header and image dimensions without fully decoding pixel rows.
pub fn validate_png_bytes(png_bytes: &[u8]) -> Result<(u32, u32), String> {
    let decoder = Decoder::new(Cursor::new(png_bytes));
    let reader = decoder
        .read_info()
        .map_err(|e| format!("invalid PNG image: {e}"))?;
    let info = reader.info();
    if info.width == 0
        || info.height == 0
        || info.width > MAX_PNG_DIMENSION
        || info.height > MAX_PNG_DIMENSION
    {
        return Err(format!(
            "PNG dimensions {}x{} out of supported range",
            info.width, info.height
        ));
    }
    Ok((info.width, info.height))
}

/// Decodes a PNG into a Windows `CF_DIB` payload (`BITMAPINFOHEADER` + bottom-up 32-bit BGRA
/// pixels) so pasting works in applications that do not read the registered `"PNG"` clipboard
/// format directly.
pub fn png_to_cf_dib(png_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut decoder = Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(
        Transformations::EXPAND | Transformations::STRIP_16 | Transformations::ALPHA,
    );
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("invalid PNG image: {e}"))?;
    {
        let info = reader.info();
        if info.width == 0
            || info.height == 0
            || info.width > MAX_PNG_DIMENSION
            || info.height > MAX_PNG_DIMENSION
        {
            return Err(format!(
                "PNG dimensions {}x{} out of supported range",
                info.width, info.height
            ));
        }
    }

    let output_size = reader
        .output_buffer_size()
        .ok_or_else(|| "PNG buffer size overflow".to_owned())?;
    let mut raw = vec![0u8; output_size];
    let frame = reader
        .next_frame(&mut raw)
        .map_err(|e| format!("failed to decode PNG pixels: {e}"))?;
    if frame.width == 0
        || frame.height == 0
        || frame.width > MAX_PNG_DIMENSION
        || frame.height > MAX_PNG_DIMENSION
    {
        return Err(format!(
            "PNG dimensions {}x{} out of supported range",
            frame.width, frame.height
        ));
    }
    if frame.bit_depth != png::BitDepth::Eight {
        return Err(format!(
            "unsupported post-transform PNG bit depth: {:?}",
            frame.bit_depth
        ));
    }
    let width = frame.width;
    let height = frame.height;
    let color_type = frame.color_type;
    let src = &raw[..frame.buffer_size()];

    let w = width as usize;
    let h = height as usize;
    let pixel_bytes = w
        .checked_mul(h)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "DIB size overflow".to_owned())?;
    let mut dib = vec![0u8; BITMAPINFOHEADER_SIZE + pixel_bytes];

    // Write 40-byte BITMAPINFOHEADER (little-endian), positive height = bottom-up DIB.
    dib[0..4].copy_from_slice(&(BITMAPINFOHEADER_SIZE as u32).to_le_bytes());
    dib[4..8].copy_from_slice(&(width as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&(height as i32).to_le_bytes());
    dib[12..14].copy_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib[14..16].copy_from_slice(&32u16.to_le_bytes()); // biBitCount
    dib[16..20].copy_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    dib[20..24].copy_from_slice(&(pixel_bytes as u32).to_le_bytes());

    let dst_pixels = &mut dib[BITMAPINFOHEADER_SIZE..];
    let dst_row_bytes = w * 4;
    let src_bpp = match color_type {
        ColorType::Rgba => 4usize,
        ColorType::Rgb => 3,
        ColorType::GrayscaleAlpha => 2,
        ColorType::Grayscale => 1,
        ColorType::Indexed => {
            return Err("unexpected indexed PNG after EXPAND transformation".into());
        }
    };
    let src_row_bytes = w
        .checked_mul(src_bpp)
        .ok_or_else(|| "PNG row stride overflow".to_owned())?;
    if src.len() < src_row_bytes * h {
        return Err("truncated PNG pixel buffer".into());
    }

    for y in 0..h {
        let src_row = &src[y * src_row_bytes..(y + 1) * src_row_bytes];
        let dst_y = h - 1 - y;
        let dst_row = &mut dst_pixels[dst_y * dst_row_bytes..(dst_y + 1) * dst_row_bytes];
        match color_type {
            ColorType::Rgba => {
                for x in 0..w {
                    let s = x * 4;
                    dst_row[s] = src_row[s + 2]; // B
                    dst_row[s + 1] = src_row[s + 1]; // G
                    dst_row[s + 2] = src_row[s]; // R
                    dst_row[s + 3] = src_row[s + 3]; // A
                }
            }
            ColorType::Rgb => {
                for x in 0..w {
                    let s = x * 3;
                    let d = x * 4;
                    dst_row[d] = src_row[s + 2];
                    dst_row[d + 1] = src_row[s + 1];
                    dst_row[d + 2] = src_row[s];
                    dst_row[d + 3] = 0xFF;
                }
            }
            ColorType::GrayscaleAlpha => {
                for x in 0..w {
                    let s = x * 2;
                    let d = x * 4;
                    let luma = src_row[s];
                    dst_row[d] = luma;
                    dst_row[d + 1] = luma;
                    dst_row[d + 2] = luma;
                    dst_row[d + 3] = src_row[s + 1];
                }
            }
            ColorType::Grayscale => {
                for (&luma, dst_px) in src_row.iter().take(w).zip(dst_row.chunks_exact_mut(4)) {
                    dst_px[0] = luma;
                    dst_px[1] = luma;
                    dst_px[2] = luma;
                    dst_px[3] = 0xFF;
                }
            }
            ColorType::Indexed => unreachable!(),
        }
    }

    Ok(dib)
}

/// Strips a Win32 verbatim path prefix (`\\?\`) returned by `GetFinalPathNameByHandleW`,
/// converting `\\?\UNC\server\share` to `\\server\share` so external `explorer.exe` accepts it.
pub fn strip_win32_verbatim_prefix(path: &str) -> String {
    if path
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"\\?\UNC\"))
    {
        format!(r"\\{}", &path[8..])
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        path.to_owned()
    }
}

/// Reads a local crash report under `%LOCALAPPDATA%\Mistle\Crashes\mistle-<ms>.txt`, refusing
/// symlinks and oversized files.
pub fn read_crash_report_text(local_app_data: &Path, report_ms: u64) -> Result<String, String> {
    let path = paths::crash_report_path(local_app_data, report_ms);
    let meta =
        fs::symlink_metadata(&path).map_err(|_| "The report is no longer available.".to_owned())?;
    if !meta.file_type().is_file() {
        return Err("The report is no longer available.".to_owned());
    }
    if meta.len() > MAX_CRASH_REPORT_BYTES {
        return Err("The crash report is too large to copy.".to_owned());
    }
    fs::read_to_string(&path).map_err(|_| "The report is no longer available.".to_owned())
}

#[cfg(windows)]
mod win {
    use std::ffi::OsString;
    use std::fs;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::thread;
    use std::time::Duration;

    use windows::Win32::Foundation::{ERROR_CANCELLED, GlobalFree, HANDLE, HGLOBAL, HWND};
    use windows::Win32::Storage::FileSystem::{
        FILE_NAME_NORMALIZED, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW,
        VOLUME_NAME_DOS,
    };
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable,
        OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
    };
    use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FileSaveDialog, IFileSaveDialog,
        SIGDN_FILESYSPATH, ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{PCWSTR, w};

    use super::{
        MAX_PNG_BYTES, SaveOutcome, decode_base64_bounded, png_to_cf_dib, read_crash_report_text,
        sanitize_suggested_filename, strip_win32_verbatim_prefix, validate_png_bytes,
    };
    use crate::paths;

    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const MAX_CLIPBOARD_UTF16_UNITS: usize = 512 * 1024;

    struct ClipboardGuard;
    impl ClipboardGuard {
        fn open(hwnd: HWND) -> Result<Self, String> {
            for attempt in 0..5 {
                // SAFETY: `hwnd` is the host window handle owned by this thread.
                if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
                    return Ok(Self);
                }
                if attempt < 4 {
                    thread::sleep(Duration::from_millis(10));
                }
            }
            Err("Could not open the Windows clipboard.".into())
        }
    }
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            // SAFETY: Matches a successful `OpenClipboard`.
            let _ = unsafe { CloseClipboard() };
        }
    }

    struct CoTaskMem(*mut std::ffi::c_void);
    impl Drop for CoTaskMem {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Pointer allocated by COM (`CoTaskMemAlloc`).
                unsafe { CoTaskMemFree(Some(self.0)) };
            }
        }
    }

    fn set_clipboard_bytes(format: u32, bytes: &[u8]) -> Result<(), String> {
        // SAFETY: Allocates movable global memory for clipboard ownership transfer.
        let hmem: HGLOBAL = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }
            .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
        // SAFETY: `hmem` is a valid movable allocation of `bytes.len()` bytes.
        let dst = unsafe { GlobalLock(hmem) };
        if dst.is_null() {
            // SAFETY: Ownership was not transferred to the clipboard.
            let _ = unsafe { GlobalFree(Some(hmem)) };
            return Err("GlobalLock failed".into());
        }
        // SAFETY: `dst` is writable for `bytes.len()` bytes and does not overlap `bytes`.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst.cast::<u8>(), bytes.len());
            let _ = GlobalUnlock(hmem);
        }
        // SAFETY: `OpenClipboard` is held by caller; on success Windows owns `hmem`.
        if let Err(err) = unsafe { SetClipboardData(format, Some(HANDLE(hmem.0))) } {
            // SAFETY: `SetClipboardData` failed, so we still own `hmem`.
            let _ = unsafe { GlobalFree(Some(hmem)) };
            return Err(format!("SetClipboardData failed: {err}"));
        }
        Ok(())
    }

    fn to_wide_z(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Spawns sibling `Mistle.exe` detached so it outlives Home.
    pub fn start_agent(agent_exe: Option<&Path>) -> Result<(), String> {
        let exe = agent_exe
            .filter(|p| p.is_file())
            .ok_or_else(|| "Could not find Mistle.exe beside Home.".to_owned())?;
        Command::new(exe)
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not start Mistle: {e}"))
    }

    /// Opens Windows Settings -> Apps -> Startup.
    pub fn open_startup_settings(hwnd: HWND) -> Result<(), String> {
        shell_open(hwnd, "ms-settings:startupapps").map_err(|_| {
            "Couldn’t open Windows Startup Apps settings. Open Settings → Apps → Startup manually."
                .to_owned()
        })
    }

    /// Opens an allowlisted external `https://` URL in the user's default browser.
    pub fn open_external_url(hwnd: HWND, url: &str) -> Result<(), String> {
        shell_open(hwnd, url)
    }

    fn shell_open(hwnd: HWND, target: &str) -> Result<(), String> {
        let wide = to_wide_z(target);
        // SAFETY: `wide` is NUL-terminated UTF-16; `ShellExecuteW` returns > 32 on success.
        let res = unsafe {
            ShellExecuteW(
                Some(hwnd),
                w!("open"),
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res.0 as isize) <= 32 {
            return Err(format!("ShellExecuteW failed with code {}", res.0 as isize));
        }
        Ok(())
    }

    fn resolve_final_path(file: &fs::File) -> Option<String> {
        let handle = HANDLE(file.as_raw_handle());
        let flags = GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0);
        let mut buf = vec![0u16; 512];
        for _ in 0..3 {
            // SAFETY: `handle` is a live read-only file handle owned by `file`; `buf` is writable.
            let len = unsafe { GetFinalPathNameByHandleW(handle, &mut buf, flags) } as usize;
            if len == 0 {
                return None;
            }
            if len < buf.len() {
                let raw = String::from_utf16_lossy(&buf[..len]);
                return Some(strip_win32_verbatim_prefix(&raw));
            }
            buf.resize(len + 1, 0);
        }
        None
    }

    fn reveal_file_in_explorer(path: &Path, missing_err: &str) -> Result<(), String> {
        let meta = fs::symlink_metadata(path).map_err(|_| missing_err.to_owned())?;
        if !meta.file_type().is_file() {
            return Err(missing_err.to_owned());
        }
        let file = fs::File::open(path).map_err(|_| missing_err.to_owned())?;
        let resolved = resolve_final_path(&file);
        drop(file);

        let path_str = match resolved.as_deref() {
            Some(s) => s,
            None => path
                .to_str()
                .ok_or_else(|| "File path contains unsupported characters.".to_owned())?,
        };
        if path_str.contains('"') || path_str.contains('\0') {
            return Err("File path contains unsupported characters.".to_owned());
        }
        Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{path_str}\""))
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not open File Explorer: {e}"))
    }

    /// Reveals `%LOCALAPPDATA%\Mistle\Crashes\mistle-<ms>.txt` in File Explorer.
    ///
    /// Opens the validated file read-only and resolves its real NTFS path via
    /// `GetFinalPathNameByHandleW` so external `explorer.exe` can locate MSIX VFS-redirected
    /// crash reports under `LocalCache\Local\...`.
    pub fn show_crash_report(local_app_data: &Path, report_ms: u64) -> Result<(), String> {
        reveal_file_in_explorer(
            &paths::crash_report_path(local_app_data, report_ms),
            "The report is no longer available.",
        )
    }

    /// Reveals a previously saved postcard file in File Explorer.
    pub fn show_saved_file(path: &Path) -> Result<(), String> {
        reveal_file_in_explorer(path, "The saved file is no longer available.")
    }

    /// Opens a previously saved regular postcard file with its default Windows viewer.
    pub fn open_saved_file(hwnd: HWND, path: &Path) -> Result<(), String> {
        let missing_err = "The saved file is no longer available.";
        let meta = fs::symlink_metadata(path).map_err(|_| missing_err.to_owned())?;
        if !meta.file_type().is_file() {
            return Err(missing_err.to_owned());
        }
        let file = fs::File::open(path).map_err(|_| missing_err.to_owned())?;
        let resolved = resolve_final_path(&file);
        drop(file);

        let path_str = match resolved.as_deref() {
            Some(s) => s,
            None => path
                .to_str()
                .ok_or_else(|| "File path contains unsupported characters.".to_owned())?,
        };
        if path_str.contains('\0') {
            return Err("File path contains unsupported characters.".to_owned());
        }
        shell_open(hwnd, path_str)
    }

    /// Copies the local crash report plain text onto the Windows clipboard.
    pub fn copy_crash_report(
        hwnd: HWND,
        local_app_data: &Path,
        report_ms: u64,
    ) -> Result<(), String> {
        let text = read_crash_report_text(local_app_data, report_ms)?;
        copy_text(hwnd, &text)
    }

    /// Writes UTF-16 text (`CF_UNICODETEXT`) to the Windows clipboard.
    pub fn copy_text(hwnd: HWND, text: &str) -> Result<(), String> {
        let wide = to_wide_z(text);
        let mut bytes = Vec::with_capacity(wide.len() * 2);
        for unit in wide {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let _guard = ClipboardGuard::open(hwnd)?;
        // SAFETY: Clipboard is open and owned by this window.
        unsafe { EmptyClipboard() }.map_err(|e| format!("EmptyClipboard failed: {e}"))?;
        set_clipboard_bytes(u32::from(CF_UNICODETEXT.0), &bytes)
    }

    /// Reads UTF-16 text (`CF_UNICODETEXT`) from the Windows clipboard, or `Ok(None)` when absent.
    pub fn read_clipboard_text(hwnd: HWND) -> Result<Option<String>, String> {
        let fmt = u32::from(CF_UNICODETEXT.0);
        // SAFETY: Queries availability of standard clipboard format.
        if unsafe { IsClipboardFormatAvailable(fmt) }.is_err() {
            return Ok(None);
        }
        let _guard = ClipboardGuard::open(hwnd)?;
        // SAFETY: Clipboard is open; returned handle is owned by the system.
        let handle = match unsafe { GetClipboardData(fmt) } {
            Ok(h) if !h.is_invalid() => h,
            _ => return Ok(None),
        };
        let hmem = HGLOBAL(handle.0);
        // SAFETY: `hmem` is a valid global memory handle from `GetClipboardData`.
        let byte_len = unsafe { GlobalSize(hmem) };
        if byte_len < 2 {
            return Ok(Some(String::new()));
        }
        let max_units = (byte_len / 2).min(MAX_CLIPBOARD_UTF16_UNITS);
        // SAFETY: Locking system clipboard memory for read-only copy.
        let ptr = unsafe { GlobalLock(hmem) };
        if ptr.is_null() {
            return Err("GlobalLock on clipboard text failed.".into());
        }
        // SAFETY: `ptr` points to at least `max_units` `u16` elements while locked.
        let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<u16>(), max_units) };
        let end = slice.iter().position(|&u| u == 0).unwrap_or(slice.len());
        let text = String::from_utf16_lossy(&slice[..end]);
        // SAFETY: Matches `GlobalLock`.
        let _ = unsafe { GlobalUnlock(hmem) };
        Ok(Some(text))
    }

    /// Copies a PNG image onto the Windows clipboard as both registered `"PNG"` and `CF_DIB`.
    pub fn copy_png(hwnd: HWND, png_base64: &str) -> Result<(), String> {
        let png_bytes = decode_base64_bounded(png_base64, MAX_PNG_BYTES)?;
        let dib_bytes = png_to_cf_dib(&png_bytes)?;
        // SAFETY: Static NUL-terminated format name.
        let png_format = unsafe { RegisterClipboardFormatW(w!("PNG")) };

        let _guard = ClipboardGuard::open(hwnd)?;
        // SAFETY: Clipboard is open.
        unsafe { EmptyClipboard() }.map_err(|e| format!("EmptyClipboard failed: {e}"))?;
        if png_format != 0 {
            set_clipboard_bytes(png_format, &png_bytes)?;
        }
        set_clipboard_bytes(u32::from(CF_DIB.0), &dib_bytes)
    }

    /// Prompts with `IFileSaveDialog` (`*.png`) and atomically saves decoded PNG bytes.
    pub fn save_png(
        hwnd: HWND,
        suggested_name: &str,
        png_base64: &str,
    ) -> Result<SaveOutcome, String> {
        let png_bytes = decode_base64_bounded(png_base64, MAX_PNG_BYTES)?;
        let _ = validate_png_bytes(&png_bytes)?;
        let safe_name = sanitize_suggested_filename(suggested_name, ".png", "Postcard.png");
        match pick_save_path(
            hwnd,
            "Save Postcard",
            "PNG Image",
            "*.png",
            "png",
            &safe_name,
        )? {
            SaveOutcome::Cancelled => Ok(SaveOutcome::Cancelled),
            SaveOutcome::Saved(path) => {
                paths::atomic_write(&path, &png_bytes)
                    .map_err(|e| format!("Could not save PNG file: {e}"))?;
                Ok(SaveOutcome::Saved(path))
            }
        }
    }

    /// Displays the native Win32 `IFileSaveDialog` on the STA UI thread.
    ///
    /// Must only be invoked from the main Win32 message loop (outside WebView2 COM callbacks and
    /// outside any active `RefCell` borrows), since `IFileSaveDialog::Show` runs a nested modal
    /// message loop.
    pub fn pick_save_path(
        hwnd: HWND,
        title: &str,
        filter_label: &str,
        filter_pattern: &str,
        default_ext: &str,
        suggested_name: &str,
    ) -> Result<SaveOutcome, String> {
        // SAFETY: STA COM/OLE is initialized on the UI thread before window creation.
        let dialog: IFileSaveDialog =
            unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }
                .map_err(|e| format!("Could not open Save dialog: {e}"))?;

        let title_w = to_wide_z(title);
        let label_w = to_wide_z(filter_label);
        let pattern_w = to_wide_z(filter_pattern);
        let ext_w = to_wide_z(default_ext);
        let name_w = to_wide_z(suggested_name);
        let spec = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(label_w.as_ptr()),
            pszSpec: PCWSTR(pattern_w.as_ptr()),
        }];

        // SAFETY: All wide buffers remain alive across the synchronous dialog calls.
        unsafe {
            let options = dialog.GetOptions().unwrap_or_default();
            let _ = dialog
                .SetOptions(options | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR);
            let _ = dialog.SetTitle(PCWSTR(title_w.as_ptr()));
            let _ = dialog.SetFileTypes(&spec);
            let _ = dialog.SetFileTypeIndex(1);
            let _ = dialog.SetDefaultExtension(PCWSTR(ext_w.as_ptr()));
            let _ = dialog.SetFileName(PCWSTR(name_w.as_ptr()));

            match dialog.Show(Some(hwnd)) {
                Ok(()) => {}
                Err(err) if err.code() == ERROR_CANCELLED.to_hresult() => {
                    return Ok(SaveOutcome::Cancelled);
                }
                Err(err) => return Err(format!("Save dialog failed: {err}")),
            }

            let item = dialog
                .GetResult()
                .map_err(|e| format!("Save dialog result failed: {e}"))?;
            let raw = item
                .GetDisplayName(SIGDN_FILESYSPATH)
                .map_err(|e| format!("Could not resolve selected path: {e}"))?;
            let _free = CoTaskMem(raw.0.cast());
            let path = PathBuf::from(OsString::from_wide(raw.as_wide()));
            Ok(SaveOutcome::Saved(path))
        }
    }
}

#[cfg(windows)]
pub use win::{
    copy_crash_report, copy_png, copy_text, open_external_url, open_saved_file,
    open_startup_settings, pick_save_path, read_clipboard_text, save_png, show_crash_report,
    show_saved_file, start_agent,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn make_sample_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, width, height);
            encoder.set_color(ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(rgba).unwrap();
        }
        out
    }

    #[test]
    fn sanitizes_suggested_filenames_and_rejects_traversal_and_reserved_names() {
        assert_eq!(
            sanitize_suggested_filename("Postcard", ".png", "Postcard.png"),
            "Postcard.png"
        );
        assert_eq!(
            sanitize_suggested_filename("winter.PNG", ".png", "Postcard.png"),
            "winter.PNG"
        );
        assert_eq!(
            sanitize_suggested_filename(r"..\..\evil:name?.mp4", ".mp4", "Postcard.mp4"),
            "evilname.mp4"
        );
        assert_eq!(
            sanitize_suggested_filename("CON.png", ".png", "Postcard.png"),
            "Postcard.png"
        );
        assert_eq!(
            sanitize_suggested_filename("   ...  ", ".png", "Postcard.png"),
            "Postcard.png"
        );
    }

    #[test]
    fn bounded_base64_decode_enforces_size_limit() {
        let data = b"mistle";
        let encoded = BASE64.encode(data);
        assert_eq!(decode_base64_bounded(&encoded, 6).unwrap(), data);
        assert!(decode_base64_bounded(&encoded, 5).is_err());
        assert!(decode_base64_bounded("not*valid*base64", 64).is_err());
    }

    #[test]
    fn png_to_cf_dib_produces_bottom_up_32bit_bgra_with_valid_header() {
        // 2x2 RGBA:
        // top row:    (R=10, G=20, B=30, A=255), (R=40, G=50, B=60, A=128)
        // bottom row: (R=70, G=80, B=90, A=200), (R=100, G=110, B=120, A=255)
        let rgba = [
            10, 20, 30, 255, 40, 50, 60, 128, // row 0 (top)
            70, 80, 90, 200, 100, 110, 120, 255, // row 1 (bottom)
        ];
        let png_bytes = make_sample_png(2, 2, &rgba);
        assert_eq!(validate_png_bytes(&png_bytes).unwrap(), (2, 2));

        let dib = png_to_cf_dib(&png_bytes).unwrap();
        assert_eq!(dib.len(), BITMAPINFOHEADER_SIZE + 2 * 2 * 4);
        assert_eq!(u32::from_le_bytes(dib[0..4].try_into().unwrap()), 40);
        assert_eq!(i32::from_le_bytes(dib[4..8].try_into().unwrap()), 2);
        assert_eq!(i32::from_le_bytes(dib[8..12].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(dib[14..16].try_into().unwrap()), 32);
        assert_eq!(u32::from_le_bytes(dib[20..24].try_into().unwrap()), 16);

        let pixels = &dib[BITMAPINFOHEADER_SIZE..];
        // Bottom row comes first in DIB, in BGRA order.
        assert_eq!(&pixels[0..8], &[90, 80, 70, 200, 120, 110, 100, 255]);
        // Top row comes second.
        assert_eq!(&pixels[8..16], &[30, 20, 10, 255, 60, 50, 40, 128]);
    }

    #[test]
    fn png_to_cf_dib_handles_rgb_grayscale_grayscale_alpha_and_indexed_inputs() {
        // 1. ColorType::Rgb (expanded to Rgba by TRANSFORMATIONS::ALPHA).
        let mut rgb_png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut rgb_png, 2, 2);
            encoder.set_color(ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&[
                    10, 20, 30, 40, 50, 60, // top row
                    70, 80, 90, 100, 110, 120, // bottom row
                ])
                .unwrap();
        }
        let dib = png_to_cf_dib(&rgb_png).unwrap();
        let px = &dib[BITMAPINFOHEADER_SIZE..];
        assert_eq!(&px[0..8], &[90, 80, 70, 255, 120, 110, 100, 255]);
        assert_eq!(&px[8..16], &[30, 20, 10, 255, 60, 50, 40, 255]);

        // 2. ColorType::Grayscale (expanded to GrayscaleAlpha by TRANSFORMATIONS::ALPHA).
        let mut gray_png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut gray_png, 2, 2);
            encoder.set_color(ColorType::Grayscale);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[16, 64, 128, 240]).unwrap();
        }
        let dib = png_to_cf_dib(&gray_png).unwrap();
        let px = &dib[BITMAPINFOHEADER_SIZE..];
        assert_eq!(&px[0..8], &[128, 128, 128, 255, 240, 240, 240, 255]);
        assert_eq!(&px[8..16], &[16, 16, 16, 255, 64, 64, 64, 255]);

        // 3. ColorType::GrayscaleAlpha.
        let mut ga_png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut ga_png, 2, 1);
            encoder.set_color(ColorType::GrayscaleAlpha);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[50, 100, 200, 255]).unwrap();
        }
        let dib = png_to_cf_dib(&ga_png).unwrap();
        let px = &dib[BITMAPINFOHEADER_SIZE..];
        assert_eq!(&px[0..8], &[50, 50, 50, 100, 200, 200, 200, 255]);

        // 4. ColorType::Indexed with palette and tRNS alpha chunk (expanded to Rgba).
        let mut idx_png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut idx_png, 2, 2);
            encoder.set_color(ColorType::Indexed);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_palette(vec![
                10, 20, 30, // index 0
                40, 50, 60, // index 1
                70, 80, 90, // index 2
                100, 110, 120, // index 3
            ]);
            encoder.set_trns(vec![255, 128, 200, 255]);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[0, 1, 2, 3]).unwrap();
        }
        let dib = png_to_cf_dib(&idx_png).unwrap();
        let px = &dib[BITMAPINFOHEADER_SIZE..];
        assert_eq!(&px[0..8], &[90, 80, 70, 200, 120, 110, 100, 255]);
        assert_eq!(&px[8..16], &[30, 20, 10, 255, 60, 50, 40, 128]);
    }

    #[test]
    fn strips_win32_verbatim_and_unc_prefixes() {
        assert_eq!(
            strip_win32_verbatim_prefix(
                r"\\?\C:\Users\Alice\AppData\Local\Packages\Mistle\LocalCache\Local\Mistle\Crashes\mistle-1.txt"
            ),
            r"C:\Users\Alice\AppData\Local\Packages\Mistle\LocalCache\Local\Mistle\Crashes\mistle-1.txt"
        );
        assert_eq!(
            strip_win32_verbatim_prefix(r"\\?\UNC\fileserver\share\mistle-1.txt"),
            r"\\fileserver\share\mistle-1.txt"
        );
        assert_eq!(
            strip_win32_verbatim_prefix(r"\\?\unc\fileserver\share\mistle-1.txt"),
            r"\\fileserver\share\mistle-1.txt"
        );
        assert_eq!(
            strip_win32_verbatim_prefix(r"C:\Users\Alice\mistle-1.txt"),
            r"C:\Users\Alice\mistle-1.txt"
        );
    }

    #[test]
    fn read_crash_report_reads_valid_file_and_rejects_missing_or_huge() {
        let dir =
            std::env::temp_dir().join(format!("mistle-home-win-crash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let report = paths::crash_report_path(&dir, 1_797_345_000_000);
        fs::create_dir_all(report.parent().unwrap()).unwrap();
        fs::write(&report, "Mistle crash report\nThread: render\n").unwrap();

        let text = read_crash_report_text(&dir, 1_797_345_000_000).unwrap();
        assert!(text.contains("Thread: render"));
        assert!(read_crash_report_text(&dir, 999).is_err());

        let huge = vec![b'x'; MAX_CRASH_REPORT_BYTES as usize + 1];
        fs::write(&report, &huge[1..]).unwrap();
        assert!(read_crash_report_text(&dir, 1_797_345_000_000).is_ok());
        fs::write(&report, &huge).unwrap();
        assert!(read_crash_report_text(&dir, 1_797_345_000_000).is_err());

        fs::remove_dir_all(&dir).unwrap();
    }
}
