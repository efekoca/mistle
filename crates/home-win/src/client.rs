//! Pure IPC client state machine, SID/pipe naming, and bounded JSON-line framing.

use std::time::Duration;

use effects_core::ipc::{Message, State};

use crate::protocol::{
    ConnectionStatus, HostToUi, LineError, MAX_LINE, PROTOCOL_VERSION, TreeGifts, WallpaperTime,
    parse_agent_line, peek_tree_gifts, peek_wallpaper_time,
};

const MAX_SID_LEN: usize = 256;
const PIPE_PREFIX: &str = r"\\.\pipe\";
const MAX_PIPE_NAME_LEN: usize = 256;

/// Delay before attempting to reconnect when the agent pipe is unavailable or disconnects.
pub const RECONNECT_DELAY: Duration = Duration::from_secs(1);

/// Whether `sid` has the syntax of a Windows string SID (`S-<rev>-<auth>(-<subauth>)*`).
pub fn is_valid_sid(sid: &str) -> bool {
    if sid.len() > MAX_SID_LEN {
        return false;
    }
    let mut parts = sid.split('-');
    let (Some("S"), Some(rev), Some(auth)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let valid_auth = match auth.strip_prefix("0x") {
        Some(hex) => (1..=12).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => digits(auth),
    };
    digits(rev) && valid_auth && parts.all(digits)
}

/// Per-user agent named pipe path (`\\.\pipe\Mistle-<SID>`), matching `platform-win::ipc`.
pub fn agent_pipe_name(user_sid: &str) -> Option<String> {
    if !is_valid_sid(user_sid) {
        return None;
    }
    let name = format!(r"{PIPE_PREFIX}Mistle-{user_sid}");
    is_valid_pipe_name(&name).then_some(name)
}

/// Validates a local Win32 named pipe path (`\\.\pipe\<leaf>` within 256 characters).
pub fn is_valid_pipe_name(name: &str) -> bool {
    let Some(leaf) = name.strip_prefix(PIPE_PREFIX) else {
        return false;
    };
    !leaf.is_empty() && name.len() <= MAX_PIPE_NAME_LEN && !leaf.contains(['\\', '\0'])
}

/// Per-user single-instance mutex name for Windows Home (`Local\MistleHome-<SID>`).
pub fn home_mutex_name(user_sid: &str) -> Option<String> {
    is_valid_sid(user_sid).then(|| format!(r"Local\MistleHome-{user_sid}"))
}

/// Per-user Win32 window class name so `FindWindowW` only targets this user's Home window.
pub fn home_window_class(user_sid: &str) -> Option<String> {
    is_valid_sid(user_sid).then(|| format!("MistleHomeWindow-{user_sid}"))
}

/// Incremental `\n`-delimited byte buffer enforcing `MAX_LINE`.
#[derive(Clone, Debug, Default)]
pub struct LineBuffer {
    buf: Vec<u8>,
}

impl LineBuffer {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }

    /// Appends `chunk` and extracts every complete line (without trailing `\n`).
    /// Returns `Err(LineError::TooLong)` if any line (complete or still-incomplete) reaches
    /// `MAX_LINE` bytes without a newline.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Vec<u8>>, LineError> {
        let mut lines = Vec::new();
        let mut rest = chunk;
        while !rest.is_empty() {
            if let Some(pos) = rest.iter().position(|&b| b == b'\n') {
                // `self.buf.len() + pos` is the line payload before `\n`; with `\n` it must be <= MAX_LINE.
                if self.buf.len() + pos >= MAX_LINE {
                    self.buf.clear();
                    return Err(LineError::TooLong);
                }
                let mut line = Vec::with_capacity(self.buf.len() + pos);
                line.extend_from_slice(&self.buf);
                line.extend_from_slice(&rest[..pos]);
                self.buf.clear();
                lines.push(line);
                rest = &rest[pos + 1..];
            } else {
                if self.buf.len() + rest.len() >= MAX_LINE {
                    self.buf.clear();
                    return Err(LineError::TooLong);
                }
                self.buf.extend_from_slice(rest);
                break;
            }
        }
        Ok(lines)
    }
}

