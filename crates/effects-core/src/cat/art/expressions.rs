//! Continuous facial expression parameters for the layered cat puppet head.
//!
//! Maps each clip's and sub-beat's authored expression schedule onto smooth C2
//! (`smootherstep`) weights in `[0.0, 1.0]` and resolves conflicting eye channels
//! so closed lids never double-stack or leak iris pixels.

use super::super::{Beat, Frame, Stage, State};
use crate::rig::lerp;
use crate::rig::puppet::Params;

/// Continuous facial expression weights in `[0.0, 1.0]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Expressions {
    pub blink: f32,
    pub happy: f32,
    pub drowsy: f32,
    pub startled: f32,
    pub yawn: f32,
    pub focus: f32,
}

impl Expressions {
    pub const NEUTRAL: Self = Self {
        blink: 0.0,
        happy: 0.0,
        drowsy: 0.0,
        startled: 0.0,
        yawn: 0.0,
        focus: 0.0,
    };

    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            blink: lerp(self.blink, other.blink, t),
            happy: lerp(self.happy, other.happy, t),
            drowsy: lerp(self.drowsy, other.drowsy, t),
            startled: lerp(self.startled, other.startled, t),
            yawn: lerp(self.yawn, other.yawn, t),
            focus: lerp(self.focus, other.focus, t),
        }
    }

    #[inline]
    pub fn max_diff(self, other: Self) -> f32 {
        (self.blink - other.blink)
            .abs()
            .max((self.happy - other.happy).abs())
            .max((self.drowsy - other.drowsy).abs())
            .max((self.startled - other.startled).abs())
            .max((self.yawn - other.yawn).abs())
            .max((self.focus - other.focus).abs())
    }

    pub fn from_face_name(name: &str, focus_body: bool) -> Self {
        match name {
            "blink" => Self {
                blink: 1.0,
                ..Self::NEUTRAL
            },
            "half-closed" | "loaf-eye" => Self {
                drowsy: 1.0,
                ..Self::NEUTRAL
            },
            "happy" => Self {
                happy: 1.0,
                ..Self::NEUTRAL
            },
            "yawn" => Self {
                yawn: 1.0,
                ..Self::NEUTRAL
            },
            "startled" if focus_body => Self {
                focus: 1.0,
                ..Self::NEUTRAL
            },
            "startled" => Self {
                startled: 1.0,
                ..Self::NEUTRAL
            },
            _ => Self::NEUTRAL,
        }
    }

    /// Resolves `(head_params, eye_params, eye_pinch)` for the layered puppet head.
    ///
    /// - Keeps eye-closing channels (`yawn`, `happy`, `blink`, `drowsy`) mutually bounded
    ///   within `[0, 1]` so overlapping arcs never thicken the closed lid or invert meshes.
    /// - Suppresses eye-widening (`startled`, `focus`) on eye layers as lids close while
    ///   preserving full `startled` ear deflection on ear layers.
    /// - Returns `eye_pinch` in `[0, 1]` to collapse eye interior meshes cleanly onto the
    ///   lid midline over the last 20% of full closure, eliminating black-coat iris bleed.
    #[inline]
    pub fn resolve_head(self, yaw: f32) -> (Params, Params, f32) {
        let yawn = self.yawn.clamp(0.0, 1.0);
        let happy = self.happy.clamp(0.0, 1.0).min(1.0 - yawn);
        let smile = (yawn + happy).min(1.0);
        let blink = self.blink.clamp(0.0, 1.0).min(1.0 - smile);
        let full_close = (smile + blink).min(1.0);
        let drowsy = self.drowsy.clamp(0.0, 1.0).min(1.0 - full_close);
        let startled = self.startled.clamp(0.0, 1.0);
        let focus = self.focus.clamp(0.0, 1.0);

        let head = Params {
            yaw,
            sit: 0.0,
            blink,
            happy,
            drowsy,
            startled,
            yawn,
            focus,
            ..Params::default()
        };

        let widen_gate = (1.0 - full_close) * (1.0 - full_close);
        let mut eye_startled = startled * widen_gate;
        let mut eye_focus = focus * widen_gate;
        let widen_sum = eye_startled + eye_focus;
        if widen_sum > 1.0 {
            eye_startled /= widen_sum;
            eye_focus /= widen_sum;
        }
        let eye = Params {
            startled: eye_startled,
            focus: eye_focus,
            ..head
        };
        let eye_pinch = if full_close >= 1.0 {
            1.0
        } else if full_close > 0.80 {
            smootherstep((full_close - 0.80) / 0.20)
        } else {
            0.0
        };
        (head, eye, eye_pinch)
    }
}

