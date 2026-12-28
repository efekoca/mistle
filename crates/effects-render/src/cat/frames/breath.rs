//! A purring cat breathes along with the recording.
use super::Pose;

pub(super) const PERIOD_MS: f64 = 3200.;
/// The part of a breath that "sleep" begins with.
const START: f64 = 103. / 192.;

/// Petted in the seat she takes two breaths a loop.
pub(super) fn seated(taken: f64) -> Pose {
    ("purr", taken / 2. % 1.)
}

/// The end of the breath that is nearest to this part of the loop.
pub(super) fn seated_end(at: f64) -> f64 {
    (2. * at).round() / 2.
}

/// How far "sleep" is with as much air in the lungs.
pub(super) fn plain((track, at): Pose) -> f64 {
    if track == "purrAsleep" {
        (at - START).rem_euclid(1.)
    } else {
        at
    }
}

/// How much of a breath of the sleeping cat is over.
pub(super) fn over(pose: Pose) -> f64 {
    (START + plain(pose)).fract()
}

/// Asleep she goes along with the recording, which begins in the breath under way. After Reduce
/// Motion they are apart: she goes on at her own pace until it, being faster, has caught up.
/// Only with empty lungs does the plain breath turn into that of a purr, and back.
pub(super) fn asleep(last: Pose, own: f64, ms: f64, purr: Option<f64>) -> Pose {
    let mut phase = (START + own).fract();
    if let Some(heard) = purr.map(f64::fract)
        && (heard - phase).rem_euclid(1.) <= ms / 1000.
    {
        phase = heard;
    }
    let emptied = phase + 0.5 < over(last);
    let purrs = if emptied {
        purr.is_some()
    } else {
        last.0 == "purrAsleep"
    };
    if purrs {
        ("purrAsleep", phase)
    } else {
        ("sleep", (phase - START).rem_euclid(1.))
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::{PERIOD_MS, over};
    use effects_core::cat::Ms;

    const INPUT: Input = Input {
        surface: Surface {
            floor: [0., 1000.],
            dock: None,
            turn_margin: REACH,
        },
        reduced: false,
        idle: Some(IdleSample {
            idle_ms: 30_000,
            stale: false,
        }),
    };

    fn sleeper(motion: &mut Motion, hz: Ms) -> (CatSchedule, Ms) {
        let timing = CatTiming {
            sit_to_loaf: [1000; 2],
            loaf_to_lie_down: [1000; 2],
            sleep_to_wake: [60_000; 2],
            ..CatTiming::desktop()
        };
        let mut cat = CatSchedule::new(1, 500., timing);
        cat.set_purr(true);
        for tick in 0.. {
            let now = tick * 1000 / hz;
            let f = cat.update(now, INPUT, &[]);
            motion.advance(&f, 0.);
            if f.state == State::Sleep {
                return (cat, now);
            }
        }
        unreachable!()
    }

    #[test]
    fn a_sleeping_breath_never_jumps_and_goes_along_with_the_recording() {
        let events = [Event::Petted, Event::PlowPassing(true)];
        for (hz, case, i) in [15, 30, 60, 120]
            .into_iter()
            .flat_map(|hz| (0..3).flat_map(move |case| (0..60).map(move |i| (hz, case, i))))
        {
            let mut motion = Motion::default();
            let (mut cat, start) = sleeper(&mut motion, hz);
            let at = start + 300 + 611 * i;
            let mut now = start;
            let mut last = ("curl", 1.);
            let (mut heard, mut purring, mut in_step) = (None, 0, 0);
            for tick in 1..50 * hz {
                let then = std::mem::replace(&mut now, start + tick * 1000 / hz);
                let due = then < at && at <= now;
                if due && case == 2 {
                    cat.set_purr(false);
                }
                let event = events.get(case).filter(|_| due);
                cat.set_breath(over(last));
                let f = cat.update(now, INPUT, event.map_or(&[], std::slice::from_ref));
                let (pose, _) = motion.advance(&f, 0.);
                let ms = (now - then) as f64;
                if [last.0, pose.0]
                    .iter()
                    .all(|t| ["sleep", "purrAsleep"].contains(t))
                {
                    let moved = (over(pose) - over(last)).rem_euclid(1.);
                    let pace = moved * PERIOD_MS / ms;
                    assert!((0.99..4.21).contains(&pace), "{hz} {case} {now} {pace}");
                    assert!(pose.0 == last.0 || over(pose) <= moved, "{hz} {case} {now}");
                }
                // Two purrs can follow each other between two frames.
                let goes_on = f.purr > heard;
                (heard, purring) = (f.purr, if goes_on { purring + now - then } else { 0 });
                if let Some(taken) = f.purr.filter(|_| purring > 3 * 1000 / hz) {
                    let apart = (over(pose) - taken.fract()).abs();
                    assert!(apart < 1e-9, "{hz} {case} {now} {apart}");
                    // The longest breath is over by then.
                    assert!(purring < 1900 || pose.0 == "purrAsleep");
                    in_step += 1;
                }
                last = pose;
            }
            assert!(in_step > 0 || case > 0, "{hz} {case} {i}");
            assert_ne!(last.0, "purrAsleep");
        }
    }
}