/// Result of feeding one incoming agent line into [`ClientState`].
#[derive(Clone, Debug, PartialEq)]
pub struct LineOutcome {
    pub messages: Vec<HostToUi>,
    /// True when the line violated framing limits and the transport should drop and reconnect.
    pub drop_connection: bool,
}

/// Pure connection state machine shared by the Windows pipe transport and macOS unit tests.
#[derive(Clone, Debug)]
pub struct ClientState {
    status: ConnectionStatus,
    last_state: Option<Box<State>>,
    last_wallpaper_time: Option<WallpaperTime>,
    last_tree_gifts: Option<TreeGifts>,
}

impl Default for ClientState {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientState {
    pub fn new() -> Self {
        Self {
            status: ConnectionStatus::Connecting,
            last_state: None,
            last_wallpaper_time: None,
            last_tree_gifts: None,
        }
    }

    pub fn status(&self) -> ConnectionStatus {
        self.status
    }

    pub fn last_state(&self) -> Option<&State> {
        self.last_state.as_deref()
    }

    /// True when an active v3 agent has delivered state and commands can be sent.
    pub fn can_send_command(&self) -> bool {
        self.status == ConnectionStatus::Connected && self.last_state.is_some()
    }

    fn connection_msg(&self) -> HostToUi {
        HostToUi::Connection {
            status: self.status,
            protocol_version: PROTOCOL_VERSION,
        }
    }

    /// Messages to replay immediately when the WebView sends `Ready`.
    pub fn snapshot_for_ready(&self) -> Vec<HostToUi> {
        let mut out = vec![self.connection_msg()];
        if let Some(time) = self.last_wallpaper_time {
            out.push(HostToUi::WallpaperTime { time });
        }
        if let Some(gifts) = &self.last_tree_gifts {
            out.push(HostToUi::TreeGifts {
                gifts: gifts.clone(),
            });
        }
        if let Some(state) = &self.last_state {
            out.push(HostToUi::AgentMessage {
                message: Box::new(Message::State(state.clone())),
            });
        }
        out
    }

    /// User-triggered reconnect (`UiToHost::Reconnect` or `StartAgent`).
    pub fn on_manual_reconnect(&mut self) -> Vec<HostToUi> {
        self.last_state = None;
        self.last_wallpaper_time = None;
        self.last_tree_gifts = None;
        let changed = self.status != ConnectionStatus::Connecting;
        self.status = ConnectionStatus::Connecting;
        if changed {
            vec![self.connection_msg()]
        } else {
            Vec::new()
        }
    }

    /// Transport opened the named pipe; stays in its current status until the first valid `State`
    /// or `VersionMismatch` arrives.
    pub fn on_pipe_opened(&mut self) {
        self.last_state = None;
        self.last_wallpaper_time = None;
        self.last_tree_gifts = None;
    }

    /// Processes one complete agent JSON line (without `\n`).
    pub fn on_agent_line(&mut self, line: &[u8]) -> LineOutcome {
        match parse_agent_line(line) {
            Ok(Message::State(state)) => {
                let next_time = peek_wallpaper_time(line);
                let next_gifts = peek_tree_gifts(line);
                let mut messages = Vec::with_capacity(4);
                let became_connected = self.status != ConnectionStatus::Connected;
                self.status = ConnectionStatus::Connected;
                self.last_state = Some(state.clone());
                if became_connected {
                    messages.push(self.connection_msg());
                }
                if let Some(time) = next_time
                    && (became_connected || self.last_wallpaper_time != Some(time))
                {
                    self.last_wallpaper_time = Some(time);
                    messages.push(HostToUi::WallpaperTime { time });
                }
                if let Some(gifts) = next_gifts
                    && (became_connected || self.last_tree_gifts.as_ref() != Some(&gifts))
                {
                    self.last_tree_gifts = Some(gifts.clone());
                    messages.push(HostToUi::TreeGifts { gifts });
                }
                messages.push(HostToUi::AgentMessage {
                    message: Box::new(Message::State(state)),
                });
                LineOutcome {
                    messages,
                    drop_connection: false,
                }
            }
            Ok(Message::Error { message }) => LineOutcome {
                messages: vec![HostToUi::AgentMessage {
                    message: Box::new(Message::Error { message }),
                }],
                drop_connection: false,
            },
            Err(LineError::VersionMismatch { agent_version }) => {
                // Match Mac Home: a peer cannot change protocol versions mid-connection once valid
                // state has already been received on this connection.
                if self.last_state.is_some() {
                    return LineOutcome {
                        messages: Vec::new(),
                        drop_connection: false,
                    };
                }
                let next = ConnectionStatus::VersionMismatch { agent_version };
                let changed = self.status != next;
                self.status = next;
                LineOutcome {
                    messages: if changed {
                        vec![self.connection_msg()]
                    } else {
                        Vec::new()
                    },
                    drop_connection: false,
                }
            }
            Err(LineError::TooLong) => LineOutcome {
                messages: Vec::new(),
                drop_connection: true,
            },
            Err(LineError::Invalid(_)) => LineOutcome {
                messages: Vec::new(),
                drop_connection: false,
            },
        }
    }

