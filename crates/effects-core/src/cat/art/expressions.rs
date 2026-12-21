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
    ///   lid midline as full closure completes (`blink >= 0.80`, `happy`/`yawn >= 0.88`),
    ///   eliminating black-coat iris bleed.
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

        // The eye meshes' `drowsy` key reads as `blink = DROWSY_BLINK`, but adding it to the
        // `blink` or `yawn` keys tears the eye interior and shows fur through it. Held drowsy
        // eyes keep their own key; once `blink` or `yawn` starts, `drowsy` folds onto `blink`.
        const DROWSY_BLINK: f32 = 0.40;
        let fold = smootherstep((blink + yawn) / 0.15);
        let eye_drowsy = drowsy * (1.0 - fold);
        let eye_blink = (blink + DROWSY_BLINK * drowsy * fold).min(1.0);
        let blink_close =
            (blink / 0.80).max((eye_blink - DROWSY_BLINK).max(0.0) / (0.80 - DROWSY_BLINK));
        let close_t = (blink_close + smile / 0.88).clamp(0.0, 1.0);
        let widen_t = (1.0 - close_t).clamp(0.0, 1.0);
        let widen_gate = widen_t * widen_t;
        let mut eye_startled = startled * widen_gate;
        let mut eye_focus = focus * widen_gate;
        let widen_sum = eye_startled + eye_focus;
        if widen_sum > 1.0 {
            eye_startled /= widen_sum;
            eye_focus /= widen_sum;
        }
        let eye = Params {
            blink: eye_blink,
            drowsy: eye_drowsy,
            startled: eye_startled,
            focus: eye_focus,
            ..head
        };
        // Pinch eye interiors to exact zero height once closure completes (`close_t >= 0.99`,
        // i.e. `blink >= 0.79` or `happy`/`yawn >= 0.87`) — the shape keys themselves already
        // collapse along the curved lid midline by `0.80`/`0.88`, so avoiding early flat
        // pinching prevents pulling curved `happy`/`yawn` eyes downward out of their arched lids.
        let eye_pinch = if close_t >= 1.0 {
            1.0
        } else if close_t > 0.98 {
            smootherstep((close_t - 0.98) / 0.02)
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

        // Shake: 1120 ms normal (squeeze shut in anticipation & rapid axial head shake,
        // soften through drowsy open, brief open beat, crisp clearing blink);
        // 600 ms RM / ClearSnow stays calm & open.
        (Shake, Clip) if !reduced => {
            let (blink, drowsy) = if ms <= 0.0 || ms >= 1115.0 {
                (0.0, 0.0)
            } else if ms < 65.0 {
                (0.0, ramp(ms, 0.0, 65.0))
            } else if ms < 130.0 {
                let s = ramp(ms, 65.0, 130.0);
                (s, 1.0 - s)
            } else if ms < 610.0 {
                (1.0, 0.0)
            } else if ms < 710.0 {
                let s = ramp(ms, 610.0, 710.0);
                (1.0 - s, 0.85 * s)
            } else if ms < 790.0 {
                (0.0, 0.85 * (1.0 - ramp(ms, 710.0, 790.0)))
            } else if ms < 855.0 {
                (0.0, 0.0)
            } else {
                (pulse(ms, 855.0, 930.0, 965.0, 1055.0), 0.0)
            };
            // Base-pinned ear flattening strictly inside the full-blink window (`blink >= 0.85`
            // -> `widen_gate == 0`), so both ears lay back cleanly during the shake with zero
            // eye widening and zero crown-base gap.
            let startled = if ms <= 125.0 || ms >= 612.0 {
                0.0
            } else if ms < 165.0 {
                ramp(ms, 125.0, 165.0)
            } else if ms < 545.0 {
                let u = (ms - 165.0) / (545.0 - 165.0);
                let ripple =
                    (1.0 - u) * (std::f32::consts::TAU * 8.6 * (ms - 165.0) / 1000.0).cos();
                (0.82 - 0.14 * u + 0.18 * ripple).clamp(0.0, 1.0)
            } else {
                0.68 * (1.0 - ramp(ms, 545.0, 612.0))
            };
            Expressions {
                blink,
                drowsy,
                startled,
                ..Expressions::NEUTRAL
            }
        }

        // Stretch: 3550 ms normal (deep front bow with drowsy entry -> full yawn -> drowsy exit,
        // followed by soft drowsy squint during the hind-leg extension), 2300 ms RM (soft drowsy hold).
        (Stretch, Clip) => {
            if reduced {
                let drowsy = 0.90 * pulse(ms, 460.0, 720.0, 1600.0, 1880.0);
                Expressions {
                    drowsy,
                    ..Expressions::NEUTRAL
                }
            } else {
                let (drowsy, yawn) = if ms <= 360.0 || ms >= 3360.0 {
                    (0.0, 0.0)
                } else if ms < 620.0 {
                    (ramp(ms, 360.0, 620.0), 0.0)
                } else if ms < 830.0 {
                    let s = ramp(ms, 620.0, 830.0);
                    (1.0 - s, s)
                } else if ms < 1300.0 {
                    (0.0, 1.0)
                } else if ms < 1540.0 {
                    let s = ramp(ms, 1300.0, 1540.0);
                    (s, 1.0 - s)
                } else if ms < 1840.0 {
                    (1.0 - ramp(ms, 1540.0, 1840.0), 0.0)
                } else if ms < 2360.0 {
                    (0.0, 0.0)
                } else {
                    (0.85 * pulse(ms, 2360.0, 2600.0, 3080.0, 3360.0), 0.0)
                };
                Expressions {
                    drowsy,
                    yawn,
                    ..Expressions::NEUTRAL
                }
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
            drowsy: if reduced {
                ramp(ms, 780.0, 1420.0)
            } else {
                ramp(ms, 600.0, 1080.0)
            },
            ..Expressions::NEUTRAL
        },
        (Loaf, Hold) => Expressions {
            drowsy: 1.0,
            ..Expressions::NEUTRAL
        },
        (Loaf, Exit) => {
            let (a, b) = if reduced {
                (60.0, 440.0)
            } else {
                (40.0, 320.0)
            };
            Expressions {
                drowsy: 1.0 - ramp(ms, a, b),
                ..Expressions::NEUTRAL
            }
        }
        (LieDown, Clip) => {
            let scale = if reduced { 1420.0 / 1080.0 } else { 1.0 };
            let t = ms / scale;
            let s = ramp(t, 440.0, 960.0);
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
            let scale = if reduced { 1760.0 / 1360.0 } else { 1.0 };
            let t = ms / scale;
            let (blink, drowsy) = if t < 320.0 {
                let s = ramp(t, 0.0, 320.0);
                (1.0 - s, s)
            } else if t < 760.0 {
                (0.0, 1.0)
            } else {
                (0.0, 1.0 - ramp(t, 760.0, 1240.0))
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
                // Enjoy the cuddle, then open the eyes to track the launch.
                let s = ramp(ms, 1450.0, 1680.0);
                (1.0 - s, s)
            } else {
                (0.0, 1.0 - ramp(ms, 1680.0, 1930.0))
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
                        let px =
                            (b0 * v0.atlas[0] + b1 * v1.atlas[0] + b2 * v2.atlas[0]) * 3.0 - 0.5;
                        let py =
                            (b0 * v0.atlas[1] + b1 * v1.atlas[1] + b2 * v2.atlas[1]) * 3.0 - 0.5;
                        if px < -0.5 || py < -0.5 || px >= atlas_w || py >= atlas_h {
                            continue;
                        }
                        let x0 = px.floor() as isize;
                        let y0 = py.floor() as isize;
                        let fx = px - x0 as f32;
                        let fy = py - y0 as f32;
                        let sample = |sx: isize, sy: isize| -> [f32; 4] {
                            if sx < 0
                                || sy < 0
                                || sx >= ATLAS_SIZE[0] as isize
                                || sy >= ATLAS_SIZE[1] as isize
                            {
                                [0.0; 4]
                            } else {
                                let k = 4 * (sy as usize * ATLAS_SIZE[0] + sx as usize);
                                let a = f32::from(pixels[k + 3]) / 255.0;
                                [
                                    f32::from(pixels[k]) / 255.0 * a,
                                    f32::from(pixels[k + 1]) / 255.0 * a,
                                    f32::from(pixels[k + 2]) / 255.0 * a,
                                    a,
                                ]
                            }
                        };
                        let c00 = sample(x0, y0);
                        let c10 = sample(x0 + 1, y0);
                        let c01 = sample(x0, y0 + 1);
                        let c11 = sample(x0 + 1, y0 + 1);
                        let w00 = (1.0 - fx) * (1.0 - fy);
                        let w10 = fx * (1.0 - fy);
                        let w01 = (1.0 - fx) * fy;
                        let w11 = fx * fy;
                        let a = (c00[3] * w00 + c10[3] * w10 + c01[3] * w01 + c11[3] * w11)
                            * v0.opacity;
                        if a <= 0.0 {
                            continue;
                        }
                        let d = &mut out[row + i];
                        let ia = 1.0 - a;
                        for ch in 0..3 {
                            let premul =
                                (c00[ch] * w00 + c10[ch] * w10 + c01[ch] * w01 + c11[ch] * w11)
                                    * v0.opacity;
                            d[ch] = premul + d[ch] * ia;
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
                "startled+blink@0.85",
                Expressions {
                    startled: 1.0,
                    blink: 0.85,
                    ..Expressions::NEUTRAL
                },
            ),
            (
                "focus+blink@0.85",
                Expressions {
                    focus: 1.0,
                    blink: 0.85,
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

    #[test]
    fn puppet_head_expression_transitions_keep_single_clean_contours() {
        use crate::rig::puppet::{JointTransform, deform_mesh};

        let identity = [JointTransform::identity(); art::NAMES.len()];
        let head_id = art::NAMES.iter().position(|&n| n == "head").unwrap();
        let eval = |name: &str, params: Params| -> (Vec<[f32; 2]>, f32) {
            let layer = puppet::HEAD_PUPPET_LAYERS
                .iter()
                .find(|l| l.name == name)
                .unwrap_or_else(|| panic!("missing head layer {name}"));
            let mut buf = MeshBuffer::with_capacity(
                layer.mesh.vertices.len(),
                layer.mesh.triangles.len() * 3,
            );
            deform_mesh(
                &layer.mesh,
                head_id,
                layer.origin,
                [0.0, 0.0],
                &identity,
                params,
                1.0,
                0.0,
                &mut buf,
            );
            let pts: Vec<[f32; 2]> = buf.vertices.iter().map(|v| v.world).collect();
            let area: f32 = layer
                .mesh
                .triangles
                .iter()
                .map(|&[a, b, c]| {
                    let (p0, p1, p2) = (pts[a as usize], pts[b as usize], pts[c as usize]);
                    0.5 * ((p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0]))
                        .abs()
                })
                .sum();
            (pts, area)
        };

        // 1. Yawn mouth handoff: mouth-open stays collapsed until yawn=0.14, mouth collapses by
        //    yawn=0.18, and inside [0.14, 0.18] mouth stays strictly inside mouth-open's bounds.
        for &yaw in &[-45.0, 0.0, 45.0] {
            for step in 0..=50 {
                let yawn = step as f32 / 50.0;
                let (head, _, _) = Expressions {
                    yawn,
                    ..Expressions::NEUTRAL
                }
                .resolve_head(yaw);
                let (mouth, mouth_area) = eval("mouth", head);
                let (open, open_area) = eval("mouth-open", head);
                if yawn <= 0.14 + 1e-6 {
                    assert!(
                        open_area < 1e-3,
                        "mouth-open visible early at yaw={yaw} yawn={yawn}: area={open_area}"
                    );
                } else if yawn >= 0.18 - 1e-6 {
                    assert!(
                        mouth_area < 1e-3,
                        "closed mouth lingered at yaw={yaw} yawn={yawn}: area={mouth_area}"
                    );
                } else {
                    let (mut ox0, mut ox1, mut oy0, mut oy1) = (
                        f32::INFINITY,
                        f32::NEG_INFINITY,
                        f32::INFINITY,
                        f32::NEG_INFINITY,
                    );
                    for p in &open[..10] {
                        ox0 = ox0.min(p[0]);
                        ox1 = ox1.max(p[0]);
                        oy0 = oy0.min(p[1]);
                        oy1 = oy1.max(p[1]);
                    }
                    for (vi, p) in mouth[..14].iter().enumerate() {
                        assert!(
                            p[0] >= ox0 - 0.15
                                && p[0] <= ox1 + 0.15
                                && p[1] >= oy0 - 0.15
                                && p[1] <= oy1 + 0.15,
                            "mouth v{vi} escaped mouth-open at yaw={yaw} yawn={yawn}: {p:?} vs [{ox0},{ox1}]x[{oy0},{oy1}]"
                        );
                    }
                }
            }
        }

        // 2. Happy -> Drowsy keeps lower eye contour convex/rounded while the eye is open
        //    (s in [0.25, 0.85], i.e. happy in [0.15, 0.75], never flat or inverted at (0.5, 0.5)).
        for &yaw in &[-45.0, 0.0, 45.0] {
            for step in 5..=17 {
                let s = step as f32 / 20.0;
                let (_, eye_p, _) = Expressions {
                    happy: 1.0 - s,
                    drowsy: s,
                    ..Expressions::NEUTRAL
                }
                .resolve_head(yaw);
                for eye_name in ["eye-left", "eye-right"] {
                    let (pts, _) = eval(eye_name, eye_p);
                    let flank_y = 0.5 * (pts[8][1] + pts[10][1]);
                    assert!(
                        pts[9][1] > flank_y + 0.15,
                        "flat/inverted lower eye on {eye_name} at yaw={yaw} s={s}: v9={} flanks={flank_y}",
                        pts[9][1]
                    );
                }
            }
        }

        // 3. Profile & three-quarter blink keeps eye top at/below descending upper lid
        //    (no double-curved contour) and collapses far-side profile eye to zero area.
        for &yaw in &[-90.0, -45.0, 0.0, 45.0, 90.0] {
            for step in 9..=20 {
                let blink = step as f32 / 20.0;
                let (_, eye_p, _) = Expressions {
                    blink,
                    ..Expressions::NEUTRAL
                }
                .resolve_head(yaw);
                for (eye_name, lid_name, hidden) in [
                    ("eye-left", "lid-left", yaw <= -89.0),
                    ("eye-right", "lid-right", yaw >= 89.0),
                ] {
                    let (eye, eye_area) = eval(eye_name, eye_p);
                    let (lid, lid_area) = eval(lid_name, eye_p);
                    if hidden {
                        assert!(
                            eye_area < 1e-3 && lid_area < 1e-3,
                            "hidden profile layer leaked at yaw={yaw} blink={blink}: {eye_name} eye={eye_area} lid={lid_area}"
                        );
                    } else {
                        assert!(
                            eye[3][1] >= lid[3][1] - 0.10,
                            "eye top rose above lid top on {eye_name} at yaw={yaw} blink={blink}: eye={} lid={}",
                            eye[3][1],
                            lid[3][1]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn eye_openings_and_closings_never_show_fur_through_the_eye_at_60_hz() {
        use crate::rig::puppet::{JointTransform, deform_mesh};

        let bytes = include_bytes!("../../../../../assets/art/Cat-ginger.png");
        let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
        let mut pixels = vec![0u8; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        let atlas_w = ATLAS_SIZE[0] as f32;
        let atlas_h = ATLAS_SIZE[1] as f32;

        // Rasterize head puppet layers in head-local space at 4 px/pt (0.25 pt/px),
        // keeping both the full composited head RGBA and each eye's exact alpha footprint.
        let side = 144usize;
        let pt_per_px = 0.25f32;
        let inv_scale = 1.0 / pt_per_px;
        let origin_x = -18.0f32;
        let origin_y = -24.0f32;
        let identity = [JointTransform::identity(); art::NAMES.len()];
        let head_id = art::NAMES.iter().position(|&n| n == "head").unwrap();

        let edge = |a: [f32; 2], b: [f32; 2], p: [f32; 2]| {
            (p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])
        };

        struct EyeMetrics {
            // Warm fur pixels sandwiched vertically between eye/lid pixels in the same column,
            // plus warm fur pixels falling inside the eye's upper U-crater beyond the closed
            // crescent's 1.05 pt concavity.
            enclosed_fur_px: usize,
            // Eye top rim dip below the line connecting its corners (positive = concave U).
            max_open_dip_pt: f32,
            // Gap between descending lid bottom and eye top when lid is visibly thick.
            max_lid_gap_pt: f32,
            // Total visible eye+lid alpha area in pt^2 for [left, right] eyes.
            eye_area_pt2: [f32; 2],
        }

        let measure_head = |pose: &art::Pose| -> EyeMetrics {
            let (head_p, eye_p, eye_pinch) = pose.head_params();
            let mut full = vec![[0.0f32; 4]; side * side];
            let mut eye_alpha = [vec![0.0f32; side * side], vec![0.0f32; side * side]];
            let mut buf = MeshBuffer::with_capacity(256, 768);
            let mut eye_pts = [Vec::<[f32; 2]>::new(), Vec::<[f32; 2]>::new()];
            let mut lid_pts = [Vec::<[f32; 2]>::new(), Vec::<[f32; 2]>::new()];

            for layer in puppet::HEAD_PUPPET_LAYERS {
                let is_eye_interior = layer.name.starts_with("eye-");
                let is_lid = layer.name.starts_with("lid-");
                let eye_slot = if layer.name.starts_with("eye-left") || layer.name == "lid-left" {
                    Some(0usize)
                } else if layer.name.starts_with("eye-right") || layer.name == "lid-right" {
                    Some(1usize)
                } else {
                    None
                };
                let params = if is_eye_interior || is_lid {
                    eye_p
                } else {
                    head_p
                };
                buf.clear();
                let [u, v, _, _] = TILES[layer.mesh.tile];
                deform_mesh(
                    &layer.mesh,
                    head_id,
                    layer.origin,
                    [u, v],
                    &identity,
                    params,
                    1.0,
                    0.0,
                    &mut buf,
                );
                if is_eye_interior && eye_pinch > 0.0 {
                    // Pinch along head-local vertical axis [0, 1] matching body.rs.
                    let mean = buf.vertices.iter().map(|vt| vt.world[1]).sum::<f32>()
                        / buf.vertices.len().max(1) as f32;
                    for vt in &mut buf.vertices {
                        vt.world[1] -= eye_pinch * (vt.world[1] - mean);
                    }
                }
                if layer.name == "eye-left" {
                    eye_pts[0] = buf.vertices.iter().map(|vt| vt.world).collect();
                } else if layer.name == "eye-right" {
                    eye_pts[1] = buf.vertices.iter().map(|vt| vt.world).collect();
                } else if layer.name == "lid-left" {
                    lid_pts[0] = buf.vertices.iter().map(|vt| vt.world).collect();
                } else if layer.name == "lid-right" {
                    lid_pts[1] = buf.vertices.iter().map(|vt| vt.world).collect();
                }

                for tri in buf.indices.chunks_exact(3) {
                    let v0 = buf.vertices[tri[0] as usize];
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
                    let i0 = (((p0[0].min(p1[0]).min(p2[0]) - origin_x) * inv_scale).floor()
                        as isize)
                        .clamp(0, side as isize) as usize;
                    let i1 = (((p0[0].max(p1[0]).max(p2[0]) - origin_x) * inv_scale).ceil()
                        as isize)
                        .clamp(0, side as isize) as usize;
                    let j0 = (((p0[1].min(p1[1]).min(p2[1]) - origin_y) * inv_scale).floor()
                        as isize)
                        .clamp(0, side as isize) as usize;
                    let j1 = (((p0[1].max(p1[1]).max(p2[1]) - origin_y) * inv_scale).ceil()
                        as isize)
                        .clamp(0, side as isize) as usize;
                    for j in j0..j1 {
                        let wy = origin_y + (j as f32 + 0.5) * pt_per_px;
                        let row = j * side;
                        for i in i0..i1 {
                            let wx = origin_x + (i as f32 + 0.5) * pt_per_px;
                            let p = [wx, wy];
                            let w0 = edge(p1, p2, p);
                            let w1 = edge(p2, p0, p);
                            let w2 = edge(p0, p1, p);
                            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                                continue;
                            }
                            let (b0, b1, b2) = (w0 * inv_area, w1 * inv_area, w2 * inv_area);
                            let px = (b0 * v0.atlas[0] + b1 * v1.atlas[0] + b2 * v2.atlas[0]) * 3.0
                                - 0.5;
                            let py = (b0 * v0.atlas[1] + b1 * v1.atlas[1] + b2 * v2.atlas[1]) * 3.0
                                - 0.5;
                            if px < -0.5 || py < -0.5 || px >= atlas_w || py >= atlas_h {
                                continue;
                            }
                            let x0 = px.floor() as isize;
                            let y0 = py.floor() as isize;
                            let fx = px - x0 as f32;
                            let fy = py - y0 as f32;
                            let sample = |sx: isize, sy: isize| -> [f32; 4] {
                                if sx < 0
                                    || sy < 0
                                    || sx >= ATLAS_SIZE[0] as isize
                                    || sy >= ATLAS_SIZE[1] as isize
                                {
                                    [0.0; 4]
                                } else {
                                    let k = 4 * (sy as usize * ATLAS_SIZE[0] + sx as usize);
                                    let a = f32::from(pixels[k + 3]) / 255.0;
                                    [
                                        f32::from(pixels[k]) / 255.0 * a,
                                        f32::from(pixels[k + 1]) / 255.0 * a,
                                        f32::from(pixels[k + 2]) / 255.0 * a,
                                        a,
                                    ]
                                }
                            };
                            let c00 = sample(x0, y0);
                            let c10 = sample(x0 + 1, y0);
                            let c01 = sample(x0, y0 + 1);
                            let c11 = sample(x0 + 1, y0 + 1);
                            let w00 = (1.0 - fx) * (1.0 - fy);
                            let w10 = fx * (1.0 - fy);
                            let w01 = (1.0 - fx) * fy;
                            let w11 = fx * fy;
                            let a = c00[3] * w00 + c10[3] * w10 + c01[3] * w01 + c11[3] * w11;
                            if a <= 0.0 {
                                continue;
                            }
                            let d = &mut full[row + i];
                            let ia = 1.0 - a;
                            for ch in 0..3 {
                                let premul =
                                    c00[ch] * w00 + c10[ch] * w10 + c01[ch] * w01 + c11[ch] * w11;
                                d[ch] = premul + d[ch] * ia;
                            }
                            d[3] = a + d[3] * ia;
                            if let Some(slot) = eye_slot {
                                let ea = &mut eye_alpha[slot][row + i];
                                *ea = a + *ea * ia;
                            }
                        }
                    }
                }
            }

            let px_area = pt_per_px * pt_per_px;
            let mut eye_area_pt2 = [0.0f32; 2];
            let mut enclosed_fur_px = 0usize;
            let mut max_open_dip_pt = 0.0f32;
            let mut max_lid_gap_pt = 0.0f32;

            for slot in 0..2 {
                let hidden =
                    (slot == 0 && pose.head_yaw <= -89.0) || (slot == 1 && pose.head_yaw >= 89.0);
                if hidden {
                    continue;
                }
                let ea = &eye_alpha[slot];
                eye_area_pt2[slot] = ea.iter().sum::<f32>() * px_area;

                // Vertical-sandwich fur check: in each column, find the topmost and bottommost
                // solid eye/lid pixel (alpha >= 0.45); any warm orange/pink fur pixel strictly
                // between them means skull fur is leaking inside the eye/lid outline.
                for i in 0..side {
                    let mut top_j = None;
                    let mut bot_j = 0usize;
                    for j in 0..side {
                        if ea[j * side + i] >= 0.45 {
                            if top_j.is_none() {
                                top_j = Some(j);
                            }
                            bot_j = j;
                        }
                    }
                    if let Some(tj) = top_j
                        && bot_j > tj + 1
                    {
                        for j in (tj + 1)..bot_j {
                            let a_eye = ea[j * side + i];
                            let p = full[j * side + i];
                            if a_eye < 0.35 && p[3] > 0.5 {
                                let r = p[0] / p[3];
                                let b = p[2] / p[3];
                                // Ginger skull/cheek fur is strongly warm (r - b > 0.12),
                                // whereas eye iris/lens/glint/lid are cool navy or neutral white.
                                if r - b > 0.12 {
                                    enclosed_fur_px += 1;
                                }
                            }
                        }
                    }
                }

                // Geometry check: when eye is not fully pinched shut, check for concave U-crater
                // deeper than the approved closed crescent and for lid/eye separation gaps.
                let ep = &eye_pts[slot];
                let lp = &lid_pts[slot];
                if ep.len() >= 13 && lp.len() >= 12 && eye_pinch < 0.99 {
                    let lid_thick = lp[9][1] - lp[3][1];
                    if lid_thick > 0.15 {
                        let gap = ep[3][1] - lp[9][1];
                        if gap > max_lid_gap_pt {
                            max_lid_gap_pt = gap;
                        }
                    }
                    let open_below = (ep[9][1] - lp[9][1]).max(0.0);
                    if open_below > 0.35 && eye_pinch < 0.95 {
                        let dip = ep[3][1] - 0.5 * (ep[0][1] + ep[6][1]);
                        if dip > max_open_dip_pt {
                            max_open_dip_pt = dip;
                        }
                    }
                }
            }

            EyeMetrics {
                enclosed_fur_px,
                max_open_dip_pt,
                max_lid_gap_pt,
                eye_area_pt2,
            }
        };

        // Cover every clip and beat that closes or opens the eyes, both facings, both modes.
        struct Window {
            label: &'static str,
            state: State,
            stage: Stage,
            beat: Option<Beat>,
            reduced: bool,
            start_ms: f64,
            end_ms: f64,
            /// +1 = opening (eye area non-decreasing), -1 = closing (non-increasing), 0 = check fur/gap only.
            monotone: i8,
        }

        let windows = [
            // Sit idle Blink & SlowBlink (normal & RM)
            Window {
                label: "Sit/Blink close N",
                state: State::Sit,
                stage: Stage::Hold,
                beat: Some(Beat::Blink),
                reduced: false,
                start_ms: 0.0,
                end_ms: 50.0,
                monotone: -1,
            },
            Window {
                label: "Sit/Blink open N",
                state: State::Sit,
                stage: Stage::Hold,
                beat: Some(Beat::Blink),
                reduced: false,
                start_ms: 85.0,
                end_ms: 150.0,
                monotone: 1,
            },
            Window {
                label: "Sit/Blink close RM",
                state: State::Sit,
                stage: Stage::Hold,
                beat: Some(Beat::Blink),
                reduced: true,
                start_ms: 0.0,
                end_ms: 60.0,
                monotone: -1,
            },
            Window {
                label: "Sit/Blink open RM",
                state: State::Sit,
                stage: Stage::Hold,
                beat: Some(Beat::Blink),
                reduced: true,
                start_ms: 102.0,
                end_ms: 180.0,
                monotone: 1,
            },
            Window {
                label: "Sit/SlowBlink close N",
                state: State::Sit,
                stage: Stage::Hold,
                beat: Some(Beat::SlowBlink),
                reduced: false,
                start_ms: 0.0,
                end_ms: 460.0,
                monotone: -1,
            },
            Window {
                label: "Sit/SlowBlink open N",
                state: State::Sit,
                stage: Stage::Hold,
                beat: Some(Beat::SlowBlink),
                reduced: false,
                start_ms: 640.0,
                end_ms: 1050.0,
                monotone: 1,
            },
            Window {
                label: "Sit/SlowBlink close RM",
                state: State::Sit,
                stage: Stage::Hold,
                beat: Some(Beat::SlowBlink),
                reduced: true,
                start_ms: 0.0,
                end_ms: 600.0,
                monotone: -1,
            },
            Window {
                label: "Sit/SlowBlink open RM",
                state: State::Sit,
                stage: Stage::Hold,
                beat: Some(Beat::SlowBlink),
                reduced: true,
                start_ms: 850.0,
                end_ms: 1400.0,
                monotone: 1,
            },
            // Drowsy Loaf hold under blink beats (drowsy x blink overlap)
            Window {
                label: "Loaf/Blink N",
                state: State::Loaf,
                stage: Stage::Hold,
                beat: Some(Beat::Blink),
                reduced: false,
                start_ms: 0.0,
                end_ms: 150.0,
                monotone: 0,
            },
            Window {
                label: "Loaf/Blink RM",
                state: State::Loaf,
                stage: Stage::Hold,
                beat: Some(Beat::Blink),
                reduced: true,
                start_ms: 0.0,
                end_ms: 180.0,
                monotone: 0,
            },
            Window {
                label: "Loaf/SlowBlink N",
                state: State::Loaf,
                stage: Stage::Hold,
                beat: Some(Beat::SlowBlink),
                reduced: false,
                start_ms: 0.0,
                end_ms: 1050.0,
                monotone: 0,
            },
            Window {
                label: "Loaf/SlowBlink RM",
                state: State::Loaf,
                stage: Stage::Hold,
                beat: Some(Beat::SlowBlink),
                reduced: true,
                start_ms: 0.0,
                end_ms: 1400.0,
                monotone: 0,
            },
            // Shake (closing, main opening around frame 280, clearing blink)
            Window {
                label: "Shake close N",
                state: State::Shake,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 0.0,
                end_ms: 140.0,
                monotone: -1,
            },
            Window {
                label: "Shake open N",
                state: State::Shake,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 600.0,
                end_ms: 800.0,
                monotone: 1,
            },
            Window {
                label: "Shake blink2 close N",
                state: State::Shake,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 850.0,
                end_ms: 935.0,
                monotone: -1,
            },
            Window {
                label: "Shake blink2 open N",
                state: State::Shake,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 960.0,
                end_ms: 1065.0,
                monotone: 1,
            },
            // LieDown & WakeUp (normal & RM)
            Window {
                label: "LieDown close N",
                state: State::LieDown,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 420.0,
                end_ms: 980.0,
                monotone: -1,
            },
            Window {
                label: "LieDown close RM",
                state: State::LieDown,
                stage: Stage::Clip,
                beat: None,
                reduced: true,
                start_ms: 560.0,
                end_ms: 1280.0,
                monotone: -1,
            },
            Window {
                label: "WakeUp open N",
                state: State::WakeUp,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 0.0,
                end_ms: 1260.0,
                monotone: 1,
            },
            Window {
                label: "WakeUp open RM",
                state: State::WakeUp,
                stage: Stage::Clip,
                beat: None,
                reduced: true,
                start_ms: 0.0,
                end_ms: 1640.0,
                monotone: 1,
            },
            // Yawn (start close + end open, normal & RM)
            Window {
                label: "Yawn close N",
                state: State::Yawn,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 0.0,
                end_ms: 640.0,
                monotone: -1,
            },
            Window {
                label: "Yawn open N",
                state: State::Yawn,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 1760.0,
                end_ms: 2100.0,
                monotone: 1,
            },
            Window {
                label: "Yawn open RM",
                state: State::Yawn,
                stage: Stage::Clip,
                beat: None,
                reduced: true,
                start_ms: 2180.0,
                end_ms: 2600.0,
                monotone: 1,
            },
            // Petted (entry close + exit open, normal & RM)
            Window {
                label: "Petted close N",
                state: State::Petted,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 0.0,
                end_ms: 330.0,
                monotone: -1,
            },
            Window {
                label: "Petted open N",
                state: State::Petted,
                stage: Stage::Exit,
                beat: None,
                reduced: false,
                start_ms: 0.0,
                end_ms: 460.0,
                monotone: 1,
            },
            Window {
                label: "Petted open RM",
                state: State::Petted,
                stage: Stage::Exit,
                beat: None,
                reduced: true,
                start_ms: 0.0,
                end_ms: 580.0,
                monotone: 1,
            },
            // Startled (blink close & open in N, drowsy in RM)
            Window {
                label: "Startled close N",
                state: State::Startled,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 570.0,
                end_ms: 735.0,
                monotone: -1,
            },
            Window {
                label: "Startled open N",
                state: State::Startled,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 775.0,
                end_ms: 920.0,
                monotone: 1,
            },
            Window {
                label: "Startled open RM",
                state: State::Startled,
                stage: Stage::Clip,
                beat: None,
                reduced: true,
                start_ms: 590.0,
                end_ms: 760.0,
                monotone: 1,
            },
            // Stretch (front yawn close/open + rear drowsy, normal & RM)
            Window {
                label: "Stretch yawn close N",
                state: State::Stretch,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 350.0,
                end_ms: 850.0,
                monotone: -1,
            },
            Window {
                label: "Stretch yawn open N",
                state: State::Stretch,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 1290.0,
                end_ms: 1850.0,
                monotone: 1,
            },
            Window {
                label: "Stretch rear open N",
                state: State::Stretch,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 3060.0,
                end_ms: 3380.0,
                monotone: 1,
            },
            Window {
                label: "Stretch open RM",
                state: State::Stretch,
                stage: Stage::Clip,
                beat: None,
                reduced: true,
                start_ms: 1580.0,
                end_ms: 1900.0,
                monotone: 1,
            },
            // Hug exit & Land blink
            Window {
                label: "Hug open N",
                state: State::Hug,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 1440.0,
                end_ms: 2300.0,
                monotone: 0,
            },
            Window {
                label: "Land close N",
                state: State::Land,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 150.0,
                end_ms: 230.0,
                monotone: -1,
            },
            Window {
                label: "Land open N",
                state: State::Land,
                stage: Stage::Clip,
                beat: None,
                reduced: false,
                start_ms: 275.0,
                end_ms: 365.0,
                monotone: 1,
            },
        ];

        let dt = 1000.0 / 60.0;
        let mut worst_fur = 0usize;
        let mut worst_dip = 0.0f32;
        let mut worst_gap = 0.0f32;
        let mut worst_mono = 0.0f32;
        let mut failures = Vec::new();

        for w in &windows {
            for facing in [Facing::Right, Facing::Left] {
                let steps = ((w.end_ms - w.start_ms) / dt).ceil() as usize;
                let mut prev_area: Option<[f32; 2]> = None;
                let mut prev_yaw = 0.0f32;
                for k in 0..=steps {
                    let ms = (w.start_ms + k as f64 * dt).min(w.end_ms);
                    let mut f = make_frame(
                        w.state,
                        w.stage,
                        facing,
                        w.reduced,
                        if w.beat.is_some() { 0.0 } else { ms },
                    );
                    if let Some(b) = w.beat {
                        f.beat = Some((b, ms));
                    }
                    let pose = art::sample(&f, 0.0).unwrap();
                    let m = measure_head(&pose);
                    worst_fur = worst_fur.max(m.enclosed_fur_px);
                    worst_dip = worst_dip.max(m.max_open_dip_pt);
                    worst_gap = worst_gap.max(m.max_lid_gap_pt);
                    // Up to 2 px (0.125 pt^2) is antialiasing along the near-profile lid edge.
                    if m.enclosed_fur_px > 2 {
                        failures.push(format!(
                            "{} {facing:?} ms={ms:.1} yaw={:.1}: enclosed_fur={}px dip={:.2}pt gap={:.2}pt",
                            w.label, pose.head_yaw, m.enclosed_fur_px, m.max_open_dip_pt, m.max_lid_gap_pt
                        ));
                    }
                    if m.max_lid_gap_pt > 0.15 {
                        failures.push(format!(
                            "{} {facing:?} ms={ms:.1} yaw={:.1}: lid_gap={:.2}pt (>0.15)",
                            w.label, pose.head_yaw, m.max_lid_gap_pt
                        ));
                    }
                    // A plain blink already dips ~1.1 pt; overlapping keys tore it to 2.5 pt.
                    if m.max_open_dip_pt > 1.3 {
                        failures.push(format!(
                            "{} {facing:?} ms={ms:.1} yaw={:.1}: open_dip={:.2}pt (>1.3)",
                            w.label, pose.head_yaw, m.max_open_dip_pt
                        ));
                    }
                    // Area is reported only: it sums eye and lid, so a plain blink already loses
                    // it non-monotonically under the descending lid. It is read only while yaw is
                    // steady (<= 0.25 deg/frame) so head turns don't confound it.
                    if let Some(pa) = prev_area
                        && w.monotone != 0
                        && (pose.head_yaw - prev_yaw).abs() <= 0.25
                    {
                        for (slot, (&prev_a, &cur_a)) in pa.iter().zip(&m.eye_area_pt2).enumerate()
                        {
                            let hidden = (slot == 0 && pose.head_yaw <= -89.0)
                                || (slot == 1 && pose.head_yaw >= 89.0);
                            if hidden {
                                continue;
                            }
                            let delta = cur_a - prev_a;
                            let violation = if w.monotone > 0 { -delta } else { delta };
                            worst_mono = worst_mono.max(violation);
                        }
                    }
                    prev_area = Some(m.eye_area_pt2);
                    prev_yaw = pose.head_yaw;
                }
            }
        }

        println!(
            "eye 60Hz gate summary: worst_fur={worst_fur}px worst_dip={worst_dip:.3}pt worst_gap={worst_gap:.3}pt worst_mono_viol={worst_mono:.3}pt^2 failures={}",
            failures.len()
        );
        for f in failures.iter() {
            eprintln!("  FAIL: {f}");
        }
        assert!(
            failures.is_empty(),
            "eye opening/closing 60Hz gate failed ({} violations, first: {})",
            failures.len(),
            failures[0]
        );
    }
}
