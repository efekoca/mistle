//! Every client gets a thread that reads its lines and one that writes to it, so whoever answers
//! never waits on a stream.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;

use super::{Command, MAX_LINE, Message};

pub type Client = u64;

/// Lines buffered for one client before it is dropped as too slow.
pub const MAX_QUEUED: usize = 64;
/// Connected clients at most; extra connections are closed at once.
pub const MAX_CLIENTS: usize = 16;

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
    outgoing: SyncSender<String>,
    close: Arc<dyn Fn() + Send + Sync>,
    // A client can connect while the main thread is still refreshing its
    // first snapshot. In particular the wallpaper checks may not have run.
    received_state: bool,
}

impl Server {
    fn register(
        &self,
        id: Client,
        outgoing: SyncSender<String>,
        close: Arc<dyn Fn() + Send + Sync>,
    ) -> bool {
        let mut clients = self.clients.lock().unwrap();
        if clients.len() >= MAX_CLIENTS {
            return false;
        }
        clients.insert(
            id,
            Peer {
                outgoing,
                close,
                received_state: false,
            },
        );
        true
    }

    /// Starts reading and writing threads for `id` and hands what it does to `on`, on its reading
    /// thread; lines that are not commands are answered here. `close` is called when a client is
    /// dropped for a full queue or write failure so blocked reads and writes unwind.
    pub fn join(
        &self,
        id: Client,
        reader: impl Read + Send + 'static,
        mut writer: impl Write + Send + 'static,
        close: impl Fn() + Send + Sync + 'static,
        on: Arc<impl Fn(&Server, Event) + Send + Sync + 'static>,
    ) -> io::Result<()> {
        let (send, lines) = sync_channel::<String>(MAX_QUEUED);
        let close: Arc<dyn Fn() + Send + Sync> = Arc::new(close);
        if !self.register(id, send, Arc::clone(&close)) {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                "too many clients",
            ));
        }
        let write_server = self.clone();
        let write_close = Arc::clone(&close);
        thread::Builder::new()
            .name("ipc-write".into())
            .spawn(move || {
                for line in lines {
                    if writer.write_all(line.as_bytes()).is_err() {
                        write_server.clients.lock().unwrap().remove(&id);
                        write_close();
                        break;
                    }
                }
            })
            .inspect_err(|_| {
                self.clients.lock().unwrap().remove(&id);
            })?;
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
                close();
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
        let mut drop_close = None;
        {
            let mut clients = self.clients.lock().unwrap();
            if let Some(client) = clients.get_mut(&id) {
                client.received_state |= matches!(message, Message::State(_));
                if client.outgoing.try_send(message.line()).is_err() {
                    drop_close = clients.remove(&id).map(|peer| peer.close);
                }
            }
        }
        if let Some(close) = drop_close {
            close();
        }
    }

    pub fn broadcast(&self, message: &Message) {
        let line = message.line();
        let is_state = matches!(message, Message::State(_));
        let mut dropped = Vec::new();
        {
            let mut clients = self.clients.lock().unwrap();
            clients.retain(|_, client| {
                if (!is_state || client.received_state)
                    && client.outgoing.try_send(line.clone()).is_err()
                {
                    dropped.push(Arc::clone(&client.close));
                    return false;
                }
                true
            });
        }
        for close in dropped {
            close();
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
    use std::sync::Condvar;
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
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
                || {},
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
            let (send, lines) = sync_channel(MAX_QUEUED);
            assert!(server.register(id, send, Arc::new(|| {})));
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

    #[derive(Default)]
    struct GateState {
        open: bool,
        closed: bool,
    }

    /// Coordinates a blocking test reader/writer with `Server`'s close callback without sleeps.
    #[derive(Default)]
    struct Gate {
        state: Mutex<GateState>,
        wake: Condvar,
    }

    impl Gate {
        fn open(&self) {
            self.state.lock().unwrap().open = true;
            self.wake.notify_all();
        }

        fn close(&self) {
            self.state.lock().unwrap().closed = true;
            self.wake.notify_all();
        }

        fn wait_close(&self) {
            let mut state = self.state.lock().unwrap();
            while !state.closed {
                state = self.wake.wait(state).unwrap();
            }
        }

        fn wait_write(&self) -> io::Result<()> {
            let mut state = self.state.lock().unwrap();
            while !state.open && !state.closed {
                state = self.wake.wait(state).unwrap();
            }
            if state.closed {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
            } else {
                Ok(())
            }
        }
    }

    struct BlockingReader(Arc<Gate>);

    impl Read for BlockingReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            self.0.wait_close();
            Ok(0)
        }
    }

    struct EofReader(Receiver<()>);

    impl Read for EofReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            let _ = self.0.recv();
            Ok(0)
        }
    }

    struct BlockingSink {
        gate: Arc<Gate>,
        entered: Option<Sender<()>>,
        written: Arc<Mutex<Vec<u8>>>,
        _closed: Sender<()>,
    }

    impl Write for BlockingSink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if let Some(tx) = self.entered.take() {
                let _ = tx.send(());
            }
            self.gate.wait_write()?;
            self.written.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn slow_client_with_blocked_sink_is_dropped_and_unblocks_reader_and_writer() {
        let server = Server::default();
        let (events_tx, heard) = channel();
        let on = {
            let tx = Mutex::new(events_tx);
            Arc::new(move |_: &Server, e| {
                let _ = tx.lock().unwrap().send(e);
            })
        };

        let slow_gate = Arc::new(Gate::default());
        let (entered_tx, entered_rx) = channel();
        let (slow_done_tx, slow_done_rx) = channel();
        server
            .join(
                1,
                BlockingReader(Arc::clone(&slow_gate)),
                BlockingSink {
                    gate: Arc::clone(&slow_gate),
                    entered: Some(entered_tx),
                    written: Arc::new(Mutex::new(Vec::new())),
                    _closed: slow_done_tx,
                },
                {
                    let gate = Arc::clone(&slow_gate);
                    move || gate.close()
                },
                Arc::clone(&on),
            )
            .unwrap();

        let (fast_eof_tx, fast_eof_rx) = channel();
        let fast_written = Arc::new(Mutex::new(Vec::new()));
        let (fast_done_tx, fast_done_rx) = channel();
        server
            .join(
                2,
                EofReader(fast_eof_rx),
                Sink {
                    written: Arc::clone(&fast_written),
                    _closed: fast_done_tx,
                },
                || {},
                Arc::clone(&on),
            )
            .unwrap();

        let mut joined = [
            heard.recv_timeout(WAIT).unwrap(),
            heard.recv_timeout(WAIT).unwrap(),
        ];
        joined.sort_by_key(|e| match e {
            Event::Joined(id) => *id,
            other => panic!("unexpected event {other:?}"),
        });
        assert_eq!(joined, [Event::Joined(1), Event::Joined(2)]);

        // Block client 1's writer on the first line, then fill its bounded queue.
        server.send(1, &error("first"));
        entered_rx.recv_timeout(WAIT).unwrap();
        for _ in 0..MAX_QUEUED {
            server.send(1, &error("queued"));
        }
        assert!(heard.try_recv().is_err());

        // One more broadcast overflows client 1's queue, dropping it while client 2 still receives.
        server.broadcast(&error("overflow"));
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        assert_eq!(
            slow_done_rx.recv_timeout(WAIT),
            Err(RecvTimeoutError::Disconnected)
        );

        let _ = fast_eof_tx.send(());
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(2));
        assert_eq!(
            replies(&fast_written, &fast_done_rx),
            vec![error("overflow")]
        );
    }

    #[test]
    fn a_briefly_busy_client_under_the_queue_limit_keeps_every_line() {
        let server = Server::default();
        let (events_tx, heard) = channel();
        let on = {
            let tx = Mutex::new(events_tx);
            Arc::new(move |_: &Server, e| {
                let _ = tx.lock().unwrap().send(e);
            })
        };

        let gate = Arc::new(Gate::default());
        let (entered_tx, entered_rx) = channel();
        let (eof_tx, eof_rx) = channel();
        let written = Arc::new(Mutex::new(Vec::new()));
        let (done_tx, done_rx) = channel();
        server
            .join(
                1,
                EofReader(eof_rx),
                BlockingSink {
                    gate: Arc::clone(&gate),
                    entered: Some(entered_tx),
                    written: Arc::clone(&written),
                    _closed: done_tx,
                },
                {
                    let gate = Arc::clone(&gate);
                    move || gate.close()
                },
                on,
            )
            .unwrap();
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));

        // 1 in-flight + 30 queued simulates a busy Home during a 10 Hz drag burst.
        server.send(1, &error("line-0"));
        entered_rx.recv_timeout(WAIT).unwrap();
        for i in 1..=30 {
            server.broadcast(&error(&format!("line-{i}")));
        }
        assert!(server.has_clients());
        assert!(heard.try_recv().is_err());

        gate.open();
        server.broadcast(&error("after-unblock"));
        // Normal client EOF lets the writer finish draining every queued line.
        let _ = eof_tx.send(());
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        let received = replies(&written, &done_rx);
        assert_eq!(received.len(), 32);
        assert_eq!(received[0], error("line-0"));
        assert_eq!(received[30], error("line-30"));
        assert_eq!(received[31], error("after-unblock"));
    }

    #[test]
    fn writer_failure_drops_the_client_and_ends_its_reader() {
        struct BrokenSink;
        impl Write for BrokenSink {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let server = Server::default();
        let (events_tx, heard) = channel();
        let on = {
            let tx = Mutex::new(events_tx);
            Arc::new(move |_: &Server, e| {
                let _ = tx.lock().unwrap().send(e);
            })
        };
        let gate = Arc::new(Gate::default());
        server
            .join(
                1,
                BlockingReader(Arc::clone(&gate)),
                BrokenSink,
                {
                    let gate = Arc::clone(&gate);
                    move || gate.close()
                },
                on,
            )
            .unwrap();
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));
        server.send(1, &error("ping"));
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        assert!(!server.has_clients());
    }

    #[test]
    fn connections_past_the_client_cap_are_rejected_and_slots_reopen() {
        let server = Server::default();
        let (events_tx, heard) = channel();
        let on = {
            let tx = Mutex::new(events_tx);
            Arc::new(move |_: &Server, e| {
                let _ = tx.lock().unwrap().send(e);
            })
        };
        let mut gates = Vec::new();
        for id in 1..=(MAX_CLIENTS as Client) {
            let gate = Arc::new(Gate::default());
            gate.open();
            server
                .join(
                    id,
                    BlockingReader(Arc::clone(&gate)),
                    io::sink(),
                    {
                        let gate = Arc::clone(&gate);
                        move || gate.close()
                    },
                    Arc::clone(&on),
                )
                .unwrap();
            gates.push(gate);
        }
        for _ in 0..MAX_CLIENTS {
            assert!(matches!(
                heard.recv_timeout(WAIT).unwrap(),
                Event::Joined(_)
            ));
        }

        let extra_gate = Arc::new(Gate::default());
        let err = server
            .join(
                (MAX_CLIENTS + 1) as Client,
                BlockingReader(Arc::clone(&extra_gate)),
                io::sink(),
                || {},
                Arc::clone(&on),
            )
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::ConnectionRefused);
        assert!(heard.try_recv().is_err());

        gates[0].close();
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));

        let reopened = Arc::new(Gate::default());
        reopened.open();
        server
            .join(
                (MAX_CLIENTS + 2) as Client,
                BlockingReader(Arc::clone(&reopened)),
                io::sink(),
                {
                    let gate = Arc::clone(&reopened);
                    move || gate.close()
                },
                Arc::clone(&on),
            )
            .unwrap();
        assert_eq!(
            heard.recv_timeout(WAIT).unwrap(),
            Event::Joined((MAX_CLIENTS + 2) as Client)
        );

        for gate in gates.into_iter().skip(1) {
            gate.close();
        }
        reopened.close();
    }
}