#[inline]
pub(super) fn smootherstep(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    (x * x * x * (x * (6.0 * x - 15.0) + 10.0)).clamp(0.0, 1.0)
}

#[inline]
fn ramp(ms: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return if ms >= end { 1.0 } else { 0.0 };
    }
    smootherstep((ms - start) / (end - start))
}

#[inline]
fn pulse(ms: f32, rise_start: f32, rise_end: f32, fall_start: f32, fall_end: f32) -> f32 {
    if ms <= rise_start || ms >= fall_end {
        0.0
    } else if ms < rise_end {
        ramp(ms, rise_start, rise_end)
    } else if ms <= fall_start {
        1.0
    } else {
        1.0 - ramp(ms, fall_start, fall_end)
    }
}

/// Evaluates the continuous expression state for any scheduled frame (clip + sub-beat).
pub(super) fn frame_expressions(frame: &Frame<'_>) -> Expressions {
    let base = clip_expressions(
        frame.state,
        frame.stage,
        frame.local_ms as f32,
        frame.reduced,
    );
    if let Some((beat, time)) = frame.beat
        && let Some(beat_expr) = beat_expressions(beat, time as f32, frame.reduced)
    {
        // Beats run during open-eye idle holds (`Sit`, `SitFront`, `Dangle`) or drowsy `Loaf`;
        // let blink/slow-blink drive the eyelids cleanly over the base expression.
        let close = (beat_expr.blink + beat_expr.drowsy).min(1.0);
        return Expressions {
            blink: base.blink.max(beat_expr.blink),
            happy: base.happy * (1.0 - close),
            drowsy: base.drowsy.max(beat_expr.drowsy) * (1.0 - beat_expr.blink),
            startled: base.startled,
            yawn: base.yawn,
            focus: base.focus,
        };
    }
    base
}

fn beat_expressions(beat: Beat, ms: f32, reduced: bool) -> Option<Expressions> {
    match beat {
        Beat::Blink => {
            let dur = if reduced { 180.0 } else { 150.0 };
            let blink = pulse(ms, 0.0, 0.32 * dur, 0.58 * dur, dur);
            Some(Expressions {
                blink,
                ..Expressions::NEUTRAL
            })
        }
        Beat::SlowBlink => {
            let dur = if reduced { 1400.0 } else { 1050.0 };
            let u = (ms / dur).clamp(0.0, 1.0);
            // Smooth cat slow-blink: open -> drowsy -> closed -> drowsy -> open.
            let (drowsy, blink) = if u <= 0.0 || u >= 1.0 {
                (0.0, 0.0)
            } else if u < 0.22 {
                (smootherstep(u / 0.22), 0.0)
            } else if u < 0.42 {
                let s = smootherstep((u - 0.22) / 0.20);
                (1.0 - s, s)
            } else if u < 0.62 {
                (0.0, 1.0)
            } else if u < 0.78 {
                let s = smootherstep((u - 0.62) / 0.16);
                (s, 1.0 - s)
            } else {
                (1.0 - smootherstep((u - 0.78) / 0.22), 0.0)
            };
            Some(Expressions {
                blink,
                drowsy,
                ..Expressions::NEUTRAL
            })
        }
        _ => None,
    }
}

