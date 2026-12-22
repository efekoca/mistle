//! Every client gets a thread that reads its lines and one that writes to it, so whoever answers
//! never waits on a stream.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use super::{Command, MAX_LINE, Message};

pub type Client = u64;

#[derive(Debug, PartialEq)]
pub enum Event {
    Joined(Client),
    Said(Client, Command),
    Left(Client),
}

/// The clients connected now.
#[derive(Clone, Default)]
pub struct Server {
    clients: Arc<Mutex<HashMap<Client, Peer>>>,
}

struct Peer {
    outgoing: Sender<String>,
    // A client can connect while the main thread is still refreshing its
    // first snapshot. In particular the wallpaper checks may not have run.
    received_state: bool,
}

impl Server {
    fn register(&self, id: Client, outgoing: Sender<String>) {
        self.clients.lock().unwrap().insert(
            id,
            Peer {
                outgoing,
                received_state: false,
            },
        );
    }

    /// Starts reading and writing threads for `id` and hands what it does to `on`, on its reading
    /// thread; lines that are not commands are answered here.
    pub fn join(
        &self,
        id: Client,
        reader: impl Read + Send + 'static,
        mut writer: impl Write + Send + 'static,
        on: Arc<impl Fn(&Server, Event) + Send + Sync + 'static>,
    ) -> io::Result<()> {
        let (send, lines) = channel::<String>();
        thread::Builder::new()
            .name("ipc-write".into())
            .spawn(move || {
                for line in lines {
                    if writer.write_all(line.as_bytes()).is_err() {
                        break;
                    }
                }
            })?;
        self.register(id, send);
        let server = self.clone();
        thread::Builder::new()
            .name("ipc-read".into())
            .spawn(move || {
                on(&server, Event::Joined(id));
                server.read(id, reader, &*on);
                server.clients.lock().unwrap().remove(&id);
                on(&server, Event::Left(id));
            })
            .inspect_err(|_| {
                self.clients.lock().unwrap().remove(&id);
            })?;
        Ok(())
    }

    /// Reads `id`'s lines until it leaves, or sends one longer than `MAX_LINE`.
    fn read(&self, id: Client, stream: impl Read, on: &impl Fn(&Server, Event)) {
        let mut reader = BufReader::new(stream);
        let mut line = Vec::new();
        loop {
            line.clear();
            let Ok(n) = (&mut reader)
                .take(MAX_LINE as u64)
                .read_until(b'\n', &mut line)
            else {
                return;
            };
            if line.last() != Some(&b'\n') {
                // Past the end of a line it gave up on, the rest of the stream can't be read.
                if n == MAX_LINE {
                    self.send(id, &error("line too long"));
                }
                return;
            }
            let text = match std::str::from_utf8(&line) {
                Ok(text) => text,
                Err(_) => {
                    self.send(id, &error("invalid UTF-8"));
                    continue;
                }
            };
            if text.trim().is_empty() {
                continue;
            }
            match Command::parse(text) {
                Ok(command) => on(self, Event::Said(id, command)),
                Err(e) => self.send(id, &error(&e)),
            }
        }
    }

    pub fn has_clients(&self) -> bool {
        !self.clients.lock().unwrap().is_empty()
    }

    pub fn send(&self, id: Client, message: &Message) {
        if let Some(client) = self.clients.lock().unwrap().get_mut(&id) {
            client.received_state |= matches!(message, Message::State(_));
            let _ = client.outgoing.send(message.line());
        }
    }

    pub fn broadcast(&self, message: &Message) {
        let line = message.line();
        for client in self.clients.lock().unwrap().values() {
            if client.received_state || !matches!(message, Message::State(_)) {
                let _ = client.outgoing.send(line.clone());
            }
        }
    }
}

