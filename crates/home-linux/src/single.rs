//! One window at a time: a second start hands its wish to the first.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::thread;
use std::time::Duration;

const LONGEST: u64 = 4096;

/// What a start asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wish {
    pub tour: bool,
    /// The desktop's leave to come to the front; empty without one.
    pub token: String,
}

impl Wish {
    fn write(&self) -> String {
        format!("{}{}", if self.tour { '1' } else { '0' }, self.token)
    }

    fn read(text: &str) -> Option<Self> {
        let token = text.get(1..)?.to_owned();
        Some(Self {
            tour: text.starts_with('1'),
            token,
        })
    }
}

/// True for the first; its `on` hears the wishes of the later ones, on another thread.
pub fn first(socket: &Path, wish: &Wish, on: impl Fn(Wish) + Send + 'static) -> io::Result<bool> {
    if let Ok(mut other) = UnixStream::connect(socket) {
        other.write_all(wish.write().as_bytes())?;
        return Ok(false);
    }
    if let Some(folder) = socket.parent() {
        fs::create_dir_all(folder)?;
    }
    match fs::remove_file(socket) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(socket)?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600))?;
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut text = String::new();
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            if stream.take(LONGEST).read_to_string(&mut text).is_ok()
                && let Some(wish) = Wish::read(&text)
            {
                on(wish);
            }
        }
    });
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_second_start_reaches_the_first_and_a_dead_one_is_replaced() {
        let dir = std::env::temp_dir().join(format!("mistle-first-{}", std::process::id()));
        let socket = dir.join("home.sock");
        fs::create_dir_all(&dir).unwrap();
        drop(UnixListener::bind(&socket).unwrap());
        let (tell, heard) = mpsc::channel();
        let on = move |wish| tell.send(wish).unwrap();
        assert!(first(&socket, &Wish::default(), on).unwrap());
        for wish in [
            Wish {
                tour: true,
                token: "kwin-7".into(),
            },
            Wish::default(),
        ] {
            assert!(!first(&socket, &wish, |_| ()).unwrap());
            assert_eq!(heard.recv_timeout(Duration::from_secs(5)).unwrap(), wish);
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
