//! The schedule owns facing and travel. Art sets are never mirrored.

use super::{Beat, BeatTiming, Clip, Cue, Facing, Frame, Marker, Ms, Stage, State, Times};
use crate::rig::clip::{Change, Ease, Key, Local};
use crate::rig::{Channels, Joint, Part, Rig, lerp};

pub mod puppet;

include!(concat!(env!("OUT_DIR"), "/cat.rs"));

pub const SPRITES: usize = PARTS + FLAKE_COUNT;

type Tracks = [&'static [Key<'static>]; 2];

type Blend = Option<(f32, Ease)>;
type SubBeat = (Beat, Tracks, &'static [usize]);

struct Animation {
    state: State,
    standing: bool,
    base: Tracks,
    hold: Times,
    sustain: &'static [Key<'static>],
    enter_blend: [Blend; 2],
    exit_blend: [Blend; 2],
    entry: Tracks,
    exit: Tracks,
    beats: &'static [SubBeat],
}

struct Art {
    reach: f64,
    grip: &'static [(f32, [f32; 2], Ease)],
    flakes: [(usize, [f32; 2], [f32; 2]); FLAKE_COUNT],
    bodies: &'static [Body],
    reduced: Rig<PARTS>,
    animations: &'static [Animation],
}

struct Body {
    rig: Rig<PARTS>,
    // Channel index and atlas tile, back to front.
    paint: &'static [(usize, usize)],
    faces: &'static [(usize, usize, [f32; 2])],
    contacts: &'static [(usize, [f32; 2])],
    sockets: &'static [(&'static str, usize, [f32; 2])],
    insert: Option<usize>,
}

#[derive(Clone, Copy)]
pub struct Pose {
    facing: Facing,
    body_id: usize,
    body: &'static Body,
    parts: [Part; PARTS],
    solved: [Part; PARTS],
    face_origin: [f32; 2],
    face_crop_delta: [f32; 2],
    grip: Option<[f32; 2]>,
    attached: bool,
    yaw: f32,
    head_yaw: f32,
    sit: f32,
    blink: f32,
    use_head_puppet: bool,
    puppet: Option<puppet::body::PuppetBody>,
}

impl Pose {
    pub fn parts(&self) -> &[Part] {
        &self.parts[..self.body.paint.len()]
    }

    /// Snow layers use the keyed opacity channel as a coverage envelope.
    pub fn layers(&self) -> impl Iterator<Item = (Part, bool)> + '_ {
        self.parts()
            .iter()
            .zip(self.body.paint)
            .map(|(&part, &(i, _))| (part, SNOW.contains(&i)))
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.body.paint.iter().position(|&(i, _)| NAMES[i] == name)
    }

    pub fn part(&self, name: &str) -> Option<&Part> {
        self.position(name).map(|i| &self.parts[i])
    }

    pub fn set_opacity(&mut self, name: &str, opacity: f32) -> bool {
        let Some(i) = self.position(name) else {
            return false;
        };
        self.parts[i].opacity = opacity.clamp(0., 1.);
        true
    }

    pub fn set_face(&mut self, name: &str) -> bool {
        let Some(&(id, _, _)) = self.body.faces.iter().find(|&&(i, _, _)| FACES[i] == name) else {
            return false;
        };
        self.expression(id)
    }

    fn expression(&mut self, face: usize) -> bool {
        let Some(&(_, tile, [x, y])) = self.body.faces.iter().find(|&&(f, _, _)| f == face) else {
            return false;
        };
        let Some(i) = self.position("face") else {
            return false;
        };
        let part = &mut self.parts[i];
        let [c, s] = part.rotation;
        let [u, v] = self.face_origin;
        part.origin = [u + c * x - s * y, v + s * x + c * y];
        part.tile = tile;
        self.face_crop_delta = [x, y];
        match FACES[face] {
            "open" => {
                self.blink = 0.0;
                self.use_head_puppet = true;
            }
            "half-closed" => {
                self.blink = 0.5;
                self.use_head_puppet = true;
            }
            "blink" => {
                self.blink = 1.0;
                self.use_head_puppet = true;
            }
            _ => {
                self.blink = 0.0;
                self.use_head_puppet = false;
            }
        }
        true
    }

    /// Position and paint index before which to draw the captured ball.
    pub fn ball(&self) -> Option<([f32; 2], usize)> {
        if !self.attached {
            return None;
        }
        Some((self.sockets("chest-grasp").next()?, self.body.insert?))
    }

    pub fn sockets<'a>(&'a self, name: &'a str) -> impl Iterator<Item = [f32; 2]> + 'a {
        self.body.sockets.iter().filter_map(move |&(id, i, point)| {
            if id != name {
                return None;
            }
            if id == "chest-grasp" && self.grip.is_some() {
                return self.grip;
            }
            let j = &self.body.rig.joints[self.body.paint[i].0];
            Some(self.parts[i].point(j, point))
        })
    }

    pub fn contacts(&self) -> impl Iterator<Item = [f32; 2]> {
        self.body.contacts.iter().filter_map(|&(i, point)| {
            let part = self.parts[i];
            let joint = &self.body.rig.joints[self.body.paint[i].0];
            (part.opacity > 0.).then(|| part.point(joint, point))
        })
    }

    pub fn point(&self, name: &str, rest: [f32; 2]) -> Option<[f32; 2]> {
        let i = self.position(name)?;
        let j = &self.body.rig.joints[self.body.paint[i].0];
        let mut part = self.parts[i];
        if name == "face" {
            part.origin = self.face_origin;
        }
        Some(part.point(j, rest))
    }
}

