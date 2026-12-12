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
    clients: Arc<Mutex<HashMap<Client, Sender<String>>>>,
}

impl Server {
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
        self.clients.lock().unwrap().insert(id, send);
        thread::Builder::new()
            .name("ipc-write".into())
            .spawn(move || {
                for line in lines {
                    if writer.write_all(line.as_bytes()).is_err() {
                        break;
                    }
                }
            })?;
        let server = self.clone();
        thread::Builder::new()
            .name("ipc-read".into())
            .spawn(move || {
                on(&server, Event::Joined(id));
                server.read(id, reader, &*on);
                server.clients.lock().unwrap().remove(&id);
                on(&server, Event::Left(id));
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
            let text = String::from_utf8_lossy(&line);
            if text.trim().is_empty() {
                continue;
            }
            match Command::parse(&text) {
                Ok(command) => on(self, Event::Said(id, command)),
                Err(e) => self.send(id, &error(&e)),
            }
        }
    }

    pub fn send(&self, id: Client, message: &Message) {
        if let Some(client) = self.clients.lock().unwrap().get(&id) {
            let _ = client.send(message.line());
        }
    }

    pub fn broadcast(&self, message: &Message) {
        let line = message.line();
        for client in self.clients.lock().unwrap().values() {
            let _ = client.send(line.clone());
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
    fn overlong_line_is_answered_and_ends_the_client() {
        let (heard, written, closed) = drive(vec![b' '; MAX_LINE + 10]);
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        assert_eq!(replies(&written, &closed), vec![error("line too long")]);
    }
}
