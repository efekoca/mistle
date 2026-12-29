//! Programs that Mistle starts.

use std::io;
use std::process::Command;

/// The program is told when the session ends. The agent holds those signals back for its loop, and
/// what it starts would do so too.
#[cfg(unix)]
pub fn heeding(command: &mut Command) -> &mut Command {
    use std::os::unix::process::CommandExt;
    // SAFETY: what `heed` calls is allowed between fork and exec.
    unsafe {
        command.pre_exec(|| {
            heed();
            io::Result::Ok(())
        })
    }
}

/// Has the signals that end a session end this program again, unless they are handled.
#[cfg(unix)]
pub fn heed() {
    // SAFETY: plain calls; `sigemptyset` initialises the set.
    unsafe {
        let mut none = std::mem::zeroed::<libc::sigset_t>();
        libc::sigemptyset(&mut none);
        libc::pthread_sigmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
    }
}

/// Whether one of these signals waits for an agent that isn't in its loop.
#[cfg(any(target_os = "linux", all(test, unix)))]
pub fn is_told_to_end() -> bool {
    // SAFETY: plain calls; `sigpending` fills in the set.
    unsafe {
        let mut waiting = std::mem::zeroed::<libc::sigset_t>();
        libc::sigpending(&mut waiting);
        [libc::SIGTERM, libc::SIGINT, libc::SIGHUP]
            .iter()
            .any(|&signal| libc::sigismember(&waiting, signal) == 1)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn a_held_back_signal_is_seen() {
        let seen = std::thread::spawn(|| {
            // SAFETY: plain calls on this thread only; the signal goes to it and ends with it.
            unsafe {
                let mut set = std::mem::zeroed::<libc::sigset_t>();
                libc::sigemptyset(&mut set);
                libc::sigaddset(&mut set, libc::SIGHUP);
                libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
                let before = is_told_to_end();
                libc::pthread_kill(libc::pthread_self(), libc::SIGHUP);
                [before, is_told_to_end()]
            }
        });
        assert_eq!(seen.join().unwrap(), [false, true]);
    }

    #[test]
    fn a_program_ends_when_it_is_told_to() {
        let told = std::thread::spawn(|| {
            // SAFETY: plain calls on this thread only.
            unsafe {
                let mut set = std::mem::zeroed::<libc::sigset_t>();
                libc::sigemptyset(&mut set);
                libc::sigaddset(&mut set, libc::SIGTERM);
                libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
            }
            let mut child = heeding(Command::new("sleep").arg("5")).spawn().unwrap();
            // SAFETY: a plain call; the child is ours.
            unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
            child.wait().unwrap().signal()
        });
        assert_eq!(told.join().unwrap(), Some(libc::SIGTERM));
    }
}
