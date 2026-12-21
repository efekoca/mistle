//! Keeps one agent per user session.

const MAX_SID_LEN: usize = 256;

/// Whether `sid` has the syntax of a Windows string SID (`S-<rev>-<auth>(-<subauth>)*`).
///
/// Rejects path/namespace separators and SDDL delimiters before the SID is embedded in kernel
/// object names or security descriptors.
pub fn is_valid_sid(sid: &str) -> bool {
    if sid.len() > MAX_SID_LEN {
        return false;
    }
    let mut parts = sid.split('-');
    let (Some("S"), Some(rev), Some(auth)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let valid_auth = match auth.strip_prefix("0x") {
        Some(hex) => (1..=12).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => digits(auth),
    };
    digits(rev) && valid_auth && parts.all(digits)
}

pub fn mutex_name(user_sid: &str) -> Option<String> {
    is_valid_sid(user_sid).then(|| format!(r"Local\Mistle-{user_sid}"))
}

/// Extracts the Win32 error code from a `FACILITY_WIN32` `HRESULT` (`0x8007_xxxx`).
pub fn win32_code_from_hresult(hr: u32) -> Option<u32> {
    ((hr & 0xFFFF_0000) == 0x8007_0000).then_some(hr & 0x0000_FFFF)
}

/// Seam for talking to an already-running agent before this second process exits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Existing {
    pub user_sid: String,
}

impl Existing {
    pub fn pipe_name(&self) -> Option<String> {
        crate::ipc::pipe_name(&self.user_sid)
    }
}

#[cfg(windows)]
mod sys {
    use std::io;
    use std::mem::size_of;

    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER,
        GetLastError, HANDLE, HLOCAL, LocalFree,
    };
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, OpenProcessToken};
    use windows::core::{PCWSTR, PWSTR};

    use super::{Existing, mutex_name, win32_code_from_hresult};

    #[derive(Debug)]
    struct OwnedHandle(HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if let Err(e) = unsafe { CloseHandle(self.0) } {
                eprintln!("CloseHandle failed: {e}");
            }
        }
    }

    struct LocalMem(HLOCAL);
    impl Drop for LocalMem {
        fn drop(&mut self) {
            if !unsafe { LocalFree(Some(self.0)) }.0.is_null() {
                eprintln!("LocalFree failed");
            }
        }
    }

    /// Holds the per-user single-instance mutex open until the agent exits.
    #[derive(Debug)]
    pub struct Guard {
        _handle: OwnedHandle,
    }

    // Created with `bInitialOwner = false`, so closing the handle from any thread is valid.
    unsafe impl Send for Guard {}
    unsafe impl Sync for Guard {}

    #[derive(Debug)]
    pub enum Lock {
        Owned(Guard),
        AlreadyRunning(Existing),
    }

    pub fn current_user_sid() -> io::Result<String> {
        let mut raw_token = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token) }
            .map_err(win32_to_io)?;
        let token = OwnedHandle(raw_token);

        let mut needed = 0u32;
        match unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut needed) } {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {}
            Err(e) => return Err(win32_to_io(e)),
        }
        if (needed as usize) < size_of::<TOKEN_USER>() {
            return Err(io::Error::other(
                "GetTokenInformation returned too few bytes",
            ));
        }

        // `TOKEN_USER` contains pointers and needs pointer alignment, not byte alignment.
        let mut buf = vec![0u64; (needed as usize).div_ceil(size_of::<u64>())];
        unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                Some(buf.as_mut_ptr().cast()),
                needed,
                &mut needed,
            )
        }
        .map_err(win32_to_io)?;

        let sid = unsafe { &*(buf.as_ptr().cast::<TOKEN_USER>()) }.User.Sid;
        let mut wide = PWSTR::null();
        unsafe { ConvertSidToStringSidW(sid, &mut wide) }.map_err(win32_to_io)?;
        let _free = LocalMem(HLOCAL(wide.0.cast()));
        unsafe { wide.to_string() }.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    pub fn acquire() -> io::Result<Lock> {
        let user_sid = current_user_sid()?;
        let name = mutex_name(&user_sid).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid user SID for mutex")
        })?;
        acquire_named(&name, user_sid)
    }

    pub(super) fn acquire_named(name: &str, user_sid: String) -> io::Result<Lock> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        match unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) } {
            Ok(handle) => {
                let guard = OwnedHandle(handle);
                if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                    // Dropping `guard` closes our duplicate handle so we do not keep the mutex
                    // alive after the owning instance exits.
                    Ok(Lock::AlreadyRunning(Existing { user_sid }))
                } else {
                    Ok(Lock::Owned(Guard { _handle: guard }))
                }
            }
            // An elevated instance in the same user session already owns `Local\Mistle-<SID>`.
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                Ok(Lock::AlreadyRunning(Existing { user_sid }))
            }
            Err(e) => Err(win32_to_io(e)),
        }
    }

    pub(crate) fn win32_to_io(err: windows::core::Error) -> io::Error {
        match win32_code_from_hresult(err.code().0 as u32) {
            Some(code) => io::Error::from_raw_os_error(code as i32),
            None => io::Error::other(err.to_string()),
        }
    }
}

#[cfg(windows)]
pub(crate) use sys::win32_to_io;
#[cfg(windows)]
pub use sys::{Guard, Lock, acquire, current_user_sid};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_sids_build_session_scoped_mutex_names() {
        for sid in [
            "S-1-5-21-3623811015-3361044348-30300820-1013",
            "S-1-12-1-1234567890-1234567890-1234567890-1234567890",
            "S-1-5-18",
            "S-1-0x123456789abc-1",
        ] {
            assert_eq!(mutex_name(sid), Some(format!(r"Local\Mistle-{sid}")));
        }
    }

    #[test]
    fn malformed_or_unsafe_sids_are_rejected() {
        for bad in [
            "",
            "S-",
            "S-1",
            "S-1-",
            "S-1-5-",
            "S-1--5",
            "X-1-5-18",
            "S-1-5-21\\evil",
            "S-1-5-21;D:(A;;GA;;;WD)",
            "S-1-5-21(A;;GA;;;WD)",
            "S-1-5-21\0-1000",
            "S-1-0x-1",
            "S-1-0x123456789abcd-1",
            "S-1-5-21 1000",
        ] {
            assert!(!is_valid_sid(bad), "{bad:?}");
            assert_eq!(mutex_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn hresult_extracts_win32_codes_only_from_win32_facility() {
        assert_eq!(win32_code_from_hresult(0x8007_0005), Some(5));
        assert_eq!(win32_code_from_hresult(0x8007_00B7), Some(183));
        assert_eq!(win32_code_from_hresult(0x8000_4005), None);
        assert_eq!(win32_code_from_hresult(0), None);
    }

    #[cfg(windows)]
    #[test]
    fn second_instance_sees_already_running_until_first_drops() {
        let sid = current_user_sid().expect("current user SID");
        let name = format!(r"Local\Mistle-test-{}-{sid}", std::process::id());
        let Lock::Owned(guard) = sys::acquire_named(&name, sid.clone()).expect("first acquire")
        else {
            panic!("expected first acquire to own the mutex");
        };
        let second = sys::acquire_named(&name, sid.clone()).expect("second acquire");
        assert!(matches!(second, Lock::AlreadyRunning(Existing { user_sid }) if user_sid == sid));
        drop(guard);
        assert!(matches!(
            sys::acquire_named(&name, sid).expect("third acquire"),
            Lock::Owned(_)
        ));
    }
}
