//! Bridge messages between the Rust host and the WebView2 UI, plus agent wire framing.

use effects_core::ipc::{self, Command, Message};
use serde::{Deserialize, Serialize};

/// Protocol version spoken with the Mistle agent.
pub const PROTOCOL_VERSION: u32 = ipc::VERSION;

/// Maximum JSON-line length on the agent named pipe, trailing newline included.
pub const MAX_LINE: usize = ipc::MAX_LINE;

/// Preview filenames for one wallpaper scene, served from `https://wallpapers.mistle.local/<file>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WallpaperPreviewInfo {
    pub scene: String,
    pub day_file: String,
    pub night_file: String,
    pub width: u32,
    pub height: u32,
}

/// Current state of the named-pipe connection to `Mistle.exe`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectionStatus {
    Connecting,
    NotRunning,
    Connected,
    VersionMismatch { agent_version: u32 },
}

/// Window sizing mode requested by the WebView2 UI (for expanded or fullscreen wallpaper preview).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewMode {
    Normal,
    Expanded,
    Fullscreen,
}

/// Wallpaper time-of-day lock mode (Windows-only agent extension).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WallpaperTime {
    #[default]
    Auto,
    Day,
    Night,
}

/// Maximum number of gift boxes allowed under the Christmas tree.
pub const MAX_TREE_GIFTS: usize = 6;

/// Minimum normalized horizontal offset for a gift box in tree SVG coordinates.
pub const MIN_TREE_GIFT_X: f32 = -12.0;

/// Maximum normalized horizontal offset for a gift box in tree SVG coordinates.
pub const MAX_TREE_GIFT_X: f32 = 142.0;

/// One gift box placed beneath the Christmas tree (Windows-only agent extension).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeGift {
    pub style: u8,
    pub x: f32,
}

/// Customizable gift-box layout beneath the Christmas tree (Windows-only agent extension).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeGifts {
    pub enabled: bool,
    pub items: Vec<TreeGift>,
}

impl Default for TreeGifts {
    fn default() -> Self {
        Self {
            enabled: true,
            items: vec![
                TreeGift { style: 2, x: 16.0 },
                TreeGift { style: 3, x: 34.0 },
                TreeGift { style: 1, x: 112.0 },
            ],
        }
    }
}

impl TreeGifts {
    /// Returns a sanitized copy keeping at most `MAX_TREE_GIFTS` valid items (`style` in `1..=3`,
    /// finite `x` clamped to `MIN_TREE_GIFT_X..=MAX_TREE_GIFT_X` and rounded to 1 decimal place).
    pub fn sanitized(&self) -> Self {
        let items = self
            .items
            .iter()
            .filter(|item| (1..=3).contains(&item.style) && item.x.is_finite())
            .take(MAX_TREE_GIFTS)
            .map(|item| {
                let clamped = item.x.clamp(MIN_TREE_GIFT_X, MAX_TREE_GIFT_X);
                let rounded = (clamped * 10.0).round() / 10.0;
                let x = if rounded == 0.0 { 0.0 } else { rounded };
                TreeGift {
                    style: item.style,
                    x,
                }
            })
            .collect();
        Self {
            enabled: self.enabled,
            items,
        }
    }
}

/// Messages posted from the Rust host into the WebView2 frontend (`PostWebMessageAsJson`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostToUi {
    Connection {
        status: ConnectionStatus,
        protocol_version: u32,
    },
    AgentMessage {
        message: Box<Message>,
    },
    WallpaperTime {
        time: WallpaperTime,
    },
    TreeGifts {
        gifts: TreeGifts,
    },
    HostInfo {
        app_version: String,
        tour_completed: bool,
        start_tour: bool,
        dark_mode: bool,
        high_contrast: bool,
        reduce_motion: bool,
        #[serde(default)]
        can_start_agent: bool,
        wallpapers_available: Vec<WallpaperPreviewInfo>,
    },
    WindowVisibility {
        visible: bool,
    },
    ClipboardText {
        request_id: u64,
        text: Option<String>,
    },
    ExportProgress {
        job_id: u64,
        fraction: f32,
    },
    ExportDone {
        job_id: u64,
        ok: bool,
        cancelled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    ActionResult {
        request_id: u64,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
}

/// Messages posted from the WebView2 frontend into the Rust host (`window.chrome.webview.postMessage`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiToHost {
    Ready,
    CloseWindow,
    SendCommand {
        command: Command,
    },
    SetWallpaperTime {
        time: WallpaperTime,
    },
    SetTreeGifts {
        gifts: TreeGifts,
    },
    Reconnect,
    StartAgent {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
    SetTourCompleted {
        completed: bool,
    },
    SetPreviewMode {
        mode: PreviewMode,
    },
    OpenStartupSettings {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
    ShowCrashReport {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
        report_ms: u64,
    },
    CopyCrashReport {
        request_id: u64,
        report_ms: u64,
    },
    CopyText {
        request_id: u64,
        text: String,
    },
    ReadClipboardText {
        request_id: u64,
    },
    CopyPng {
        request_id: u64,
        png_base64: String,
    },
    SavePng {
        request_id: u64,
        suggested_name: String,
        png_base64: String,
    },
    OpenLastSavedPostcard {
        request_id: u64,
    },
    ShowLastSavedPostcard {
        request_id: u64,
    },
    BeginMp4Export {
        job_id: u64,
        width: u32,
        height: u32,
        fps: u32,
        total_frames: u32,
        suggested_name: String,
    },
    PushMp4Frame {
        job_id: u64,
        frame_index: u32,
        rgba_base64: String,
    },
    PushMp4FrameSlot {
        job_id: u64,
        frame_index: u32,
        slot: u32,
    },
    FinishMp4Export {
        job_id: u64,
    },
    CancelMp4Export {
        job_id: u64,
    },
}

/// Failure when framing or decoding a JSON line exchanged with the agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineError {
    TooLong,
    VersionMismatch { agent_version: u32 },
    Invalid(String),
}

#[derive(Deserialize)]
struct EnvelopePeek<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(default)]
    version: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct WallpaperTimePeek {
    #[serde(default)]
    wallpaper_time: Option<WallpaperTime>,
}

