//! The schedule owns facing and travel. Art sets are never mirrored.

use super::{Beat, BeatTiming, Clip, Facing, Frame, Ms, Stage, State, Times};
use crate::rig::clip::{Change, Ease, Key, Local};
use crate::rig::{Channels, Joint, Part, Rig};

include!(concat!(env!("OUT_DIR"), "/cat.rs"));

type Tracks = [&'static [Key<'static>]; 2];

struct Animation {
    state: State,
    body: usize,
    standing: bool,
    base: &'static [Key<'static>],
    entry: Tracks,
    exit: Tracks,
    beats: &'static [(Beat, Tracks)],
}

struct Art {
    bodies: &'static [Body],
    reduced: Rig<PARTS>,
    animations: &'static [Animation],
}

struct Body {
    rig: Rig<PARTS>,
    // Channel index and atlas tile, back to front.
    paint: &'static [(usize, usize)],
    faces: &'static [(usize, usize)],
    contacts: &'static [(usize, [f32; 2])],
    sockets: &'static [(&'static str, usize)],
}

#[derive(Clone, Copy)]
pub struct Pose {
    body: &'static Body,
    parts: [Part; PARTS],
}

impl Pose {
    pub fn parts(&self) -> &[Part] {
        &self.parts[..self.body.paint.len()]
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
        let Some(&(_, tile)) = self.body.faces.iter().find(|&&(i, _)| FACES[i] == name) else {
            return false;
        };
        let Some(i) = self.position("face") else {
            return false;
        };
        self.parts[i].tile = tile;
        true
    }

    /// One pivot per attached child, in the socket's authored order.
    pub fn sockets<'a>(&'a self, name: &'a str) -> impl Iterator<Item = [f32; 2]> + 'a {
        self.body.sockets.iter().filter_map(move |&(id, i)| {
            if id != name {
                return None;
            }
            let j = &self.body.rig.joints[self.body.paint[i].0];
            Some(self.parts[i].point(j, j.pivot))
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
        Some(self.parts[i].point(j, rest))
    }
}

impl Art {
    fn solve(&'static self, pose: Local<PARTS>, reduced: bool, snow: f32) -> Pose {
        let body = &self.bodies[pose.body];
        let solved =
            body.rig
                .solve_active(pose.channels, reduced.then_some(BELL), body.paint.len());
        let mut parts = solved;
        for (part, &(i, tile)) in parts.iter_mut().zip(body.paint) {
            *part = solved[i];
            part.tile = tile;
            if i == FACE {
                if let Some(&(_, tile)) = body.faces.iter().find(|&&(f, _)| f == pose.face) {
                    part.tile = tile;
                }
            }
            part.opacity = pose.opacity[i].clamp(0., 1.);
            if SNOW.contains(&i) {
                part.opacity *= snow.clamp(0., 1.);
            }
        }
        Pose { body, parts }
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
            opacity: [1.; PARTS],
            face: OPEN,
            body: RIG,
        };
        match frame.state {
            State::Walk => pose.channels = rig.walk(frame.stride as f32),
            State::Start => pose.channels = rig.blend(START_EASE.sample(ms / START[mode] as f32)),
            State::Stop => pose.channels = rig.blend(1. - STOP_EASE.sample(ms / STOP[mode] as f32)),
            state => {
                let clip = self.animations.iter().find(|c| c.state == state)?;
                pose.body = clip.body;
                if !clip.standing {
                    pose.channels = Channels {
                        angles: [0.; PARTS],
                        root: [0.; 2],
                    };
                }
                pose.apply(clip.base, 0.);
                pose.apply(
                    clip.entry[mode],
                    if frame.stage == Stage::Clip {
                        ms
                    } else {
                        f32::INFINITY
                    },
                );
                if frame.stage == Stage::Exit {
                    pose.apply(clip.exit[mode], ms);
                }
                if let Some((beat, time)) = frame.beat {
                    let (_, tracks) = clip
                        .beats
                        .iter()
                        .chain(self.animations.iter().flat_map(|c| c.beats))
                        .find(|(id, _)| *id == beat)?;
                    pose.overlay(tracks[mode], time as f32);
                }
            }
        }
        Some(pose)
    }
}

fn set(facing: Facing) -> Option<&'static Art> {
    SETS.iter()
        .find(|(id, _)| *id == facing)
        .map(|(_, art)| art)
}

/// Returns None when this facing or clip hasn't been drawn.
pub fn sample(frame: &Frame<'_>, snow: f32) -> Option<Pose> {
    let art = set(frame.facing)?;
    Some(art.solve(art.local(frame)?, frame.reduced, snow))
}

/// Optional breath on an already scheduled frame. Fade weight to zero before walking.
pub fn stand(facing: Facing, reduced: bool, ms: f32, weight: f32, snow: f32) -> Option<Pose> {
    let art = set(facing)?;
    let mut channels = art.bodies[RIG].rig.stand();
    let (period, amplitude) = BREATH_CYCLE[reduced as usize];
    let angle = amplitude * weight * (std::f32::consts::TAU * (ms % period) / period).sin();
    channels.angles[BREATH] += angle;
    for &i in COUNTERS {
        channels.angles[i] -= angle;
    }
    Some(art.solve(
        Local {
            channels,
            opacity: [1.; PARTS],
            face: OPEN,
            body: RIG,
        },
        reduced,
        snow,
    ))
}

#[cfg(test)]
mod tests;
