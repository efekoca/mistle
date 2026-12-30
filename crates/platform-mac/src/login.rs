use std::cell::RefCell;
use std::sync::LazyLock;

use dispatch2::{DispatchQueue, DispatchRetained};
use effects_core::tr;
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

#[derive(Clone, Copy, Debug, PartialEq)]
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

#[derive(Default)]
struct Known {
    login: Option<Login>,
    changes: u32,
    pending: bool,
}

impl Known {
    fn question(&mut self) -> Option<u32> {
        (!std::mem::replace(&mut self.pending, true)).then_some(self.changes)
    }

    /// Ignores an answer to a question asked before the last change. True if it says something new.
    fn answer(&mut self, changes: u32, login: Login) -> bool {
        if changes != self.changes {
            return false;
        }
        self.pending = false;
        self.login.replace(login) != Some(login)
    }

    fn change(&mut self) -> u32 {
        self.pending = true;
        self.changes = self.changes.wrapping_add(1);
        self.changes
    }
}

thread_local! {
    static KNOWN: RefCell<Known> = RefCell::default();
}

/// What macOS said last. `None` before its first answer and outside an app bundle.
pub(crate) fn current() -> Option<Login> {
    KNOWN.with_borrow(|known| known.login)
}

/// Where macOS is asked. A busy Mac can take seconds to answer, so the main thread doesn't wait.
static QUESTIONS: LazyLock<DispatchRetained<DispatchQueue>> =
    LazyLock::new(|| DispatchQueue::new("app.getmistle.mistle.login", None));

/// Asks macOS again and tells Home if the answer changed.
pub(crate) fn refresh() {
    if !available() {
        return;
    }
    let Some(changes) = KNOWN.with_borrow_mut(Known::question) else {
        return;
    };
    QUESTIONS.exec_async(move || {
        let login = Login::from_status(status(&service()));
        DispatchQueue::main().exec_async(move || {
            if KNOWN.with_borrow_mut(|known| known.answer(changes, login)) {
                crate::control::publish();
            }
        });
    });
}

fn needs_change(current: isize, on: bool) -> bool {
    if on {
        !matches!(current, ENABLED | REQUIRES_APPROVAL)
    } else {
        !matches!(current, NOT_REGISTERED | NOT_FOUND)
    }
}

/// Changes the login item, and hands `then` the result once macOS has answered.
pub(crate) fn set(on: bool, then: impl FnOnce(Result<(), String>) + Send + 'static) {
    if !available() {
        then(Err(
            tr("Launch at Login works only from the Mistle app.").to_owned()
        ));
        return;
    }
    let changes = KNOWN.with_borrow_mut(Known::change);
    QUESTIONS.exec_async(move || {
        let service = service();
        let result = change(&service, on);
        let login = Login::from_status(status(&service));
        DispatchQueue::main().exec_async(move || {
            KNOWN.with_borrow_mut(|known| known.answer(changes, login));
            crate::control::publish();
            then(result);
        });
    });
}

fn change(service: &AnyObject, on: bool) -> Result<(), String> {
    if !needs_change(status(service), on) {
        return Ok(());
    }
    let mut err: Option<Retained<NSError>> = None;
    let ok: bool = unsafe {
        if on {
            msg_send![service, registerAndReturnError: &mut err]
        } else {
            msg_send![service, unregisterAndReturnError: &mut err]
        }
    };
    if ok {
        Ok(())
    } else {
        Err(err.map_or_else(
            || tr("Couldn’t change Launch at Login.").to_owned(),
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
    fn refresh_shares_an_outstanding_login_check() {
        let mut known = Known::default();
        let asked = known.question().unwrap();
        assert_eq!(known.question(), None);
        let change = known.change();
        assert!(!known.answer(asked, Login::from_status(ENABLED)));
        assert_eq!(known.question(), None);
        assert!(known.answer(change, Login::from_status(NOT_REGISTERED)));
        assert_eq!(known.question(), Some(change));
    }

    #[test]
    fn a_late_answer_does_not_undo_a_change() {
        let (off, on) = (
            Login::from_status(NOT_REGISTERED),
            Login::from_status(ENABLED),
        );
        let mut known = Known::default();
        assert!(known.answer(0, off));
        assert!(!known.answer(0, off));
        let change = known.change();
        assert!(!known.answer(0, off));
        assert!(known.answer(change, on));
        assert!(!known.answer(0, off));
        assert_eq!(known.login, Some(on));
    }

    #[test]
    fn a_bare_agent_cannot_change_login_items() {
        assert!(!available());
        assert!(current().is_none());
        for on in [true, false] {
            let (told, answer) = std::sync::mpsc::channel();
            set(on, move |result| told.send(result).unwrap());
            assert_eq!(
                answer.try_recv().unwrap().unwrap_err(),
                "Launch at Login works only from the Mistle app."
            );
        }
    }
}
