use std::time::Duration;

// Allow a slow present and visual teardown, but never wait indefinitely on a hung driver.
const LIMIT: Duration = Duration::from_secs(2);

pub(crate) enum Wake {
    Exited,
    Input,
    Quit(i32),
    Timeout,
    Failed,
}

pub(crate) fn wait_for_exit(
    elapsed: impl Fn() -> Duration,
    mut pump: impl FnMut(u32) -> Wake,
    repost_quit: impl FnOnce(i32),
) -> bool {
    let mut quit = None;
    let exited = loop {
        let left = LIMIT.saturating_sub(elapsed());
        let wake = if left.is_zero() {
            Wake::Timeout
        } else {
            pump(left.as_nanos().div_ceil(1_000_000) as u32)
        };
        match wake {
            Wake::Exited => break true,
            Wake::Input => {}
            Wake::Quit(code) => quit = Some(code),
            Wake::Timeout => {
                eprintln!("Render thread did not exit within {LIMIT:?}; continuing shutdown.");
                break false;
            }
            Wake::Failed => break false,
        }
    };
    if let Some(code) = quit {
        repost_quit(code);
    }
    exited
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn continuous_input_cannot_extend_shutdown_or_swallow_quit() {
        let elapsed = Cell::new(Duration::ZERO);
        let mut waits = vec![];
        let mut quit = None;
        let exited = wait_for_exit(
            || elapsed.get(),
            |ms| {
                waits.push(ms);
                elapsed.set(elapsed.get() + Duration::from_millis(750));
                if waits.len() == 1 {
                    Wake::Quit(7)
                } else {
                    Wake::Input
                }
            },
            |code| quit = Some(code),
        );
        assert!(!exited);
        assert_eq!(waits, [2000, 1250, 500]);
        assert_eq!(quit, Some(7));
    }

    #[test]
    fn shutdown_joins_only_a_signalled_thread() {
        for (wake, expected) in [
            (Wake::Exited, true),
            (Wake::Timeout, false),
            (Wake::Failed, false),
        ] {
            let mut events = [wake].into_iter();
            assert_eq!(
                wait_for_exit(
                    || LIMIT - Duration::from_nanos(1),
                    |ms| {
                        assert_eq!(ms, 1);
                        events.next().unwrap()
                    },
                    |_| panic!("unexpected quit"),
                ),
                expected
            );
        }
    }
}
