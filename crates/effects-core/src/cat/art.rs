//! The schedule owns facing and travel. Art sets are never mirrored.

use super::{Beat, BeatTiming, Clip, Cue, Facing, Frame, Marker, Ms, Stage, State, Times};
use crate::rig::clip::{Change, Ease, Key, Local};
use crate::rig::{Channels, Joint, Part, Rig, lerp};

mod expressions;
pub mod puppet;

pub use expressions::Expressions;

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
    ear_flap: [f32; 2],
    stretch: f32,
    expr: Expressions,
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
        self.expr = Expressions::from_face_name(FACES[face], false);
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
    pub(super) fn solve(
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
            ear_flap: [0.0; 2],
            stretch: 0.0,
            expr: Expressions::NEUTRAL,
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

    pub(super) fn local(&self, frame: &Frame<'_>) -> Option<Local<PARTS>> {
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

/// Playful forward-upward launch velocity (pt/s) imparted when the cat kicks the
/// hugged snowball off its paws at `Cue::BallRelease` (continues the final kick
/// path tangent cleanly into real Desk flight without triggering `Startled`).
pub fn hug_release_velocity(facing: Facing) -> [f64; 2] {
    [facing.sign() * 160.0, -118.0]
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
            if ms <= end {
                let t = ease.sample(((ms - start) / (end - start)).clamp(0.0, 1.0));
                return Some(std::array::from_fn(|i| lerp(a[i], b[i], t) - anchor[i]));
            }
        }
        None
    }

    fn pose(
        &'static self,
        frame: &Frame<'_>,
        local: Local<PARTS>,
        expr: Expressions,
        snow: f32,
        coverage: f32,
    ) -> Pose {
        let mut pose = self.solve(frame.facing, local, frame.reduced, snow);
        if frame.state == State::Hug && !frame.reduced {
            let attached = frame.local_ms < (RELEASE as f64);
            let sample_ms = if attached {
                frame.local_ms as f32
            } else {
                RELEASE as f32
            };
            pose.grip = self.grip(sample_ms, pose.body.rig.anchor);
            pose.attached = attached;
        }
        let snow_back = pose.part("snow-back").map_or(snow, |p| p.opacity);
        let mut pose = if frame.state == State::Turn {
            if frame.seated_turn {
                puppet::seated::solve_seated_turn(self, frame, pose, snow_back)
            } else {
                puppet::body::solve_standing_turn(self, frame, pose, snow_back)
            }
        } else if frame.state == State::SitFront {
            let clip = *super::CatTiming::default().clip(State::SitFront);
            let mode = frame.reduced as usize;
            puppet::seated::solve_sit_front(
                self,
                frame,
                pose,
                clip.duration[mode] as f32,
                clip.exit[mode] as f32,
                snow_back,
            )
        } else if frame.state == State::Carried {
            let dur = super::CatTiming::default().clip(State::Carried).duration
                [frame.reduced as usize] as f32;
            puppet::held::solve_carried(frame, pose, dur, snow_back)
        } else if frame.state == State::Dangle {
            puppet::held::solve_dangle(frame, pose)
        } else if frame.state == State::StandToSit {
            let dur = super::CatTiming::default().clip(State::StandToSit).duration
                [frame.reduced as usize] as f32;
            puppet::body::solve_stand_to_sit(self, frame, pose, dur, snow_back)
        } else if frame.state == State::SitToStand {
            let dur = super::CatTiming::default().clip(State::SitToStand).duration
                [frame.reduced as usize] as f32;
            puppet::body::solve_sit_to_stand(self, frame, pose, dur, snow_back)
        } else if frame.state == State::Loaf {
            let clip = *super::CatTiming::default().clip(State::Loaf);
            let mode = frame.reduced as usize;
            puppet::lying::solve_loaf(
                self,
                frame,
                pose,
                clip.duration[mode] as f32,
                clip.exit[mode] as f32,
                snow_back,
            )
        } else if frame.state == State::LieDown {
            let dur = super::CatTiming::default().clip(State::LieDown).duration
                [frame.reduced as usize] as f32;
            puppet::lying::solve_lie_down(self, frame, pose, dur, snow_back)
        } else if frame.state == State::Sleep {
            puppet::lying::solve_sleep(frame, pose, snow_back)
        } else if frame.state == State::WakeUp {
            let dur = super::CatTiming::default().clip(State::WakeUp).duration
                [frame.reduced as usize] as f32;
            puppet::lying::solve_wake_up(self, frame, pose, dur, snow_back)
        } else {
            match frame.state {
                State::Crouch => puppet::play::solve_crouch(frame, pose, snow_back),
                State::Bat => puppet::play::solve_bat(frame, pose, snow_back),
                State::Pounce => puppet::play::solve_pounce(self, frame, pose, snow_back),
                State::Hug => puppet::play::solve_hug(frame, pose, snow_back),
                State::Land => puppet::play::solve_land(self, frame, pose, snow_back),
                State::Startled => puppet::play::solve_startled(frame, pose, snow_back),
                State::Shake => puppet::shake::solve_shake(frame, pose, coverage),
                State::Stretch => puppet::stretch::solve_stretch(frame, pose, snow_back),
                _ => {
                    if matches!(
                        frame.state,
                        State::Stand | State::Walk | State::Start | State::Stop
                    ) {
                        pose.puppet = Some(puppet::body::PuppetBody::from_rig_pose(&pose));
                    } else if matches!(frame.state, State::Sit | State::Yawn | State::Petted) {
                        let s = frame.facing.sign() as f32;
                        pose.yaw = s * 45.0;
                        pose.head_yaw = s * 45.0;
                        pose.sit = 1.0;
                        pose.puppet = Some(puppet::body::PuppetBody::from_seated_pose(&pose));
                    }
                    pose
                }
            }
        };
        if let Some((
            beat @ (Beat::EarTwitch | Beat::DreamTwitch | Beat::SlowBlink | Beat::HeadGlance),
            _,
        )) = frame.beat
            && let Some(base) = self.local(&Frame {
                beat: None,
                ..*frame
            })
        {
            // The sculpted head is one mesh group. Transfer the additive beat
            // without applying the registration angles of the old ear tiles.
            use puppet::body::joint_id;
            let delta = |i: usize| local.channels.angles[i] - base.channels.angles[i];
            const NEAR: usize = joint_id("ear-near");
            const FAR: usize = joint_id("ear-far");
            const HEAD: usize = joint_id("head");
            // Sleep shares the same local drawing in both directions.
            let mirror = if beat == Beat::DreamTwitch {
                frame.facing.sign() as f32
            } else {
                1.
            };
            let near = mirror * delta(NEAR).to_radians();
            let far = mirror * delta(FAR).to_radians();
            pose.ear_flap = match frame.facing {
                Facing::Right => [near, far],
                Facing::Left => [far, near],
            };
            if beat == Beat::HeadGlance && matches!(frame.state, State::Sit | State::SitFront) {
                pose.head_yaw += 1.5 * delta(HEAD);
            }
        }
        pose.expr = expr;
        pose
    }
}