// Isolated samples can bake in a fixed coverage. The live renderer keeps
// this envelope at full strength and supplies deposition independently.
fn apply_coverage(local: &mut Local<PARTS>, snow: f32) {
    if snow != 1. {
        for &i in SNOW {
            local.opacity[i] *= snow.clamp(0., 1.);
        }
    }
}

impl Art {
    fn solve(
        &'static self,
        facing: Facing,
        mut pose: Local<PARTS>,
        reduced: bool,
        snow: f32,
    ) -> Pose {
        apply_coverage(&mut pose, snow);
        let body = &self.bodies[pose.body];
        let mut channels = pose.channels;
        for (axis, correction) in channels.root.iter_mut().zip(pose.registration) {
            *axis += correction;
        }
        let mut solved = body
            .rig
            .solve_active(channels, reduced.then_some(BELL), body.paint.len());
        let (scope, delta) = pose.scoped_offset;
        for &i in scope {
            for (axis, d) in solved[i].origin.iter_mut().zip(delta) {
                *axis += d;
            }
        }
        let mut parts = solved;
        for (part, &(i, tile)) in parts.iter_mut().zip(body.paint) {
            *part = solved[i];
            part.tile = tile;
            part.opacity = pose.opacity[i].clamp(0., 1.);
        }
        let default_yaw = facing.sign() as f32 * 90.0;
        let mut result = Pose {
            facing,
            body_id: pose.body,
            body,
            parts,
            solved,
            face_origin: solved[FACE].origin,
            face_crop_delta: [0.0; 2],
            grip: None,
            attached: false,
            yaw: default_yaw,
            head_yaw: default_yaw,
            sit: 0.0,
            blink: 0.0,
            use_head_puppet: true,
            puppet: None,
        };
        result.expression(pose.face);
        result
    }

    pub(super) fn solve_stand(&'static self, facing: Facing, reduced: bool, snow: f32) -> Pose {
        let rig = if reduced {
            &self.reduced
        } else {
            &self.bodies[RIG].rig
        };
        self.solve(
            facing,
            Local {
                channels: rig.stand(),
                registration: [0.; 2],
                scoped_offset: (&[], [0.; 2]),
                opacity: [1.; PARTS],
                face: OPEN,
                body: RIG,
            },
            reduced,
            snow,
        )
    }

    fn animation(&self, frame: &Frame<'_>) -> Option<&Animation> {
        self.animations.iter().find(|clip| {
            clip.state == frame.state
                && (clip.state != State::Turn || clip.standing != frame.seated_turn)
        })
    }