#[derive(Serialize)]
struct SetWallpaperTimeWire {
    #[serde(rename = "type")]
    kind: &'static str,
    time: WallpaperTime,
}

#[derive(Deserialize)]
struct TreeGiftsPeek {
    #[serde(default)]
    tree_gifts: Option<TreeGifts>,
}

#[derive(Serialize)]
struct SetTreeGiftsWire {
    #[serde(rename = "type")]
    kind: &'static str,
    gifts: TreeGifts,
}

/// Extracts the Windows-only `"wallpaper_time"` field from an agent JSON line (without `\n`),
/// returning `None` if absent or unparseable.
pub fn peek_wallpaper_time(line: &[u8]) -> Option<WallpaperTime> {
    let trimmed = line.strip_suffix(b"\r").unwrap_or(line);
    serde_json::from_slice::<WallpaperTimePeek>(trimmed)
        .ok()
        .and_then(|peek| peek.wallpaper_time)
}

/// Serializes the Windows-only `set_wallpaper_time` command as a `\n`-terminated JSON line
/// within `MAX_LINE`.
pub fn format_set_wallpaper_time_line(time: WallpaperTime) -> Result<Vec<u8>, LineError> {
    let payload = SetWallpaperTimeWire {
        kind: "set_wallpaper_time",
        time,
    };
    let mut bytes = serde_json::to_vec(&payload).map_err(|e| LineError::Invalid(e.to_string()))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_LINE {
        return Err(LineError::TooLong);
    }
    Ok(bytes)
}

/// Extracts the Windows-only `"tree_gifts"` field from an agent JSON line (without `\n`),
/// returning `None` if absent or unparseable, and sanitizing valid payloads.
pub fn peek_tree_gifts(line: &[u8]) -> Option<TreeGifts> {
    let trimmed = line.strip_suffix(b"\r").unwrap_or(line);
    serde_json::from_slice::<TreeGiftsPeek>(trimmed)
        .ok()
        .and_then(|peek| peek.tree_gifts)
        .map(|gifts| gifts.sanitized())
}

/// Serializes the Windows-only `set_tree_gifts` command as a `\n`-terminated JSON line
/// within `MAX_LINE`, sanitizing `gifts` before encoding.
pub fn format_set_tree_gifts_line(gifts: &TreeGifts) -> Result<Vec<u8>, LineError> {
    let payload = SetTreeGiftsWire {
        kind: "set_tree_gifts",
        gifts: gifts.sanitized(),
    };
    let mut bytes = serde_json::to_vec(&payload).map_err(|e| LineError::Invalid(e.to_string()))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_LINE {
        return Err(LineError::TooLong);
    }
    Ok(bytes)
}

/// Parses one agent-to-Home JSON line (without trailing `\n`), checking line length and protocol
/// version before full `State` deserialization so newer/older incompatible agents report
/// `VersionMismatch` even when their state schema differs.
pub fn parse_agent_line(line: &[u8]) -> Result<Message, LineError> {
    // `MAX_LINE` includes the trailing newline, so the payload must be strictly shorter.
    if line.len() >= MAX_LINE {
        return Err(LineError::TooLong);
    }
    let trimmed = line.strip_suffix(b"\r").unwrap_or(line);
    let peek: EnvelopePeek<'_> =
        serde_json::from_slice(trimmed).map_err(|e| LineError::Invalid(e.to_string()))?;
    if peek.kind == "state" {
        let Some(raw_version) = peek.version.and_then(|v| v.as_u64()) else {
            return Err(LineError::Invalid("missing or non-integer version".into()));
        };
        let Ok(version) = u32::try_from(raw_version) else {
            return Err(LineError::Invalid("version out of u32 range".into()));
        };
        if version == 0 {
            return Err(LineError::Invalid("version must be positive".into()));
        }
        if version != PROTOCOL_VERSION {
            return Err(LineError::VersionMismatch {
                agent_version: version,
            });
        }
    }
    serde_json::from_slice(trimmed).map_err(|e| LineError::Invalid(e.to_string()))
}