pub fn sample(frame: &Frame<'_>, snow: f32) -> Option<Pose> {
    let frame = playback(frame);
    let art = set(frame.facing);
    let expr = expressions::frame_expressions(&frame);
    Some(art.pose(&frame, art.local(&frame)?, expr, snow, snow))
}

const EXPR_BLEND_MS: f32 = 120.0;
const STAND_RESIDUAL_BLEND_MS: f32 = 100.0;

#[derive(Clone, Copy)]
struct ExprBlend {
    from: Expressions,
    duration: f32,
    authored: bool,
}

/// Keeps a fixed source for the entire blend, independent of presentation rate.
#[derive(Default)]
pub struct Player {
    previous: Option<(State, Stage, Facing, Local<PARTS>, Pose)>,
    source: Option<(Local<PARTS>, Pose)>,
    residual_blend: Option<(puppet::body::PuppetBody, puppet::body::PuppetBody, f32)>,
    expr_blend: Option<ExprBlend>,
}

impl Player {
    /// Bakes live carry pendulum rotation into the last cached pose so releasing
    /// the cat mid-swing starts righting from the exact tilted frame on screen.
    pub fn record_swing(&mut self, swing: Option<([f32; 2], f32)>) {
        if let (Some((pivot, deg)), Some((_, _, _, _, prev_pose))) = (swing, &mut self.previous) {
            puppet::fall::bake_swing(prev_pose, pivot, deg);
        }
    }

    pub fn sample(&mut self, frame: &Frame<'_>, snow: f32) -> Option<Pose> {
        self.sample_with_fall(frame, snow, puppet::fall::LAND_CONTACT_MS)
    }