    fn local(&self, frame: &Frame<'_>) -> Option<Local<PARTS>> {
        let mode = frame.reduced as usize;
        let rig = if frame.reduced {
            &self.reduced
        } else {
            &self.bodies[RIG].rig
        };
        let ms = frame.local_ms as f32;
        let mut pose = Local {
            channels: rig.stand(),
            registration: [0.; 2],
            scoped_offset: (&[], [0.; 2]),
            opacity: [1.; PARTS],
            face: OPEN,
            body: RIG,
        };
        match frame.state {
            State::Stand if frame.stage == Stage::Hold => {
                breathe(&mut pose.channels, frame.reduced, ms, 1.)
            }
            State::Walk => pose.channels = rig.walk(frame.stride as f32),
            State::Start => pose.channels = rig.blend(START_EASE.sample(ms / START[mode] as f32)),
            // The stop sole references use polynomial cubic-out, unlike the keyed Bezier.
            State::Stop => {
                pose.channels = rig.blend((1. - ms / STOP[mode] as f32).clamp(0., 1.).powi(3))
            }
            _ => {
                let clip = self.animation(frame)?;

                if !clip.standing {
                    pose.channels = Channels {
                        angles: [0.; PARTS],
                        root: [0.; 2],
                    };
                }
                pose.apply(clip.base[mode], 0.);
                let at = if frame.stage == Stage::Clip {
                    ms
                } else {
                    clip.hold[mode] as f32
                };
                pose.apply(clip.entry[mode], at);
                if frame.stage == Stage::Exit {
                    pose.apply(clip.exit[mode], ms);
                } else if frame.stage == Stage::Hold && !frame.reduced && !clip.sustain.is_empty() {
                    pose.apply(clip.sustain, ms % SWAY as f32);
                }
                if let Some((beat, time)) = frame.beat {
                    let source =
                        if matches!(beat, Beat::SleepSigh | Beat::DreamTwitch | Beat::TailTip) {
                            clip
                        } else {
                            self.animations.iter().find(|c| c.state == State::Sit)?
                        };
                    if let Some((_, tracks, scope)) =
                        source.beats.iter().find(|(id, _, _)| *id == beat)
                    {
                        let face = pose.face;
                        let weight = if beat == Beat::HeadGlance {
                            frame.glance.clamp(-1., 1.)
                        } else {
                            1.
                        };
                        let root = pose.channels.root;
                        pose.overlay(tracks[mode], time as f32, weight);
                        if !scope.is_empty() {
                            pose.scoped_offset = (
                                scope,
                                std::array::from_fn(|i| pose.channels.root[i] - root[i]),
                            );
                            pose.channels.root = root;
                        }
                        if tracks[mode].last().is_some_and(|k| time as f32 >= k.ms) {
                            pose.face = face;
                        }
                    }
                }
            }
        }
        pose.channels.root[0] *= frame.root_scale;
        Some(pose)
    }
}

fn set(facing: Facing) -> &'static Art {
    match facing {
        Facing::Right => &SETS[0].1,
        Facing::Left => &SETS[1].1,
    }
}

pub fn reach(facing: Facing) -> f64 {
    set(facing).reach
}

pub(super) fn grasp_offset(facing: Facing) -> f64 {
    let art = set(facing);
    f64::from(art.grip[0].1[0] - art.bodies[RIG].rig.anchor[0])
}

fn playback<'a>(frame: &Frame<'a>) -> Frame<'a> {
    if frame.stage == Stage::ClearSnow {
        Frame {
            state: State::Shake,
            stage: Stage::Clip,
            reduced: true,
            ..*frame
        }
    } else {
        *frame
    }
}

impl Art {
    fn grip(&self, ms: f32, anchor: [f32; 2]) -> Option<[f32; 2]> {
        for keys in self.grip.windows(2) {
            let [(start, a, _), (end, b, ease)] = [keys[0], keys[1]];
            if ms < end {
                let t = ease.sample((ms - start) / (end - start));
                return Some(std::array::from_fn(|i| lerp(a[i], b[i], t) - anchor[i]));
            }
        }
        None
    }

