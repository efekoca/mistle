//! The named pipe Home reaches the agent at.

#[cfg(windows)]
mod pipe;

use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicU8, Ordering::Acquire};
use std::sync::{Arc, Mutex};

use effects_core::ipc::MAX_LINE;
use effects_core::ipc::server::{Client, Event};

use crate::instance::is_valid_sid;
use crate::scene::tree::{TreeGifts, format_tree_gifts_json, parse_tree_gifts_value};
use crate::wallpaper::WallpaperTime;

const PIPE_PREFIX: &str = r"\\.\pipe\";
const MAX_PIPE_NAME_LEN: usize = 256;

/// Per-user named pipe path, so two users signed in at once never meet.
pub fn pipe_name(user_sid: &str) -> Option<String> {
    if !is_valid_sid(user_sid) {
        return None;
    }
    let name = format!(r"{PIPE_PREFIX}Mistle-{user_sid}");
    is_valid_pipe_name(&name).then_some(name)
}

/// Checks that `name` is a local named pipe path (`\\.\pipe\<leaf>`) within Win32's 256-char limit.
pub fn is_valid_pipe_name(name: &str) -> bool {
    let Some(leaf) = name.strip_prefix(PIPE_PREFIX) else {
        return false;
    };
    !leaf.is_empty() && name.len() <= MAX_PIPE_NAME_LEN && !leaf.contains(['\\', '\0'])
}

/// Protected SDDL DACL granting full access solely to `user_sid` and denying all other principals.
pub fn owner_only_sddl(user_sid: &str) -> Option<String> {
    is_valid_sid(user_sid).then(|| format!("D:P(A;;GA;;;{user_sid})"))
}

/// Windows-only IPC commands handled alongside core `effects_core::ipc::Command` lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WinCommand {
    SetWallpaperTime(WallpaperTime),
    SetTreeGifts(TreeGifts),
}

/// Combined IPC events delivered to the Windows agent UI thread.
#[derive(Debug, PartialEq)]
pub enum IpcEvent {
    Core(Event),
    Win(Client, WinCommand),
}

fn skip_json_ws(bytes: &[u8], i: &mut usize) {
    while let Some(&b) = bytes.get(*i) {
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            *i += 1;
        } else {
            break;
        }
    }
}

fn parse_json_string(bytes: &[u8], i: &mut usize) -> Option<String> {
    if bytes.get(*i) != Some(&b'"') {
        return None;
    }
    *i += 1;
    let mut out = String::new();
    let mut chunk_start = *i;
    while let Some(&b) = bytes.get(*i) {
        match b {
            b'"' => {
                out.push_str(std::str::from_utf8(&bytes[chunk_start..*i]).ok()?);
                *i += 1;
                return Some(out);
            }
            b'\\' => {
                out.push_str(std::str::from_utf8(&bytes[chunk_start..*i]).ok()?);
                *i += 1;
                let esc = *bytes.get(*i)?;
                *i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let end = i.checked_add(4)?;
                        let hex = std::str::from_utf8(bytes.get(*i..end)?).ok()?;
                        if !hex.bytes().all(|h| h.is_ascii_hexdigit()) {
                            return None;
                        }
                        let code = u16::from_str_radix(hex, 16).ok()?;
                        *i = end;
                        let ch = char::from_u32(u32::from(code))?;
                        out.push(ch);
                    }
                    _ => return None,
                }
                chunk_start = *i;
            }
            0x00..=0x1F => return None,
            _ => {
                *i += 1;
            }
        }
    }
    None
}