fn error(message: &str) -> Message {
    Message::Error {
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(2);

    struct Sink {
        written: Arc<Mutex<Vec<u8>>>,
        // Dropping this when the writer thread exits wakes the test without polling.
        _closed: Sender<()>,
    }

    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.written.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn drive(input: Vec<u8>) -> (Receiver<Event>, Arc<Mutex<Vec<u8>>>, Receiver<()>) {
        let server = Server::default();
        let (events, heard) = channel();
        let events = Mutex::new(events);
        let written = Arc::new(Mutex::new(Vec::new()));
        let (tx, closed) = channel();
        let sink = Sink {
            written: written.clone(),
            _closed: tx,
        };
        server
            .join(
                1,
                Cursor::new(input),
                sink,
                Arc::new(move |_: &Server, e| {
                    let _ = events.lock().unwrap().send(e);
                }),
            )
            .unwrap();
        (heard, written, closed)
    }

    fn replies(written: &Mutex<Vec<u8>>, closed: &Receiver<()>) -> Vec<Message> {
        assert_eq!(
            closed.recv_timeout(WAIT),
            Err(RecvTimeoutError::Disconnected)
        );
        let raw = written.lock().unwrap();
        let text = std::str::from_utf8(&raw).unwrap();
        assert!(text.is_empty() || text.ends_with('\n'));
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn broadcasts_cannot_overtake_the_first_refreshed_snapshot() {
        let server = Server::default();
        let connect = |id| {
            let (send, lines) = channel();
            server.register(id, send);
            lines
        };
        let active = connect(1);
        let joining = connect(2);
        let state = include_str!("../../protocol.jsonl")
            .lines()
            .filter_map(|line| serde_json::from_str::<Message>(line).ok())
            .find(|m| matches!(m, Message::State(_)))
            .unwrap();
        server.send(1, &state);
        assert_eq!(active.try_recv().unwrap(), state.line());
        server.send(2, &error("invalid input"));
        assert_eq!(joining.try_recv().unwrap(), error("invalid input").line());
        server.broadcast(&state);
        assert_eq!(active.try_recv().unwrap(), state.line());
        assert!(joining.try_recv().is_err());
        server.send(2, &state);
        server.broadcast(&state);
        assert_eq!(
            joining.try_iter().collect::<Vec<_>>(),
            [state.line(), state.line()]
        );
    }

    #[test]
    fn lines_are_parsed_blanks_skipped_and_bad_lines_answered() {
        let input = b"{\"type\":\"set_paused\",\"paused\":true}\n\nnot json\n".to_vec();
        let (heard, written, closed) = drive(input);
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));
        assert_eq!(
            heard.recv_timeout(WAIT).unwrap(),
            Event::Said(1, Command::SetPaused { paused: true })
        );
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        let messages = replies(&written, &closed);
        assert_eq!(messages.len(), 1);
        assert!(matches!(messages[0], Message::Error { .. }));
    }

    #[test]
    fn motion_preference_reaches_the_agent() {
        let (heard, _, _) = drive(b"{\"type\":\"set_wallpaper_motion\",\"on\":false}\n".to_vec());
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));
        assert_eq!(
            heard.recv_timeout(WAIT).unwrap(),
            Event::Said(1, Command::SetWallpaperMotion { on: false })
        );
    }

    #[test]
    fn overlong_line_is_answered_and_ends_the_client() {
        let (heard, written, closed) = drive(vec![b' '; MAX_LINE + 10]);
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        assert_eq!(replies(&written, &closed), vec![error("line too long")]);
    }

    #[test]
    fn invalid_utf8_is_rejected_without_dropping_the_connection() {
        // Without strict UTF-8 validation, a stray high byte inside a JSON string would be
        // replaced by U+FFFD and parsed as a valid command.
        let mut input = Vec::new();
        input.extend_from_slice(b"{\"type\":\"set_density\",\"name\":\"\xff\"}\n");
        input.extend_from_slice(b"\x80\xc0\n");
        input.extend_from_slice(b"{\"type\":\"refresh\"}\n");

        let (heard, written, closed) = drive(input);
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));
        assert_eq!(
            heard.recv_timeout(WAIT).unwrap(),
            Event::Said(1, Command::Refresh)
        );
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        assert_eq!(
            replies(&written, &closed),
            vec![error("invalid UTF-8"), error("invalid UTF-8")]
        );
    }

    #[test]
    fn truncated_json_and_whitespace_lines_allow_following_commands() {
        let input = concat!(
            "\n",
            "   \t\r\n",
            "{\"type\":\"set_paused\",\"paused\":\n",
            "\r\n",
            "{\"type\":\"set_paused\",\"paused\":false}\n",
            "{\"type\":\"refresh\"",
        )
        .as_bytes()
        .to_vec();

        let (heard, written, closed) = drive(input);
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));
        assert_eq!(
            heard.recv_timeout(WAIT).unwrap(),
            Event::Said(1, Command::SetPaused { paused: false })
        );
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        let messages = replies(&written, &closed);
        assert_eq!(messages.len(), 1);
        assert!(matches!(messages[0], Message::Error { .. }));
    }

    #[test]
    fn lines_up_to_max_line_pass_and_one_byte_over_disconnects() {
        let padded_refresh = |total_len: usize| {
            let body = b"{\"type\":\"refresh\"}";
            let pad = total_len - body.len() - 1;
            let mut line = Vec::with_capacity(total_len);
            line.extend_from_slice(body);
            line.resize(body.len() + pad, b' ');
            line.push(b'\n');
            assert_eq!(line.len(), total_len);
            line
        };

        let mut input = Vec::new();
        input.extend_from_slice(&padded_refresh(MAX_LINE - 1));
        input.extend_from_slice(&padded_refresh(MAX_LINE));
        input.extend_from_slice(&padded_refresh(MAX_LINE + 1));
        input.extend_from_slice(b"{\"type\":\"set_paused\",\"paused\":true}\n");

        let (heard, written, closed) = drive(input);
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));
        assert_eq!(
            heard.recv_timeout(WAIT).unwrap(),
            Event::Said(1, Command::Refresh)
        );
        assert_eq!(
            heard.recv_timeout(WAIT).unwrap(),
            Event::Said(1, Command::Refresh)
        );
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        assert_eq!(replies(&written, &closed), vec![error("line too long")]);
    }
}
