//! Mistle's window on Linux: the page that `home-win` carries, in the desktop's own Qt WebEngine.
//! Only [`qt`] needs Linux; the rest builds, and is tested, on every Unix.

pub mod movie;
pub mod page;
mod words;

#[cfg(unix)]
pub mod agent;
#[cfg(unix)]
pub mod host;
#[cfg(target_os = "linux")]
pub mod qt;
#[cfg(unix)]
pub mod single;