fn clip_expressions(state: State, stage: Stage, ms: f32, reduced: bool) -> Expressions {
    use Stage::*;
    use State::*;
    match (state, stage) {
        // Yawn: 2100 ms normal / 2600 ms RM.
        // Anticipatory heavy lids -> wide ~1.5 s yawn -> contented post-yawn happy squint -> open.
        (Yawn, Clip) => {
            let scale = if reduced { 2600.0 / 2100.0 } else { 1.0 };
            let t = ms / scale;
            let (drowsy, yawn, happy) = if t <= 0.0 || t >= 2100.0 {
                (0.0, 0.0, 0.0)
            } else if t < 220.0 {
                (ramp(t, 0.0, 220.0), 0.0, 0.0)
            } else if t < 620.0 {
                let s = ramp(t, 220.0, 620.0);
                (1.0 - s, s, 0.0)
            } else if t < 1460.0 {
                (0.0, 1.0, 0.0)
            } else if t < 1780.0 {
                let s = ramp(t, 1460.0, 1780.0);
                (0.0, 1.0 - s, s)
            } else {
                (0.0, 0.0, 1.0 - ramp(t, 1780.0, 2100.0))
            };
            Expressions {
                drowsy,
                yawn,
                happy,
                ..Expressions::NEUTRAL
            }
        }

        // Petted: Clip 380 / 520 ms (open -> drowsy -> happy), Hold (happy),
        // Exit 460 / 580 ms (happy -> drowsy -> open).
        (Petted, Clip) => {
            let (mid, peak) = if reduced {
                (151.0, 480.0)
            } else {
                (110.0, 310.0)
            };
            let (drowsy, happy) = if ms <= 0.0 {
                (0.0, 0.0)
            } else if ms < mid {
                (ramp(ms, 0.0, mid), 0.0)
            } else if ms < peak {
                let s = ramp(ms, mid, peak);
                (1.0 - s, s)
            } else {
                (0.0, 1.0)
            };
            Expressions {
                drowsy,
                happy,
                ..Expressions::NEUTRAL
            }
        }
        (Petted, Hold) => Expressions {
            happy: 1.0,
            ..Expressions::NEUTRAL
        },
        (Petted, Exit) => {
            let (mid, end) = if reduced {
                (277.0, 580.0)
            } else {
                (220.0, 460.0)
            };
            let (happy, drowsy) = if ms <= 0.0 {
                (1.0, 0.0)
            } else if ms < mid {
                let s = ramp(ms, 0.0, mid);
                (1.0 - s, s)
            } else if ms < end {
                (0.0, 1.0 - ramp(ms, mid, end))
            } else {
                (0.0, 0.0)
            };
            Expressions {
                happy,
                drowsy,
                ..Expressions::NEUTRAL
            }
        }

        // Shake: 1480 ms normal (close tightly through head toss, heavy-lidded settle, clearing blink);
        // 600 ms RM / ClearSnow stays open.
        (Shake, Clip) if !reduced => {
            let (blink, drowsy) = if ms <= 0.0 || ms >= 1475.0 {
                (0.0, 0.0)
            } else if ms < 145.0 {
                (ramp(ms, 0.0, 145.0), 0.0)
            } else if ms < 940.0 {
                (1.0, 0.0)
            } else if ms < 1055.0 {
                let s = ramp(ms, 940.0, 1055.0);
                (1.0 - s, 0.9 * s)
            } else if ms < 1175.0 {
                (0.0, 0.9 * (1.0 - ramp(ms, 1055.0, 1175.0)))
            } else if ms < 1215.0 {
                (0.0, 0.0)
            } else {
                (pulse(ms, 1215.0, 1315.0, 1350.0, 1475.0), 0.0)
            };
            Expressions {
                blink,
                drowsy,
                ..Expressions::NEUTRAL
            }
        }

        // Stretch: 3200 ms normal (two soft eye closes during front/hind stretch), 2100 ms RM (one).
        (Stretch, Clip) => {
            let blink = if reduced {
                pulse(ms, 590.0, 770.0, 1610.0, 1790.0)
            } else {
                pulse(ms, 490.0, 650.0, 1340.0, 1500.0)
                    .max(pulse(ms, 2180.0, 2320.0, 2540.0, 2680.0))
            };
            Expressions {
                blink,
                ..Expressions::NEUTRAL
            }
        }

        // Remaining (legacy-body) clips still emit smooth expression curves so Pose values
        // and cross-clip `entryBlend` transitions stay continuous.
        (Startled, Clip) => {
            if reduced {
                let (startled, drowsy) = if ms < 60.0 {
                    (ramp(ms, 0.0, 60.0), 0.0)
                } else if ms < 460.0 {
                    (1.0, 0.0)
                } else if ms < 595.0 {
                    let s = ramp(ms, 460.0, 595.0);
                    (1.0 - s, s)
                } else {
                    (0.0, 1.0 - ramp(ms, 595.0, 760.0))
                };
                Expressions {
                    startled,
                    drowsy,
                    ..Expressions::NEUTRAL
                }
            } else {
                let (startled, blink) = if ms < 60.0 {
                    (ramp(ms, 0.0, 60.0), 0.0)
                } else if ms < 580.0 {
                    (1.0, 0.0)
                } else if ms < 720.0 {
                    let s = ramp(ms, 580.0, 720.0);
                    (1.0 - s, s)
                } else if ms < 780.0 {
                    (0.0, 1.0)
                } else {
                    (0.0, 1.0 - ramp(ms, 780.0, 920.0))
                };
                Expressions {
                    startled,
                    blink,
                    ..Expressions::NEUTRAL
                }
            }
        }
        (Crouch, Clip) => Expressions {
            focus: ramp(ms, 0.0, if reduced { 180.0 } else { 140.0 }),
            ..Expressions::NEUTRAL
        },
        (Crouch, Hold) => Expressions {
            focus: 1.0,
            ..Expressions::NEUTRAL
        },
        (Crouch, Exit) => {
            let (a, b) = if reduced {
                (380.0, 650.0)
            } else {
                (220.0, 420.0)
            };
            Expressions {
                focus: 1.0 - ramp(ms, a, b),
                ..Expressions::NEUTRAL
            }
        }
        (Pounce, Clip) => Expressions {
            focus: 1.0 - ramp(ms, 180.0, 320.0),
            ..Expressions::NEUTRAL
        },
        (Loaf, Clip) => Expressions {
            drowsy: ramp(ms, 0.0, if reduced { 360.0 } else { 260.0 }),
            ..Expressions::NEUTRAL
        },
        (Loaf, Hold) => Expressions {
            drowsy: 1.0,
            ..Expressions::NEUTRAL
        },
        (Loaf, Exit) => {
            let (a, b) = if reduced {
                (380.0, 640.0)
            } else {
                (240.0, 440.0)
            };
            Expressions {
                drowsy: 1.0 - ramp(ms, a, b),
                ..Expressions::NEUTRAL
            }
        }
        (LieDown, Clip) => {
            let scale = if reduced { 1050.0 / 760.0 } else { 1.0 };
            let t = ms / scale;
            let s = ramp(t, 160.0, 340.0);
            Expressions {
                drowsy: 1.0 - s,
                blink: s,
                ..Expressions::NEUTRAL
            }
        }
        (Sleep, _) => Expressions {
            blink: 1.0,
            ..Expressions::NEUTRAL
        },
        (WakeUp, Clip) => {
            let scale = if reduced { 1430.0 / 1030.0 } else { 1.0 };
            let t = ms / scale;
            let (blink, drowsy) = if t < 240.0 {
                let s = ramp(t, 0.0, 240.0);
                (1.0 - s, s)
            } else if t < 760.0 {
                (0.0, 1.0)
            } else {
                (0.0, 1.0 - ramp(t, 760.0, 1000.0))
            };
            Expressions {
                blink,
                drowsy,
                ..Expressions::NEUTRAL
            }
        }
        (Hug, Clip) => {
            let (happy, drowsy) = if ms < 160.0 {
                (ramp(ms, 0.0, 160.0), 0.0)
            } else if ms < 1450.0 {
                (1.0, 0.0)
            } else if ms < 1680.0 {
                let s = ramp(ms, 1450.0, 1680.0);
                (1.0 - s, s)
            } else if ms < 2050.0 {
                (0.0, 1.0)
            } else {
                (0.0, 1.0 - ramp(ms, 2050.0, 2280.0))
            };
            Expressions {
                happy,
                drowsy,
                ..Expressions::NEUTRAL
            }
        }
        (Carried, Clip) if !reduced => Expressions {
            startled: pulse(ms, 0.0, 110.0, 170.0, 260.0),
            ..Expressions::NEUTRAL
        },
        (Land, Clip) => {
            let blink = if reduced {
                pulse(ms, 160.0, 230.0, 310.0, 400.0)
            } else {
                pulse(ms, 160.0, 220.0, 280.0, 360.0)
            };
            Expressions {
                blink,
                ..Expressions::NEUTRAL
            }
        }
        _ => Expressions::NEUTRAL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cat::art::{self, ATLAS_SIZE, Player, TILES, puppet};
    use crate::cat::{CatTiming, Facing, Frame, Stage, State};
    use crate::rig::puppet::MeshBuffer;
    use std::io::Cursor;

    fn make_frame(
        state: State,
        stage: Stage,
        facing: Facing,
        reduced: bool,
        ms: f64,
    ) -> Frame<'static> {
        Frame {
            state,
            stage,
            local_ms: ms,
            facing,
            seated_turn: false,
            travel: 0.0,
            stride: 0.0,
            root_scale: 1.0,
            glance: 0.0,
            x: 0.0,
            on_dock: false,
            reduced,
            beat: None,
            next_change_ms: None,
            events: &[],
        }
    }

    #[test]
    fn closed_expressions_never_stack_lids_or_keep_eye_widening() {
        for &yawn in &[0.0, 0.5, 1.0] {
            for &happy in &[0.0, 0.5, 1.0] {
                for &blink in &[0.0, 0.5, 1.0] {
                    for &drowsy in &[0.0, 0.5, 1.0] {
                        for &startled in &[0.0, 1.0] {
                            for &focus in &[0.0, 1.0] {
                                let expr = Expressions {
                                    blink,
                                    happy,
                                    drowsy,
                                    startled,
                                    yawn,
                                    focus,
                                };
                                let (head, eye, pinch) = expr.resolve_head(45.0);
                                let close = head.yawn + head.happy + head.blink;
                                assert!(close <= 1.0 + 1e-6, "over-closed: {expr:?} -> {head:?}");
                                assert!(
                                    head.drowsy <= 1.0 - close + 1e-6,
                                    "drowsy stacked: {expr:?} -> {head:?}"
                                );
                                assert!(eye.startled + eye.focus <= 1.0 + 1e-6);
                                if yawn >= 1.0 || happy >= 1.0 {
                                    assert_eq!(head.blink, 0.0);
                                }
                                if close >= 1.0 - 1e-6 {
                                    assert_eq!(eye.startled, 0.0);
                                    assert_eq!(eye.focus, 0.0);
                                    assert_eq!(pinch, 1.0);
                                    // Ears keep full startled angle even while blinking.
                                    assert_eq!(head.startled, startled);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn black_coat_has_zero_amber_iris_bleed_when_eyes_are_closed() {
        let bytes = include_bytes!("../../../../../assets/art/Cat-black.png");
        let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
        let mut pixels = vec![0u8; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();

        let count_amber = |pose: &art::Pose| -> usize {
            let mut buf =
                MeshBuffer::with_capacity(puppet::CAT_MAX_VERTICES, puppet::CAT_MAX_INDICES);
            pose.deform_with_tiles(None, TILES, &mut buf);
            let side = 512usize;
            let pt_per_px = 0.25f32;
            let half = side as f32 * 0.5;
            let inv_scale = 1.0 / pt_per_px;
            let atlas_w = ATLAS_SIZE[0] as f32;
            let atlas_h = ATLAS_SIZE[1] as f32;
            let mut out = vec![[0.0f32; 4]; side * side];
            let edge = |a: [f32; 2], b: [f32; 2], p: [f32; 2]| {
                (p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])
            };
            for tri in buf.indices.chunks_exact(3) {
                let v0 = buf.vertices[tri[0] as usize];
                if v0.feather > 0.5 || v0.opacity <= 0.0 {
                    continue;
                }
                let mut v1 = buf.vertices[tri[1] as usize];
                let mut v2 = buf.vertices[tri[2] as usize];
                let mut area = edge(v0.world, v1.world, v2.world);
                if area.abs() < 1e-6 {
                    continue;
                }
                if area < 0.0 {
                    std::mem::swap(&mut v1, &mut v2);
                    area = -area;
                }
                let inv_area = 1.0 / area;
                let (p0, p1, p2) = (v0.world, v1.world, v2.world);
                let i0 = ((p0[0].min(p1[0]).min(p2[0]) * inv_scale + half).floor() as isize)
                    .clamp(0, side as isize) as usize;
                let i1 = ((p0[0].max(p1[0]).max(p2[0]) * inv_scale + half).ceil() as isize)
                    .clamp(0, side as isize) as usize;
                let j0 = ((p0[1].min(p1[1]).min(p2[1]) * inv_scale + half).floor() as isize)
                    .clamp(0, side as isize) as usize;
                let j1 = ((p0[1].max(p1[1]).max(p2[1]) * inv_scale + half).ceil() as isize)
                    .clamp(0, side as isize) as usize;
                for j in j0..j1 {
                    let wy = (j as f32 + 0.5 - half) * pt_per_px;
                    let row = j * side;
                    for i in i0..i1 {
                        let wx = (i as f32 + 0.5 - half) * pt_per_px;
                        let p = [wx, wy];
                        let w0 = edge(p1, p2, p);
                        let w1 = edge(p2, p0, p);
                        let w2 = edge(p0, p1, p);
                        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                            continue;
                        }
                        let (b0, b1, b2) = (w0 * inv_area, w1 * inv_area, w2 * inv_area);
                        let au = (b0 * v0.atlas[0] + b1 * v1.atlas[0] + b2 * v2.atlas[0]) * 3.0;
                        let av = (b0 * v0.atlas[1] + b1 * v1.atlas[1] + b2 * v2.atlas[1]) * 3.0;
                        if au < 0.0 || av < 0.0 || au >= atlas_w || av >= atlas_h {
                            continue;
                        }
                        let k = 4 * (av as usize * ATLAS_SIZE[0] + au as usize);
                        let a = f32::from(pixels[k + 3]) / 255.0 * v0.opacity;
                        if a <= 0.0 {
                            continue;
                        }
                        let d = &mut out[row + i];
                        let ia = 1.0 - a;
                        for ch in 0..3 {
                            d[ch] = f32::from(pixels[k + ch]) / 255.0 * a + d[ch] * ia;
                        }
                        d[3] = a + d[3] * ia;
                    }
                }
            }
            // Count visible amber iris pixels in the head eye band relative to head pivot
            // (excludes collar bell below and pink inner ears above).
            let head_id = art::NAMES.iter().position(|&n| n == "head").unwrap();
            let ([hx, hy], _) = pose.puppet_joint(head_id).unwrap();
            let mut amber = 0usize;
            for j in 0..side {
                let wy = (j as f32 + 0.5 - half) * pt_per_px;
                let dy = wy - hy;
                if !(-11.0..=-2.0).contains(&dy) {
                    continue;
                }
                for i in 0..side {
                    let wx = (i as f32 + 0.5 - half) * pt_per_px;
                    let dx = wx - hx;
                    if !(-13.0..=13.0).contains(&dx) {
                        continue;
                    }
                    let p = out[j * side + i];
                    if p[3] > 0.15 {
                        let r = p[0] / p[3];
                        let g = p[1] / p[3];
                        let b = p[2] / p[3];
                        if r > b + 0.15 && g > b + 0.10 && r > 0.35 {
                            amber += 1;
                        }
                    }
                }
            }
            amber
        };

        let cases = [
            (
                "blink",
                Expressions {
                    blink: 1.0,
                    ..Expressions::NEUTRAL
                },
            ),
            (
                "happy",
                Expressions {
                    happy: 1.0,
                    ..Expressions::NEUTRAL
                },
            ),
            (
                "yawn",
                Expressions {
                    yawn: 1.0,
                    ..Expressions::NEUTRAL
                },
            ),
            (
                "startled+blink",
                Expressions {
                    startled: 1.0,
                    blink: 1.0,
                    ..Expressions::NEUTRAL
                },
            ),
            (
                "focus+blink",
                Expressions {
                    focus: 1.0,
                    blink: 1.0,
                    ..Expressions::NEUTRAL
                },
            ),
            (
                "happy+blink",
                Expressions {
                    happy: 1.0,
                    blink: 1.0,
                    ..Expressions::NEUTRAL
                },
            ),
            (
                "yawn+blink",
                Expressions {
                    yawn: 1.0,
                    blink: 1.0,
                    ..Expressions::NEUTRAL
                },
            ),
        ];

        for (state, facing, ms) in [
            (State::Stand, Facing::Right, 0.0),
            (State::Sit, Facing::Right, 0.0),
            (State::Turn, Facing::Right, 600.0),
            (State::Sit, Facing::Left, 0.0),
            (State::Stand, Facing::Left, 0.0),
        ] {
            let base =
                art::sample(&make_frame(state, Stage::Clip, facing, false, ms), 0.0).unwrap();
            assert!(
                count_amber(&base) > 50,
                "open eyes should have visible amber iris for {state:?} {facing:?}"
            );
            for &(label, expr) in &cases {
                let mut pose = base;
                pose.set_expressions(expr);
                let leaked = count_amber(&pose);
                assert_eq!(
                    leaked, 0,
                    "black coat amber bleed ({leaked} px) on {state:?} {facing:?} {label}"
                );
            }
        }
    }

    #[test]
    fn entry_blend_and_joins_keep_expressions_continuous() {
        let timing = CatTiming::default();

        // 1. Yawn -> SitToStand join is neutral on both sides and keeps puppet head throughout.
        let yawn_dur = timing.clip(State::Yawn).duration[0] as f64;
        let yawn_end = art::sample(
            &make_frame(State::Yawn, Stage::Clip, Facing::Right, false, yawn_dur),
            0.0,
        )
        .unwrap();
        let rise_start = art::sample(
            &make_frame(State::SitToStand, Stage::Clip, Facing::Right, false, 0.0),
            0.0,
        )
        .unwrap();
        assert!(yawn_end.uses_head_puppet() && rise_start.uses_head_puppet());
        assert_eq!(yawn_end.expressions(), Expressions::NEUTRAL);
        assert_eq!(rise_start.expressions(), Expressions::NEUTRAL);

        // 2. Sit mid-SlowBlink interrupted by Petted (entryBlend 110 ms) blends continuously.
        let mut player = Player::default();
        let mut sit = make_frame(State::Sit, Stage::Hold, Facing::Right, false, 0.0);
        sit.beat = Some((Beat::SlowBlink, 500.0));
        let before = player.sample(&sit, 0.0).unwrap().expressions();
        assert!(before.blink > 0.9);
        let mut prev = before;
        for step in 0..=12 {
            let ms = step as f64 * (1000.0 / 30.0);
            let cur = player
                .sample(
                    &make_frame(State::Petted, Stage::Clip, Facing::Right, false, ms),
                    0.0,
                )
                .unwrap()
                .expressions();
            if step == 0 {
                assert_eq!(cur, before);
            } else {
                assert!(
                    cur.max_diff(prev) < 0.55,
                    "step {step} jumped: {prev:?} -> {cur:?}"
                );
            }
            prev = cur;
        }
        assert_eq!(prev.happy, 1.0);

        // 3. Loaf (drowsy=1) -> Petted (entryBlend 110 ms) stays drowsy without flashing open.
        let mut player = Player::default();
        let loaf = player
            .sample(
                &make_frame(State::Loaf, Stage::Hold, Facing::Right, false, 0.0),
                0.0,
            )
            .unwrap()
            .expressions();
        assert_eq!(loaf.drowsy, 1.0);
        for ms in [0.0, 33.0, 66.0, 100.0, 110.0] {
            let cur = player
                .sample(
                    &make_frame(State::Petted, Stage::Clip, Facing::Right, false, ms),
                    0.0,
                )
                .unwrap()
                .expressions();
            assert!(
                (cur.drowsy - 1.0).abs() < 1e-4,
                "Loaf->Petted flashed open at {ms}ms: {cur:?}"
            );
        }

        // 4. Petted Hold -> Exit (exitBlend 220 ms) is continuous through exit to Sit.
        let mut player = Player::default();
        let hold = player
            .sample(
                &make_frame(State::Petted, Stage::Hold, Facing::Right, false, 175.0),
                0.0,
            )
            .unwrap()
            .expressions();
        assert_eq!(hold.happy, 1.0);
        let mut prev = hold;
        for step in 0..=15 {
            let ms = (step as f64 * (1000.0 / 30.0)).min(460.0);
            let cur = player
                .sample(
                    &make_frame(State::Petted, Stage::Exit, Facing::Right, false, ms),
                    0.0,
                )
                .unwrap()
                .expressions();
            assert!(
                cur.max_diff(prev) < 0.35,
                "Petted exit step {step}: {prev:?} -> {cur:?}"
            );
            prev = cur;
        }
        assert_eq!(prev, Expressions::NEUTRAL);

        // 5. Sit mid-SlowBlink interrupted by Turn (no entryBlend) still decays smoothly.
        let mut player = Player::default();
        let before = player.sample(&sit, 0.0).unwrap().expressions();
        let t0 = player
            .sample(
                &make_frame(State::Turn, Stage::Clip, Facing::Right, false, 0.0),
                0.0,
            )
            .unwrap()
            .expressions();
        assert_eq!(t0, before);
        let t60 = player
            .sample(
                &make_frame(State::Turn, Stage::Clip, Facing::Right, false, 60.0),
                0.0,
            )
            .unwrap()
            .expressions();
        assert!((t60.blink - 0.5 * before.blink).abs() < 1e-3);
        let t120 = player
            .sample(
                &make_frame(State::Turn, Stage::Clip, Facing::Right, false, 120.0),
                0.0,
            )
            .unwrap()
            .expressions();
        assert_eq!(t120, Expressions::NEUTRAL);
    }
}
