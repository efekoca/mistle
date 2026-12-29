//! The line to the agent, over its socket. It comes back by itself when the agent does.

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use home_win::client::{LineBuffer, RECONNECT_DELAY};

/// An agent that takes no lines for this long is as good as gone.
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    Opened,
    Line(Vec<u8>),
    Lost,
}

type Line = Arc<Mutex<Option<UnixStream>>>;

pub struct Agent {
    line: Line,
    again: Sender<()>,
}

impl Agent {
    /// Hands what it hears to `on`, on a thread of its own, for as long as the program runs.
    pub fn call(socket: PathBuf, on: impl Fn(Heard) + Send + 'static) -> Self {
        let line = Line::default();
        let (again, asked) = mpsc::channel();
        let kept = line.clone();
        thread::spawn(move || {
            loop {
                if let Ok(stream) = UnixStream::connect(&socket)
                    && stream.set_write_timeout(Some(PATIENCE)).is_ok()
                    && let Ok(writer) = stream.try_clone()
                {
                    set(&kept, Some(writer));
                    on(Heard::Opened);
                    listen(stream, &on);
                    set(&kept, None);
                }
                on(Heard::Lost);
                if asked.recv_timeout(RECONNECT_DELAY) == Err(RecvTimeoutError::Disconnected) {
                    return;
                }
            }
        });
        Self { line, again }
    }

    pub fn send(&self, line: &[u8]) {
        let mut stream = self.line.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = stream.as_mut()
            && open.write_all(line).is_err()
        {
            let _ = open.shutdown(Shutdown::Both);
            *stream = None;
        }
    }

    /// Hangs up, and calls again without waiting.
    pub fn redial(&self) {
        // The old line first: the new one may be there as soon as it is asked for.
        if let Some(open) = &*self.line.lock().unwrap_or_else(PoisonError::into_inner) {
            let _ = open.shutdown(Shutdown::Both);
        }
        let _ = self.again.send(());
    }
}

fn set(line: &Line, stream: Option<UnixStream>) {
    *line.lock().unwrap_or_else(PoisonError::into_inner) = stream;
}

fn listen(mut stream: UnixStream, on: &impl Fn(Heard)) {
    let mut lines = LineBuffer::new();
    let mut chunk = [0; 16 * 1024];
    while let Ok(read @ 1..) = stream.read(&mut chunk) {
        let Ok(whole) = lines.push(&chunk[..read]) else {
            return;
        };
        for line in whole {
            on(Heard::Line(line));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixListener;

    #[test]
    fn it_talks_and_calls_again_after_the_agent_restarts() {
        let dir = std::env::temp_dir().join(format!("mistle-line-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("agent.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let (tell, heard) = mpsc::channel();
        let agent = Agent::call(socket, move |event| tell.send(event).unwrap());
        let next = || heard.recv_timeout(Duration::from_secs(5)).unwrap();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            assert_eq!(next(), Heard::Opened);
            stream.write_all(b"one\ntw").unwrap();
            assert_eq!(next(), Heard::Line(b"one".into()));
            stream.write_all(b"o\n").unwrap();
            assert_eq!(next(), Heard::Line(b"two".into()));
            agent.send(b"back\n");
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            assert_eq!(line, "back\n");
            drop(stream);
            assert_eq!(next(), Heard::Lost);
            agent.redial();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
