use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSBundle, NSError};

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

const NOT_REGISTERED: isize = 0;
const ENABLED: isize = 1;
const REQUIRES_APPROVAL: isize = 2;
const NOT_FOUND: isize = 3;

fn service() -> Retained<AnyObject> {
    unsafe { msg_send![objc2::class!(SMAppService), mainAppService] }
}

fn status(service: &AnyObject) -> isize {
    unsafe { msg_send![service, status] }
}

fn available() -> bool {
    NSBundle::mainBundle()
        .bundlePath()
        .to_string()
        .ends_with(".app")
}

#[derive(Debug, PartialEq)]
pub(crate) struct Login {
    pub enabled: bool,
    pub requires_approval: bool,
}

impl Login {
    fn from_status(value: isize) -> Self {
        Self {
            enabled: value == ENABLED,
            requires_approval: value == REQUIRES_APPROVAL,
        }
    }
}

pub(crate) fn current() -> Option<Login> {
    available().then(|| Login::from_status(status(&service())))
}

fn needs_change(current: isize, on: bool) -> bool {
    if on {
        !matches!(current, ENABLED | REQUIRES_APPROVAL)
    } else {
        !matches!(current, NOT_REGISTERED | NOT_FOUND)
    }
}

pub(crate) fn set(on: bool) -> Result<(), String> {
    if !available() {
        return Err("Launch at Login works only from the Mistle app.".to_owned());
    }
    let service = service();
    let current = status(&service);
    if !needs_change(current, on) {
        return Ok(());
    }
    let mut err: Option<Retained<NSError>> = None;
    let ok: bool = unsafe {
        if on {
            msg_send![&service, registerAndReturnError: &mut err]
        } else {
            msg_send![&service, unregisterAndReturnError: &mut err]
        }
    };
    if ok {
        Ok(())
    } else {
        Err(err.map_or_else(
            || "Couldn’t change Launch at Login.".to_owned(),
            |e| e.localizedDescription().to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_is_pending_without_registering_again() {
        let pending = Login::from_status(REQUIRES_APPROVAL);
        assert!(pending.requires_approval && !pending.enabled);
        assert!(!needs_change(REQUIRES_APPROVAL, true));
        assert!(needs_change(REQUIRES_APPROVAL, false));
        assert!(needs_change(NOT_REGISTERED, true));
        let approved = Login::from_status(ENABLED);
        assert!(approved.enabled && !approved.requires_approval);
        assert!(!needs_change(ENABLED, true));
    }

    #[test]
    fn a_bare_agent_cannot_change_login_items() {
        assert!(!available());
        assert!(current().is_none());
        for on in [true, false] {
            assert_eq!(
                set(on).unwrap_err(),
                "Launch at Login works only from the Mistle app."
            );
        }
    }
}
