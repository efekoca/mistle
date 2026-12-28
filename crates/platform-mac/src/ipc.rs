//! The Unix socket Home talks to the agent over.

use std::fs;
use std::io;
use std::net::Shutdown;
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::thread;
use std::time::Duration;

use effects_core::ipc::server::{Client, Event, Server};

const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

fn attach(
    server: &Server,
    id: Client,
    stream: UnixStream,
    write_timeout: Duration,
    on: Arc<impl Fn(&Server, Event) + Send + Sync + 'static>,
) -> io::Result<()> {
    stream.set_write_timeout(Some(write_timeout))?;
    let writer = stream.try_clone()?;
    let closer = stream.try_clone()?;
    server.join(
        id,
        stream,
        writer,
        move || {
            let _ = closer.shutdown(Shutdown::Both);
        },
        on,
    )
}

/// Listens at `path`, which only this user may reach, and hands what clients do to `on`, on the
/// clients' threads; lines that are not commands are answered here. Fails if another agent answers
/// at `path`.
pub(crate) fn listen(
    path: &Path,
    on: impl Fn(&Server, Event) + Send + Sync + 'static,
) -> io::Result<Server> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    // Two simultaneous launches must not unlink each other's freshly bound sockets.
    let busy = || io::Error::new(io::ErrorKind::AddrInUse, "another agent is listening");
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_EXLOCK | libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path.with_extension("lock"))
        .map_err(|e| {
            if e.kind() == io::ErrorKind::WouldBlock {
                busy()
            } else {
                e
            }
        })?;
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_socket() => {
            match UnixStream::connect(path) {
                Ok(_) => return Err(busy()),
                Err(e)
                    if e.kind() == io::ErrorKind::ConnectionRefused
                        || e.raw_os_error() == Some(libc::EPROTOTYPE) => {}
                Err(e) => return Err(e),
            }
            fs::remove_file(path)?;
        }
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "expected a socket",
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    let server = Server::default();
    let on = Arc::new(on);
    let s = server.clone();
    thread::Builder::new().name("ipc".into()).spawn(move || {
        let _lock = lock;
        let next = AtomicU64::new(1);
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(stream) => stream,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    // At the file descriptor limit the next accept would fail immediately too.
                    thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            let id = next.fetch_add(1, Relaxed);
            if let Err(e) = attach(&s, id, stream, WRITE_TIMEOUT, on.clone()) {
                eprintln!("ipc client {id}: {e}");
            }
        }
    })?;
    Ok(server)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    use effects_core::ipc::{Command, MAX_LINE, Message};

    const WAIT: Duration = Duration::from_secs(2);

    fn error(message: &str) -> Message {
        Message::Error {
            message: message.into(),
        }
    }

    /// A fresh socket path, and a server there that reports its events.
    fn serve(name: &str) -> (PathBuf, Server, Receiver<Event>) {
        let dir = std::env::temp_dir().join(format!("dw-ipc-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("agent.sock");
        let (events, heard) = channel();
        let events = Mutex::new(events);
        let server = listen(&path, move |_, e| {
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
        // The agent may hang up before the rest of the line is written.
        let _ = s.write_all(&vec![b' '; MAX_LINE + 10]);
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
    fn simultaneous_launches_keep_one_listener_and_leave_regular_files_alone() {
        let dir = std::env::temp_dir().join(format!("dw-race-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.sock");
        fs::write(&path, "keep").unwrap();
        assert_eq!(
            listen(&path, |_, _| {}).err().unwrap().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "keep");
        fs::remove_file(&path).unwrap();
        let start = std::sync::Barrier::new(4);
        let winners = thread::scope(|scope| {
            let jobs: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        match listen(&path, |_, _| {}) {
                            Ok(_) => 1,
                            Err(e) if e.kind() == io::ErrorKind::AddrInUse => 0,
                            Err(e) => panic!("{e}"),
                        }
                    })
                })
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap()).sum::<usize>()
        });
        assert_eq!(winners, 1);
        UnixStream::connect(&path).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_stale_socket_is_replaced_but_a_live_agent_is_left_alone() {
        let (path, _server, _heard) = serve("live");
        assert_eq!(
            listen(&path, |_, _| {}).err().map(|e| e.kind()),
            Some(io::ErrorKind::AddrInUse)
        );
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&path), mode(path.parent().unwrap())), (0o600, 0o700));

        // A socket file no one listens at. Not a closed stream listener: a test spawning a process
        // meanwhile can inherit it before close-on-exec is set, and keep it answering.
        let stale = path.with_file_name("stale.sock");
        drop(std::os::unix::net::UnixDatagram::bind(&stale).unwrap());
        assert!(stale.exists());
        let _server = listen(&stale, |_, _| {}).unwrap();
        UnixStream::connect(&stale).unwrap();
    }

    #[test]
    fn a_non_reading_unix_client_is_dropped_and_unblocks_both_ends() {
        use std::io::Read;

        let server = Server::default();
        let (events, heard) = channel();
        let on = {
            let events = Mutex::new(events);
            Arc::new(move |_: &Server, e| {
                let _ = events.lock().unwrap().send(e);
            })
        };

        let (slow_srv, mut slow_cli) = UnixStream::pair().unwrap();
        slow_cli.set_read_timeout(Some(WAIT)).unwrap();
        attach(&server, 1, slow_srv, WRITE_TIMEOUT, Arc::clone(&on)).unwrap();

        let (fast_srv, fast_cli) = UnixStream::pair().unwrap();
        fast_cli.set_read_timeout(Some(WAIT)).unwrap();
        let mut fast_in = BufReader::new(fast_cli);
        attach(&server, 2, fast_srv, WRITE_TIMEOUT, Arc::clone(&on)).unwrap();

        let mut joined = [
            heard.recv_timeout(WAIT).unwrap(),
            heard.recv_timeout(WAIT).unwrap(),
        ];
        joined.sort_by_key(|e| match e {
            Event::Joined(id) => *id,
            other => panic!("unexpected event {other:?}"),
        });
        assert_eq!(joined, [Event::Joined(1), Event::Joined(2)]);

        // Flood client 1 without reading from slow_cli until its kernel buffer and 64-line queue
        // fill; shutdown(Both) ends both reader and writer well before the 5 s timeout.
        let mut left = false;
        let big = error(&"x".repeat(4096));
        for _ in 0..512 {
            server.send(1, &big);
            if heard.try_recv() == Ok(Event::Left(1)) {
                left = true;
                break;
            }
        }
        if !left {
            assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        }
        assert!(
            server.has_clients(),
            "healthy client 2 should stay connected"
        );
        server.broadcast(&error("still alive"));
        assert_eq!(answer(&mut fast_in), error("still alive"));

        // Draining slow_cli reaches EOF once the server shuts down both directions.
        let mut drained = Vec::new();
        slow_cli.read_to_end(&mut drained).unwrap();
    }

    #[test]
    fn a_stalled_unix_client_hits_the_write_timeout_and_disconnects() {
        use std::io::Read;

        let server = Server::default();
        let (events, heard) = channel();
        let on = {
            let events = Mutex::new(events);
            Arc::new(move |_: &Server, e| {
                let _ = events.lock().unwrap().send(e);
            })
        };

        let (srv, mut cli) = UnixStream::pair().unwrap();
        cli.set_read_timeout(Some(WAIT)).unwrap();
        attach(&server, 1, srv, Duration::from_millis(50), on).unwrap();
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));

        // 20 x 32 KiB fills the socket buffer without overflowing the 64-line queue.
        let chunk = error(&"y".repeat(32 * 1024));
        for _ in 0..20 {
            server.send(1, &chunk);
        }
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        assert!(!server.has_clients());

        let mut drained = Vec::new();
        cli.read_to_end(&mut drained).unwrap();
    }

    #[test]
    fn connections_past_the_client_cap_are_closed_immediately() {
        use effects_core::ipc::server::MAX_CLIENTS;

        let (path, _server, heard) = serve("cap");
        let mut clients = Vec::new();
        for _ in 0..MAX_CLIENTS {
            clients.push(connect(&path, &heard));
        }

        let extra = UnixStream::connect(&path).unwrap();
        // macOS refuses a timeout once the other end has closed, as it may have by now.
        let _ = extra.set_read_timeout(Some(WAIT));
        let mut extra_in = BufReader::new(extra);
        let mut line = String::new();
        assert_eq!(extra_in.read_line(&mut line).unwrap(), 0);
        assert!(heard.try_recv().is_err());

        let (_, _, dropped_id) = clients.pop().unwrap();
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(dropped_id));

        let _reconnected = connect(&path, &heard);
    }
}