    /// Transport could not open the pipe or lost an active connection; will retry after
    /// `RECONNECT_DELAY`.
    pub fn on_disconnected(&mut self) -> Vec<HostToUi> {
        self.last_state = None;
        self.last_wallpaper_time = None;
        self.last_tree_gifts = None;
        let changed = self.status != ConnectionStatus::NotRunning;
        self.status = ConnectionStatus::NotRunning;
        if changed {
            vec![self.connection_msg()]
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_STATE: &str = r#"{"type":"state","version":3,"densities":["Light"],"winds":["Breeze"],"frame_rates":[30],"density":"Light","wind":"Breeze","fps":30,"paused":false,"status":"Snowing","dock_support":"off","keep_windows_clean":false,"screens":[],"previewing":false,"wallpaper":false,"wallpaper_available":false,"launch_at_login":false,"launch_at_login_available":false,"power_saving":false}"#;

    #[test]
    fn sid_pipe_mutex_and_window_class_names_match_platform_win() {
        let sid = "S-1-5-21-3623811015-3361044348-30300820-1013";
        assert!(is_valid_sid(sid));
        assert_eq!(
            agent_pipe_name(sid).as_deref(),
            Some(r"\\.\pipe\Mistle-S-1-5-21-3623811015-3361044348-30300820-1013")
        );
        assert_eq!(
            home_mutex_name(sid).as_deref(),
            Some(r"Local\MistleHome-S-1-5-21-3623811015-3361044348-30300820-1013")
        );
        assert_eq!(
            home_window_class(sid).as_deref(),
            Some("MistleHomeWindow-S-1-5-21-3623811015-3361044348-30300820-1013")
        );

        for bad in ["", "not-a-sid", "S-1-5-21\\bad", "S-1-5-21\0-1000"] {
            assert!(!is_valid_sid(bad));
            assert_eq!(agent_pipe_name(bad), None);
            assert_eq!(home_mutex_name(bad), None);
            assert_eq!(home_window_class(bad), None);
        }
    }

    #[test]
    fn line_buffer_splits_chunks_and_enforces_max_line() {
        let mut buf = LineBuffer::new();
        assert!(buf.push(b"{\"type\":\"err").unwrap().is_empty());
        let lines = buf
            .push(b"or\",\"message\":\"a\"}\n{\"x\":1}\npart")
            .unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], br#"{"type":"error","message":"a"}"#);
        assert_eq!(lines[1], br#"{"x":1}"#);

        // Exactly MAX_LINE - 1 payload bytes + '\n' (= MAX_LINE total) succeeds.
        buf.clear();
        let exact = vec![b'a'; MAX_LINE - 1];
        assert!(buf.push(&exact).unwrap().is_empty());
        let out = buf.push(b"\n").unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].len(), MAX_LINE - 1);

        // MAX_LINE payload bytes without '\n' fails immediately.
        buf.clear();
        assert_eq!(buf.push(&vec![b'a'; MAX_LINE]), Err(LineError::TooLong));
    }