/// Parses a Windows-only extension command from a JSON line without external dependencies.
///
/// Accepts `{"type":"set_wallpaper_time","time":"auto"|"day"|"night"}` and
/// `{"type":"set_tree_gifts","gifts":{"enabled":...,"items":[...]}}` in any key order with
/// arbitrary JSON whitespace. Returns `None` for all core commands, unknown types, extra or
/// duplicate keys, invalid syntax, or invalid values so `effects_core::ipc::server::Server`
/// handles them normally.
pub fn parse_win_command(line: &str) -> Option<WinCommand> {
    let bytes = line.as_bytes();
    let mut i = 0;
    skip_json_ws(bytes, &mut i);
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    skip_json_ws(bytes, &mut i);
    if bytes.get(i) == Some(&b'}') {
        return None;
    }

    let mut kind: Option<String> = None;
    let mut time: Option<String> = None;
    let mut gifts: Option<TreeGifts> = None;

    loop {
        let key = parse_json_string(bytes, &mut i)?;
        skip_json_ws(bytes, &mut i);
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        skip_json_ws(bytes, &mut i);
        match key.as_str() {
            "type" => {
                let value = parse_json_string(bytes, &mut i)?;
                if kind.replace(value).is_some() {
                    return None;
                }
            }
            "time" => {
                let value = parse_json_string(bytes, &mut i)?;
                if time.replace(value).is_some() {
                    return None;
                }
            }
            "gifts" => {
                let value = parse_tree_gifts_value(bytes, &mut i)?;
                if gifts.replace(value).is_some() {
                    return None;
                }
            }
            _ => return None,
        }
        skip_json_ws(bytes, &mut i);
        match bytes.get(i)? {
            b',' => {
                i += 1;
                skip_json_ws(bytes, &mut i);
                if bytes.get(i) == Some(&b'}') {
                    return None;
                }
            }
            b'}' => {
                i += 1;
                break;
            }
            _ => return None,
        }
    }

    skip_json_ws(bytes, &mut i);
    if i != bytes.len() {
        return None;
    }
    match kind.as_deref()? {
        "set_wallpaper_time" if gifts.is_none() => {
            let mode = WallpaperTime::parse(time.as_deref()?)?;
            Some(WinCommand::SetWallpaperTime(mode))
        }
        "set_tree_gifts" if time.is_none() => Some(WinCommand::SetTreeGifts(gifts?)),
        _ => None,
    }
}

const STATE_PREFIX: &[u8] = b"{\"type\":\"state\",";
const EMPTY_STATE: &[u8] = b"{\"type\":\"state\"}\n";
const WALLPAPER_TIME_MARKER: &[u8] = b"\"wallpaper_time\":";
const TREE_GIFTS_MARKER: &[u8] = b"\"tree_gifts\":";

fn is_state_line(line: &[u8]) -> bool {
    (line.starts_with(STATE_PREFIX) || line == EMPTY_STATE) && line.ends_with(b"}\n")
}

fn contains_marker(line: &[u8], marker: &[u8]) -> bool {
    line.windows(marker.len()).any(|window| window == marker)
}

fn splice_state_suffix(line: &[u8], addition: &str) -> Vec<u8> {
    if addition.is_empty() {
        return line.to_vec();
    }
    let Some(new_len) = line.len().checked_add(addition.len()) else {
        return line.to_vec();
    };
    if new_len > MAX_LINE {
        return line.to_vec();
    }

    let split = line.len() - 2;
    let mut out = Vec::with_capacity(new_len);
    out.extend_from_slice(&line[..split]);
    out.extend_from_slice(addition.as_bytes());
    out.extend_from_slice(b"}\n");
    out
}

/// Injects `"wallpaper_time":"<mode>"` into an outgoing `Message::State` JSON line while staying
/// within `effects_core::ipc::MAX_LINE`.
pub fn inject_wallpaper_time(line: &[u8], mode: WallpaperTime) -> Vec<u8> {
    if !is_state_line(line) || contains_marker(line, WALLPAPER_TIME_MARKER) {
        return line.to_vec();
    }
    let addition = format!(",\"wallpaper_time\":\"{}\"", mode.as_str());
    splice_state_suffix(line, &addition)
}

/// Injects `"wallpaper_time":"<mode>"` and `"tree_gifts":{...}` into an outgoing `Message::State`
/// JSON line when absent, while staying within `effects_core::ipc::MAX_LINE`.
pub fn inject_state_extensions(line: &[u8], mode: WallpaperTime, gifts: &TreeGifts) -> Vec<u8> {
    if !is_state_line(line) {
        return line.to_vec();
    }
    let has_time = contains_marker(line, WALLPAPER_TIME_MARKER);
    let has_gifts = contains_marker(line, TREE_GIFTS_MARKER);
    if has_time && has_gifts {
        return line.to_vec();
    }

    let mut addition = String::new();
    if !has_time {
        let _ = write!(addition, ",\"wallpaper_time\":\"{}\"", mode.as_str());
    }
    if !has_gifts {
        let _ = write!(
            addition,
            ",\"tree_gifts\":{}",
            format_tree_gifts_json(gifts)
        );
    }
    splice_state_suffix(line, &addition)
}

