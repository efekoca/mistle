//! Programs that Mistle starts.

use std::process::Command;

/// The program is told when the session ends. The agent holds those signals back for its loop, and
/// what it starts would do so too.
#[cfg(unix)]
pub fn heeding(command: &mut Command) -> &mut Command {
    use std::os::unix::process::CommandExt;
    // SAFETY: plain calls, allowed between fork and exec; `sigemptyset` initialises the set.
    unsafe {
        command.pre_exec(|| {
            let mut none = std::mem::zeroed::<libc::sigset_t>();
            libc::sigemptyset(&mut none);
            libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
            Ok(())
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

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
