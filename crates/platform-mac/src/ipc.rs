//! The Unix socket Home talks to the agent over. Every client gets a thread that reads its lines
//! and one that writes to it, so whoever answers never waits on a socket.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use effects_core::ipc::{Command, MAX_LINE, Message};

pub(crate) type Client = u64;

#[derive(Debug, PartialEq)]
pub(crate) enum Event {
    Joined(Client),
    Said(Client, Command),
    Left(Client),
}

/// The clients connected now.
#[derive(Clone, Default)]
pub(crate) struct Server {
    clients: Arc<Mutex<HashMap<Client, Sender<String>>>>,
}

impl Server {
    /// Listens at `path`, which only this user may reach, and hands what clients do to `on`, on
    /// the clients' threads; lines that are not commands are answered here. Fails if another
    /// agent answers at `path`.
    pub fn listen(
        path: &Path,
        on: impl Fn(&Server, Event) + Send + Sync + 'static,
    ) -> io::Result<Server> {
        if UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "another agent is listening",
            ));
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        let server = Server::default();
        let on = Arc::new(on);
        let s = server.clone();
        thread::Builder::new().name("ipc".into()).spawn(move || {
            let next = AtomicU64::new(1);
            for stream in listener.incoming().flatten() {
                let id = next.fetch_add(1, Relaxed);
                if let Err(e) = s.join(id, stream, on.clone()) {
                    eprintln!("ipc client {id}: {e}");
                }
            }
        })?;
        Ok(server)
    }

    fn join(
        &self,
        id: Client,
        stream: UnixStream,
        on: Arc<impl Fn(&Server, Event) + Send + Sync + 'static>,
    ) -> io::Result<()> {
        let mut writer = stream.try_clone()?;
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
                server.read(id, stream, &*on);
                server.clients.lock().unwrap().remove(&id);
                on(&server, Event::Left(id));
            })?;
        Ok(())
    }

    /// Reads `id`'s lines until it leaves, or sends one longer than `MAX_LINE`.
    fn read(&self, id: Client, stream: UnixStream, on: &impl Fn(&Server, Event)) {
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
    use std::path::PathBuf;
    use std::sync::mpsc::Receiver;
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(2);

    /// A fresh socket path, and a server there that reports its events.
    fn serve(name: &str) -> (PathBuf, Server, Receiver<Event>) {
        let dir = std::env::temp_dir().join(format!("dw-ipc-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("agent.sock");
        let (events, heard) = channel();
        let events = Mutex::new(events);
        let server = Server::listen(&path, move |_, e| {
            let _ = events.lock().unwrap().send(e);
        })
        .unwrap();
        (path, server, heard)
    }

    fn connect(path: &Path, heard: &Receiver<Event>) -> (UnixStream, BufReader<UnixStream>, u64) {
        let stream = UnixStream::connect(path).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let reader = BufReader::new(stream.try_clone().unwrap());
        let Event::Joined(id) = heard.recv_timeout(WAIT).unwrap() else {
            panic!("joins first")
        };
        (stream, reader, id)
    }

    fn answer(reader: &mut BufReader<UnixStream>) -> Message {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    #[test]
    fn clients_are_heard_and_answered_apart_and_together() {
        let (path, server, heard) = serve("two");
        let (mut a, mut a_in, a_id) = connect(&path, &heard);
        let (_b, mut b_in, b_id) = connect(&path, &heard);
        a.write_all(b"{\"type\":\"set_paused\",\"paused\":true}\n\n")
            .unwrap();
        assert_eq!(
            heard.recv_timeout(WAIT).unwrap(),
            Event::Said(a_id, Command::SetPaused { paused: true })
        );
        server.send(b_id, &error("to b"));
        assert_eq!(answer(&mut b_in), error("to b"));
        server.broadcast(&error("to all"));
        assert_eq!(answer(&mut a_in), error("to all"));
        assert_eq!(answer(&mut b_in), error("to all"));
        drop(a);
        drop(a_in);
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(a_id));
    }

    #[test]
    fn a_bad_line_is_answered_and_the_client_stays() {
        let (path, _server, heard) = serve("bad");
        let (mut s, mut input, id) = connect(&path, &heard);
        s.write_all(b"not json\n{\"type\":\"toggle\"}\n").unwrap();
        for _ in 0..2 {
            assert!(matches!(answer(&mut input), Message::Error { .. }));
        }
        s.write_all(b"{\"type\":\"end_preview\"}\n").unwrap();
        assert_eq!(
            heard.recv_timeout(WAIT).unwrap(),
            Event::Said(id, Command::EndPreview)
        );
    }

    #[test]
    fn an_overlong_line_is_refused_and_ends_the_connection() {
        let (path, _server, heard) = serve("long");
        let (mut s, mut input, id) = connect(&path, &heard);
        s.write_all(&vec![b' '; MAX_LINE + 10]).unwrap();
        assert_eq!(answer(&mut input), error("line too long"));
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(id));
    }

    #[test]
    fn a_client_that_leaves_mid_line_says_nothing() {
        let (path, _server, heard) = serve("half");
        let (mut s, _input, id) = connect(&path, &heard);
        s.write_all(b"{\"type\":\"set_paused\",\"paused\":tr")
            .unwrap();
        s.shutdown(std::net::Shutdown::Both).unwrap();
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(id));
    }

    #[test]
    fn a_stale_socket_is_replaced_but_a_live_agent_is_left_alone() {
        let (path, _server, _heard) = serve("live");
        assert_eq!(
            Server::listen(&path, |_, _| {}).err().map(|e| e.kind()),
            Some(io::ErrorKind::AddrInUse)
        );
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&path), mode(path.parent().unwrap())), (0o600, 0o700));

        // A socket file no one listens at. Not a closed stream listener: a test spawning a process
        // meanwhile can inherit it before close-on-exec is set, and keep it answering.
        let stale = path.with_file_name("stale.sock");
        drop(std::os::unix::net::UnixDatagram::bind(&stale).unwrap());
        assert!(stale.exists());
        let _server = Server::listen(&stale, |_, _| {}).unwrap();
        UnixStream::connect(&stale).unwrap();
    }
}