/// Intercepts complete `\n`-terminated Windows extension command lines before `Server::read` sees
/// them, passing every other line (including overlong or malformed input) through verbatim.
pub struct ExtensionReader<R, F> {
    inner: BufReader<R>,
    on_win: F,
    pending: Vec<u8>,
    pos: usize,
    in_overlong_line: bool,
}

impl<R: Read, F: FnMut(WinCommand)> ExtensionReader<R, F> {
    pub fn new(inner: R, on_win: F) -> Self {
        Self {
            inner: BufReader::new(inner),
            on_win,
            pending: Vec::new(),
            pos: 0,
            in_overlong_line: false,
        }
    }
}

impl<R: Read, F: FnMut(WinCommand)> Read for ExtensionReader<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.pos < self.pending.len() {
                let available = &self.pending[self.pos..];
                let n = available.len().min(buf.len());
                buf[..n].copy_from_slice(&available[..n]);
                self.pos += n;
                if self.pos == self.pending.len() {
                    self.pending.clear();
                    self.pos = 0;
                }
                return Ok(n);
            }

            self.pending.clear();
            self.pos = 0;
            let n = (&mut self.inner)
                .take(MAX_LINE as u64)
                .read_until(b'\n', &mut self.pending)?;
            if n == 0 {
                return Ok(0);
            }

            let complete = self.pending.last() == Some(&b'\n');
            if self.in_overlong_line {
                if complete {
                    self.in_overlong_line = false;
                }
                continue;
            }
            if !complete {
                if n == MAX_LINE {
                    self.in_overlong_line = true;
                }
                continue;
            }

            if let Ok(text) = std::str::from_utf8(&self.pending)
                && let Some(cmd) = parse_win_command(text)
            {
                self.pending.clear();
                (self.on_win)(cmd);
                continue;
            }
        }
    }
}

/// Buffers outgoing IPC bytes up to `\n` and splices the current `WallpaperTime` and `TreeGifts`
/// into `state` lines without unbounded memory growth.
pub struct ExtensionWriter<W> {
    inner: W,
    wallpaper_time: Arc<AtomicU8>,
    tree_gifts: Arc<Mutex<TreeGifts>>,
    line: Vec<u8>,
    bypass: bool,
}

impl<W> ExtensionWriter<W> {
    pub fn new(inner: W, wallpaper_time: Arc<AtomicU8>, tree_gifts: Arc<Mutex<TreeGifts>>) -> Self {
        Self {
            inner,
            wallpaper_time,
            tree_gifts,
            line: Vec::new(),
            bypass: false,
        }
    }

    pub fn into_inner(self) -> W {
        self.inner
    }

    fn current_extensions(&self) -> (WallpaperTime, TreeGifts) {
        let mode = WallpaperTime::from_u8(self.wallpaper_time.load(Acquire));
        let gifts = *self.tree_gifts.lock().unwrap_or_else(|e| e.into_inner());
        (mode, gifts)
    }
}