    pub fn sample_with_fall(&mut self, frame: &Frame<'_>, snow: f32, fall_ms: f32) -> Option<Pose> {
        let frame = playback(frame);
        let art = set(frame.facing);
        let sample_local = |f: &Frame<'_>| {
            let mut local = art.local(f)?;
            apply_coverage(&mut local, snow);
            Some(local)
        };
        let mut local = sample_local(&frame)?;
        let mut expr = expressions::frame_expressions(&frame);
        let mode = frame.reduced as usize;
        let blend = art.animation(&frame).and_then(|clip| match frame.stage {
            Stage::Clip => clip.enter_blend[mode],
            Stage::Exit => clip.exit_blend[mode],
            _ => None,
        });
        if let Some((state, stage, facing, mut held, mut held_pose)) = self.previous {
            let prev_expr = held_pose.expr;
            // The new world anchor already includes the completed recoil.
            if state == State::Startled && frame.state == State::Shake {
                let recoil_dx = held.channels.root[0];
                held.channels.root[0] = 0.;
                if let Some(ref mut body) = held_pose.puppet {
                    puppet::body::shift_body(body, -recoil_dx, 0.0);
                }
            }
            if state != frame.state || stage != frame.stage || facing != frame.facing {
                self.source = (facing == frame.facing).then_some((held, held_pose));
                self.residual_blend = None;
                if facing == frame.facing
                    && blend.is_none()
                    && frame.state != State::Land
                    && state == State::Stand
                    && stage == Stage::Hold
                    && matches!(
                        frame.state,
                        State::StandToSit | State::Start | State::Stretch | State::Turn
                    )
                    && let Some(start_local) = sample_local(&Frame {
                        local_ms: 0.,
                        ..frame
                    })
                {
                    let start_pose = art.pose(
                        &Frame {
                            local_ms: 0.,
                            ..frame
                        },
                        start_local,
                        expr,
                        1.,
                        snow,
                    );
                    if held_pose.uses_unified_body()
                        && start_pose.uses_unified_body()
                        && !poses_match_puppet(&held_pose, &start_pose)
                    {
                        self.residual_blend = Some((
                            held_pose.puppet.unwrap(),
                            start_pose.puppet.unwrap(),
                            STAND_RESIDUAL_BLEND_MS,
                        ));
                    }
                }
                let start_expr = expressions::frame_expressions(&Frame {
                    local_ms: 0.,
                    ..frame
                });
                self.expr_blend = if prev_expr.max_diff(start_expr) > 1e-4 {
                    Some(match blend {
                        Some((duration, _)) if frame.state != State::Land => ExprBlend {
                            from: prev_expr,
                            duration,
                            authored: true,
                        },
                        _ => ExprBlend {
                            from: prev_expr,
                            duration: EXPR_BLEND_MS,
                            authored: false,
                        },
                    })
                } else {
                    None
                };
            }
        }
        if let Some(eb) = self.expr_blend {
            let ms = frame.local_ms as f32;
            if ms < eb.duration {
                let s = expressions::smootherstep(ms / eb.duration);
                let target = if eb.authored {
                    expressions::frame_expressions(&Frame {
                        local_ms: f64::from(eb.duration),
                        ..frame
                    })
                } else {
                    expr
                };
                expr = eb.from.lerp(target, s);
            } else {
                self.expr_blend = None;
            }
        }
        let mut legacy_override = false;
        if let Some((mut held, held_pose)) = self.source {
            let is_unified_drop = frame.state == State::Land
                && frame.stage == Stage::Clip
                && held_pose.uses_unified_body();
            let drop_window = if is_unified_drop {
                puppet::fall::drop_window_ms(&held_pose, &frame)
            } else {
                0.0
            };
            if is_unified_drop && (frame.local_ms as f32) < drop_window {
                let contact_frame = Frame {
                    local_ms: f64::from(drop_window),
                    ..frame
                };
                let contact_local = sample_local(&contact_frame).unwrap();
                let contact_pose = art.pose(&contact_frame, contact_local, expr, 1., snow);
                let mut fallen = puppet::fall::solve_drop_fall(
                    &held_pose,
                    &contact_pose,
                    &frame,
                    fall_ms,
                    drop_window,
                );
                fallen.expr = expr;
                self.previous = Some((frame.state, frame.stage, frame.facing, local, fallen));
                return Some(fallen);
            } else if let Some((base_duration, ease)) = blend {
                let curled = held_pose.puppet.as_ref().is_some_and(|b| b.curl > 0.05);
                let duration = if curled && frame.state != State::Land {
                    base_duration.max(240.0)
                } else {
                    base_duration
                };
                if (frame.local_ms as f32) < duration {
                    let target = |ms| {
                        sample_local(&Frame {
                            local_ms: ms,
                            ..frame
                        })
                        .unwrap()
                    };
                    let start = target(0.);
                    let start_pose = art.pose(
                        &Frame {
                            local_ms: 0.,
                            ..frame
                        },
                        start,
                        expr,
                        1.,
                        snow,
                    );
                    if art.matches(&held, &start)
                        && (!held_pose.uses_unified_body()
                            || !start_pose.uses_unified_body()
                            || poses_match_puppet(&held_pose, &start_pose))
                    {
                        self.source = None;
                    } else if held_pose.uses_unified_body() && start_pose.uses_unified_body() {
                        let end_local = target(f64::from(duration));
                        let end_pose = art.pose(
                            &Frame {
                                local_ms: f64::from(duration),
                                ..frame
                            },
                            end_local,
                            expr,
                            1.,
                            snow,
                        );
                        let raw_u = (frame.local_ms as f32 / duration).clamp(0.0, 1.0);
                        // Ease into a lift from the side more gradually. Otherwise at
                        // 15 Hz the haunch sweeps across the chest in the first step.
                        let mut ease_in = 0.16;
                        if frame.state == State::Carried
                            && let Some(body) = &held_pose.puppet
                        {
                            ease_in +=
                                0.21 * expressions::smootherstep((body.hips_yaw.abs() - 60.) / 30.);
                        }
                        let t = puppet::body::cruise_e(raw_u, ease_in);
                        let mut blended = puppet::body::blend_puppet_pose(&held_pose, &end_pose, t);
                        blended.expr = expr;
                        self.previous =
                            Some((frame.state, frame.stage, frame.facing, local, blended));
                        return Some(blended);
                    } else {
                        let end = target(f64::from(duration));
                        let t = ease.sample(frame.local_ms as f32 / duration);
                        for i in 0..2 {
                            held.channels.root[i] =
                                lerp(held.channels.root[i], end.channels.root[i], t);
                            held.registration[i] =
                                lerp(held.registration[i], end.registration[i], t);
                            held.scoped_offset.1[i] *= 1. - t;
                        }
                        for &(i, _) in art.bodies[end.body].paint {
                            held.channels.angles[i] =
                                lerp(held.channels.angles[i], end.channels.angles[i], t);
                            held.opacity[i] = lerp(held.opacity[i], end.opacity[i], t);
                        }
                        local = held;
                        legacy_override =
                            !held_pose.uses_unified_body() && start_pose.uses_unified_body();
                    }
                } else {
                    self.source = None;
                }
            } else {
                self.source = None;
            }
        }
        let mut pose = if legacy_override {
            let mut p = art.solve(frame.facing, local, frame.reduced, 1.);
            p.expr = expr;
            p
        } else {
            art.pose(&frame, local, expr, 1., snow)
        };
        if let Some((held_b, start_b, dur)) = self.residual_blend {
            let ms = frame.local_ms as f32;
            if ms < dur {
                let w = 1.0 - expressions::smootherstep(ms / dur);
                if let Some(ref mut cur_b) = pose.puppet {
                    puppet::body::apply_residual_decay(cur_b, &held_b, &start_b, w);
                }
                if let Some(cur_copy) = pose.puppet {
                    let head_yaw = pose.head_yaw;
                    puppet::body::sync_pose_parts_from_puppet(&mut pose, &cur_copy, head_yaw, true);
                }
            } else {
                self.residual_blend = None;
            }
        }
        self.previous = Some((frame.state, frame.stage, frame.facing, local, pose));
        Some(pose)
    }
}

