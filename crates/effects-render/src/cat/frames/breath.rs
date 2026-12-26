//! The breath of the sleeping cat. Its lungs go from -1, empty, to 1, and further up in a purr.
use super::Pose;
use effects_core::cat::purr::{Breath, INHALE};
use std::f64::consts::PI;

pub(super) const PERIOD_MS: f64 = 3200.;
/// The breaths of a purr are this many times deeper.
const DEEPER: f64 = 2.9;
/// The part of a breath that "sleep" begins with.
const START: f64 = 103. / 192.;
/// The most that the lungs take in or let out in a millisecond.
const PACE: f64 = 0.02;

fn wave(phase: f64) -> f64 {
    let half = if phase < INHALE {
        phase / INHALE - 1.
    } else {
        (phase - INHALE) / (1. - INHALE)
    };
    (PI * half).cos()
}

fn lungs((track, u): Pose) -> f64 {
    match track {
        "sleep" => wave((START + u).fract()),
        "purrAsleep" => 2. * DEEPER * u - 1.,
        // A sigh or a dream ends as "sleep" begins.
        _ => wave(START),
    }
}

fn pose(lungs: f64) -> Pose {
    ("purrAsleep", (lungs + 1.) / (2. * DEEPER))
}

/// Petted in the seat she takes two breaths a loop.
pub(super) fn seated(breath: Breath) -> Pose {
    ("purr", breath.taken / 2. % 1.)
}

/// The end of the breath that is nearest to this part of the loop.
pub(super) fn seated_end(at: f64) -> f64 {
    (2. * at).round() / 2.
}

pub(super) fn asleep(breath: Breath) -> Pose {
    let depth = 1. + (DEEPER - 1.) * breath.depth;
    pose(depth * (1. + wave(breath.taken.fract())) - 1.)
}

/// How deep the breath of a sleeping cat still is when something wakes her.
pub(super) fn plain() -> Pose {
    pose(wave(START))
}

/// Where "sleep" goes on after a purr that has let all the air out, or was cut short.
pub(super) fn resume(last: Pose) -> f64 {
    let empty = last.0 == "purrAsleep" && lungs(last) < -0.9;
    if empty { 1. - START } else { 0. }
}

/// Lungs can't jump. In and out of a purr they go on from where they are, and the first breath of
/// one never lets any air out.
pub(super) fn follow(last: Pose, next: Pose, ms: f64, breath: Option<Breath>) -> Pose {
    if ![last.0, next.0].contains(&"purrAsleep") {
        return next;
    }
    let (from, to) = (lungs(last), lungs(next));
    let reach = PACE * ms.max(0.);
    let fills = breath.is_some_and(|b| b.taken < INHALE);
    let air = to.clamp(if fills { from } else { from - reach }, from + reach);
    if air == to { next } else { pose(air) }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::{PACE, asleep, lungs};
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
    fn the_lungs_never_jump_and_a_purr_draws_every_breath_in_full() {
        let events = [Event::Petted, Event::PlowPassing(true)];
        for (hz, case, i) in [15, 30, 60, 120]
            .into_iter()
            .flat_map(|hz| (0..3).flat_map(move |case| (0..60).map(move |i| (hz, case, i))))
        {
            let mut motion = Motion::default();
            let (mut cat, start) = sleeper(&mut motion, hz);
            let at = start + 300 + 611 * i;
            let mut now = start;
            let mut last = ("sleep", 0.);
            let mut peak = -1_f64;
            for tick in 1..50 * hz {
                let then = std::mem::replace(&mut now, start + tick * 1000 / hz);
                let due = then < at && at <= now;
                if due && case == 2 {
                    cat.set_purr(false);
                }
                let event = events.get(case).filter(|_| due);
                let f = cat.update(now, INPUT, event.map_or(&[], std::slice::from_ref));
                let (pose, _) = motion.advance(&f, 0.);
                let air = lungs(pose);
                if [last.0, pose.0].contains(&"purrAsleep") {
                    let from = lungs(last);
                    let most = PACE * (now - then) as f64 + 1e-9;
                    assert!((air - from).abs() <= most, "{hz} {case} {now} {from} {air}");
                }
                if let Some(breath) = f.purr.filter(|_| now < at) {
                    let wanted = lungs(asleep(breath));
                    assert!((air - wanted).abs() < 0.04, "{hz} {now}");
                }
                peak = peak.max(air);
                last = pose;
            }
            assert!(at < start + 5000 || peak > 4.7, "{hz} {case} {peak}");
        }
    }
}