impl<W: Write> Write for ExtensionWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut rest = buf;
        while !rest.is_empty() {
            if self.bypass {
                if let Some(nl) = rest.iter().position(|&b| b == b'\n') {
                    self.inner.write_all(&rest[..=nl])?;
                    self.bypass = false;
                    rest = &rest[nl + 1..];
                } else {
                    self.inner.write_all(rest)?;
                    break;
                }
                continue;
            }

            if let Some(nl) = rest.iter().position(|&b| b == b'\n') {
                let piece = &rest[..=nl];
                if self.line.is_empty() && piece.len() <= MAX_LINE {
                    let (mode, gifts) = self.current_extensions();
                    let out = inject_state_extensions(piece, mode, &gifts);
                    self.inner.write_all(&out)?;
                } else if self.line.len().saturating_add(piece.len()) <= MAX_LINE {
                    self.line.extend_from_slice(piece);
                    let (mode, gifts) = self.current_extensions();
                    let out = inject_state_extensions(&self.line, mode, &gifts);
                    self.line.clear();
                    self.inner.write_all(&out)?;
                } else {
                    if !self.line.is_empty() {
                        self.inner.write_all(&self.line)?;
                        self.line.clear();
                    }
                    self.inner.write_all(piece)?;
                }
                rest = &rest[nl + 1..];
            } else if self.line.len().saturating_add(rest.len()) > MAX_LINE {
                if !self.line.is_empty() {
                    self.inner.write_all(&self.line)?;
                    self.line.clear();
                }
                self.inner.write_all(rest)?;
                self.bypass = true;
                break;
            } else {
                self.line.extend_from_slice(rest);
                break;
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(windows)]
pub use pipe::{Listener, listen, listen_at, listen_ext, listen_ext_at};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::Existing;

    #[test]
    fn pipe_name_and_sddl_include_only_valid_sids() {
        let sid = "S-1-5-21-3623811015-3361044348-30300820-1013";
        assert_eq!(
            pipe_name(sid).as_deref(),
            Some(r"\\.\pipe\Mistle-S-1-5-21-3623811015-3361044348-30300820-1013")
        );
        assert_eq!(
            owner_only_sddl(sid).as_deref(),
            Some("D:P(A;;GA;;;S-1-5-21-3623811015-3361044348-30300820-1013)")
        );
        assert_eq!(
            Existing {
                user_sid: sid.to_owned()
            }
            .pipe_name(),
            pipe_name(sid)
        );
        for bad in ["", "S-1-5-21\\bad", "S-1-5-21)(A;;GA;;;WD)", "not-a-sid"] {
            assert_eq!(pipe_name(bad), None, "{bad:?}");
            assert_eq!(owner_only_sddl(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn pipe_name_validation_rejects_non_pipe_nested_and_overlong_names() {
        assert!(is_valid_pipe_name(r"\\.\pipe\Mistle-S-1-5-18"));
        assert!(!is_valid_pipe_name(r"\\.\pipe\"));
        assert!(!is_valid_pipe_name(r"\\server\pipe\Mistle"));
        assert!(!is_valid_pipe_name(r"\\.\pipe\nested\name"));
        assert!(!is_valid_pipe_name("\\\\.\\pipe\\nul\0byte"));
        let too_long = format!(r"\\.\pipe\{}", "a".repeat(250));
        assert!(!is_valid_pipe_name(&too_long));
    }

    #[test]
    fn parse_win_command_handles_key_orders_whitespace_and_rejects_non_matching_lines() {
        use crate::scene::tree::TreeGift;

        assert_eq!(
            parse_win_command(r#"{"type":"set_wallpaper_time","time":"auto"}"#),
            Some(WinCommand::SetWallpaperTime(WallpaperTime::Auto))
        );
        assert_eq!(
            parse_win_command(
                "  { \"time\" \t : \"day\" , \n \"type\" : \"set_wallpaper_time\" } \r\n"
            ),
            Some(WinCommand::SetWallpaperTime(WallpaperTime::Day))
        );
        assert_eq!(
            parse_win_command(r#"{"type":"set_wallpaper_time","time":"night"}"#),
            Some(WinCommand::SetWallpaperTime(WallpaperTime::Night))
        );

        let custom_gifts = TreeGifts::new(
            true,
            &[
                TreeGift { style: 1, x: 16.5 },
                TreeGift { style: 3, x: 112.0 },
            ],
        );
        assert_eq!(
            parse_win_command(
                r#"{"type":"set_tree_gifts","gifts":{"enabled":true,"items":[{"style":1,"x":16.5},{"style":3,"x":112}]}}"#
            ),
            Some(WinCommand::SetTreeGifts(custom_gifts))
        );
        assert_eq!(
            parse_win_command(
                " { \"gifts\" : { \"items\" : [ ] , \"enabled\" : false } , \"type\" : \"set_tree_gifts\" } \r\n"
            ),
            Some(WinCommand::SetTreeGifts(TreeGifts::new(false, &[])))
        );

        for ignored in [
            "",
            "{}",
            "not json",
            r#"{"type":"set_paused","paused":true}"#,
            r#"{"type":"set_density","name":"Heavy"}"#,
            r#"{"type":"refresh"}"#,
            r#"{"type":"set_wallpaper_time"}"#,
            r#"{"type":"set_wallpaper_time","time":"dusk"}"#,
            r#"{"type":"set_wallpaper_time","time":1}"#,
            r#"{"type":"set_wallpaper_time","time":null}"#,
            r#"{"type":"set_wallpaper_time","time":"day","time":"night"}"#,
            r#"{"type":"set_wallpaper_time","time":"day","gifts":{"enabled":true,"items":[]}}"#,
            r#"{"type":"set_wallpaper_time","time":"day",}"#,
            r#"{"type":"set_wallpaper_time","time":"day"} extra"#,
            r#"{"type":"set_tree_gifts"}"#,
            r#"{"type":"set_tree_gifts","gifts":null}"#,
            r#"{"type":"set_tree_gifts","gifts":{"enabled":true,"items":[{"style":9,"x":10}]}}"#,
            r#"{"type":"set_tree_gifts","gifts":{"enabled":true,"items":[]},"time":"day"}"#,
            r#"{"type":"set_tree_gifts","gifts":{"enabled":true,"items":[]},"extra":"x"}"#,
        ] {
            assert_eq!(parse_win_command(ignored), None, "{ignored}");
        }
    }

    #[test]
    fn inject_wallpaper_time_splices_state_lines_only_and_enforces_max_line() {
        assert_eq!(
            inject_wallpaper_time(
                b"{\"type\":\"state\",\"version\":3}\n",
                WallpaperTime::Night
            ),
            b"{\"type\":\"state\",\"version\":3,\"wallpaper_time\":\"night\"}\n"
        );
        assert_eq!(
            inject_wallpaper_time(b"{\"type\":\"state\"}\n", WallpaperTime::Day),
            b"{\"type\":\"state\",\"wallpaper_time\":\"day\"}\n"
        );

        // Error lines, already-tagged lines, and non-newline-terminated lines stay untouched.
        let err_line = b"{\"type\":\"error\",\"message\":\"bad\"}\n";
        assert_eq!(
            inject_wallpaper_time(err_line, WallpaperTime::Night),
            err_line
        );
        let tagged = b"{\"type\":\"state\",\"wallpaper_time\":\"auto\"}\n";
        assert_eq!(inject_wallpaper_time(tagged, WallpaperTime::Day), tagged);
        let no_nl = b"{\"type\":\"state\",\"version\":3}";
        assert_eq!(inject_wallpaper_time(no_nl, WallpaperTime::Day), no_nl);

        // MAX_LINE boundary: exact fit injects; one byte over stays untouched.
        let addition_len = r#","wallpaper_time":"night""#.len();
        let prefix = b"{\"type\":\"state\",\"pad\":\"";
        let suffix = b"\"}\n";
        let exact_pad = MAX_LINE - prefix.len() - suffix.len() - addition_len;
        let mut exact = Vec::new();
        exact.extend_from_slice(prefix);
        exact.extend(std::iter::repeat_n(b'a', exact_pad));
        exact.extend_from_slice(suffix);
        let injected = inject_wallpaper_time(&exact, WallpaperTime::Night);
        assert_eq!(injected.len(), MAX_LINE);
        assert!(injected.ends_with(b"\",\"wallpaper_time\":\"night\"}\n"));

        let mut over = Vec::new();
        over.extend_from_slice(prefix);
        over.extend(std::iter::repeat_n(b'a', exact_pad + 1));
        over.extend_from_slice(suffix);
        assert_eq!(inject_wallpaper_time(&over, WallpaperTime::Night), over);
    }

    #[test]
    fn inject_state_extensions_splices_both_fields_and_enforces_max_line() {
        let gifts = TreeGifts::default();
        let gifts_json = format_tree_gifts_json(&gifts);
        assert_eq!(
            inject_state_extensions(
                b"{\"type\":\"state\",\"version\":3}\n",
                WallpaperTime::Night,
                &gifts
            ),
            format!(
                "{{\"type\":\"state\",\"version\":3,\"wallpaper_time\":\"night\",\"tree_gifts\":{gifts_json}}}\n"
            )
            .into_bytes()
        );
        assert_eq!(
            inject_state_extensions(b"{\"type\":\"state\"}\n", WallpaperTime::Day, &gifts),
            format!(
                "{{\"type\":\"state\",\"wallpaper_time\":\"day\",\"tree_gifts\":{gifts_json}}}\n"
            )
            .into_bytes()
        );

        // Only missing fields are spliced.
        let with_time = b"{\"type\":\"state\",\"wallpaper_time\":\"auto\"}\n";
        assert_eq!(
            inject_state_extensions(with_time, WallpaperTime::Day, &gifts),
            format!(
                "{{\"type\":\"state\",\"wallpaper_time\":\"auto\",\"tree_gifts\":{gifts_json}}}\n"
            )
            .into_bytes()
        );
        let with_gifts = b"{\"type\":\"state\",\"tree_gifts\":{\"enabled\":false,\"items\":[]}}\n";
        assert_eq!(
            inject_state_extensions(with_gifts, WallpaperTime::Day, &gifts),
            b"{\"type\":\"state\",\"tree_gifts\":{\"enabled\":false,\"items\":[]},\"wallpaper_time\":\"day\"}\n"
        );
        let with_both =
            b"{\"type\":\"state\",\"wallpaper_time\":\"auto\",\"tree_gifts\":{\"enabled\":false,\"items\":[]}}\n";
        assert_eq!(
            inject_state_extensions(with_both, WallpaperTime::Day, &gifts),
            with_both
        );

        let err_line = b"{\"type\":\"error\",\"message\":\"bad\"}\n";
        assert_eq!(
            inject_state_extensions(err_line, WallpaperTime::Night, &gifts),
            err_line
        );

        // MAX_LINE boundary: exact fit injects; one byte over stays untouched.
        let addition = format!(",\"wallpaper_time\":\"night\",\"tree_gifts\":{gifts_json}");
        let prefix = b"{\"type\":\"state\",\"pad\":\"";
        let suffix = b"\"}\n";
        let exact_pad = MAX_LINE - prefix.len() - suffix.len() - addition.len();
        let mut exact = Vec::new();
        exact.extend_from_slice(prefix);
        exact.extend(std::iter::repeat_n(b'a', exact_pad));
        exact.extend_from_slice(suffix);
        let injected = inject_state_extensions(&exact, WallpaperTime::Night, &gifts);
        assert_eq!(injected.len(), MAX_LINE);
        assert!(injected.ends_with(format!("\"{addition}}}\n").as_bytes()));

        let mut over = Vec::new();
        over.extend_from_slice(prefix);
        over.extend(std::iter::repeat_n(b'a', exact_pad + 1));
        over.extend_from_slice(suffix);
        assert_eq!(
            inject_state_extensions(&over, WallpaperTime::Night, &gifts),
            over
        );
    }

    #[test]
    fn extension_reader_intercepts_win_commands_and_preserves_other_lines_verbatim() {
        use crate::scene::tree::TreeGift;

        let input = concat!(
            "{\"type\":\"set_wallpaper_time\",\"time\":\"night\"}\n",
            "{\"type\":\"set_tree_gifts\",\"gifts\":{\"enabled\":true,\"items\":[{\"style\":2,\"x\":24.5}]}}\n",
            "{\"type\":\"set_paused\",\"paused\":true}\n",
            "{\"type\":\"set_wallpaper_time\",\"time\":\"bad\"}\n",
            "{\"type\":\"set_tree_gifts\",\"gifts\":{\"enabled\":true,\"items\":[{\"style\":9,\"x\":10}]}}\n",
            "{\"time\":\"day\",\"type\":\"set_wallpaper_time\"}\n",
            "not json\n",
        );
        let mut seen = Vec::new();
        let mut reader = ExtensionReader::new(io::Cursor::new(input.as_bytes()), |cmd| {
            seen.push(cmd);
        });
        let mut passthrough = Vec::new();
        let mut chunk = [0u8; 7];
        loop {
            let n = reader.read(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            passthrough.extend_from_slice(&chunk[..n]);
        }
        assert_eq!(
            seen,
            vec![
                WinCommand::SetWallpaperTime(WallpaperTime::Night),
                WinCommand::SetTreeGifts(TreeGifts::new(true, &[TreeGift { style: 2, x: 24.5 }])),
                WinCommand::SetWallpaperTime(WallpaperTime::Day),
            ]
        );
        assert_eq!(
            String::from_utf8(passthrough).unwrap(),
            concat!(
                "{\"type\":\"set_paused\",\"paused\":true}\n",
                "{\"type\":\"set_wallpaper_time\",\"time\":\"bad\"}\n",
                "{\"type\":\"set_tree_gifts\",\"gifts\":{\"enabled\":true,\"items\":[{\"style\":9,\"x\":10}]}}\n",
                "not json\n",
            )
        );

        // Overlong line passes through verbatim without misinterpreting its tail as a command.
        let mut overlong = vec![b' '; MAX_LINE];
        overlong.extend_from_slice(b"{\"type\":\"set_wallpaper_time\",\"time\":\"night\"}\n");
        let mut overlong_seen = Vec::new();
        let mut overlong_reader = ExtensionReader::new(io::Cursor::new(overlong.clone()), |cmd| {
            overlong_seen.push(cmd);
        });
        let mut read_back = Vec::new();
        overlong_reader.read_to_end(&mut read_back).unwrap();
        assert!(overlong_seen.is_empty());
        assert_eq!(read_back, overlong);
    }

    #[test]
    fn extension_writer_injects_current_mode_across_chunks_and_bypasses_overlong_writes() {
        use std::sync::atomic::Ordering::Release;

        use crate::scene::tree::TreeGift;

        let mode = Arc::new(AtomicU8::new(WallpaperTime::Day.as_u8()));
        let gifts = Arc::new(Mutex::new(TreeGifts::default()));
        let default_gifts_json = format_tree_gifts_json(&TreeGifts::default());
        let mut writer =
            ExtensionWriter::new(Vec::<u8>::new(), Arc::clone(&mode), Arc::clone(&gifts));

        // Split one State line across two writes.
        writer.write_all(b"{\"type\":\"state\",").unwrap();
        assert!(writer.inner.is_empty());
        writer.write_all(b"\"version\":3}\n").unwrap();

        // Update both extensions and send an Error line + another State line in one write.
        let updated_gifts = TreeGifts::new(false, &[TreeGift { style: 1, x: 50.0 }]);
        let updated_gifts_json = format_tree_gifts_json(&updated_gifts);
        mode.store(WallpaperTime::Night.as_u8(), Release);
        *gifts.lock().unwrap() = updated_gifts;
        writer
            .write_all(b"{\"type\":\"error\",\"message\":\"x\"}\n{\"type\":\"state\"}\n")
            .unwrap();

        // Overlong write without newline flushes directly without unbounded buffering.
        let big = vec![b'z'; MAX_LINE + 16];
        writer.write_all(&big).unwrap();
        writer.write_all(b"\n").unwrap();
        writer.flush().unwrap();

        let out = writer.into_inner();
        let mut expected = Vec::new();
        expected.extend_from_slice(
            format!(
                "{{\"type\":\"state\",\"version\":3,\"wallpaper_time\":\"day\",\"tree_gifts\":{default_gifts_json}}}\n"
            )
            .as_bytes(),
        );
        expected.extend_from_slice(b"{\"type\":\"error\",\"message\":\"x\"}\n");
        expected.extend_from_slice(
            format!(
                "{{\"type\":\"state\",\"wallpaper_time\":\"night\",\"tree_gifts\":{updated_gifts_json}}}\n"
            )
            .as_bytes(),
        );
        expected.extend_from_slice(&big);
        expected.push(b'\n');
        assert_eq!(out, expected);
    }
}
