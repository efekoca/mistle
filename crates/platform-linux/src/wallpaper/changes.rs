//! Plasma tells nobody that the user has chosen another picture, but it writes down what its
//! desktops show.

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;

use effects_core::profile;

const FILE: &[u8] = b"plasma-org.kde.plasma.desktop-appletsrc";

pub struct Changes(OwnedFd);

impl Changes {
    pub fn follow() -> io::Result<Self> {
        let folder = std::ffi::CString::new(profile::config().as_os_str().as_bytes())?;
        // SAFETY: plain calls; `folder` ends in a nul and outlives them, and the descriptor is ours.
        unsafe {
            let raw = libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK);
            if raw < 0 {
                return Err(io::Error::last_os_error());
            }
            let fd = OwnedFd::from_raw_fd(raw);
            let events = libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE;
            if libc::inotify_add_watch(raw, folder.as_ptr(), events) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(fd))
        }
    }

    /// Whether Plasma has written since the last call.
    pub fn any(&self) -> bool {
        const HEAD: usize = size_of::<libc::inotify_event>();
        let mut any = false;
        let mut bytes = [0u8; 4096];
        loop {
            // SAFETY: the buffer is as large as it says.
            let read =
                unsafe { libc::read(self.0.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len()) };
            let Ok(read @ 1..) = usize::try_from(read) else {
                return any;
            };
            let mut rest = &bytes[..read];
            while let Some(head) = rest.first_chunk::<HEAD>() {
                // Its last field is the length of the name that follows.
                let length = u32::from_ne_bytes([
                    head[HEAD - 4],
                    head[HEAD - 3],
                    head[HEAD - 2],
                    head[HEAD - 1],
                ]) as usize;
                let name = &rest[HEAD..(HEAD + length).min(rest.len())];
                any |= name.split(|&b| b == 0).next() == Some(FILE);
                rest = &rest[(HEAD + length).min(rest.len())..];
            }
        }
    }
}

impl AsFd for Changes {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