/// Serializes one Home-to-agent `Command` as a `\n`-terminated JSON line within `MAX_LINE`.
pub fn format_command_line(command: &Command) -> Result<Vec<u8>, LineError> {
    let mut bytes = serde_json::to_vec(command).map_err(|e| LineError::Invalid(e.to_string()))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_LINE {
        return Err(LineError::TooLong);
    }
    Ok(bytes)
}

/// Parses a `UiToHost` message coming from WebView2 `WebMessageReceived`.
pub fn parse_ui_message(json: &str) -> Result<UiToHost, String> {
    serde_json::from_str(json).map_err(|e| format!("invalid UI message: {e}"))
}

/// Decodes a raw `WebMessageAsJson` payload from WebView2, accepting both native JS objects
/// (`postMessage({ type: "ready" })`) and JSON-encoded strings (`postMessage(JSON.stringify(...))`).
pub fn decode_webview_message(raw_json: &str) -> Result<UiToHost, String> {
    match parse_ui_message(raw_json) {
        Ok(msg) => Ok(msg),
        Err(first_err) => {
            if let Ok(inner) = serde_json::from_str::<String>(raw_json) {
                parse_ui_message(&inner)
            } else {
                Err(first_err)
            }
        }
    }
}

/// Serializes a `HostToUi` message for WebView2 `PostWebMessageAsJson`.
pub fn serialize_host_message(message: &HostToUi) -> Result<String, String> {
    serde_json::to_string(message).map_err(|e| format!("serialize host message: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROTOCOL_EXAMPLES: &str = include_str!("../../effects-core/protocol.jsonl");

    fn protocol_lines() -> impl Iterator<Item = (&'static str, serde_json::Value)> {
        PROTOCOL_EXAMPLES
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with("//"))
            .map(|l| {
                let value: serde_json::Value = serde_json::from_str(l).expect("example is JSON");
                (l, value)
            })
    }

    #[test]
    fn every_protocol_jsonl_line_round_trips_through_bridge_messages() {
        let mut command_count = 0usize;
        let mut message_count = 0usize;

        for (line, value) in protocol_lines() {
            let kind = value["type"].as_str().expect("type");
            if kind == "state" || kind == "error" {
                let parsed = parse_agent_line(line.as_bytes()).expect(line);
                let host = HostToUi::AgentMessage {
                    message: Box::new(parsed.clone()),
                };
                let encoded = serialize_host_message(&host).expect("serialize HostToUi");
                let decoded: HostToUi = serde_json::from_str(&encoded).expect("decode HostToUi");
                assert_eq!(decoded, host, "{line}");
                let HostToUi::AgentMessage { message } = decoded else {
                    unreachable!();
                };
                assert_eq!(serde_json::to_value(*message).unwrap(), value, "{line}");
                message_count += 1;
            } else {
                let command = Command::parse(line).expect(line);
                let ui_json = serde_json::json!({
                    "type": "send_command",
                    "command": value,
                })
                .to_string();
                let ui = parse_ui_message(&ui_json).expect(line);
                assert_eq!(
                    ui,
                    UiToHost::SendCommand {
                        command: command.clone()
                    },
                    "{line}"
                );
                let wire = format_command_line(&command).expect(line);
                assert!(wire.ends_with(b"\n"));
                assert!(wire.len() <= MAX_LINE);
                let back: serde_json::Value =
                    serde_json::from_slice(&wire[..wire.len() - 1]).unwrap();
                assert_eq!(back, value, "{line}");
                command_count += 1;
            }
        }

        assert!(
            command_count >= 45,
            "expected all commands in protocol.jsonl"
        );
        assert!(message_count >= 4, "expected state and error examples");
    }

    #[test]
    fn detects_version_mismatch_even_when_payload_differs_from_v3() {
        let future = br#"{"type":"state","version":4,"completely_new_schema":true}"#;
        assert_eq!(
            parse_agent_line(future),
            Err(LineError::VersionMismatch { agent_version: 4 })
        );

        let older = br#"{"type":"state","version":2,"old_field":1}"#;
        assert_eq!(
            parse_agent_line(older),
            Err(LineError::VersionMismatch { agent_version: 2 })
        );

        let zero = br#"{"type":"state","version":0}"#;
        assert!(matches!(parse_agent_line(zero), Err(LineError::Invalid(_))));
    }

    #[test]
    fn rejects_overlong_agent_and_command_lines() {
        let too_long = vec![b' '; MAX_LINE];
        assert_eq!(parse_agent_line(&too_long), Err(LineError::TooLong));

        let huge_command = Command::SetDensity {
            name: "x".repeat(MAX_LINE),
        };
        assert_eq!(format_command_line(&huge_command), Err(LineError::TooLong));
    }

    #[test]
    fn bridge_enums_round_trip_all_variants() {
        let host_samples = [
            HostToUi::Connection {
                status: ConnectionStatus::Connecting,
                protocol_version: PROTOCOL_VERSION,
            },
            HostToUi::Connection {
                status: ConnectionStatus::NotRunning,
                protocol_version: PROTOCOL_VERSION,
            },
            HostToUi::Connection {
                status: ConnectionStatus::Connected,
                protocol_version: PROTOCOL_VERSION,
            },
            HostToUi::Connection {
                status: ConnectionStatus::VersionMismatch { agent_version: 9 },
                protocol_version: PROTOCOL_VERSION,
            },
            HostToUi::WallpaperTime {
                time: WallpaperTime::Auto,
            },
            HostToUi::WallpaperTime {
                time: WallpaperTime::Day,
            },
            HostToUi::WallpaperTime {
                time: WallpaperTime::Night,
            },
            HostToUi::TreeGifts {
                gifts: TreeGifts::default(),
            },
            HostToUi::TreeGifts {
                gifts: TreeGifts {
                    enabled: false,
                    items: Vec::new(),
                },
            },
            HostToUi::HostInfo {
                app_version: "1.2.3 (1.2.3.0)".into(),
                tour_completed: false,
                start_tour: true,
                dark_mode: true,
                high_contrast: false,
                reduce_motion: true,
                can_start_agent: true,
                wallpapers_available: vec![WallpaperPreviewInfo {
                    scene: "aurora-fjord".into(),
                    day_file: "aurora-fjord-3840x2160-1.jpg".into(),
                    night_file: "aurora-fjord-3840x2160-3.jpg".into(),
                    width: 3840,
                    height: 2160,
                }],
            },
            HostToUi::WindowVisibility { visible: false },
            HostToUi::ClipboardText {
                request_id: 7,
                text: Some("MIST-5J42-FP43-GRN1-22HN".into()),
            },
            HostToUi::ExportProgress {
                job_id: 1,
                fraction: 0.5,
            },
            HostToUi::ExportDone {
                job_id: 1,
                ok: true,
                cancelled: false,
                error: None,
            },
            HostToUi::ActionResult {
                request_id: 3,
                ok: false,
                error: Some("The report is no longer available.".into()),
            },
        ];

        for msg in host_samples {
            let json = serialize_host_message(&msg).unwrap();
            let back: HostToUi = serde_json::from_str(&json).unwrap();
            assert_eq!(back, msg);
        }

        let ui_samples = [
            r#"{"type":"ready"}"#,
            r#"{"type":"close_window"}"#,
            r#"{"type":"set_wallpaper_time","time":"auto"}"#,
            r#"{"type":"set_wallpaper_time","time":"day"}"#,
            r#"{"type":"set_wallpaper_time","time":"night"}"#,
            r#"{"type":"set_tree_gifts","gifts":{"enabled":true,"items":[{"style":2,"x":16.0},{"style":3,"x":34.0},{"style":1,"x":112.0}]}}"#,
            r#"{"type":"set_tree_gifts","gifts":{"enabled":false,"items":[]}}"#,
            r#"{"type":"reconnect"}"#,
            r#"{"type":"start_agent"}"#,
            r#"{"type":"start_agent","request_id":9}"#,
            r#"{"type":"set_tour_completed","completed":true}"#,
            r#"{"type":"set_preview_mode","mode":"normal"}"#,
            r#"{"type":"set_preview_mode","mode":"expanded"}"#,
            r#"{"type":"set_preview_mode","mode":"fullscreen"}"#,
            r#"{"type":"open_startup_settings"}"#,
            r#"{"type":"show_crash_report","report_ms":1797345000000}"#,
            r#"{"type":"copy_crash_report","request_id":1,"report_ms":1797345000000}"#,
            r#"{"type":"copy_text","request_id":2,"text":"hello"}"#,
            r#"{"type":"read_clipboard_text","request_id":3}"#,
            r#"{"type":"copy_png","request_id":4,"png_base64":"AAAA"}"#,
            r#"{"type":"save_png","request_id":5,"suggested_name":"Postcard.png","png_base64":"AAAA"}"#,
            r#"{"type":"open_last_saved_postcard","request_id":6}"#,
            r#"{"type":"show_last_saved_postcard","request_id":7}"#,
            r#"{"type":"begin_mp4_export","job_id":10,"width":2560,"height":1440,"fps":30,"total_frames":180,"suggested_name":"Postcard.mp4"}"#,
            r#"{"type":"push_mp4_frame","job_id":10,"frame_index":0,"rgba_base64":"AAAA"}"#,
            r#"{"type":"push_mp4_frame_slot","job_id":10,"frame_index":0,"slot":0}"#,
            r#"{"type":"finish_mp4_export","job_id":10}"#,
            r#"{"type":"cancel_mp4_export","job_id":10}"#,
        ];

        for raw in ui_samples {
            let parsed = parse_ui_message(raw).expect(raw);
            let encoded = serde_json::to_string(&parsed).unwrap();
            let reparsed = parse_ui_message(&encoded).unwrap();
            assert_eq!(reparsed, parsed, "{raw}");
            // WebView2 `postMessage(JSON.stringify(obj))` arrives as a JSON-encoded string.
            let stringified = serde_json::to_string(&encoded).unwrap();
            assert_eq!(
                decode_webview_message(&stringified).unwrap(),
                parsed,
                "{raw}"
            );
            assert_eq!(decode_webview_message(&encoded).unwrap(), parsed, "{raw}");
        }
    }

    fn collect_ui_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read ui dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                collect_ui_files(&path, out);
            } else {
                out.push(path);
            }
        }
    }

    fn extract_urls(text: &str) -> Vec<String> {
        let mut urls = Vec::new();
        for prefix in ["http://", "https://"] {
            let mut offset = 0;
            while let Some(pos) = text[offset..].find(prefix) {
                let start = offset + pos;
                let end = text[start..]
                    .find(|c: char| {
                        c.is_whitespace() || matches!(c, '"' | '\'' | ')' | '>' | '<' | ';' | ',')
                    })
                    .map_or(text.len(), |rel| start + rel);
                urls.push(text[start..end].to_owned());
                offset = end;
            }
        }
        urls
    }

    fn extract_double_quoted_type_values(text: &str) -> Vec<String> {
        let mut values = Vec::new();
        let needle = "type: \"";
        let mut offset = 0;
        while let Some(pos) = text[offset..].find(needle) {
            let start = offset + pos + needle.len();
            if let Some(end_rel) = text[start..].find('"') {
                values.push(text[start..start + end_rel].to_owned());
                offset = start + end_rel + 1;
            } else {
                break;
            }
        }
        values
    }

    #[test]
    fn ui_assets_exist_resolve_local_imports_and_are_strictly_offline() {
        let ui_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        for required in [
            "index.html",
            "styles.css",
            "app.js",
            "js/bridge.js",
            "js/constants.js",
            "js/assets.js",
            "js/dom.js",
            "js/tree-render.js",
            "js/postcard-render.js",
            "js/aurora-gl.js",
            "js/views/tour.js",
            "js/views/snow-tab.js",
            "js/views/objects-tab.js",
            "js/views/wallpaper-tab.js",
            "js/views/general-tab.js",
            "js/views/removal-modal.js",
        ] {
            let path = ui_dir.join(required);
            assert!(
                path.is_file(),
                "missing required UI asset: {}",
                path.display()
            );
            let meta = std::fs::metadata(&path).expect("metadata");
            assert!(meta.len() > 0, "empty UI asset: {}", path.display());
        }

        let mut all_files = Vec::new();
        collect_ui_files(&ui_dir, &mut all_files);
        all_files.sort();
        assert!(!all_files.is_empty());

        let allowed_prefixes = [
            "https://home.mistle.local",
            "https://art.mistle.local",
            "https://wallpapers.mistle.local",
        ];

        for file in &all_files {
            let text = std::fs::read_to_string(file).expect("read UI asset as UTF-8");
            for url in extract_urls(&text) {
                let is_svg_ns = url == "http://www.w3.org/2000/svg";
                let is_allowed_host = allowed_prefixes.iter().any(|p| url.starts_with(p));
                assert!(
                    is_svg_ns || is_allowed_host,
                    "disallowed external URL '{url}' in {}",
                    file.display()
                );
            }

            if file.extension().and_then(|e| e.to_str()) == Some("js") {
                let parent = file.parent().expect("parent dir");
                let mut offset = 0;
                while let Some(pos) = text[offset..].find(" from \"") {
                    let start = offset + pos + " from \"".len();
                    let Some(end_rel) = text[start..].find('"') else {
                        break;
                    };
                    let spec = &text[start..start + end_rel];
                    assert!(
                        spec.starts_with("./") || spec.starts_with("../"),
                        "non-relative ES module import '{spec}' in {}",
                        file.display()
                    );
                    let resolved = parent.join(spec);
                    assert!(
                        resolved.is_file(),
                        "broken ES module import '{spec}' in {} -> {}",
                        file.display(),
                        resolved.display()
                    );
                    offset = start + end_rel + 1;
                }
            }
        }
    }

    #[test]
    fn js_bridge_ui_to_host_and_agent_commands_match_protocol() {
        let ui_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        let bridge_src = std::fs::read_to_string(ui_dir.join("js/bridge.js")).expect("bridge.js");

        // Every `type: "..."` emitted by bridge.js must correspond to a real `UiToHost` variant.
        let bridge_types: std::collections::BTreeSet<String> =
            extract_double_quoted_type_values(&bridge_src)
                .into_iter()
                .collect();

        let expected_ui_to_host: std::collections::BTreeMap<&str, &str> = [
            ("ready", r#"{"type":"ready"}"#),
            ("close_window", r#"{"type":"close_window"}"#),
            ("send_command", r#"{"type":"send_command","command":{"type":"refresh"}}"#),
            ("set_wallpaper_time", r#"{"type":"set_wallpaper_time","time":"night"}"#),
            (
                "set_tree_gifts",
                r#"{"type":"set_tree_gifts","gifts":{"enabled":true,"items":[{"style":2,"x":16.0}]}}"#,
            ),
            ("reconnect", r#"{"type":"reconnect"}"#),
            ("start_agent", r#"{"type":"start_agent","request_id":1}"#),
            ("set_tour_completed", r#"{"type":"set_tour_completed","completed":true}"#),
            ("set_preview_mode", r#"{"type":"set_preview_mode","mode":"expanded"}"#),
            ("open_startup_settings", r#"{"type":"open_startup_settings","request_id":2}"#),
            ("show_crash_report", r#"{"type":"show_crash_report","request_id":3,"report_ms":1}"#),
            ("copy_crash_report", r#"{"type":"copy_crash_report","request_id":4,"report_ms":1}"#),
            ("copy_text", r#"{"type":"copy_text","request_id":5,"text":"hi"}"#),
            ("read_clipboard_text", r#"{"type":"read_clipboard_text","request_id":6}"#),
            ("copy_png", r#"{"type":"copy_png","request_id":7,"png_base64":"AAAA"}"#),
            (
                "save_png",
                r#"{"type":"save_png","request_id":8,"suggested_name":"Postcard.png","png_base64":"AAAA"}"#,
            ),
            (
                "open_last_saved_postcard",
                r#"{"type":"open_last_saved_postcard","request_id":9}"#,
            ),
            (
                "show_last_saved_postcard",
                r#"{"type":"show_last_saved_postcard","request_id":10}"#,
            ),
            (
                "begin_mp4_export",
                r#"{"type":"begin_mp4_export","job_id":1,"width":2560,"height":1440,"fps":30,"total_frames":180,"suggested_name":"Postcard.mp4"}"#,
            ),
            (
                "push_mp4_frame",
                r#"{"type":"push_mp4_frame","job_id":1,"frame_index":0,"rgba_base64":"AAAA"}"#,
            ),
            (
                "push_mp4_frame_slot",
                r#"{"type":"push_mp4_frame_slot","job_id":1,"frame_index":0,"slot":0}"#,
            ),
            ("finish_mp4_export", r#"{"type":"finish_mp4_export","job_id":1}"#),
            ("cancel_mp4_export", r#"{"type":"cancel_mp4_export","job_id":1}"#),
        ]
        .into_iter()
        .collect();

        for kind in &bridge_types {
            let sample = expected_ui_to_host
                .get(kind.as_str())
                .unwrap_or_else(|| panic!("bridge.js emits unknown UiToHost type '{kind}'"));
            parse_ui_message(sample).unwrap_or_else(|e| panic!("UiToHost '{kind}' failed: {e}"));
        }
        for kind in expected_ui_to_host.keys() {
            assert!(
                bridge_types.contains(*kind),
                "bridge.js is missing UiToHost message type '{kind}'"
            );
        }

        // Every agent Command `{ type: "..." }` emitted across UI views must match `effects_core::ipc::Command`.
        let valid_commands: std::collections::BTreeSet<String> = protocol_lines()
            .filter_map(|(_, v)| {
                let kind = v["type"].as_str()?;
                (kind != "state" && kind != "error").then(|| kind.to_owned())
            })
            .collect();

        let mut view_files = Vec::new();
        collect_ui_files(&ui_dir.join("js/views"), &mut view_files);
        view_files.push(ui_dir.join("js/constants.js"));
        view_files.push(ui_dir.join("app.js"));

        let mut emitted_commands = std::collections::BTreeSet::new();
        for file in view_files {
            let src = std::fs::read_to_string(&file).expect("read view JS");
            for kind in extract_double_quoted_type_values(&src) {
                // Skip HTML input types like `type: "button"`, `type: "text"`, `type: "range"`.
                if matches!(kind.as_str(), "button" | "text" | "range") {
                    continue;
                }
                assert!(
                    valid_commands.contains(&kind),
                    "UI emits unknown agent Command type '{kind}' in {}",
                    file.display()
                );
                emitted_commands.insert(kind);
            }
        }
        assert!(
            emitted_commands.contains("set_cat_preview"),
            "expected UI to emit set_cat_preview"
        );
        assert!(
            emitted_commands.len() >= 30,
            "expected views to emit core agent commands, found only {}",
            emitted_commands.len()
        );
    }

    #[test]
    fn cat_preview_command_and_state_round_trip_with_legacy_omission() {
        for enabled in [true, false] {
            let ui_json = format!(
                r#"{{"type":"send_command","command":{{"type":"set_cat_preview","enabled":{enabled}}}}}"#
            );
            let ui = parse_ui_message(&ui_json).expect("parse SetCatPreview UI message");
            assert_eq!(
                ui,
                UiToHost::SendCommand {
                    command: Command::SetCatPreview { enabled },
                }
            );
            let wire = format_command_line(&Command::SetCatPreview { enabled }).unwrap();
            assert_eq!(
                wire,
                format!("{{\"type\":\"set_cat_preview\",\"enabled\":{enabled}}}\n").into_bytes()
            );
        }

        let base = r#"{"type":"state","version":3,"densities":["Light"],"winds":["Breeze"],"frame_rates":[30],"density":"Light","wind":"Breeze","fps":30,"paused":false,"status":"Snowing","dock_support":"exact","keep_windows_clean":false,"cat_enabled":true,"cat_coat":"ginger","screens":[],"previewing":false,"wallpaper":false,"wallpaper_available":false,"launch_at_login":false,"launch_at_login_available":false,"power_saving":false"#;

        for (suffix, expected) in [
            ("}", None),
            (r#","cat_preview":null}"#, None),
            (r#","cat_preview":true}"#, Some(true)),
            (r#","cat_preview":false}"#, Some(false)),
        ] {
            let line = format!("{base}{suffix}");
            let msg = parse_agent_line(line.as_bytes()).expect(&line);
            let Message::State(state) = &msg else {
                panic!("expected state");
            };
            assert_eq!(state.cat_preview, expected, "{line}");
            let encoded = serialize_host_message(&HostToUi::AgentMessage {
                message: Box::new(msg),
            })
            .unwrap();
            let value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
            match expected {
                None => assert!(value["message"].get("cat_preview").is_none(), "{line}"),
                Some(flag) => assert_eq!(value["message"]["cat_preview"], flag, "{line}"),
            }
        }
    }

    #[test]
    fn wallpaper_time_peek_and_wire_formatting() {
        assert_eq!(
            peek_wallpaper_time(br#"{"type":"state","version":3,"wallpaper_time":"auto"}"#),
            Some(WallpaperTime::Auto)
        );
        assert_eq!(
            peek_wallpaper_time(b"{\"type\":\"state\",\"version\":3,\"wallpaper_time\":\"day\"}\r"),
            Some(WallpaperTime::Day)
        );
        assert_eq!(
            peek_wallpaper_time(br#"{"type":"state","version":3,"wallpaper_time":"night"}"#),
            Some(WallpaperTime::Night)
        );
        assert_eq!(
            peek_wallpaper_time(br#"{"type":"state","version":3}"#),
            None
        );
        assert_eq!(
            peek_wallpaper_time(br#"{"type":"state","version":3,"wallpaper_time":"dusk"}"#),
            None
        );
        assert_eq!(peek_wallpaper_time(b"not json"), None);

        for (time, expected) in [
            (
                WallpaperTime::Auto,
                &b"{\"type\":\"set_wallpaper_time\",\"time\":\"auto\"}\n"[..],
            ),
            (
                WallpaperTime::Day,
                &b"{\"type\":\"set_wallpaper_time\",\"time\":\"day\"}\n"[..],
            ),
            (
                WallpaperTime::Night,
                &b"{\"type\":\"set_wallpaper_time\",\"time\":\"night\"}\n"[..],
            ),
        ] {
            let wire = format_set_wallpaper_time_line(time).unwrap();
            assert_eq!(wire, expected);
            assert!(wire.len() <= MAX_LINE);
        }
    }

    #[test]
    fn tree_gifts_sanitize_peek_and_wire_formatting() {
        let defaults = TreeGifts::default();
        assert_eq!(
            defaults,
            TreeGifts {
                enabled: true,
                items: vec![
                    TreeGift { style: 2, x: 16.0 },
                    TreeGift { style: 3, x: 34.0 },
                    TreeGift { style: 1, x: 112.0 },
                ],
            }
        );

        let dirty = TreeGifts {
            enabled: true,
            items: vec![
                TreeGift { style: 0, x: 10.0 },
                TreeGift { style: 4, x: 20.0 },
                TreeGift {
                    style: 1,
                    x: f32::NAN,
                },
                TreeGift {
                    style: 2,
                    x: f32::INFINITY,
                },
                TreeGift {
                    style: 3,
                    x: f32::NEG_INFINITY,
                },
                TreeGift { style: 1, x: -99.0 },
                TreeGift { style: 2, x: -0.04 },
                TreeGift { style: 3, x: 12.34 },
                TreeGift { style: 1, x: 12.36 },
                TreeGift { style: 2, x: 999.0 },
                TreeGift { style: 3, x: 50.0 },
                TreeGift { style: 1, x: 60.0 },
            ],
        };
        let cleaned = dirty.sanitized();
        assert_eq!(cleaned.items.len(), MAX_TREE_GIFTS);
        assert_eq!(
            cleaned,
            TreeGifts {
                enabled: true,
                items: vec![
                    TreeGift {
                        style: 1,
                        x: MIN_TREE_GIFT_X,
                    },
                    TreeGift { style: 2, x: 0.0 },
                    TreeGift { style: 3, x: 12.3 },
                    TreeGift { style: 1, x: 12.4 },
                    TreeGift {
                        style: 2,
                        x: MAX_TREE_GIFT_X,
                    },
                    TreeGift { style: 3, x: 50.0 },
                ],
            }
        );
        assert!(cleaned.items[1].x.is_sign_positive());

        assert_eq!(
            peek_tree_gifts(
                br#"{"type":"state","version":3,"tree_gifts":{"enabled":true,"items":[{"style":2,"x":16.0},{"style":3,"x":34.0},{"style":1,"x":112.0}]}}"#
            ),
            Some(defaults.clone())
        );
        assert_eq!(
            peek_tree_gifts(
                b"{\"type\":\"state\",\"version\":3,\"tree_gifts\":{\"enabled\":false,\"items\":[]}}\r"
            ),
            Some(TreeGifts {
                enabled: false,
                items: Vec::new(),
            })
        );
        assert_eq!(
            peek_tree_gifts(
                br#"{"type":"state","version":3,"tree_gifts":{"enabled":true,"items":[{"style":9,"x":5.0},{"style":1,"x":-50.0},{"style":2,"x":-0.04},{"style":3,"x":200.0}]}}"#
            ),
            Some(TreeGifts {
                enabled: true,
                items: vec![
                    TreeGift {
                        style: 1,
                        x: MIN_TREE_GIFT_X,
                    },
                    TreeGift { style: 2, x: 0.0 },
                    TreeGift {
                        style: 3,
                        x: MAX_TREE_GIFT_X,
                    },
                ],
            })
        );
        assert_eq!(peek_tree_gifts(br#"{"type":"state","version":3}"#), None);
        assert_eq!(
            peek_tree_gifts(br#"{"type":"state","version":3,"tree_gifts":null}"#),
            None
        );
        assert_eq!(
            peek_tree_gifts(br#"{"type":"state","version":3,"tree_gifts":"invalid"}"#),
            None
        );
        assert_eq!(peek_tree_gifts(b"not json"), None);

        let wire = format_set_tree_gifts_line(&defaults).unwrap();
        assert_eq!(
            wire,
            b"{\"type\":\"set_tree_gifts\",\"gifts\":{\"enabled\":true,\"items\":[{\"style\":2,\"x\":16.0},{\"style\":3,\"x\":34.0},{\"style\":1,\"x\":112.0}]}}\n"
        );
        assert!(wire.len() <= MAX_LINE);

        let sanitized_wire = format_set_tree_gifts_line(&dirty).unwrap();
        assert!(sanitized_wire.ends_with(b"\n"));
        assert!(sanitized_wire.len() <= MAX_LINE);
        let parsed: serde_json::Value =
            serde_json::from_slice(&sanitized_wire[..sanitized_wire.len() - 1]).unwrap();
        assert_eq!(parsed["type"], "set_tree_gifts");
        let parsed_gifts: TreeGifts = serde_json::from_value(parsed["gifts"].clone()).unwrap();
        assert_eq!(parsed_gifts, cleaned);
    }

    #[test]
    fn aurora_gl_uses_converted_srgb_constants_not_display_p3() {
        let aurora_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/js/aurora-gl.js");
        let src = std::fs::read_to_string(&aurora_path).expect("read aurora-gl.js");

        let expected_srgb = [
            // AURORA_FS
            "vec3(1.0, 0.81124943, 0.4432804)",
            "vec3(0.5115783, 1.0, 0.8290456)",
            "vec3(0.0, 1.0, 0.65000767)",
            "vec3(0.14184627, 0.79146254, 1.0)",
            // COZY_FS
            "vec3(0.8657403, 0.9424137, 1.0)",
            "vec3(1.0, 0.65110326, 0.20405707)",
            "vec3(1.0, 0.91643095, 0.600065)",
            "vec3(1.0, 0.7262925, 0.26595044)",
            "vec3(1.0, 0.9478201, 0.70184636)",
            // WATER_DETAIL_FS
            "vec3(1.0, 0.8744693, 0.48376244)",
            "vec3(0.6468993, 0.8968624, 1.0)",
            // SNOW_DETAIL_FS
            "vec3(0.5618632, 0.8270681, 1.0)",
            "vec3(0.87322176, 0.96279776, 1.0)",
            "vec3(1.0, 0.8006754, 0.0)",
            "vec3(1.0, 0.9687112, 0.48015767)",
            "vec3(0.8832329, 0.9727992, 1.0)",
        ];
        let forbidden_p3 = [
            "vec3(1.0, 0.82, 0.50)",
            "vec3(1.0, 0.82, 0.5)",
            "vec3(0.64, 1.0, 0.84)",
            "vec3(0.40, 1.0, 0.68)",
            "vec3(0.4, 1.0, 0.68)",
            "vec3(0.38, 0.78, 1.0)",
            "vec3(0.88, 0.94, 1.0)",
            "vec3(1.0, 0.67, 0.31)",
            "vec3(1.0, 0.92, 0.64)",
            "vec3(1.0, 0.74, 0.36)",
            "vec3(1.0, 0.95, 0.73)",
            "vec3(1.0, 0.88, 0.54)",
            "vec3(0.70, 0.89, 1.0)",
            "vec3(0.7, 0.89, 1.0)",
            "vec3(0.62, 0.82, 1.0)",
            "vec3(0.89, 0.96, 1.0)",
            "vec3(1.0, 0.81, 0.20)",
            "vec3(1.0, 0.81, 0.2)",
            "vec3(1.0, 0.97, 0.55)",
            "vec3(0.90, 0.97, 1.0)",
            "vec3(0.9, 0.97, 1.0)",
        ];

        for needle in expected_srgb {
            assert!(
                src.contains(needle),
                "aurora-gl.js missing converted sRGB constant `{needle}`"
            );
        }
        for needle in forbidden_p3 {
            assert!(
                !src.contains(needle),
                "aurora-gl.js still contains unconverted Display P3 constant `{needle}`"
            );
        }
    }
}
