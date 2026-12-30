//! The Unix socket other programs of the same user talk to the agent over. Holding its lock also
//! makes this the only agent that writes the settings beside it.

use std::fs::{self, File};
use std::io;
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::thread;
use std::time::Duration;

use effects_core::ipc::server::{Client, Event, Server};
use effects_core::wallpaper::time::WallpaperTime;

mod hour;

pub use hour::Kept;
use hour::{Heard, Told};

const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// What clients do.
pub enum Said {
    Shared(Event),
    /// Not in the shared protocol.
    SetWallpaperTime(Client, WallpaperTime),
}

fn attach(
    server: &Server,
    id: Client,
    stream: UnixStream,
    kept: Kept,
    on: Arc<impl Fn(Said) + Send + Sync + 'static>,
) -> io::Result<()> {
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let writer = Told(stream.try_clone()?, kept);
    let closer = stream.try_clone()?;
    let asked = on.clone();
    let reader = Heard::new(stream, move |time| asked(Said::SetWallpaperTime(id, time)));
    server.join(
        id,
        reader,
        writer,
        move || {
            let _ = closer.shutdown(Shutdown::Both);
        },
        Arc::new(move |_: &Server, event| on(Said::Shared(event))),
    )
}

fn busy() -> io::Error {
    io::Error::new(io::ErrorKind::AddrInUse, "another agent is listening")
}

/// Whether an agent listens at `path`.
pub fn is_heard(path: &Path) -> bool {
    UnixStream::connect(path).is_ok()
}

/// The lock lasts as long as the file stays open, however this process ends.
fn lock(path: &Path) -> io::Result<File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    // SAFETY: the descriptor is open for the whole call.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(file);
    }
    let error = io::Error::last_os_error();
    Err(if error.kind() == io::ErrorKind::WouldBlock {
        busy()
    } else {
        error
    })
}

/// Listens at `path`, which only this user may reach, and hands what clients do to `on`, on the
/// clients' threads; lines that are not commands are answered here. Every state goes out with the
/// time `kept` for the wallpaper. Fails if another agent holds `path`.
pub fn listen(
    path: &Path,
    kept: Kept,
    on: impl Fn(Said) + Send + Sync + 'static,
) -> io::Result<Server> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    // Two simultaneous launches must not unlink each other's freshly bound sockets.
    let lock = lock(&path.with_extension("lock"))?;
    match fs::symlink_metadata(path) {
        // The lock is ours, so whoever bound this socket is gone.
        Ok(meta) if meta.file_type().is_socket() => fs::remove_file(path)?,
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
        for stream in listener.incoming().flatten() {
            let id = next.fetch_add(1, Relaxed);
            if let Err(e) = attach(&s, id, stream, kept.clone(), on.clone()) {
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

    use effects_core::ipc::{Command, Message};

    const WAIT: Duration = Duration::from_secs(2);

    fn fresh(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mistle-ipc-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("agent.sock")
    }

    fn serve(path: &Path) -> io::Result<(Server, Receiver<Event>)> {
        let (events, heard) = channel();
        let events = Mutex::new(events);
        let server = listen(path, Kept::default(), move |said| {
            if let Said::Shared(event) = said {
                let _ = events.lock().unwrap().send(event);
            }
        })?;
        Ok((server, heard))
    }

    #[test]
    fn a_command_is_heard_and_a_bad_line_is_answered() {
        let path = fresh("talk");
        let (server, heard) = serve(&path).unwrap();
        let mut stream = UnixStream::connect(&path).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut answer = || {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            serde_json::from_str::<Message>(&line).unwrap()
        };
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));
        stream
            .write_all(b"not json\n{\"type\":\"quit\"}\n")
            .unwrap();
        assert!(matches!(answer(), Message::Error { .. }));
        assert_eq!(
            heard.recv_timeout(WAIT).unwrap(),
            Event::Said(1, Command::Quit)
        );
        let message = "to all".to_owned();
        server.broadcast(&Message::Error {
            message: message.clone(),
        });
        assert_eq!(answer(), Message::Error { message });
        drop((stream, reader));
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Left(1));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_second_agent_is_refused_and_leaves_the_first_one_listening() {
        let path = fresh("second");
        assert!(!is_heard(&path));
        let (_server, heard) = serve(&path).unwrap();
        let refused = serve(&path).err().unwrap();
        assert_eq!(refused.kind(), io::ErrorKind::AddrInUse);
        let _stream = UnixStream::connect(&path).unwrap();
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), Event::Joined(1));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_socket_left_by_a_crash_is_replaced_and_a_file_is_not() {
        let path = fresh("stale");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "keep").unwrap();
        let refused = serve(&path).err().unwrap();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&path).unwrap(), "keep");
        fs::remove_file(&path).unwrap();
        drop(UnixListener::bind(&path).unwrap());
        // A program that another test starts has the socket too until it is on its way.
        let refused = (0..200).any(|_| {
            thread::sleep(Duration::from_millis(10));
            UnixStream::connect(&path).is_err()
        });
        assert!(refused, "nobody listens there");
        let (_server, _heard) = serve(&path).unwrap();
        UnixStream::connect(&path).unwrap();
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