    #[test]
    fn client_state_transitions_connecting_connected_mismatch_disconnected_retry() {
        let mut client = ClientState::new();
        assert_eq!(client.status(), ConnectionStatus::Connecting);
        assert!(!client.can_send_command());

        // Ready before connection completes replays Connecting.
        assert_eq!(
            client.snapshot_for_ready(),
            vec![HostToUi::Connection {
                status: ConnectionStatus::Connecting,
                protocol_version: PROTOCOL_VERSION,
            }]
        );

        // First state transitions Connecting -> Connected and forwards state.
        let outcome = client.on_agent_line(SAMPLE_STATE.as_bytes());
        assert!(!outcome.drop_connection);
        assert_eq!(client.status(), ConnectionStatus::Connected);
        assert!(client.can_send_command());
        assert_eq!(outcome.messages.len(), 2);
        assert_eq!(
            outcome.messages[0],
            HostToUi::Connection {
                status: ConnectionStatus::Connected,
                protocol_version: PROTOCOL_VERSION,
            }
        );
        assert!(matches!(outcome.messages[1], HostToUi::AgentMessage { .. }));

        // Second state does not re-emit redundant Connection status.
        let second = client.on_agent_line(SAMPLE_STATE.as_bytes());
        assert_eq!(second.messages.len(), 1);
        assert!(matches!(second.messages[0], HostToUi::AgentMessage { .. }));

        // Error line forwards Error message while keeping Connected status.
        let err_line = br#"{"type":"error","message":"unknown density"}"#;
        let err_outcome = client.on_agent_line(err_line);
        assert_eq!(client.status(), ConnectionStatus::Connected);
        assert_eq!(
            err_outcome.messages,
            vec![HostToUi::AgentMessage {
                message: Box::new(Message::Error {
                    message: "unknown density".into()
                }),
            }]
        );

        // Ready while connected replays Connected + cached State.
        assert_eq!(client.snapshot_for_ready().len(), 2);

        // Disconnect clears cached state and transitions to NotRunning.
        let disc = client.on_disconnected();
        assert_eq!(client.status(), ConnectionStatus::NotRunning);
        assert!(!client.can_send_command());
        assert_eq!(
            disc,
            vec![HostToUi::Connection {
                status: ConnectionStatus::NotRunning,
                protocol_version: PROTOCOL_VERSION,
            }]
        );
        // Repeated disconnect retries while agent is off stay silent.
        assert!(client.on_disconnected().is_empty());

        // Manual retry switches back to Connecting.
        assert_eq!(
            client.on_manual_reconnect(),
            vec![HostToUi::Connection {
                status: ConnectionStatus::Connecting,
                protocol_version: PROTOCOL_VERSION,
            }]
        );

        // Version mismatch before valid state transitions to VersionMismatch.
        let mismatch = client.on_agent_line(br#"{"type":"state","version":4}"#);
        assert_eq!(
            client.status(),
            ConnectionStatus::VersionMismatch { agent_version: 4 }
        );
        assert!(!client.can_send_command());
        assert_eq!(
            mismatch.messages,
            vec![HostToUi::Connection {
                status: ConnectionStatus::VersionMismatch { agent_version: 4 },
                protocol_version: PROTOCOL_VERSION,
            }]
        );

        // Overlong line requests transport drop.
        let overlong = client.on_agent_line(&vec![b'x'; MAX_LINE]);
        assert!(overlong.drop_connection);
    }

    #[test]
    fn client_state_tracks_wallpaper_time_deduplicates_replays_and_resets() {
        fn state_with_time(time: &str) -> String {
            let trimmed = SAMPLE_STATE
                .strip_suffix('}')
                .expect("sample state ends with brace");
            format!(r#"{trimmed},"wallpaper_time":"{time}"}}"#)
        }

        let mut client = ClientState::new();

        // Initial State with wallpaper_time emits Connection, WallpaperTime, AgentMessage.
        let first = client.on_agent_line(state_with_time("night").as_bytes());
        assert!(!first.drop_connection);
        assert_eq!(first.messages.len(), 3);
        assert_eq!(
            first.messages[0],
            HostToUi::Connection {
                status: ConnectionStatus::Connected,
                protocol_version: PROTOCOL_VERSION,
            }
        );
        assert_eq!(
            first.messages[1],
            HostToUi::WallpaperTime {
                time: WallpaperTime::Night,
            }
        );
        assert!(matches!(first.messages[2], HostToUi::AgentMessage { .. }));

        // Repeated identical wallpaper_time is deduplicated.
        let repeated = client.on_agent_line(state_with_time("night").as_bytes());
        assert_eq!(repeated.messages.len(), 1);
        assert!(matches!(
            repeated.messages[0],
            HostToUi::AgentMessage { .. }
        ));

        // Changing wallpaper_time emits WallpaperTime before AgentMessage.
        let changed = client.on_agent_line(state_with_time("day").as_bytes());
        assert_eq!(changed.messages.len(), 2);
        assert_eq!(
            changed.messages[0],
            HostToUi::WallpaperTime {
                time: WallpaperTime::Day,
            }
        );
        assert!(matches!(changed.messages[1], HostToUi::AgentMessage { .. }));

        // snapshot_for_ready replays Connection, WallpaperTime, AgentMessage.
        let snap = client.snapshot_for_ready();
        assert_eq!(snap.len(), 3);
        assert_eq!(
            snap[0],
            HostToUi::Connection {
                status: ConnectionStatus::Connected,
                protocol_version: PROTOCOL_VERSION,
            }
        );
        assert_eq!(
            snap[1],
            HostToUi::WallpaperTime {
                time: WallpaperTime::Day,
            }
        );
        assert!(matches!(snap[2], HostToUi::AgentMessage { .. }));

        // Disconnect clears cached wallpaper_time.
        let disc = client.on_disconnected();
        assert_eq!(
            disc,
            vec![HostToUi::Connection {
                status: ConnectionStatus::NotRunning,
                protocol_version: PROTOCOL_VERSION,
            }]
        );
        assert_eq!(
            client.snapshot_for_ready(),
            vec![HostToUi::Connection {
                status: ConnectionStatus::NotRunning,
                protocol_version: PROTOCOL_VERSION,
            }]
        );

        // Reconnecting with the same mode emits WallpaperTime again.
        client.on_pipe_opened();
        let reconnected = client.on_agent_line(state_with_time("day").as_bytes());
        assert_eq!(reconnected.messages.len(), 3);
        assert_eq!(
            reconnected.messages[1],
            HostToUi::WallpaperTime {
                time: WallpaperTime::Day,
            }
        );

        // Manual reconnect also clears cached wallpaper_time.
        let _ = client.on_manual_reconnect();
        assert_eq!(
            client.snapshot_for_ready(),
            vec![HostToUi::Connection {
                status: ConnectionStatus::Connecting,
                protocol_version: PROTOCOL_VERSION,
            }]
        );
    }

    #[test]
    fn client_state_tracks_tree_gifts_deduplicates_replays_and_resets() {
        use crate::protocol::TreeGift;

        fn state_with_gifts(gifts_json: &str) -> String {
            let trimmed = SAMPLE_STATE
                .strip_suffix('}')
                .expect("sample state ends with brace");
            format!(r#"{trimmed},"tree_gifts":{gifts_json}}}"#)
        }

        let initial_gifts = TreeGifts {
            enabled: true,
            items: vec![
                TreeGift { style: 2, x: 16.0 },
                TreeGift { style: 1, x: 112.0 },
            ],
        };
        let initial_json =
            r#"{"enabled":true,"items":[{"style":2,"x":16.0},{"style":1,"x":112.0}]}"#;
        let updated_gifts = TreeGifts {
            enabled: false,
            items: vec![TreeGift { style: 3, x: 34.5 }],
        };
        let updated_json = r#"{"enabled":false,"items":[{"style":3,"x":34.5}]}"#;

        let mut client = ClientState::new();

        // Initial State with tree_gifts emits Connection, TreeGifts, AgentMessage.
        let first = client.on_agent_line(state_with_gifts(initial_json).as_bytes());
        assert!(!first.drop_connection);
        assert_eq!(first.messages.len(), 3);
        assert_eq!(
            first.messages[0],
            HostToUi::Connection {
                status: ConnectionStatus::Connected,
                protocol_version: PROTOCOL_VERSION,
            }
        );
        assert_eq!(
            first.messages[1],
            HostToUi::TreeGifts {
                gifts: initial_gifts.clone(),
            }
        );
        assert!(matches!(first.messages[2], HostToUi::AgentMessage { .. }));

        // Repeated identical tree_gifts is deduplicated.
        let repeated = client.on_agent_line(state_with_gifts(initial_json).as_bytes());
        assert_eq!(repeated.messages.len(), 1);
        assert!(matches!(
            repeated.messages[0],
            HostToUi::AgentMessage { .. }
        ));

        // Changing tree_gifts emits TreeGifts before AgentMessage.
        let changed = client.on_agent_line(state_with_gifts(updated_json).as_bytes());
        assert_eq!(changed.messages.len(), 2);
        assert_eq!(
            changed.messages[0],
            HostToUi::TreeGifts {
                gifts: updated_gifts.clone(),
            }
        );
        assert!(matches!(changed.messages[1], HostToUi::AgentMessage { .. }));

        // snapshot_for_ready replays Connection, TreeGifts, AgentMessage.
        let snap = client.snapshot_for_ready();
        assert_eq!(snap.len(), 3);
        assert_eq!(
            snap[0],
            HostToUi::Connection {
                status: ConnectionStatus::Connected,
                protocol_version: PROTOCOL_VERSION,
            }
        );
        assert_eq!(
            snap[1],
            HostToUi::TreeGifts {
                gifts: updated_gifts.clone(),
            }
        );
        assert!(matches!(snap[2], HostToUi::AgentMessage { .. }));

        // Disconnect clears cached tree_gifts.
        let disc = client.on_disconnected();
        assert_eq!(
            disc,
            vec![HostToUi::Connection {
                status: ConnectionStatus::NotRunning,
                protocol_version: PROTOCOL_VERSION,
            }]
        );
        assert_eq!(
            client.snapshot_for_ready(),
            vec![HostToUi::Connection {
                status: ConnectionStatus::NotRunning,
                protocol_version: PROTOCOL_VERSION,
            }]
        );

        // Reconnecting with the same layout emits TreeGifts again.
        client.on_pipe_opened();
        let reconnected = client.on_agent_line(state_with_gifts(updated_json).as_bytes());
        assert_eq!(reconnected.messages.len(), 3);
        assert_eq!(
            reconnected.messages[1],
            HostToUi::TreeGifts {
                gifts: updated_gifts,
            }
        );

        // Manual reconnect also clears cached tree_gifts.
        let _ = client.on_manual_reconnect();
        assert_eq!(
            client.snapshot_for_ready(),
            vec![HostToUi::Connection {
                status: ConnectionStatus::Connecting,
                protocol_version: PROTOCOL_VERSION,
            }]
        );
    }

    #[test]
    fn client_state_preserves_cat_preview_support_and_omission() {
        let base = SAMPLE_STATE
            .strip_suffix('}')
            .expect("sample state ends with brace");
        let mut client = ClientState::new();

        // Missing `cat_preview` (legacy agent or missing 3D assets) stays `None`.
        let legacy = format!(r#"{base},"cat_enabled":true,"cat_coat":"grey"}}"#);
        let first = client.on_agent_line(legacy.as_bytes());
        assert!(!first.drop_connection);
        assert_eq!(client.last_state().and_then(|s| s.cat_preview), None);

        // Present `cat_preview` forwards `Some(true)` / `Some(false)` into `last_state` and replay.
        for enabled in [true, false] {
            let line =
                format!(r#"{base},"cat_enabled":true,"cat_coat":"grey","cat_preview":{enabled}}}"#);
            let outcome = client.on_agent_line(line.as_bytes());
            assert!(!outcome.drop_connection);
            assert_eq!(
                client.last_state().and_then(|s| s.cat_preview),
                Some(enabled)
            );
            assert!(outcome.messages.iter().any(|msg| matches!(
                msg,
                HostToUi::AgentMessage { message }
                    if matches!(message.as_ref(), Message::State(state) if state.cat_preview == Some(enabled))
            )));
        }
    }
}
