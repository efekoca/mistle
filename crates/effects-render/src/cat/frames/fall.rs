//! Support loss. All entry rows meet halfway along the same reach.
//! Phase zero of brace is the airborne twin of absorb's first frame.
use super::*;

pub(in crate::cat) fn steps(id: &str) -> Option<usize> {
    match id {
        "reachDash" => Some(8),
        "reachWalk" | "reachStep" => Some(9),
        "reachBody" | "reachTurn" | "reachPivot" | "reachWall" => Some(12),
        "reachRest" | "reachLife" => Some(15),
        _ => None,
    }
}

/// All frames of a reach track.
fn count(id: &str) -> usize {
    match id {
        "reachDash" => 40,
        "reachWall" => 48,
        "reachWalk" | "reachStep" => 216,
        _ => 240,
    }
}

/// The row that leads from a pose on the run or on an edge to the common reach.
pub(super) fn grabbed(pose: Pose) -> Pose {
    let (track, row, rows) = match pose {
        // By the way it looks: up, out, down, and past the edge.
        ("climb", _) => ("reachWall", 0., 4.),
        ("settleOut" | "settleIn", ..0.5) => ("reachWall", 0., 4.),
        ("settleIn" | "clingIn", _) => ("reachWall", 3., 4.),
        ("passIn", t) => ("reachWall", 1. + (2. * t).round(), 4.),
        ("passOut", t) => ("reachWall", 3. - (2. * t).round(), 4.),
        ("settleOut" | "clingOut" | "slideOut" | "slideIn", _) => ("reachWall", 1., 4.),
        ("slideIn45" | "slideIn62" | "slideIn79" | "slideOut86", _) => ("reachWall", 2., 4.),
        ("bolt" | "burst" | "dash" | "leap", t) => ("reachDash", (5. * t).floor().min(4.), 5.),
        ("spin" | "spinOut" | "alight" | "alightOut", _) => return ("alarm", 1.),
        _ => return pose,
    };
    let last = count(track) as f64;
    (track, row * last / rows / (last - 1.))
}

pub(in crate::cat) fn airborne(id: &str) -> bool {
    id == "brace" || steps(id).is_some()
}

fn neutral((id, at): Pose) -> Option<f64> {
    match id {
        "lookLeft" | "lookRight" => Some(0.),
        "slowBlink" | "flinch" | "quietFlinch" => Some(at.round()),
        _ => None,
    }
}

fn smooth(t: f64) -> f64 {
    let u = t.clamp(0., 1.);
    u * u * (3. - 2. * u)
}

pub(super) struct Reach {
    source: Pose,
    track: &'static str,
    row: usize,
    steps: usize,
    last: usize,
    start: f64,
    duration: f64,
    opening: f64,
    previous: f64,
    amplitude: f64,
}

impl FrameSet {
    pub(in crate::cat) fn reaching(&self) -> bool {
        self.motion.reach.is_some()
    }

