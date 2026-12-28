//! Only the resident sends frames. A stalled or disconnected display falls silent too.
use super::Sample;
use std::{
    fmt::Display,
    io::{self, Write},
    sync::{
        Once, OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

// A dropped frame or two at the lowest frame rate must not break the purr.
const STALE: Duration = Duration::from_millis(250);
const CHECK: Duration = Duration::from_secs(2);

pub trait Player: Default + 'static {
    type Error: Display;
    const REFILL: Duration = STALE;

    /// Check capture sessions and refresh the default output. Fail closed.
    fn available(&mut self) -> Result<bool, Self::Error>;
    fn play(&mut self, sample: Sample) -> Result<(), Self::Error>;
    fn stop(&mut self);
}

fn failed(reason: impl Display) {
    static LOG: Once = Once::new();
    LOG.call_once(|| {
        let _ = writeln!(io::stderr(), "Kiri's Purr unavailable: {reason}");
    });
}

type Frame = (Instant, Sample);

pub struct Output {
    sender: OnceLock<Option<SyncSender<Frame>>>,
    active: AtomicBool,
    blocked: AtomicBool,
}

impl Output {
    pub const fn silent() -> Self {
        Self {
            sender: OnceLock::new(),
            active: AtomicBool::new(false),
            blocked: AtomicBool::new(false),
        }
    }

    pub fn stop(&self) {
        if self.active.swap(false, Relaxed)
            && let Some(Some(tx)) = self.sender.get()
        {
            let _ = tx.try_send((Instant::now(), Sample::default()));
        }
    }

    pub fn update<P: Player>(&'static self, sample: Sample) {
        if sample.gain <= 0. {
            if self.active.load(Relaxed) {
                self.stop();
            }
            return;
        }
        if self.blocked.load(Relaxed) {
            return;
        }
        self.active.store(true, Relaxed);
        let tx = self.sender.get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel(16);
            thread::Builder::new()
                .name("Purr".into())
                .spawn(move || self.run(rx, &mut P::default()))
                .map(|_| tx)
                .map_err(failed)
                .ok()
        });
        if let Some(tx) = tx {
            // Opening a device can take longer than a frame. Never wait for the worker.
            let _ = tx.try_send((Instant::now(), sample));
        }
    }

    fn run<P: Player>(&self, rx: Receiver<Frame>, player: &mut P) {
        while let Ok(mut frame) = rx.recv() {
            let mut check = frame.0;
            loop {
                if !self.active.load(Relaxed) || frame.1.gain == 0. {
                    break;
                }
                if let Ok(new) = rx.try_recv() {
                    frame = new;
                    continue;
                }
                if frame.0.elapsed() >= STALE {
                    break;
                }
                if frame.0 >= check {
                    check = frame.0 + CHECK;
                    if !player.available().map_err(failed).unwrap_or(false) {
                        self.blocked.store(true, Relaxed);
                        break;
                    }
                    // A device query can take several frames. Recheck before playing.
                    continue;
                }
                if let Err(e) = player.play(frame.1) {
                    failed(e);
                    self.blocked.store(true, Relaxed);
                    break;
                }
                let timeout = P::REFILL.min(STALE.saturating_sub(frame.0.elapsed()));
                match rx.recv_timeout(timeout) {
                    Ok(new) => frame = new,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => break,
                }
            }
            player.stop();
            if self.blocked.load(Relaxed) {
                // During a call only an explicit stop needs to wake the worker.
                while let Ok((_, sample)) =
                    rx.recv_timeout(check.saturating_duration_since(Instant::now()))
                {
                    if sample.gain == 0. {
                        break;
                    }
                }
                self.blocked.store(false, Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PET: Sample = Sample {
        gain: 1.,
        position: 0.7,
    };

    #[derive(Default)]
    struct Probe {
        feed: Option<(SyncSender<Frame>, Instant)>,
        checks: u32,
        played: u32,
        error: bool,
    }

    impl Player for Probe {
        type Error = &'static str;

        fn available(&mut self) -> Result<bool, Self::Error> {
            self.checks += 1;
            if self.error {
                Err("no device")
            } else {
                Ok(self.feed.is_some() && self.checks == 1)
            }
        }

        fn play(&mut self, sample: Sample) -> Result<(), Self::Error> {
            let (tx, start) = self.feed.as_ref().unwrap();
            self.played += 1;
            assert!(self.played <= 60);
            let time = *start + Duration::from_secs_f64(self.played as f64 / 30.);
            tx.send((time, sample)).unwrap();
            Ok(())
        }

        fn stop(&mut self) {
            self.feed = None;
        }
    }

    #[test]
    fn no_worker_for_silence_and_no_playback_during_calls_or_device_errors() {
        static OUT: Output = Output::silent();
        OUT.update::<Probe>(Sample::default());
        OUT.stop();
        assert!(OUT.sender.get().is_none());

        for (late_call, error) in [(false, false), (true, false), (false, true)] {
            let (tx, rx) = mpsc::sync_channel(1);
            OUT.active.store(true, Relaxed);
            let start = Instant::now();
            tx.send((start, PET)).unwrap();
            let mut player = Probe {
                feed: late_call.then_some((tx, start)),
                error,
                ..Probe::default()
            };
            OUT.run(rx, &mut player);
            assert_eq!(player.checks, if late_call { 2 } else { 1 });
            assert_eq!(player.played, if late_call { 60 } else { 0 });
            assert!(player.feed.is_none());
        }
    }
}