    fn pose(&'static self, frame: &Frame<'_>, local: Local<PARTS>, snow: f32) -> Pose {
        let mut pose = self.solve(frame.facing, local, frame.reduced, snow);
        if frame.state == State::Hug && !frame.reduced && frame.local_ms < (RELEASE as f64) {
            pose.grip = self.grip(frame.local_ms as f32, pose.body.rig.anchor);
            pose.attached = true;
        }
        if let Some((beat, time)) = frame.beat {
            if let Some(b) = smooth_beat_blink(beat, time as f32, frame.reduced) {
                pose.blink = b;
                pose.use_head_puppet = true;
            }
        }
        let snow_back = pose.part("snow-back").map_or(snow, |p| p.opacity);
        if frame.state == State::Turn && !frame.seated_turn {
            return puppet::body::solve_standing_turn(self, frame, pose, snow_back);
        }
        if frame.state == State::StandToSit {
            let dur = super::CatTiming::default().clip(State::StandToSit).duration
                [frame.reduced as usize] as f32;
            return puppet::body::solve_stand_to_sit(self, frame, pose, dur, snow_back);
        }
        if frame.state == State::SitToStand {
            let dur = super::CatTiming::default().clip(State::SitToStand).duration
                [frame.reduced as usize] as f32;
            return puppet::body::solve_sit_to_stand(self, frame, pose, dur, snow_back);
        }
        if matches!(
            frame.state,
            State::Stand | State::Walk | State::Start | State::Stop | State::Stretch
        ) {
            pose.puppet = Some(puppet::body::PuppetBody::from_rig_pose(&pose));
        } else if matches!(
            frame.state,
            State::Sit | State::Yawn | State::Shake | State::Petted
        ) {
            let s = frame.facing.sign() as f32;
            pose.yaw = s * 45.0;
            pose.head_yaw = s * 45.0;
            pose.sit = 1.0;
            pose.puppet = Some(puppet::body::PuppetBody::from_seated_pose(&pose));
        }
        pose
    }
}

/// Smooth continuous blink weight (`0.0` open .. `1.0` closed) for `Beat::Blink` and
/// `Beat::SlowBlink`, replacing discrete `*-face-blink` tile swaps on the puppet head.
fn smooth_beat_blink(beat: Beat, ms: f32, reduced: bool) -> Option<f32> {
    let smooth = |x: f32| {
        let t = x.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    match beat {
        Beat::Blink => {
            let dur = if reduced { 180.0 } else { 150.0 };
            let t = ms / dur;
            if t <= 0.0 || t >= 1.0 {
                Some(0.0)
            } else if t < 0.32 {
                Some(smooth(t / 0.32))
            } else if t < 0.58 {
                Some(1.0)
            } else {
                Some(1.0 - smooth((t - 0.58) / 0.42))
            }
        }
        Beat::SlowBlink => {
            let dur = if reduced { 1400.0 } else { 1050.0 };
            let t = ms / dur;
            if t <= 0.0 || t >= 1.0 {
                Some(0.0)
            } else if t < 0.25 {
                Some(0.5 * smooth(t / 0.25))
            } else if t < 0.48 {
                Some(0.5 + 0.5 * smooth((t - 0.25) / 0.23))
            } else if t < 0.60 {
                Some(1.0)
            } else if t < 0.72 {
                Some(1.0 - 0.5 * smooth((t - 0.60) / 0.12))
            } else {
                Some(0.5 * (1.0 - smooth((t - 0.72) / 0.28)))
            }
        }
        _ => None,
    }
}

pub fn sample(frame: &Frame<'_>, snow: f32) -> Option<Pose> {
    let frame = playback(frame);
    let art = set(frame.facing);
    Some(art.pose(&frame, art.local(&frame)?, snow))
}

/// Keeps a fixed source for the entire blend, independent of presentation rate.
#[derive(Default)]
pub struct Player {
    previous: Option<(State, Stage, Facing, Local<PARTS>)>,
    source: Option<Local<PARTS>>,
}

impl Player {
    pub fn sample(&mut self, frame: &Frame<'_>, snow: f32) -> Option<Pose> {
        let frame = playback(frame);
        let art = set(frame.facing);
        let sample_local = |f: &Frame<'_>| {
            let mut local = art.local(f)?;
            apply_coverage(&mut local, snow);
            Some(local)
        };
        let mut local = sample_local(&frame)?;
        if let Some((state, stage, facing, mut held)) = self.previous {
            // The new world anchor already includes the completed recoil.
            if state == State::Startled && frame.state == State::Shake {
                held.channels.root[0] = 0.;
            }
            if state != frame.state || stage != frame.stage || facing != frame.facing {
                self.source = (facing == frame.facing).then_some(held);
            }
        }
        if let Some(mut held) = self.source {
            let mode = frame.reduced as usize;
            let blend = art.animation(&frame).and_then(|clip| match frame.stage {
                Stage::Clip => clip.enter_blend[mode],
                Stage::Exit => clip.exit_blend[mode],
                _ => None,
            });
            if let Some((duration, ease)) =
                blend.filter(|(duration, _)| (frame.local_ms as f32) < *duration)
            {
                let target = |ms| {
                    sample_local(&Frame {
                        local_ms: ms,
                        ..frame
                    })
                    .unwrap()
                };
                let start = target(0.);
                if art.matches(&held, &start) {
                    self.source = None;
                } else {
                    let end = target(f64::from(duration));
                    let t = ease.sample(frame.local_ms as f32 / duration);
                    for i in 0..2 {
                        held.channels.root[i] =
                            lerp(held.channels.root[i], end.channels.root[i], t);
                        held.registration[i] = lerp(held.registration[i], end.registration[i], t);
                        held.scoped_offset.1[i] *= 1. - t;
                    }
                    for &(i, _) in art.bodies[end.body].paint {
                        held.channels.angles[i] =
                            lerp(held.channels.angles[i], end.channels.angles[i], t);
                        held.opacity[i] = lerp(held.opacity[i], end.opacity[i], t);
                    }
                    local = held;
                }
            } else {
                self.source = None;
            }
        }
        self.previous = Some((frame.state, frame.stage, frame.facing, local));
        Some(art.pose(&frame, local, 1.))
    }
}