fn poses_match_puppet(a: &Pose, b: &Pose) -> bool {
    let (Some(pa), Some(pb)) = (a.puppet.as_ref(), b.puppet.as_ref()) else {
        return false;
    };
    (pa.chest_yaw - pb.chest_yaw).abs() < 1e-2
        && (pa.hips_yaw - pb.hips_yaw).abs() < 1e-2
        && (pa.tail_yaw - pb.tail_yaw).abs() < 1e-2
        && (pa.sit - pb.sit).abs() < 1e-3
        && (pa.crouch - pb.crouch).abs() < 1e-3
        && (pa.bat - pb.bat).abs() < 1e-3
        && (pa.hug - pb.hug).abs() < 1e-3
        && (pa.front - pb.front).abs() < 1e-3
        && (pa.carry - pb.carry).abs() < 1e-3
        && (pa.curl - pb.curl).abs() < 1e-3
        && (a.stretch - b.stretch).abs() < 1e-3
        && (a.ear_flap[0] - b.ear_flap[0]).abs() < 1e-3
        && (a.ear_flap[1] - b.ear_flap[1]).abs() < 1e-3
        && pa
            .world_pivot
            .iter()
            .zip(&pb.world_pivot)
            .all(|(x, y)| (x[0] - y[0]).abs() < 0.05 && (x[1] - y[1]).abs() < 0.05)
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
