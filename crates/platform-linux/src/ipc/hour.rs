//! What Home and the agent say about the time of day the wallpaper keeps. The shared protocol
//! doesn't know it, as on the Mac the picture itself follows the clock; the Windows agent says it
//! the same way.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

use effects_core::ipc::MAX_LINE;
use effects_core::wallpaper::time::WallpaperTime;
use serde::Deserialize;

/// What the wallpaper keeps to now, for every line that tells the agent's state.
pub type Kept = Arc<Mutex<WallpaperTime>>;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename = "set_wallpaper_time",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Asked {
    SetWallpaperTime { time: WallpaperTime },
}

fn asked(line: &[u8]) -> Option<WallpaperTime> {
    match serde_json::from_slice(line) {
        Ok(Asked::SetWallpaperTime { time }) => Some(time),
        Err(_) => None,
    }
}

/// Takes the lines that ask for a time out of what a client says.
pub struct Heard<R, F> {
    stream: BufReader<R>,
    line: Vec<u8>,
    given: usize,
    /// The last piece ended before its line did.
    amid: bool,
    ask: F,
}

impl<R: Read, F: FnMut(WallpaperTime)> Heard<R, F> {
    pub fn new(stream: R, ask: F) -> Self {
        Self {
            stream: BufReader::new(stream),
            line: Vec::new(),
            given: 0,
            amid: false,
            ask,
        }
    }
}

impl<R: Read, F: FnMut(WallpaperTime)> Read for Heard<R, F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.given == self.line.len() {
            self.line.clear();
            self.given = 0;
            let mut piece = (&mut self.stream).take(MAX_LINE as u64);
            if piece.read_until(b'\n', &mut self.line)? == 0 {
                return Ok(0);
            }
            let ends = self.line.ends_with(b"\n");
            if !std::mem::replace(&mut self.amid, !ends)
                && let Some(time) = asked(&self.line)
            {
                (self.ask)(time);
                self.line.clear();
            }
        }
        let rest = &self.line[self.given..];
        let n = rest.len().min(buffer.len());
        buffer[..n].copy_from_slice(&rest[..n]);
        self.given += n;
        Ok(n)
    }
}

/// Adds the time to every state the server writes, which it does a whole line at a time.
pub struct Told<W>(pub W, pub Kept);

impl<W: Write> Write for Told<W> {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        const STATE: &[u8] = b"{\"type\":\"state\",";
        match line.strip_suffix(b"}\n") {
            Some(state) if line.starts_with(STATE) => {
                let time = *self.1.lock().expect("no panic while held");
                let time = serde_json::to_string(&time)?;
                let mut whole = state.to_vec();
                whole.extend_from_slice(b",\"wallpaper_time\":");
                whole.extend_from_slice(time.as_bytes());
                whole.extend_from_slice(b"}\n");
                self.0.write_all(&whole)?;
            }
            _ => self.0.write_all(line)?,
        }
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_taken_out_and_every_other_line_goes_through() {
        let long = "x".repeat(MAX_LINE + 5);
        let ask = r#"{"type":"set_wallpaper_time","time":"night"}"#;
        let lines = [
            r#"{"type":"refresh"}"#,
            r#"{"type":"set_wallpaper_time","time":"noon"}"#,
            &format!("{long}{ask}"),
            "last",
        ];
        let said = format!("{ask}\n{}\n{ask}\r\n{}", lines[..3].join("\n"), lines[3]);
        let mut asks = Vec::new();
        let mut heard = String::new();
        Heard::new(said.as_bytes(), |time| asks.push(time))
            .read_to_string(&mut heard)
            .unwrap();
        assert_eq!(asks, [WallpaperTime::Night; 2]);
        assert!(heard == lines.join("\n"));
    }

    #[test]
    fn only_a_state_tells_the_time() {
        let kept = Kept::default();
        let mut wire = Vec::new();
        let mut told = Told(&mut wire, kept.clone());
        told.write_all(b"{\"type\":\"state\",\"version\":3}\n")
            .unwrap();
        *kept.lock().unwrap() = WallpaperTime::Day;
        told.write_all(b"{\"type\":\"state\",\"version\":3}\n")
            .unwrap();
        told.write_all(b"{\"type\":\"error\",\"message\":\"m\"}\n")
            .unwrap();
        let expected = concat!(
            "{\"type\":\"state\",\"version\":3,\"wallpaper_time\":\"auto\"}\n",
            "{\"type\":\"state\",\"version\":3,\"wallpaper_time\":\"day\"}\n",
            "{\"type\":\"error\",\"message\":\"m\"}\n",
        );
        assert_eq!(String::from_utf8(wire).unwrap(), expected);
    }
}