    pub(super) fn start_reach(&mut self, f: &Frame<'_>, fall_ms: f32) {
        let Some((state, _, source)) = self.motion.last else {
            return;
        };
        if fall_ms <= 225. && !running(source.0) || matches!(state, State::Carried | State::Dangle)
        {
            return;
        }
        let track = match source.0 {
            "walk" => "reachWalk",
            "start" | "stop" => "reachStep",
            "turn" | "turnOut" => "reachTurn",
            "sitTurn" | "sitTurnOut" | "front" => "reachPivot",
            // Both forepaws can be well above every entry row. Let the original arc finish.
            "shy" | "shove" | "shoveNear" | "rub" | "peer" | "hop" | "settle" | "hopOut" => return,
            "wash" | "scratch" | "preen" | "watch" => "reachLife",
            "loaf" | "curl" | "sleep" | "wake" | "jolt" | "perk" => "reachRest",
            "absorb" | "softLand" | "cushion" | "land" | "flinch" | "quietFlinch" | "spring"
            | "miss" | "alarm" | "alarmStand" | "spin" | "spinOut" | "alightOut" => "reachBody",
            "bolt" | "burst" | "dash" => "reachDash",
            "leap" => "reachWall",
            track if upright(track) => "reachWall",
            _ => match state {
                State::SitFront => "reachPivot",
                State::Loaf | State::LieDown | State::Sleep | State::WakeUp => "reachRest",
                State::Sit
                | State::Stand
                | State::SitToStand
                | State::StandToSit
                | State::Stretch
                | State::Petted
                | State::Yawn
                | State::Shake => "reachBody",
                _ => return,
            },
        };
        // Match in screen space once, including the lifted paw of a gesture.
        // Both halves of a turn already use the current facing basis.
        let shown = &self.poses[self.index(source)];
        let range = &self.tracks[track];
        let steps = steps(track).unwrap();
        let distance = |p: &Capture| {
            p.feet
                .iter()
                .chain(&p.centers)
                .zip(shown.feet.iter().chain(&shown.centers))
                .map(|([x, y], [a, b])| (x - a).powi(2) + (y - b).powi(2))
                .sum::<f32>()
        };
        let row = match source {
            ("walk", at) => ((at * 24.) as usize).min(23),
            ("start" | "stop", at) => {
                ((at * 12.) as usize).min(11) + if source.0 == "stop" { 12 } else { 0 }
            }
            _ => self.poses[range.clone()]
                .chunks_exact(steps)
                .map(|row| distance(&row[0]))
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(0, |(row, _)| row),
        };
        let contact = TIMING.clip(State::Land).markers[0].0[f.reduced as usize] as f64;
        let start = f.local_ms / contact;
        if start >= 1. {
            return;
        }
        let duration = if f.reduced {
            contact
        } else {
            f64::from(fall_ms)
        } * (1. - start);
        let opening: f64 = match track {
            "reachWalk" | "reachStep" | "reachDash" => 110.,
            "reachBody" => 130.,
            _ => 172.,
        };
        // A short flight may leave just two draws to relax the head and open the paws.
        let opening = if neutral(source).is_some() {
            (if f.reduced { 210_f64 } else { 150. }).min(duration * 0.9)
        } else {
            (opening * if f.reduced { 1.35 } else { 1. }).min(duration * 0.49)
        };
        self.motion.reach = Some(Reach {
            source,
            track,
            row,
            steps,
            last: range.len() - 1,
            start,
            duration,
            opening,
            previous: 0.,
            amplitude: if f.reduced { 0. } else { 1. },
        });
    }
}

impl Reach {
    pub(super) fn sample(&mut self, target: Pose, reduced: bool) -> Pose {
        if target.0 == "land" {
            let at = if self.previous < 0. { target.1 } else { 0. };
            self.previous = -1.;
            return ("absorb", at);
        }
        let ms = (target.1 - self.start).max(0.) * self.duration / (1. - self.start);
        let change = (ms - self.previous).max(0.) / 100.;
        self.previous = ms;
        self.amplitude = (self.amplitude + if reduced { -change } else { change }).clamp(0., 1.);
        if ms < self.opening {
            let mut t = ms / self.opening;
            let mut source = self.source;
            // Unwind the head before the seated row starts moving the shoulders.
            if let Some(end) = neutral(source) {
                source.1 += (end - source.1) * smooth(t / 0.25);
                t = ((t - 0.25) / 0.75).max(0.);
            }
            let step = (t * (self.steps + 1) as f64).round() as usize;
            if step == 0 {
                return source;
            }
            if step <= self.steps {
                return (
                    self.track,
                    (self.row * self.steps + step - 1) as f64 / self.last as f64,
                );
            }
        }
        let extend = smooth((ms - self.opening) / 92.);
        let align = smooth((self.duration - ms) / 138_f64.min(self.duration - self.opening));
        ("brace", 0.5 * (1. + self.amplitude * extend) * align)
    }
}

// Continue an interrupted row toward the common pose, then follow the
// same wrist path back to the start of extend. A quick release can
// interrupt this handoff again before the grip is fully established.
pub(super) fn interrupt(source: Pose, t: f64) -> Pose {
    if t <= 0. {
        return source;
    }
    if let Some(steps) = steps(source.0) {
        let count = count(source.0);
        let index = (source.1 * (count - 1) as f64).round() as usize;
        let left = steps - index % steps;
        let split = 0.6 * left as f64 / steps as f64;
        if t < split {
            let step = (left as f64 * t / split).round() as usize;
            if step < left {
                return (source.0, (index + step) as f64 / (count - 1) as f64);
            }
        }
        return ("brace", 0.5 * smooth((1. - t) / (1. - split)));
    }
    ("brace", source.1 * smooth(1. - t))
}