impl Art {
    fn matches(&self, a: &Local<PARTS>, b: &Local<PARTS>) -> bool {
        a.face == b.face
            && a.channels.root == b.channels.root
            && a.registration == b.registration
            && a.scoped_offset == b.scoped_offset
            && self.bodies[a.body].paint == self.bodies[b.body].paint
            && self.bodies[a.body].paint.iter().all(|&(i, _)| {
                a.channels.angles[i] == b.channels.angles[i]
                    && (SNOW.contains(&i) || a.opacity[i] == b.opacity[i])
            })
    }
}

/// Detached powder is independent of the pose after the emission cue.
pub fn puff(facing: Facing, ms: f32, amount: f32) -> impl Iterator<Item = Part> {
    let t = ms / 1000.;
    let art = set(facing);
    let anchor = art.bodies[RIG].rig.anchor;
    let opacity = amount * (1. - (ms - FADE[0]) / (FADE[1] - FADE[0])).clamp(0., 1.);
    art.flakes
        .iter()
        .filter(move |_| ms >= 0. && opacity > 0.)
        .map(move |&(tile, [x, y], [vx, vy])| {
            let [_, _, w, h] = TILES[tile];
            Part {
                tile,
                origin: [
                    x - anchor[0] - w / 2. + vx * t,
                    y - anchor[1] - h / 2. + vy * t + 0.5 * GRAVITY * t * t,
                ],
                rotation: [1., 0.],
                opacity,
            }
        })
}

fn breathe(channels: &mut Channels<PARTS>, reduced: bool, ms: f32, weight: f32) {
    let (period, amplitude) = BREATH_CYCLE[reduced as usize];
    let angle = amplitude * weight * (std::f32::consts::TAU * (ms % period) / period).sin();
    channels.angles[BREATH] += angle;
    for &i in COUNTERS {
        channels.angles[i] -= angle;
    }
}

/// Optional breath on an already scheduled frame. Fade weight to zero before walking.
pub fn stand(facing: Facing, reduced: bool, ms: f32, weight: f32, snow: f32) -> Option<Pose> {
    let art = set(facing);
    let mut channels = art.bodies[RIG].rig.stand();
    breathe(&mut channels, reduced, ms, weight);
    let mut pose = art.solve(
        facing,
        Local {
            channels,
            registration: [0.; 2],
            scoped_offset: (&[], [0.; 2]),
            opacity: [1.; PARTS],
            face: OPEN,
            body: RIG,
        },
        reduced,
        snow,
    );
    pose.puppet = Some(puppet::body::PuppetBody::from_rig_pose(&pose));
    Some(pose)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod motion;
