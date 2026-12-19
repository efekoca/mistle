//! Unified continuous body puppet skeleton and clip solvers for standing `Turn`,
//! `StandToSit`, and `SitToStand` (plus shared rest endpoints `Stand`, `Walk`, `Sit`, `Yawn`).
//!
//! All clips on the unified body puppet draw the exact same fixed list of body meshes
//! in one fixed paint order with zero tile swaps and zero opacity crossfades. Surfaces
//! hide or emerge solely by narrowing smoothly at silhouette edges via `"yaw"` and `"sit"`
//! shape keys.

use super::{BOUND_MESHES, HEAD_PUPPET_JOINT, HEAD_PUPPET_LAYERS, TILE_MESHES, is_head_part};
use std::sync::LazyLock;

use crate::cat::Frame;
use crate::cat::art::{Art, FACE, Facing, NAMES, PARTS, Pose, RIG, SETS, TILES};
use crate::rig::Part;
use crate::rig::puppet::{DeformedVertex, JointTransform, Mesh, MeshBuffer, Params, deform_mesh};

const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

pub(super) const fn joint_id(name: &str) -> usize {
    let mut i = 0;
    while i < NAMES.len() {
        if str_eq(NAMES[i], name) {
            return i;
        }
        i += 1;
    }
    panic!("unknown cat joint name")
}

pub(super) const TAIL_1: usize = joint_id("tail-1");
pub(super) const TAIL_2: usize = joint_id("tail-2");
pub(super) const TAIL_3: usize = joint_id("tail-3");
pub(super) const HIND_FAR_HIP: usize = joint_id("hind-far-hip");
pub(super) const HIND_FAR_THIGH: usize = joint_id("hind-far-thigh");
pub(super) const HIND_FAR_SHIN: usize = joint_id("hind-far-shin");
pub(super) const HIND_FAR_PAW: usize = joint_id("hind-far-paw");
pub(super) const FORE_FAR_SHOULDER: usize = joint_id("fore-far-shoulder");
pub(super) const FORE_FAR_UPPER: usize = joint_id("fore-far-upper");
pub(super) const FORE_FAR_FORE: usize = joint_id("fore-far-fore");
pub(super) const FORE_FAR_PAW: usize = joint_id("fore-far-paw");
pub(super) const HIND_NEAR_HIP: usize = joint_id("hind-near-hip");
pub(super) const FORE_NEAR_SHOULDER: usize = joint_id("fore-near-shoulder");
pub(super) const HIPS: usize = joint_id("hips");
pub(super) const CHEST: usize = joint_id("chest");
pub(super) const HIND_NEAR_THIGH: usize = joint_id("hind-near-thigh");
pub(super) const HAUNCH: usize = joint_id("haunch");
pub(super) const HIND_NEAR_SHIN: usize = joint_id("hind-near-shin");
pub(super) const HIND_NEAR_PAW: usize = joint_id("hind-near-paw");
pub(super) const FORE_NEAR_UPPER: usize = joint_id("fore-near-upper");
pub(super) const FORE_NEAR_FORE: usize = joint_id("fore-near-fore");
pub(super) const FORE_NEAR_PAW: usize = joint_id("fore-near-paw");
pub(super) const NECK: usize = joint_id("neck");
pub(super) const HEAD: usize = joint_id("head");
pub(super) const COLLAR: usize = joint_id("collar");
pub(super) const BELL: usize = joint_id("bell");
pub(super) const SNOW_BACK: usize = joint_id("snow-back");
pub(super) const SNOW_HEAD: usize = joint_id("snow");

/// Rest physical centers (in art space, before subtracting anchor [48, 52]) for torso
/// parts that share a unified world center across right flank, left flank, and front bib.
fn right_rig() -> &'static crate::rig::Rig<PARTS> {
    &SETS[0].1.bodies[RIG].rig
}

fn left_rig() -> &'static crate::rig::Rig<PARTS> {
    &SETS[1].1.bodies[RIG].rig
}

/// Returns whether a joint uses its tile center (instead of its rig pivot) as the shared
/// unified center between right flank, left flank, and front bib.
#[inline]
fn is_center_joint(j: usize) -> bool {
    matches!(j, HIPS | CHEST | HAUNCH | NECK | COLLAR)
}

#[inline]
fn tile_center_in_rig(rig: &crate::rig::Rig<PARTS>, j: usize, tile: usize) -> [f32; 2] {
    let orig = rig.joints[j].origin;
    let [_, _, w, h] = TILES[tile];
    [orig[0] + w * 0.5, orig[1] + h * 0.5]
}

#[inline]
fn rest_pivot_for(rig: &crate::rig::Rig<PARTS>, j: usize, paint: &[(usize, usize)]) -> [f32; 2] {
    if is_center_joint(j) {
        let tile = paint.iter().find(|&&(idx, _)| idx == j).unwrap().1;
        tile_center_in_rig(rig, j, tile)
    } else {
        rig.joints[j].pivot
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RestSide {
    Right,
    Left,
    Bilateral,
    Bib,
    TuckBackR,
    TuckBackL,
    SleepBackR,
    SleepBackL,
    SleepFoldR,
    SleepFoldL,
    TuckTailR,
    TuckTailL,
    TailWrapR,
    TailWrapL,
}

const CURL_TAIL_FRONT: f32 = 0.52;
const CURL_CHEST_COLLAPSE_END: f32 = 0.34;
const CURL_HIND_PAW_END: f32 = 0.28;
const CURL_HIND_THIGH_END: f32 = 0.44;
const CURL_CHEST_END: f32 = 0.42;

#[derive(Clone, Copy, PartialEq, Eq)]
enum YawRegion {
    Chest,
    Hips,
    Tail,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HugRegion {
    Back,
    Collar,
    Bell,
    Fold,
    HugTail,
    HugForeNearLimb,
    HugForeFarLimb,
    HugHindLimb,
    HugForeNearPaw,
    HugForeFarPaw,
    HugHindPaw,
    StandTorso,
    StandHaunch,
    StandCollar,
    StandForeNearLimb,
    StandForeFarLimb,
    StandHindLimb,
    StandForeNearPaw,
    StandForeFarPaw,
    StandHindNearPaw,
    StandHindFarPaw,
    StandTail,
}

const HUG_HIND_PAW_HANDOFF: f32 = 0.58;
const HUG_HIND_PAW_OVER_LEG: f32 = 0.78;
const HUG_FORE_FAR_PAW_HANDOFF: f32 = 0.54;
const HUG_FORE_FAR_PAW_OVER_BALL: f32 = 0.84;
const HUG_FORE_NEAR_PAW_HANDOFF: f32 = 0.50;
const HUG_FORE_NEAR_PAW_OVER_BALL: f32 = 0.80;

struct BodyLayer {
    mesh_id: &'static str,
    joint: usize,
    side: RestSide,
    yaw_region: YawRegion,
    is_snow: bool,
}

impl BodyLayer {
    const fn is_hug_layer(&self) -> bool {
        let b = self.mesh_id.as_bytes();
        b.len() >= 11 && b[7] == b'h' && b[8] == b'u' && b[9] == b'g' && b[10] == b'-'
    }

    const fn hug_region(&self) -> HugRegion {
        if self.is_hug_layer() {
            match self.joint {
                HIPS => HugRegion::Back,
                NECK | COLLAR => HugRegion::Collar,
                CHEST => HugRegion::Fold,
                TAIL_1 => HugRegion::HugTail,
                FORE_NEAR_PAW => HugRegion::HugForeNearPaw,
                FORE_FAR_PAW => HugRegion::HugForeFarPaw,
                HIND_NEAR_PAW | HIND_FAR_PAW => HugRegion::HugHindPaw,
                FORE_NEAR_UPPER => HugRegion::HugForeNearLimb,
                FORE_FAR_UPPER => HugRegion::HugForeFarLimb,
                _ => HugRegion::HugHindLimb,
            }
        } else if self.joint == BELL {
            HugRegion::Bell
        } else if matches!(self.joint, NECK | COLLAR) {
            HugRegion::StandCollar
        } else if matches!(self.joint, TAIL_1 | TAIL_2 | TAIL_3) {
            HugRegion::StandTail
        } else if self.joint == HAUNCH {
            HugRegion::StandHaunch
        } else if matches!(self.joint, HIPS | CHEST | SNOW_BACK) {
            HugRegion::StandTorso
        } else if self.joint == FORE_NEAR_PAW {
            HugRegion::StandForeNearPaw
        } else if self.joint == FORE_FAR_PAW {
            HugRegion::StandForeFarPaw
        } else if self.joint == HIND_NEAR_PAW {
            HugRegion::StandHindNearPaw
        } else if self.joint == HIND_FAR_PAW {
            HugRegion::StandHindFarPaw
        } else if matches!(
            self.joint,
            FORE_NEAR_SHOULDER | FORE_NEAR_UPPER | FORE_NEAR_FORE
        ) {
            HugRegion::StandForeNearLimb
        } else if matches!(
            self.joint,
            FORE_FAR_SHOULDER | FORE_FAR_UPPER | FORE_FAR_FORE
        ) {
            HugRegion::StandForeFarLimb
        } else {
            HugRegion::StandHindLimb
        }
    }
}

/// Fixed back-to-front body paint order shared across all unified-puppet states.
/// Head group (`ear-far`, `head`, `ear-near`, `face`, `snow`) is inserted right before `snow-back`.
const BODY_LAYERS_BEFORE_HEAD: &[BodyLayer] = &[
    BodyLayer {
        mesh_id: "puppet:tail-1-r",
        joint: TAIL_1,
        side: RestSide::Right,
        yaw_region: YawRegion::Tail,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:tail-2-r",
        joint: TAIL_2,
        side: RestSide::Right,
        yaw_region: YawRegion::Tail,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:tail-3-r",
        joint: TAIL_3,
        side: RestSide::Right,
        yaw_region: YawRegion::Tail,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:tail-1-l",
        joint: TAIL_1,
        side: RestSide::Left,
        yaw_region: YawRegion::Tail,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:tail-2-l",
        joint: TAIL_2,
        side: RestSide::Left,
        yaw_region: YawRegion::Tail,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:tail-3-l",
        joint: TAIL_3,
        side: RestSide::Left,
        yaw_region: YawRegion::Tail,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hind-far-hip",
        joint: HIND_FAR_HIP,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hind-far-thigh-r",
        joint: HIND_FAR_THIGH,
        side: RestSide::Right,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hind-far-thigh-l",
        joint: HIND_FAR_THIGH,
        side: RestSide::Left,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hind-far-shin",
        joint: HIND_FAR_SHIN,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hind-far-paw",
        joint: HIND_FAR_PAW,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hips-r",
        joint: HIPS,
        side: RestSide::Right,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hips-l",
        joint: HIPS,
        side: RestSide::Left,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:tuck-back-r",
        joint: HIPS,
        side: RestSide::TuckBackR,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:tuck-back-l",
        joint: HIPS,
        side: RestSide::TuckBackL,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:sleep-back",
        joint: HIPS,
        side: RestSide::SleepBackR,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:sleep-back-l",
        joint: HIPS,
        side: RestSide::SleepBackL,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:sleep-fold",
        joint: HIPS,
        side: RestSide::SleepFoldR,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:sleep-fold-l",
        joint: HIPS,
        side: RestSide::SleepFoldL,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:fore-far-shoulder",
        joint: FORE_FAR_SHOULDER,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:fore-far-upper",
        joint: FORE_FAR_UPPER,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:fore-far-fore",
        joint: FORE_FAR_FORE,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:fore-far-paw",
        joint: FORE_FAR_PAW,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hind-near-hip",
        joint: HIND_NEAR_HIP,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:fore-near-shoulder",
        joint: FORE_NEAR_SHOULDER,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:chest-r",
        joint: CHEST,
        side: RestSide::Right,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:chest-l",
        joint: CHEST,
        side: RestSide::Left,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:bib",
        joint: CHEST,
        side: RestSide::Bib,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-back",
        joint: HIPS,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-hind-far-r",
        joint: HIND_FAR_THIGH,
        side: RestSide::Right,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-hind-far-l",
        joint: HIND_FAR_THIGH,
        side: RestSide::Left,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-pad-far",
        joint: HIND_FAR_PAW,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-fore-far-r",
        joint: FORE_FAR_UPPER,
        side: RestSide::Right,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-fore-far-l",
        joint: FORE_FAR_UPPER,
        side: RestSide::Left,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hind-near-thigh-r",
        joint: HIND_NEAR_THIGH,
        side: RestSide::Right,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hind-near-thigh-l",
        joint: HIND_NEAR_THIGH,
        side: RestSide::Left,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:haunch-r",
        joint: HAUNCH,
        side: RestSide::Right,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:haunch-l",
        joint: HAUNCH,
        side: RestSide::Left,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hind-near-shin",
        joint: HIND_NEAR_SHIN,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hind-near-paw",
        joint: HIND_NEAR_PAW,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:fore-near-upper",
        joint: FORE_NEAR_UPPER,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:fore-near-fore",
        joint: FORE_NEAR_FORE,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:fore-near-paw",
        joint: FORE_NEAR_PAW,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:neck-r",
        joint: NECK,
        side: RestSide::Right,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:neck-l",
        joint: NECK,
        side: RestSide::Left,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:collar-r",
        joint: COLLAR,
        side: RestSide::Right,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:collar-l",
        joint: COLLAR,
        side: RestSide::Left,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-neck",
        joint: NECK,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-collar",
        joint: COLLAR,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:bell",
        joint: BELL,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
];

const BODY_LAYERS_AFTER_HEAD: &[BodyLayer] = &[
    BodyLayer {
        mesh_id: "puppet:hug-fold",
        joint: CHEST,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-fore-far-paw",
        joint: FORE_FAR_PAW,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-hind-near-leg",
        joint: HIND_NEAR_THIGH,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-pad-near",
        joint: HIND_NEAR_PAW,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-fore-near-arm",
        joint: FORE_NEAR_UPPER,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-fore-near-paw",
        joint: FORE_NEAR_PAW,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Chest,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-tail-r",
        joint: TAIL_1,
        side: RestSide::Right,
        yaw_region: YawRegion::Tail,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:hug-tail-l",
        joint: TAIL_1,
        side: RestSide::Left,
        yaw_region: YawRegion::Tail,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:tuck-tail-r",
        joint: HIPS,
        side: RestSide::TuckTailR,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:tuck-tail-l",
        joint: HIPS,
        side: RestSide::TuckTailL,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:tail-wrap-r",
        joint: HIPS,
        side: RestSide::TailWrapR,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:tail-wrap-l",
        joint: HIPS,
        side: RestSide::TailWrapL,
        yaw_region: YawRegion::Hips,
        is_snow: false,
    },
    BodyLayer {
        mesh_id: "puppet:snow-back",
        joint: SNOW_BACK,
        side: RestSide::Bilateral,
        yaw_region: YawRegion::Hips,
        is_snow: true,
    },
];

pub const UNIFIED_BODY_LAYER_COUNT: usize =
    BODY_LAYERS_BEFORE_HEAD.len() + BODY_LAYERS_AFTER_HEAD.len();
pub(crate) const BEFORE_HEAD_LAYER_COUNT: usize = BODY_LAYERS_BEFORE_HEAD.len();

/// Camera-toward paint depth of a pre-head body layer for the current `PuppetBody`
/// state (smaller = farther / painted first; larger = nearer / painted on top).
///
/// Ties preserve each layer's canonical index in `BODY_LAYERS_BEFORE_HEAD` via stable
/// insertion sort, keeping every rest pose pixel-identical while keeping hind parts
/// behind the forebody when turning through or near front view (`yaw = 0`).
#[inline]
fn body_layer_depth(layer: &BodyLayer, state: &PuppetBody) -> f32 {
    if layer.is_hug_layer() {
        return match layer.joint {
            NECK | COLLAR => 40.0,
            _ => 1.5,
        };
    }
    match layer.joint {
        TAIL_1 | TAIL_2 | TAIL_3 => -100.0,
        HIND_FAR_HIP | HIND_FAR_THIGH | HIND_FAR_SHIN | HIND_FAR_PAW => -50.0,
        HIPS => -30.0,
        FORE_FAR_SHOULDER | FORE_FAR_UPPER | FORE_FAR_FORE | FORE_FAR_PAW => 0.0,
        FORE_NEAR_SHOULDER => 0.25,
        CHEST => {
            if layer.side == RestSide::Bib {
                1.0
            } else {
                0.5
            }
        }
        HIND_NEAR_HIP | HIND_NEAR_THIGH | HAUNCH | HIND_NEAR_SHIN | HIND_NEAR_PAW => {
            // Compact postures (`Sit`, `Crouch`, `Bat`, `Startled`, `Petted`, `Shake`, `Hug`)
            // sit upright at ±45 deg, airborne `Dangle`/`Carried` rest at +30 deg, and extended
            // standing/lying postures span ±90 deg. Crossing the forebody plane at `cross_deg`
            // puts hind legs & haunch strictly behind `fore-far`, `chest`, and `bib` near front
            // view during transitions while keeping every rest pose (`!state.is_transition` or
            // `|hips_yaw| >= cross_deg`) in exact canonical order `[0..48]` with zero pixel drift.
            let compact = (state.sit + state.crouch.abs() + state.bat.abs() + state.hug.abs())
                .clamp(0.0, 1.0);
            let cross_deg = lerp(lerp(87.0, 41.0, compact), 28.0, state.carry.clamp(0.0, 1.0));
            let eff_yaw = match layer.side {
                RestSide::Right => state.hips_yaw,
                RestSide::Left => -state.hips_yaw,
                _ => state.hips_yaw.abs(),
            };
            if (!state.is_transition && state.front < 0.01) || eff_yaw.abs() >= cross_deg {
                if layer.joint == HIND_NEAR_HIP {
                    0.125
                } else {
                    2.0 + (eff_yaw.abs() - cross_deg).clamp(0.0, 15.0)
                }
            } else if eff_yaw < 0.0 {
                // Opposite-side flank turned away from the camera sits behind the forebody
                // and near hind leg, while staying in front of `hips`/`tuck-back` (`-30.0`)
                // so fast yaw reversals out of curled states never pop against the back.
                -25.0
            } else {
                (eff_yaw - cross_deg).clamp(-20.0, -0.5)
            }
        }
        FORE_NEAR_UPPER | FORE_NEAR_FORE | FORE_NEAR_PAW => 20.0,
        NECK | COLLAR | BELL => 40.0,
        _ => 0.0,
    }
}

/// Horizontal foreshortening scale for seated/carried `tail-1/2/3` as `|tail_yaw|` sweeps
/// below the `45 deg` reference angle where the `"sit"` and `"carry"` tracks were authored.
/// Returns `1.0` whenever `abs_yaw >= 45.0` or `pose_w <= 0.0`, keeping all rest poses exact.
#[inline]
pub(super) fn seated_tail_foreshorten(abs_yaw: f32, pose_w: f32) -> f32 {
    if abs_yaw >= 45.0 || pose_w <= 0.0 {
        return 1.0;
    }
    let u = (abs_yaw / 45.0).clamp(0.0, 1.0);
    let w = pose_w.clamp(0.0, 1.0);
    let raw = lerp(u, 1.0, w);
    if raw <= 1e-4 {
        0.0
    } else {
        (lerp(u, smoothstep(u), 0.10 * w) / raw).clamp(0.0, 1.0)
    }
}

fn find_mesh(id: &str) -> &'static Mesh {
    BOUND_MESHES
        .iter()
        .find(|b| b.id == id)
        .map(|b| &b.mesh)
        .unwrap_or_else(|| panic!("missing unified puppet mesh {id}"))
}

/// Meshes of `BODY_LAYERS_BEFORE_HEAD` followed by `BODY_LAYERS_AFTER_HEAD`, resolved once
/// so the per-frame deform does no string lookups.
static LAYER_MESHES: LazyLock<[&'static Mesh; UNIFIED_BODY_LAYER_COUNT]> = LazyLock::new(|| {
    let mut layers = BODY_LAYERS_BEFORE_HEAD.iter().chain(BODY_LAYERS_AFTER_HEAD);
    std::array::from_fn(|_| find_mesh(layers.next().unwrap().mesh_id))
});

fn layer_meshes() -> (&'static [&'static Mesh], &'static [&'static Mesh]) {
    LAYER_MESHES.split_at(BODY_LAYERS_BEFORE_HEAD.len())
}

/// Returns the fixed list of atlas tile indices drawn for the body by any unified-puppet pose.
pub fn unified_body_tile_set() -> [usize; UNIFIED_BODY_LAYER_COUNT] {
    LAYER_MESHES.map(|m| m.tile)
}

/// Compact per-pose state for the unified continuous body puppet.
#[derive(Clone, Copy)]
pub(crate) struct PuppetBody {
    pub chest_yaw: f32,
    pub hips_yaw: f32,
    pub tail_yaw: f32,
    pub sit: f32,
    pub crouch: f32,
    pub bat: f32,
    pub hug: f32,
    pub front: f32,
    pub carry: f32,
    pub curl: f32,
    /// Anchor-relative world position of each joint's pivot (or shared center for torso parts).
    pub world_pivot: [[f32; 2]; PARTS],
    /// World rotation angle in radians for each joint.
    pub world_angle: [f32; PARTS],
    pub snow_back: f32,
    /// True when solved by continuous IK/FK transition solver (`Turn`, `StandToSit`, `SitToStand`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub is_transition: bool,
}

/// Computes the exact world-space head puppet pivot `[14.5, 19.0]` (canonical 29x23 head space)
/// and rotation angle from any solved `Pose`, matching approved `Stand` and `Sit` head placement.
pub(super) fn head_puppet_pivot_from_pose(pose: &Pose) -> ([f32; 2], f32) {
    let part = &pose.solved[HEAD];
    let joint = &pose.body.rig.joints[HEAD];
    let head_tile = pose.part("head").map_or(part.tile, |p| p.tile);
    let head_w = TILES[head_tile][2];
    let rest_piv = [joint.origin[0] + head_w * 0.5, joint.origin[1] + 15.0];
    (part.point(joint, rest_piv), part_angle(part))
}

/// Returns the fixed atlas tile index of `cat-snow` (the head snow cap).
#[inline]
fn head_snow_tile() -> usize {
    SETS[0].1.bodies[RIG]
        .paint
        .iter()
        .find(|&&(idx, _)| idx == SNOW_HEAD)
        .unwrap()
        .1
}

/// Rest origin of `cat-snow` relative to the head puppet pivot for a given `head_yaw`.
#[inline]
fn head_snow_origin(head_yaw: f32) -> [f32; 2] {
    let u = (head_yaw / 90.0).clamp(-1.0, 1.0);
    // Exact (-8.0/-9.0, -17.0) at ±90 deg profile; hugs the rounded puppet crown (+1.0 pt)
    // across three-quarter and front views (|yaw| <= 45 deg) so grain centers align cleanly.
    let crown = smoothstep(((1.0 - u.abs()) / 0.45).clamp(0.0, 1.0));
    [-8.5 + 0.5 * u * u * u, -17.0 + crown]
}

impl PuppetBody {
    /// Extracts an exact unified-puppet body state from a solved `RIG` pose (`Stand`, `Walk`,
    /// `Start`, `Stop`, `Stretch`) so rest and walking frames share the exact same mesh stack as transitions.
    pub(crate) fn from_rig_pose(pose: &Pose) -> Self {
        let yaw = pose.facing.sign() as f32 * 90.0;
        let rig = &pose.body.rig;
        let mut world_pivot = [[0.0f32; 2]; PARTS];
        let mut world_angle = [0.0f32; PARTS];
        for &(i, tile) in pose.body.paint {
            let p = &pose.solved[i];
            let j = &rig.joints[i];
            let rest_p = if is_center_joint(i) {
                tile_center_in_rig(rig, i, tile)
            } else {
                j.pivot
            };
            world_pivot[i] = p.point(j, rest_p);
            world_angle[i] = p.rotation[1].atan2(p.rotation[0]);
        }
        let (hp, ha) = head_puppet_pivot_from_pose(pose);
        world_pivot[HEAD] = hp;
        world_angle[HEAD] = ha;
        Self {
            chest_yaw: yaw,
            hips_yaw: yaw,
            tail_yaw: yaw,
            sit: 0.0,
            crouch: 0.0,
            bat: 0.0,
            hug: 0.0,
            front: 0.0,
            carry: 0.0,
            curl: 0.0,
            world_pivot,
            world_angle,
            snow_back: pose.part("snow-back").map_or(0.0, |p| p.opacity),
            is_transition: false,
        }
    }

    /// Builds the seated unified-puppet body state for `Sit`, `Yawn`, `Shake`, and `Petted`,
    /// composing live sub-beat, lean, shake, and yawn channel deltas on top of the canonical seated posture.
    pub(crate) fn from_seated_pose(pose: &Pose) -> Self {
        let mut body = canonical_sit_body(pose.facing);
        body.snow_back = pose.part("snow-back").map_or(0.0, |p| p.opacity);

        // Apply any root/hip translation delta (e.g. Petted lean, Shake toss, Yawn sway).
        let hips_rest = pose.body.rig.joints[HIPS].pivot;
        let hips_cur = pose.solved[HIPS].point(&pose.body.rig.joints[HIPS], hips_rest);
        let hips_delta = [
            hips_cur[0] - (hips_rest[0] - pose.body.rig.anchor[0]),
            hips_cur[1] - (hips_rest[1] - pose.body.rig.anchor[1]),
        ];
        if hips_delta[0].abs() + hips_delta[1].abs() > 1e-4 {
            for j in [
                HIPS, CHEST, HAUNCH, NECK, COLLAR, BELL, SNOW_BACK, TAIL_1, TAIL_2, TAIL_3,
            ] {
                body.world_pivot[j] = add(body.world_pivot[j], hips_delta);
            }
        }

        // Apply live sub-beat / yawn / shake / petted rotations relative to Sit rest pose.
        // (`SEATED` Left rest key0 carries a static neck=-10 deg / collar=-9 deg SVG alignment
        // offset that is already upright in `canonical_sit_body`.)
        let s = pose.facing.sign() as f32;
        let (rest_neck, rest_collar) = if pose.facing == Facing::Left {
            (-10.0f32.to_radians(), -9.0f32.to_radians())
        } else {
            (0.0, 0.0)
        };
        let hips_ang = part_angle(&pose.solved[HIPS]);
        let chest_ang = part_angle(&pose.solved[CHEST]);
        let neck_ang = part_angle(&pose.solved[NECK]) - rest_neck;
        let collar_ang = part_angle(&pose.solved[COLLAR]) - rest_collar;
        let bell_ang = part_angle(&pose.solved[BELL]);

        // Propagate spine FK around the seated hips (-10*s, -12) and chest (1*s, -10) pivots
        // so Yawn, Shake, and Petted sway stretches the back line smoothly without steps.
        let rotate_group = |body: &mut PuppetBody, pivot: [f32; 2], da: f32, joints: &[usize]| {
            if da.abs() <= 1e-5 {
                return;
            }
            for &j in joints {
                body.world_pivot[j] = add(pivot, rot(sub(body.world_pivot[j], pivot), da));
                body.world_angle[j] += da;
            }
        };
        let hips_piv = add([-10.0 * s, -12.0], hips_delta);
        let chest_piv = add([1.0 * s, -10.0], hips_delta);
        rotate_group(
            &mut body,
            hips_piv,
            hips_ang,
            &[HIPS, HAUNCH, SNOW_BACK, CHEST, NECK, COLLAR, BELL],
        );
        let local_chest = chest_ang - hips_ang;
        rotate_group(
            &mut body,
            chest_piv,
            local_chest,
            &[CHEST, NECK, COLLAR, BELL],
        );
        // Subtle spine follow-through on the upper back so leaning back in Yawn stretches
        // the neck-to-haunch curve smoothly rather than kinking at the chest-hips seam.
        if local_chest.abs() > 1e-5 {
            rotate_group(&mut body, hips_piv, local_chest * 0.35, &[HIPS, SNOW_BACK]);
        }
        let local_neck = neck_ang - chest_ang;
        let neck_piv = body.world_pivot[NECK];
        rotate_group(&mut body, neck_piv, local_neck, &[NECK, COLLAR, BELL]);
        body.world_angle[COLLAR] += collar_ang - neck_ang;
        body.world_angle[BELL] += bell_ang - collar_ang;

        let (hp, ha) = head_puppet_pivot_from_pose(pose);
        body.world_pivot[HEAD] = hp;
        body.world_angle[HEAD] = ha;

        // TailSwish / SitSigh tail animation: compose relative rotations from tail-1 -> tail-2 -> tail-3.
        let t1 = part_angle(&pose.solved[TAIL_1]);
        let t2 = part_angle(&pose.solved[TAIL_2]);
        let t3 = part_angle(&pose.solved[TAIL_3]);
        if t1.abs() + t2.abs() + t3.abs() > 1e-4 {
            let p1 = body.world_pivot[TAIL_1];
            let d12 = sub(body.world_pivot[TAIL_2], p1);
            let d23 = sub(body.world_pivot[TAIL_3], body.world_pivot[TAIL_2]);
            body.world_angle[TAIL_1] += t1;
            body.world_pivot[TAIL_2] = add(p1, rot(d12, t1));
            body.world_angle[TAIL_2] += t2;
            body.world_pivot[TAIL_3] = add(body.world_pivot[TAIL_2], rot(d23, t2));
            body.world_angle[TAIL_3] += t3;
        }
        body
    }

    /// Visits every `(layer_name, tile_index)` actually emitted by `deform()` in paint order.
    pub(crate) fn visit_drawn_tiles(
        &self,
        pose: &Pose,
        mut visit: impl FnMut(&'static str, usize),
    ) {
        let (before, after) = layer_meshes();
        for (layer, mesh) in BODY_LAYERS_BEFORE_HEAD.iter().zip(before) {
            visit(layer.mesh_id, mesh.tile);
        }
        if pose.part("head").is_none_or(|p| p.opacity > 0.0) {
            for layer in HEAD_PUPPET_LAYERS {
                visit(layer.name, layer.mesh.tile);
            }
        }
        for (layer, mesh) in BODY_LAYERS_AFTER_HEAD.iter().zip(after) {
            visit(layer.mesh_id, mesh.tile);
        }
        visit("snow", head_snow_tile());
    }

    /// Computes the back-to-front paint order of `BODY_LAYERS_BEFORE_HEAD` without
    /// allocating, using stable insertion sort over `body_layer_depth`.
    #[inline]
    pub(crate) fn before_head_order(&self) -> [usize; BEFORE_HEAD_LAYER_COUNT] {
        let mut order: [usize; BEFORE_HEAD_LAYER_COUNT] = std::array::from_fn(|i| i);
        let depths: [f32; BEFORE_HEAD_LAYER_COUNT] =
            std::array::from_fn(|i| body_layer_depth(&BODY_LAYERS_BEFORE_HEAD[i], self));
        for i in 1..BEFORE_HEAD_LAYER_COUNT {
            let idx = order[i];
            let d = depths[idx];
            let mut j = i;
            while j > 0 && depths[order[j - 1]] > d {
                order[j] = order[j - 1];
                j -= 1;
            }
            order[j] = idx;
        }
        order
    }

    /// Returns the camera-toward depth of a pre-head body layer by mesh ID (test helper).
    #[cfg(test)]
    pub(crate) fn layer_depth_by_name(&self, mesh_id: &str) -> Option<f32> {
        if matches!(
            mesh_id,
            "puppet:hug-fore-far-paw" | "puppet:hug-fore-near-paw"
        ) {
            return Some(35.0);
        }
        BODY_LAYERS_BEFORE_HEAD
            .iter()
            .find(|l| l.mesh_id == mesh_id)
            .map(|l| body_layer_depth(l, self))
    }

    /// Deforms the unified body puppet + head group into `out` without allocating.
    pub(crate) fn deform(
        &self,
        pose: &Pose,
        swing: Option<([f32; 2], f32)>,
        tiles: &[[f32; 4]],
        out: &mut MeshBuffer,
    ) -> Option<usize> {
        self.deform_inner(pose, swing, tiles, out, None, |_, _, _| {})
    }

    /// Test-only helper that renders using an explicit pre-head paint order (for pop/baseline tests).
    #[cfg(test)]
    pub(crate) fn deform_with_order(
        &self,
        pose: &Pose,
        swing: Option<([f32; 2], f32)>,
        tiles: &[[f32; 4]],
        order: &[usize; BEFORE_HEAD_LAYER_COUNT],
        out: &mut MeshBuffer,
        spans: &mut Vec<(&'static str, usize, usize)>,
    ) -> Option<usize> {
        spans.clear();
        self.deform_inner(pose, swing, tiles, out, Some(order), |name, start, end| {
            spans.push((name, start, end));
        })
    }

    fn deform_inner(
        &self,
        pose: &Pose,
        swing: Option<([f32; 2], f32)>,
        tiles: &[[f32; 4]],
        out: &mut MeshBuffer,
        order_override: Option<&[usize; BEFORE_HEAD_LAYER_COUNT]>,
        mut on_layer: impl FnMut(&'static str, usize, usize),
    ) -> Option<usize> {
        out.clear();
        let rig_r = right_rig();
        let rig_l = left_rig();
        let paint_r = SETS[0].1.bodies[RIG].paint;
        let paint_l = SETS[1].1.bodies[RIG].paint;
        let swing_rot = swing.map(|(pivot, deg)| (pivot, deg.to_radians().sin_cos()));

        let lagged;
        let state = if self.carry > 0.0
            && let Some((_, deg)) = swing
            && deg != 0.0
        {
            lagged = super::held::with_swing_lag(*self, deg);
            &lagged
        } else {
            self
        };

        let tail_curl_eff = if state.curl <= 0.0 {
            0.0
        } else {
            let gate = smoothstep(((state.sit - 0.55) / 0.42).clamp(0.0, 1.0))
                * (1.0 - ((state.tail_yaw.abs() - 45.0) / 25.0).clamp(0.0, 1.0));
            state.curl * gate
        };
        let tail_lock =
            if tail_curl_eff > 0.0 && state.carry <= 0.01 && state.tail_yaw.abs() >= 44.5 {
                smoothstep(ramp(tail_curl_eff, 0.02, 0.30))
            } else {
                0.0
            };
        let tail_dir = if state.tail_yaw < 0.0 { -1.0 } else { 1.0 };

        let mut tf_r = [JointTransform::identity(); PARTS];
        let mut tf_l = [JointTransform::identity(); PARTS];
        for i in 0..PARTS {
            let rp_r = rest_pivot_for(rig_r, i, paint_r);
            let rp_l = rest_pivot_for(rig_l, i, paint_l);
            let mut wp = state.world_pivot[i];
            let mut ang = state.world_angle[i];
            if tail_lock > 0.0 && matches!(i, TAIL_1 | TAIL_2 | TAIL_3) {
                // Keep curled tail segments locked rigidly in `HIPS` space while `"curl"`
                // unwinds during drops (`Loaf/Sleep -> Land`) so `tail-1/2/3` never split
                // apart before handing off cleanly to `fall.rs`'s airborne FK rudder.
                let d_hips = match i {
                    TAIL_1 => [-12.0 * tail_dir, 8.5],
                    TAIL_2 => [-27.0 * tail_dir, 6.5],
                    TAIL_3 => [-28.0 * tail_dir, -2.5],
                    _ => [0.0, 0.0],
                };
                let hips_wp = add(
                    state.world_pivot[HIPS],
                    rot(d_hips, state.world_angle[HIPS]),
                );
                wp = lerp2(wp, hips_wp, tail_lock);
                ang = lerp_angle(ang, state.world_angle[HIPS], tail_lock);
            }
            let (s, c) = ang.sin_cos();
            let mut jr = JointTransform::from_pivots(rp_r, wp, c, s);
            let mut jl = JointTransform::from_pivots(rp_l, wp, c, s);
            if let Some((pivot, (sa, ca))) = swing_rot {
                jr = jr.rotate_about(pivot, sa, ca);
                jl = jl.rotate_about(pivot, sa, ca);
            }
            tf_r[i] = jr;
            tf_l[i] = jl;
        }

        // Bib rest space: cat-sit-chest (18x18) centered on rig_r's chest physical center.
        let chest_center_r = rest_pivot_for(rig_r, CHEST, paint_r);

        let emit_layer = |layer: &BodyLayer, mesh: &Mesh, out: &mut MeshBuffer| {
            let opacity = if layer.is_snow { state.snow_back } else { 1.0 };
            if opacity <= 0.0 {
                return;
            }
            let yaw = match layer.yaw_region {
                YawRegion::Chest => state.chest_yaw,
                YawRegion::Hips => state.hips_yaw,
                YawRegion::Tail => state.tail_yaw,
            };
            // Gate flank tracks so a yaw-collapsed opposite flank never un-collapses.
            let flank_sit_scale = if layer.yaw_region == YawRegion::Tail {
                1.0
            } else {
                1.0 - state.front
            };
            // Stagger supine roll progression so the supine back overlaps the standing/seated
            // torso smoothly, limbs stay full-length across each paw handoff, and paws stay
            // strictly rigid (full rest size or hidden, never scaled into shrinking dots).
            // The dark `hug-fold` cavity stays closed (0 area) so the light belly stays clean.
            let hug_region = if state.hug == 0.0 {
                0.0
            } else {
                let a = state.hug.abs();
                let local = match layer.hug_region() {
                    HugRegion::Back => ramp(a, 0.02, 0.68),
                    HugRegion::Collar => ramp(a, 0.34, 0.78),
                    HugRegion::Bell => a,
                    HugRegion::Fold => 0.0,
                    HugRegion::HugTail => ramp(a, 0.54, 0.94),
                    HugRegion::HugForeNearLimb => ramp(a, HUG_FORE_NEAR_PAW_OVER_BALL, 0.97),
                    HugRegion::HugForeFarLimb => {
                        ramp(a, HUG_FORE_FAR_PAW_HANDOFF, HUG_FORE_FAR_PAW_OVER_BALL)
                    }
                    HugRegion::HugHindLimb => ramp(a, 0.30, 0.58),
                    HugRegion::HugForeNearPaw => {
                        if a >= HUG_FORE_NEAR_PAW_HANDOFF {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    HugRegion::HugForeFarPaw => {
                        if a >= HUG_FORE_FAR_PAW_HANDOFF {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    HugRegion::HugHindPaw => {
                        if a >= HUG_HIND_PAW_HANDOFF {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    HugRegion::StandTorso
                    | HugRegion::StandHaunch
                    | HugRegion::StandCollar
                    | HugRegion::StandForeNearLimb
                    | HugRegion::StandForeFarLimb
                    | HugRegion::StandHindLimb
                    | HugRegion::StandForeNearPaw
                    | HugRegion::StandForeFarPaw
                    | HugRegion::StandHindNearPaw
                    | HugRegion::StandHindFarPaw
                    | HugRegion::StandTail => 0.0,
                };
                state.hug.signum() * local
            };
            let hug_keep = if state.hug == 0.0
                || layer.is_hug_layer()
                || matches!(layer.hug_region(), HugRegion::Bell)
            {
                1.0
            } else {
                let a = state.hug.abs();
                match layer.hug_region() {
                    HugRegion::StandTorso => 1.0 - ramp(a, 0.22, 0.80),
                    HugRegion::StandHaunch => 1.0 - ramp(a, 0.52, 0.84),
                    HugRegion::StandCollar => 1.0 - ramp(a, 0.12, 0.44),
                    HugRegion::StandForeNearLimb => 1.0 - ramp(a, HUG_FORE_NEAR_PAW_HANDOFF, 0.72),
                    HugRegion::StandForeFarLimb => 1.0 - ramp(a, HUG_FORE_FAR_PAW_HANDOFF, 0.78),
                    HugRegion::StandHindLimb => 1.0 - ramp(a, 0.54, 0.80),
                    HugRegion::StandForeNearPaw => {
                        if a < HUG_FORE_NEAR_PAW_HANDOFF {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    HugRegion::StandForeFarPaw => {
                        if a < HUG_FORE_FAR_PAW_HANDOFF {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    HugRegion::StandHindNearPaw => {
                        if a < HUG_HIND_PAW_HANDOFF {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    HugRegion::StandHindFarPaw => {
                        if a < HUG_HIND_PAW_HANDOFF
                            && state.sit <= 0.01
                            && state.crouch.abs() <= 0.01
                        {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    HugRegion::StandTail => 1.0 - ramp(a, 0.14, 0.64),
                    _ => 1.0,
                }
            };
            if hug_keep <= 0.0 {
                return;
            }
            let flank_gate = |value: f32| match layer.side {
                RestSide::Right => value.max(0.0) * (yaw / 30.0).clamp(0.0, 1.0),
                RestSide::Left => value.min(0.0) * (-yaw / 30.0).clamp(0.0, 1.0),
                RestSide::Bilateral | RestSide::Bib => value,
                RestSide::TuckBackR
                | RestSide::TuckBackL
                | RestSide::SleepBackR
                | RestSide::SleepBackL
                | RestSide::SleepFoldR
                | RestSide::SleepFoldL
                | RestSide::TuckTailR
                | RestSide::TuckTailL
                | RestSide::TailWrapR
                | RestSide::TailWrapL => 0.0,
            };
            // Lying curl tracks (`hips`, `haunch`, `tail-1/2/3`, `bib`, tucked limbs) are authored
            // for `sit == 1.0`, `|yaw| == 45 deg`. When an airborne righting transition
            // (`Loaf/Sleep -> Land`) leaves `sit == 1.0` or turns toward profile (`|yaw| > 45 deg`),
            // decay `curl_eff` smoothly to 0 so `hips`, `chest`, `tail`, and all four limbs open in
            // lockstep before `bib` collapses at profile yaw.
            let curl_eff = if state.curl <= 0.0 {
                0.0
            } else {
                let gate = smoothstep(((state.sit - 0.55) / 0.42).clamp(0.0, 1.0))
                    * (1.0 - ((yaw.abs() - 45.0) / 25.0).clamp(0.0, 1.0));
                state.curl * gate
            };
            let mut eval_yaw = yaw;
            let mut tail_scale_x = 1.0f32;
            let (sit, front, carry, crouch, bat, hug, curl) = if layer.is_hug_layer() {
                let h = match layer.side {
                    RestSide::Right => hug_region.max(0.0),
                    RestSide::Left => hug_region.min(0.0),
                    RestSide::Bilateral | RestSide::Bib => hug_region,
                    _ => 0.0,
                };
                // Hug layers rest collapsed to zero area; skip them until the roll opens them.
                if h == 0.0 {
                    return;
                }
                (0.0, 0.0, 0.0, 0.0, 0.0, h, 0.0)
            } else if matches!(
                layer.side,
                RestSide::TuckBackR
                    | RestSide::TuckBackL
                    | RestSide::SleepBackR
                    | RestSide::SleepBackL
                    | RestSide::SleepFoldR
                    | RestSide::SleepFoldL
                    | RestSide::TuckTailR
                    | RestSide::TuckTailL
                    | RestSide::TailWrapR
                    | RestSide::TailWrapL
            ) {
                // Legacy static lying back/tail swap layers are never emitted: ONE continuous back
                // (`hips` + `haunch`) and ONE continuous 3-segment tail (`tail-1/2/3`) handle all
                // of `Sit <-> Loaf <-> Sleep <-> WakeUp` with zero layer transitions.
                return;
            } else {
                // Release limb and chest curl-hides slightly ahead of `curl_eff` during drops so
                // shins, forearms, and chest stay attached to every extending paw.
                let limb_gate = smoothstep(((state.sit - 0.75) / 0.23).clamp(0.0, 1.0))
                    * (1.0 - ((yaw.abs() - 45.0) / 18.0).clamp(0.0, 1.0));
                let limb_curl = state.curl * limb_gate;
                let is_limb_or_chest = matches!(
                    layer.joint,
                    CHEST
                        | FORE_NEAR_UPPER
                        | FORE_NEAR_FORE
                        | FORE_FAR_UPPER
                        | FORE_FAR_FORE
                        | HIND_NEAR_THIGH
                        | HIND_NEAR_SHIN
                        | HIND_NEAR_PAW
                );
                // Early-return only genuinely tucked limbs/chest/collar once fully occluded;
                // `hips`, `haunch`, and `tail-1/2/3` stay continuously alive across all `curl`.
                if curl_eff > 0.0 {
                    let skip = match (layer.side, layer.joint) {
                        (RestSide::Right | RestSide::Left, HIND_NEAR_THIGH) => {
                            limb_curl >= CURL_HIND_THIGH_END
                        }
                        (RestSide::Right | RestSide::Left, CHEST) => limb_curl >= CURL_CHEST_END,
                        (RestSide::Right | RestSide::Left, HIND_FAR_THIGH) => state.sit >= 0.99,
                        (RestSide::Bilateral, HIND_NEAR_SHIN) => limb_curl >= 0.16,
                        (RestSide::Bilateral, HIND_NEAR_PAW) => limb_curl >= CURL_HIND_PAW_END,
                        (_, NECK | COLLAR | BELL) => limb_curl >= 1.94,
                        _ => false,
                    };
                    if skip {
                        return;
                    }
                }
                let rem = 1.0 - hug_region.abs();
                let sit_eff = state.sit.min(rem);
                let crouch_eff = state.crouch.clamp(-rem, rem);
                let eff_curl = if is_limb_or_chest && layer.side != RestSide::Bib {
                    limb_curl
                } else {
                    curl_eff
                };
                let is_flank_tail = layer.yaw_region == YawRegion::Tail
                    && matches!(layer.side, RestSide::Right | RestSide::Left);
                if is_flank_tail {
                    let signed_yaw = if layer.side == RestSide::Right {
                        yaw
                    } else {
                        -yaw
                    };
                    let carry_gate = if layer.side == RestSide::Right && signed_yaw > 0.0 {
                        state.carry * (signed_yaw / 45.0).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let pose_w = (sit_eff + carry_gate).clamp(0.0, 1.0);
                    if signed_yaw > 0.0 && signed_yaw < 45.0 && pose_w > 0.0 {
                        let sign = if layer.side == RestSide::Right {
                            1.0
                        } else {
                            -1.0
                        };
                        // Both `"sit"` and `"carry"` tail shape keys are authored at `±45 deg`;
                        // evaluating them closer to `±45 deg` and foreshortening world X cleanly
                        // prevents negative-width triangle inversion as the tail sweeps behind hips.
                        eval_yaw = lerp(signed_yaw, 45.0, pose_w) * sign;
                        tail_scale_x = seated_tail_foreshorten(signed_yaw, pose_w);
                    }
                }
                let (sit, curl) = match layer.side {
                    RestSide::Right => (
                        if is_flank_tail && yaw > 0.0 && yaw < 45.0 && sit_eff > 0.0 {
                            sit_eff
                        } else {
                            sit_eff * flank_sit_scale * (yaw / 30.0).clamp(0.0, 1.0)
                        },
                        if eff_curl > 0.0 {
                            eff_curl * (yaw / 45.0).clamp(0.0, 1.0)
                        } else {
                            0.0
                        },
                    ),
                    RestSide::Left => (
                        if is_flank_tail && -yaw > 0.0 && -yaw < 45.0 && sit_eff > 0.0 {
                            sit_eff
                        } else {
                            sit_eff * flank_sit_scale * (-yaw / 30.0).clamp(0.0, 1.0)
                        },
                        if eff_curl > 0.0 {
                            eff_curl * (-yaw / 45.0).clamp(0.0, 1.0)
                        } else {
                            0.0
                        },
                    ),
                    RestSide::Bilateral | RestSide::Bib => (sit_eff, eff_curl),
                    _ => unreachable!(),
                };
                let front_span = if layer.yaw_region == YawRegion::Hips {
                    18.0
                } else {
                    12.0
                };
                // Left Carried sets `front` solely to plump hips across yaw = 0; fade it out on
                // neck/collar as `carry` rises so they never double-add front + carry and protrude,
                // without a one-frame step when a front-facing sit is picked up.
                let front_base = if matches!(layer.joint, NECK | COLLAR) {
                    state.front * (1.0 - (state.carry / 0.15).min(1.0))
                } else {
                    state.front
                };
                let front = match layer.side {
                    RestSide::Right => front_base * (1.0 + yaw / front_span).clamp(0.0, 1.0),
                    RestSide::Left => front_base * (1.0 - yaw / front_span).clamp(0.0, 1.0),
                    RestSide::Bilateral | RestSide::Bib => front_base,
                    _ => 0.0,
                };
                let carry = match (layer.side, layer.yaw_region) {
                    (RestSide::Right, YawRegion::Chest) => {
                        let front_fade = if matches!(layer.joint, NECK | COLLAR) {
                            (1.0 - yaw.max(0.0) / 40.0).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        state.carry * (1.0 + yaw / 12.0).clamp(0.0, 1.0) * front_fade
                    }
                    (RestSide::Left, YawRegion::Chest) => {
                        let front_fade = if matches!(layer.joint, NECK | COLLAR) {
                            (1.0 + yaw.min(0.0) / 40.0).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        state.carry * (1.0 - yaw / 12.0).clamp(0.0, 1.0) * front_fade
                    }
                    (RestSide::Right, YawRegion::Hips) => {
                        state.carry * ((yaw + 15.0) / 45.0).clamp(0.0, 1.0)
                    }
                    (RestSide::Right, YawRegion::Tail) => {
                        state.carry * (yaw / 45.0).clamp(0.0, 1.0)
                    }
                    (RestSide::Left, YawRegion::Hips | YawRegion::Tail) => 0.0,
                    (RestSide::Bilateral | RestSide::Bib, _) => state.carry,
                    _ => 0.0,
                };
                let hug_val = if layer.joint == BELL { hug_region } else { 0.0 };
                (
                    sit,
                    front,
                    carry,
                    flank_gate(crouch_eff),
                    flank_gate(state.bat),
                    hug_val,
                    curl,
                )
            };
            let (origin, transforms) = match layer.side {
                RestSide::Right | RestSide::Bilateral => (rig_r.joints[layer.joint].origin, &tf_r),
                RestSide::Left => (rig_l.joints[layer.joint].origin, &tf_l),
                RestSide::Bib => {
                    let [_, _, bw, bh] = TILES[mesh.tile];
                    (
                        [chest_center_r[0] - bw * 0.5, chest_center_r[1] - bh * 0.5],
                        &tf_r,
                    )
                }
                _ => unreachable!(),
            };
            let [u, v, _, _] = tiles[mesh.tile];
            let feather = if layer.is_snow { 1.0 } else { 0.0 };
            let start = out.vertices.len();
            let stretch = if pose.stretch == 0.0 {
                0.0
            } else {
                match layer.side {
                    RestSide::Right => pose.stretch.max(0.0),
                    RestSide::Left => (-pose.stretch).max(0.0),
                    RestSide::Bilateral => pose.stretch,
                    _ => 0.0,
                }
            };
            deform_mesh(
                mesh,
                layer.joint,
                origin,
                [u, v],
                transforms,
                Params {
                    yaw: eval_yaw,
                    sit,
                    crouch,
                    bat,
                    hug,
                    front,
                    carry,
                    curl,
                    stretch,
                    ..Params::default()
                },
                opacity,
                feather,
                out,
            );
            // Smoothly tuck standing/seated layers into their connected socket inside the
            // rolling torso during supine Hug transitions so no limb or tail tip detaches
            // and standing hips/haunch never bury below y = 0.
            if hug_keep < 1.0 {
                let hips_safe = [
                    state.world_pivot[HIPS][0],
                    state.world_pivot[HIPS][1].min(-11.0),
                ];
                let haunch_safe = [
                    state.world_pivot[HAUNCH][0],
                    state.world_pivot[HAUNCH][1].min(-10.5),
                ];
                let chest_safe = [
                    state.world_pivot[CHEST][0],
                    state.world_pivot[CHEST][1].min(-12.0),
                ];
                let wp = match layer.joint {
                    TAIL_1 | TAIL_2 | TAIL_3 => {
                        lerp2(haunch_safe, state.world_pivot[TAIL_1], hug_keep)
                    }
                    FORE_NEAR_UPPER | FORE_NEAR_FORE | FORE_NEAR_PAW | FORE_NEAR_SHOULDER => {
                        let sock = [
                            state.world_pivot[FORE_NEAR_UPPER][0],
                            lerp(state.world_pivot[FORE_NEAR_UPPER][1], -2.5, hug_keep),
                        ];
                        lerp2(chest_safe, sock, hug_keep)
                    }
                    FORE_FAR_UPPER | FORE_FAR_FORE | FORE_FAR_PAW | FORE_FAR_SHOULDER => {
                        let sock = [
                            state.world_pivot[FORE_FAR_UPPER][0],
                            lerp(state.world_pivot[FORE_FAR_UPPER][1], -3.0, hug_keep),
                        ];
                        lerp2(chest_safe, sock, hug_keep)
                    }
                    HIND_NEAR_THIGH | HIND_NEAR_SHIN | HIND_NEAR_PAW | HIND_NEAR_HIP => {
                        let sock = [
                            state.world_pivot[HIND_NEAR_THIGH][0],
                            lerp(state.world_pivot[HIND_NEAR_THIGH][1], -2.5, hug_keep),
                        ];
                        lerp2(haunch_safe, sock, hug_keep)
                    }
                    HIND_FAR_THIGH | HIND_FAR_SHIN | HIND_FAR_PAW | HIND_FAR_HIP => {
                        lerp2(hips_safe, state.world_pivot[HIND_FAR_THIGH], hug_keep)
                    }
                    CHEST => chest_safe,
                    HAUNCH => haunch_safe,
                    HIPS | SNOW_BACK => hips_safe,
                    NECK | COLLAR => {
                        // Tuck opening/closing collar and neck ruff directly under the head chin
                        // so white fur never spills out behind the cheek.
                        let under_head = [
                            lerp(state.world_pivot[HEAD][0], state.world_pivot[NECK][0], 0.45),
                            state.world_pivot[HEAD][1] + 2.5,
                        ];
                        lerp2(under_head, state.world_pivot[layer.joint], hug_keep)
                    }
                    _ => state.world_pivot[layer.joint],
                };
                let center = match swing_rot {
                    Some((pivot, (sa, ca))) => {
                        let dx = wp[0] - pivot[0];
                        let dy = wp[1] - pivot[1];
                        [pivot[0] + ca * dx - sa * dy, pivot[1] + sa * dx + ca * dy]
                    }
                    None => wp,
                };
                for vert in &mut out.vertices[start..] {
                    vert.world[0] = center[0] + (vert.world[0] - center[0]) * hug_keep;
                    vert.world[1] = center[1] + (vert.world[1] - center[1]) * hug_keep;
                }
            }
            // Smoothly foreshorten seated/carried tail segments along local X around their
            // joint pivot as the tail sweeps behind the rump through `tail_yaw = 0`.
            if tail_scale_x < 1.0 {
                let wp = state.world_pivot[layer.joint];
                let (center, axis_x) = match swing_rot {
                    Some((pivot, (sa, ca))) => {
                        let dx = wp[0] - pivot[0];
                        let dy = wp[1] - pivot[1];
                        (
                            [pivot[0] + ca * dx - sa * dy, pivot[1] + sa * dx + ca * dy],
                            [ca, sa],
                        )
                    }
                    None => (wp, [1.0, 0.0]),
                };
                let shrink = 1.0 - tail_scale_x;
                for vert in &mut out.vertices[start..] {
                    let rx = vert.world[0] - center[0];
                    let ry = vert.world[1] - center[1];
                    let proj = rx * axis_x[0] + ry * axis_x[1];
                    vert.world[0] -= proj * shrink * axis_x[0];
                    vert.world[1] -= proj * shrink * axis_x[1];
                }
            }
            // Trim Left Loaf bib width to match `cat-left-tuck-bib` (19 pt vs 22 pt Right).
            if curl_eff > 0.0 && layer.side == RestSide::Bib && yaw < 0.0 {
                let left_w = smoothstep((-yaw / 45.0).clamp(0.0, 1.0)) * curl_eff.min(1.0);
                let x_keep = lerp(1.0, 0.875, left_w);
                if x_keep < 1.0 {
                    let wp = state.world_pivot[CHEST];
                    let cx = match swing_rot {
                        Some((pivot, (sa, ca))) => {
                            pivot[0] + ca * (wp[0] - pivot[0]) - sa * (wp[1] - pivot[1])
                        }
                        None => wp[0],
                    };
                    for vert in &mut out.vertices[start..] {
                        vert.world[0] = cx + (vert.world[0] - cx) * x_keep;
                    }
                }
            }
            // Fold side chest cleanly inside white bib before the tuck-back handoff, and hide
            // neck/collar/bell behind the lowering head during Sleep. Seated tail segments NEVER
            // shrink in open air; they slide behind the opaque rump at full thickness instead.
            if curl > 0.0 {
                let keep = match (layer.side, layer.joint) {
                    (RestSide::Right | RestSide::Left, CHEST) => {
                        1.0 - smoothstep(ramp(curl, 0.04, CURL_CHEST_COLLAPSE_END))
                    }
                    (_, NECK | COLLAR | BELL) if curl > 1.12 => {
                        1.0 - smoothstep(ramp(curl, 1.15, 1.72))
                    }
                    _ => 1.0,
                };
                if keep < 1.0 {
                    let wp = state.world_pivot[layer.joint];
                    let center = match swing_rot {
                        Some((pivot, (sa, ca))) => {
                            let dx = wp[0] - pivot[0];
                            let dy = wp[1] - pivot[1];
                            [pivot[0] + ca * dx - sa * dy, pivot[1] + sa * dx + ca * dy]
                        }
                        None => wp,
                    };
                    for vert in &mut out.vertices[start..] {
                        vert.world[0] = center[0] + (vert.world[0] - center[0]) * keep;
                        vert.world[1] = center[1] + (vert.world[1] - center[1]) * keep;
                    }
                }
            }
        };

        let want_ball = pose.ball().is_some();
        let mut split_index = None;
        let (before, after) = layer_meshes();
        let default_order;
        let before_order = match order_override {
            Some(o) => o,
            None => {
                default_order = state.before_head_order();
                &default_order
            }
        };
        let hug_a = state.hug.abs();
        let pre_head_fore_far_paw =
            (HUG_FORE_FAR_PAW_HANDOFF..HUG_FORE_FAR_PAW_OVER_BALL).contains(&hug_a);
        let pre_head_fore_near_paw =
            (HUG_FORE_NEAR_PAW_HANDOFF..HUG_FORE_NEAR_PAW_OVER_BALL).contains(&hug_a);
        let pad_near_behind_leg = (HUG_HIND_PAW_HANDOFF..HUG_HIND_PAW_OVER_LEG).contains(&hug_a);

        // Once the living 3-segment tail clears the rump edge (`curl_eff >= CURL_TAIL_FRONT`,
        // where tail has 0 px overlap with rump interior or head), paint `tail-1/2/3` after
        // head (right before `snow-back`) so the exact same tail wraps seamlessly across the
        // lower flank and over the sleeping muzzle with zero depth pop.
        let tail_in_front = tail_curl_eff >= CURL_TAIL_FRONT;

        let mut emitted_pre_head_hug_paws = false;
        let emit_pre_head_hug_paws =
            |out: &mut MeshBuffer, on_layer: &mut dyn FnMut(&'static str, usize, usize)| {
                for (idx, flag) in [
                    (1usize, pre_head_fore_far_paw),
                    (5usize, pre_head_fore_near_paw),
                ] {
                    if !flag {
                        continue;
                    }
                    let layer = &BODY_LAYERS_AFTER_HEAD[idx];
                    let mesh = after[idx];
                    let i0 = out.indices.len();
                    emit_layer(layer, mesh, out);
                    let i1 = out.indices.len();
                    if i1 > i0 {
                        on_layer(layer.mesh_id, i0, i1);
                    }
                }
            };

        for &li in before_order {
            let layer = &BODY_LAYERS_BEFORE_HEAD[li];
            if tail_in_front
                && matches!(layer.joint, TAIL_1 | TAIL_2 | TAIL_3)
                && !layer.is_hug_layer()
            {
                continue;
            }
            if !emitted_pre_head_hug_paws
                && (pre_head_fore_far_paw || pre_head_fore_near_paw)
                && body_layer_depth(layer, state) >= 40.0
            {
                emit_pre_head_hug_paws(out, &mut on_layer);
                emitted_pre_head_hug_paws = true;
            }
            let mesh = before[li];
            let i0 = out.indices.len();
            emit_layer(layer, mesh, out);
            let i1 = out.indices.len();
            if i1 > i0 {
                on_layer(layer.mesh_id, i0, i1);
            }
        }
        if !emitted_pre_head_hug_paws && (pre_head_fore_far_paw || pre_head_fore_near_paw) {
            emit_pre_head_hug_paws(out, &mut on_layer);
        }

        // Render the 24 ordered layers from `cat-puppet-head.json` around the head puppet pivot.
        let wp = self.world_pivot[HEAD];
        let (hs, hc) = self.world_angle[HEAD].sin_cos();
        let mut hjt = JointTransform::from_rigid(hc, hs, wp[0], wp[1]);
        if let Some((pivot, (sa, ca))) = swing_rot {
            hjt = hjt.rotate_about(pivot, sa, ca);
        }
        let mut head_tf = [JointTransform::identity(); PARTS];
        head_tf[HEAD_PUPPET_JOINT] = hjt;

        let head_opacity = pose.part("head").map_or(1.0, |p| p.opacity);
        if head_opacity > 0.0 {
            let (head_params, eye_params, eye_pinch) = pose.head_params();
            let head_up = [-hjt.sin, hjt.cos];
            let has_ear_flap = pose.ear_flap[0] != 0.0 || pose.ear_flap[1] != 0.0;
            let ear_base_x = 8.2 - ((pose.head_yaw.abs() - 45.0).max(0.0) / 45.0) * 2.4;
            let left_ear_pivot = if has_ear_flap {
                hjt.apply([-ear_base_x, -9.8])
            } else {
                [0.0; 2]
            };
            let right_ear_pivot = if has_ear_flap {
                hjt.apply([ear_base_x, -9.8])
            } else {
                [0.0; 2]
            };
            let head_i0 = out.indices.len();
            for layer in HEAD_PUPPET_LAYERS {
                let is_eye_interior = layer.name.starts_with("eye-");
                let params = if is_eye_interior || layer.name.starts_with("lid-") {
                    eye_params
                } else {
                    head_params
                };
                let start = out.vertices.len();
                let [u, v, _, _] = tiles[layer.mesh.tile];
                deform_mesh(
                    &layer.mesh,
                    HEAD_PUPPET_JOINT,
                    layer.origin,
                    [u, v],
                    &head_tf,
                    params,
                    head_opacity,
                    0.0,
                    out,
                );
                if is_eye_interior && eye_pinch > 0.0 {
                    pinch_along_axis(&mut out.vertices[start..], head_up, eye_pinch);
                }
                if has_ear_flap {
                    let flap = if layer.name.starts_with("ear-left-") {
                        Some((left_ear_pivot, pose.ear_flap[0]))
                    } else if layer.name.starts_with("ear-right-") {
                        Some((right_ear_pivot, pose.ear_flap[1]))
                    } else {
                        None
                    };
                    if let Some((pivot, rad)) = flap
                        && rad != 0.0
                    {
                        rotate_vertices_about(&mut out.vertices[start..], pivot, rad);
                    }
                }
            }
            let head_i1 = out.indices.len();
            if head_i1 > head_i0 {
                on_layer("head-group", head_i0, head_i1);
            }
        }

        let mut ai = 0usize;
        while ai < BODY_LAYERS_AFTER_HEAD.len() {
            let layer = &BODY_LAYERS_AFTER_HEAD[ai];
            if want_ball && layer.mesh_id == "puppet:hug-fore-far-paw" {
                split_index = Some(out.indices.len());
            }
            if tail_in_front && layer.mesh_id == "puppet:snow-back" {
                for ti in 0..6 {
                    let tl = &BODY_LAYERS_BEFORE_HEAD[ti];
                    let tm = before[ti];
                    let i0 = out.indices.len();
                    emit_layer(tl, tm, out);
                    let i1 = out.indices.len();
                    if i1 > i0 {
                        on_layer(tl.mesh_id, i0, i1);
                    }
                }
            }
            if (ai == 1 && pre_head_fore_far_paw) || (ai == 5 && pre_head_fore_near_paw) {
                ai += 1;
                continue;
            }
            // Emit `hug-pad-near` immediately behind `hug-hind-near-leg` while emerging/tucking
            // so the rigid 1.0x pad enters and exits with 0 unoccluded pixels, then swap back
            // once completely clear of the leg (0 px overlap at `HUG_HIND_PAW_OVER_LEG`).
            if ai == 2 && pad_near_behind_leg {
                for idx in [3usize, 2usize] {
                    let l = &BODY_LAYERS_AFTER_HEAD[idx];
                    let m = after[idx];
                    let i0 = out.indices.len();
                    emit_layer(l, m, out);
                    let i1 = out.indices.len();
                    if i1 > i0 {
                        on_layer(l.mesh_id, i0, i1);
                    }
                }
                ai += 2;
                continue;
            }
            let mesh = after[ai];
            let i0 = out.indices.len();
            emit_layer(layer, mesh, out);
            let i1 = out.indices.len();
            if i1 > i0 {
                on_layer(layer.mesh_id, i0, i1);
            }
            ai += 1;
        }
        let snow_opacity = pose.part("snow").map_or(0.0, |p| p.opacity);
        if snow_opacity > 0.0 {
            let tile = head_snow_tile();
            let [u, v, _, _] = tiles[tile];
            deform_mesh(
                &TILE_MESHES[tile],
                HEAD_PUPPET_JOINT,
                head_snow_origin(pose.head_yaw),
                [u, v],
                &head_tf,
                Params {
                    yaw: pose.head_yaw,
                    ..Params::default()
                },
                snow_opacity,
                1.0,
                out,
            );
        }
        split_index
    }
}

#[inline]
fn rotate_vertices_about(verts: &mut [DeformedVertex], pivot: [f32; 2], rad: f32) {
    let (sa, ca) = rad.sin_cos();
    for v in verts.iter_mut() {
        let dx = v.world[0] - pivot[0];
        let dy = v.world[1] - pivot[1];
        v.world[0] = pivot[0] + ca * dx - sa * dy;
        v.world[1] = pivot[1] + sa * dx + ca * dy;
    }
}

#[inline]
fn pinch_along_axis(verts: &mut [DeformedVertex], axis: [f32; 2], amount: f32) {
    if verts.is_empty() {
        return;
    }
    let mut sum = 0.0f32;
    for v in verts.iter() {
        sum += v.world[0] * axis[0] + v.world[1] * axis[1];
    }
    let mean = sum / verts.len() as f32;
    for v in verts.iter_mut() {
        let d = (v.world[0] * axis[0] + v.world[1] * axis[1]) - mean;
        v.world[0] -= amount * d * axis[0];
        v.world[1] -= amount * d * axis[1];
    }
}

// --- Math helpers ---

#[inline]
pub(super) fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let diff =
        (b - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    a + diff * t
}

/// Blends two unified `PuppetBody` skeletons across all parameters and joint pivots.
#[inline]
pub(super) fn blend_body(a: &PuppetBody, b: &PuppetBody, t: f32) -> PuppetBody {
    let mut world_pivot = [[0.0f32; 2]; PARTS];
    let mut world_angle = [0.0f32; PARTS];
    for i in 0..PARTS {
        world_pivot[i] = lerp2(a.world_pivot[i], b.world_pivot[i], t);
        world_angle[i] = lerp_angle(a.world_angle[i], b.world_angle[i], t);
    }
    PuppetBody {
        chest_yaw: lerp(a.chest_yaw, b.chest_yaw, t),
        hips_yaw: lerp(a.hips_yaw, b.hips_yaw, t),
        tail_yaw: lerp(a.tail_yaw, b.tail_yaw, t),
        sit: lerp(a.sit, b.sit, t),
        crouch: lerp(a.crouch, b.crouch, t),
        bat: lerp(a.bat, b.bat, t),
        hug: lerp(a.hug, b.hug, t),
        front: lerp(a.front, b.front, t),
        carry: lerp(a.carry, b.carry, t),
        curl: lerp(a.curl, b.curl, t),
        world_pivot,
        world_angle,
        snow_back: lerp(a.snow_back, b.snow_back, t),
        is_transition: true,
    }
}

/// Translates every joint pivot of `body` by `(dx, dy)`.
#[inline]
pub(in crate::cat::art) fn shift_body(body: &mut PuppetBody, dx: f32, dy: f32) {
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    for p in &mut body.world_pivot {
        p[0] += dx;
        p[1] += dy;
    }
}

/// Applies a decaying additive residual `(held - start) * w` to `cur` so mid-breath
/// `Stand Hold` transitions into standing clips start with zero frame-0 discontinuity
/// while preserving live clip motion (`Start`/`StandToSit`/`Stretch`/`Turn`).
pub(in crate::cat::art) fn apply_residual_decay(
    cur: &mut PuppetBody,
    held: &PuppetBody,
    start: &PuppetBody,
    w: f32,
) {
    let w = w.clamp(0.0, 1.0);
    if w <= 0.0 {
        return;
    }
    for j in 0..PARTS {
        let dp = sub(held.world_pivot[j], start.world_pivot[j]);
        let da = lerp_angle(start.world_angle[j], held.world_angle[j], 1.0) - start.world_angle[j];
        cur.world_pivot[j] = add(cur.world_pivot[j], [dp[0] * w, dp[1] * w]);
        cur.world_angle[j] += da * w;
    }
}

/// Smoothly interpolates two unified-puppet poses during `Player` `entryBlend`/`exitBlend`
/// with zero tile swaps and zero opacity crossfades.
pub(in crate::cat::art) fn blend_puppet_pose(src: &Pose, dst: &Pose, t: f32) -> Pose {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return *src;
    }
    if t >= 1.0 {
        return *dst;
    }
    let (Some(sb), Some(db)) = (src.puppet.as_ref(), dst.puppet.as_ref()) else {
        return *dst;
    };
    let mut body = blend_body(sb, db, t);
    // When uncurling from deep `Sleep` (`curl = 2.0 -> 0.0`), give the `0.62 -> 0.00` loaf-to-sit
    // unfold a balanced half of the blend window so the emerging tail and rump never compress into
    // 3–4 frames, and route the 3-segment tail via continuous rigid FK across the full blend.
    if sb.curl > 1.1 && db.curl <= 0.05 {
        let curl_u = 1.0 - (1.0 - t).powi(2);
        body.curl = lerp(sb.curl, db.curl, curl_u);
    }
    let tail_u = if (sb.curl > 0.05 && db.curl <= 0.05) || (db.curl > 0.05 && sb.curl <= 0.05) {
        Some(t)
    } else {
        None
    };
    if let Some(tu) = tail_u {
        let tail_scale = |b: &PuppetBody| {
            let abs_yaw = b.tail_yaw.abs();
            let carry_gate = if b.tail_yaw >= 0.0 {
                b.carry * (abs_yaw / 45.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let pose_w = (b.sit + carry_gate).clamp(0.0, 1.0);
            if abs_yaw > 0.0 && abs_yaw < 45.0 && pose_w > 0.0 {
                seated_tail_foreshorten(abs_yaw, pose_w).max(0.05)
            } else {
                1.0
            }
        };
        let sx_s = tail_scale(sb);
        let sx_d = tail_scale(db);
        let sx_b = tail_scale(&body);
        let unscale = |v: [f32; 2], sx: f32| [v[0] / sx, v[1]];
        let base = lerp2(sb.world_pivot[TAIL_1], db.world_pivot[TAIL_1], tu);
        let a1 = lerp_angle(sb.world_angle[TAIL_1], db.world_angle[TAIL_1], tu);
        let a2 = lerp_angle(sb.world_angle[TAIL_2], db.world_angle[TAIL_2], tu);
        let a3 = lerp_angle(sb.world_angle[TAIL_3], db.world_angle[TAIL_3], tu);
        let src12 = rot(
            unscale(sub(sb.world_pivot[TAIL_2], sb.world_pivot[TAIL_1]), sx_s),
            a1 - sb.world_angle[TAIL_1],
        );
        let dst12 = rot(
            unscale(sub(db.world_pivot[TAIL_2], db.world_pivot[TAIL_1]), sx_d),
            a1 - db.world_angle[TAIL_1],
        );
        let src23 = rot(
            unscale(sub(sb.world_pivot[TAIL_3], sb.world_pivot[TAIL_2]), sx_s),
            a2 - sb.world_angle[TAIL_2],
        );
        let dst23 = rot(
            unscale(sub(db.world_pivot[TAIL_3], db.world_pivot[TAIL_2]), sx_d),
            a2 - db.world_angle[TAIL_2],
        );
        let d12 = lerp2(src12, dst12, tu);
        let d23 = lerp2(src23, dst23, tu);
        body.world_pivot[TAIL_1] = base;
        body.world_angle[TAIL_1] = a1;
        body.world_pivot[TAIL_2] = add(base, [d12[0] * sx_b, d12[1]]);
        body.world_angle[TAIL_2] = a2;
        body.world_pivot[TAIL_3] = add(body.world_pivot[TAIL_2], [d23[0] * sx_b, d23[1]]);
        body.world_angle[TAIL_3] = a3;
    }
    let mut out = *dst;
    out.puppet = Some(body);
    out.yaw = lerp(src.yaw, dst.yaw, t);
    out.head_yaw = lerp(src.head_yaw, dst.head_yaw, t);
    out.sit = lerp(src.sit, dst.sit, t);
    out.ear_flap = [
        lerp(src.ear_flap[0], dst.ear_flap[0], t),
        lerp(src.ear_flap[1], dst.ear_flap[1], t),
    ];
    out.stretch = lerp(src.stretch, dst.stretch, t);
    out.expr = src.expr.lerp(dst.expr, t);
    out
}

#[inline]
pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
pub(super) fn lerp2(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t)]
}

#[inline]
pub(super) fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

#[inline]
pub(super) fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

#[inline]
pub(super) fn rot(v: [f32; 2], rad: f32) -> [f32; 2] {
    let (s, c) = rad.sin_cos();
    [c * v[0] - s * v[1], s * v[0] + c * v[1]]
}

#[inline]
pub(super) fn part_angle(p: &Part) -> f32 {
    p.rotation[1].atan2(p.rotation[0])
}

#[inline]
pub(super) fn smootherstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

#[inline]
pub(super) fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[inline]
pub(super) fn ramp(s: f32, a: f32, b: f32) -> f32 {
    if b <= a {
        return if s >= b { 1.0 } else { 0.0 };
    }
    ((s - a) / (b - a)).clamp(0.0, 1.0)
}

/// Smooth C1 trapezoidal cruise curve: cosine ease-in over `e`, constant-velocity cruise
/// over `1 - 2e`, cosine ease-out over `e`.
#[inline]
pub(in crate::cat::art) fn cruise_e(t: f32, e: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    let inv = 1.0 / (1.0 - e);
    if x < e {
        let u = x / e;
        e * inv * (0.5 * u - (std::f32::consts::PI * u).sin() / (2.0 * std::f32::consts::PI))
    } else if x <= 1.0 - e {
        (x - 0.5 * e) * inv
    } else {
        let u = (1.0 - x) / e;
        1.0 - e * inv * (0.5 * u - (std::f32::consts::PI * u).sin() / (2.0 * std::f32::consts::PI))
    }
}

#[inline]
pub(super) fn cruise(t: f32) -> f32 {
    cruise_e(t, 0.18)
}

/// Evaluates one non-slipping step over `[t0, t1]`: lifts steeply off the ground (`y < -0.9`)
/// before horizontal X travel begins (`u in [0.05, 0.95]`) and touches down vertically.
#[allow(clippy::too_many_arguments)]
pub(super) fn step_sole(
    s: f32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    t0: f32,
    t1: f32,
    lift: f32,
) -> [f32; 2] {
    if s <= t0 {
        return [x0, y0];
    }
    if s >= t1 {
        return [x1, y1];
    }
    let u = (s - t0) / (t1 - t0);
    let ux = cruise_e(ramp(u, 0.07, 0.93), 0.16);
    let x = lerp(x0, x1, ux);
    // Smooth finite-slope takeoff/touchdown with enough early/late clearance to prevent slip.
    let arch = (std::f32::consts::PI * u).sin().powf(0.80);
    let y = lerp(y0, y1, smoothstep(u)) - lift * arch;
    [x, y]
}

/// Two-segment sequential stepping schedule for a paw during a 180-degree turn.
#[allow(clippy::too_many_arguments)]
pub(super) fn two_step_sole(
    s: f32,
    x0: f32,
    xm: f32,
    x1: f32,
    w1: (f32, f32),
    w2: (f32, f32),
    lift1: f32,
    lift2: f32,
) -> [f32; 2] {
    if s < w2.0 {
        step_sole(s, x0, 0.0, xm, 0.0, w1.0, w1.1, lift1)
    } else {
        step_sole(s, xm, 0.0, x1, 0.0, w2.0, w2.1, lift2)
    }
}

/// Returns the vector from a paw's ankle pivot to its flat sole center `(4.5, 5.5)` in tile
/// coordinates, matching the `"yaw"` shape-key shift on bilateral paw tiles.
#[inline]
pub(super) fn paw_sole_offset(joint: usize, yaw: f32) -> [f32; 2] {
    let rig_r = right_rig();
    let rig_l = left_rig();
    let rel_r = sub(rig_r.joints[joint].origin, rig_r.joints[joint].pivot);
    let rel_l = sub(rig_l.joints[joint].origin, rig_l.joints[joint].pivot);
    // frac = 0 at yaw=+90 (right), 0.5 at yaw=0, 1 at yaw=-90 (left).
    let frac = ((90.0 - yaw) / 180.0).clamp(0.0, 1.0);
    let orig_rel = lerp2(rel_r, rel_l, frac);
    [orig_rel[0] + 4.5, orig_rel[1] + 5.5]
}

/// Exact 2-bone analytical IK in Y-down screen space with continuous bend attenuation.
///
/// `bend` in `[-1.0, +1.0]` smoothly scales the lateral knee/elbow offset (`-1` toward `-X`,
/// `0` straight head-on at `yaw = 0`, `+1` toward `+X`) so joints never snap across `yaw = 0`.
pub(super) fn solve_leg_ik(
    hip: [f32; 2],
    ankle: [f32; 2],
    l1: f32,
    l2: f32,
    bend: f32,
) -> ([f32; 2], f32, f32) {
    let dx = ankle[0] - hip[0];
    let dy = ankle[1] - hip[1];
    let dist = dx.hypot(dy).max(1e-3);
    let min_d = (l1 - l2).abs() + 0.25;
    let max_d = (l1 + l2) - 0.02;
    let d = dist.clamp(min_d, max_d);

    let ux = dx / dist;
    let uy = dy / dist;
    // Unit perpendicular pointing toward +X when limb hangs down (+Y).
    let (px, py) = (uy, -ux);

    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt() * bend.clamp(-1.0, 1.0);

    let mid = [
        hip[0] + l1 * (ux * cos_a + px * sin_a),
        hip[1] + l1 * (uy * cos_a + py * sin_a),
    ];

    let v1 = sub(mid, hip);
    let v2 = sub(ankle, mid);
    let a1 = (-v1[0]).atan2(v1[1]);
    let a2 = (-v2[0]).atan2(v2[1]);
    (mid, a1, a2)
}

/// Solves a 2-bone leg into `body`.
#[allow(clippy::too_many_arguments)]
pub(super) fn write_leg(
    body: &mut PuppetBody,
    upper: usize,
    lower: usize,
    paw: usize,
    hip: [f32; 2],
    sole: [f32; 2],
    yaw: f32,
    l1: f32,
    l2: f32,
    bend: f32,
    paw_angle: f32,
) {
    let off = paw_sole_offset(paw, yaw);
    let mut ankle = [sole[0] - off[0], sole[1] - off[1]];
    // Clamp ankle inside reachable bone circle so the paw can never detach from the shin.
    let dx = ankle[0] - hip[0];
    let dy = ankle[1] - hip[1];
    let dist = dx.hypot(dy);
    let max_reach = (l1 + l2) - 0.05;
    if dist > max_reach {
        let s = max_reach / dist;
        ankle = [hip[0] + dx * s, hip[1] + dy * s];
    }
    let (mid, a1, a2) = solve_leg_ik(hip, ankle, l1, l2, bend);
    body.world_pivot[upper] = hip;
    body.world_angle[upper] = a1;
    body.world_pivot[lower] = mid;
    body.world_angle[lower] = a2;
    body.world_pivot[paw] = ankle;
    body.world_angle[paw] = paw_angle;
}

/// Applies a decaying Stand-rest IK calibration offset so legs solved by `write_leg` /
/// `solve_leg_ik` join `canonical_stand_body` with zero angular or pivot snap at Stand
/// endpoints (`stand_w == 1.0`) while leaving full-motion IK untouched (`stand_w == 0.0`).
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_stand_leg_calibration(
    body: &mut PuppetBody,
    stand: &PuppetBody,
    upper: usize,
    lower: usize,
    paw: usize,
    l1_rest: f32,
    l2_rest: f32,
    stand_w: f32,
) {
    let w = stand_w.clamp(0.0, 1.0);
    if w <= 0.0 {
        return;
    }
    let rest_yaw = stand.chest_yaw;
    let rest_sole = add(stand.world_pivot[paw], paw_sole_offset(paw, rest_yaw));
    let mut rest_ik = *stand;
    write_leg(
        &mut rest_ik,
        upper,
        lower,
        paw,
        stand.world_pivot[upper],
        rest_sole,
        rest_yaw,
        l1_rest,
        l2_rest,
        -rest_yaw.signum(),
        0.0,
    );
    for j in [upper, lower, paw] {
        let dp = sub(stand.world_pivot[j], rest_ik.world_pivot[j]);
        let da =
            lerp_angle(rest_ik.world_angle[j], stand.world_angle[j], 1.0) - rest_ik.world_angle[j];
        body.world_pivot[j] = add(body.world_pivot[j], [dp[0] * w, dp[1] * w]);
        body.world_angle[j] += da * w;
    }
}

/// Forward kinematics for the 3-segment tail chain (`tail-1 -> tail-2 -> tail-3`),
/// scaled cleanly by `tail_yaw` and `sit` so segments stay tightly joined at every angle.
pub(super) fn write_tail_fk(
    body: &mut PuppetBody,
    base: [f32; 2],
    a1: f32,
    a2: f32,
    a3: f32,
    tail_yaw: f32,
    sit: f32,
) {
    let abs_yaw = tail_yaw.abs();
    let sign = if tail_yaw >= 0.0 { 1.0 } else { -1.0 };
    let scale_x = seated_tail_foreshorten(abs_yaw, sit);
    let eval_abs = if abs_yaw < 45.0 && sit > 0.0 {
        lerp(abs_yaw, 45.0, sit)
    } else {
        abs_yaw
    };
    // Match `puppet:tail-*-r/l` linear yaw keys:
    // (0: 0.0, 0.80, 0deg), (22: 0.24, 0.85, 10deg), (45: 0.50, 0.90, 8deg),
    // (68: 0.76, 0.95, 4deg), (90: 1.0, 1.0, 0deg).
    let (yaw_sx, yaw_sy, yaw_r1_deg) = if eval_abs <= 22.0 {
        let u = eval_abs / 22.0;
        (lerp(0.0, 0.24, u), lerp(0.80, 0.85, u), lerp(0.0, 10.0, u))
    } else if eval_abs <= 45.0 {
        let u = (eval_abs - 22.0) / 23.0;
        (lerp(0.24, 0.50, u), lerp(0.85, 0.90, u), lerp(10.0, 8.0, u))
    } else if eval_abs <= 68.0 {
        let u = (eval_abs - 45.0) / 23.0;
        (lerp(0.50, 0.76, u), lerp(0.90, 0.95, u), lerp(8.0, 4.0, u))
    } else {
        let u = ((eval_abs - 68.0) / 22.0).clamp(0.0, 1.0);
        (lerp(0.76, 1.0, u), lerp(0.95, 1.0, u), lerp(4.0, 0.0, u))
    };
    let sit_gate = if abs_yaw < 45.0 && sit > 0.0 {
        sit
    } else {
        (abs_yaw / 30.0).clamp(0.0, 1.0) * sit
    };

    // Rest bone vectors from RIG_RIGHT: d12 = (-8.5, -5.0), d23 = (-2.0, -9.0).
    // At sit=1 (yaw=±45), interpolate directly to approved SEATED tail bone vectors:
    // (-16,-7) -> (-31,-9) [d12 = (-15,-2)] -> (-32,-18) [d23 = (-1,-9)].
    let d12_stand = rot(
        [-8.5 * sign * yaw_sx, -5.0 * yaw_sy],
        yaw_r1_deg.to_radians() * sign,
    );
    let d23_stand = [-2.0 * sign * yaw_sx, -9.0 * yaw_sy];
    let d12 = lerp2(d12_stand, [-15.0 * sign, -2.0], sit_gate);
    let d23 = lerp2(d23_stand, [-sign, -9.0], sit_gate);
    let r12 = rot(d12, a1);
    let r23 = rot(d23, a2);
    let p2 = add(base, [r12[0] * scale_x, r12[1]]);
    let p3 = add(p2, [r23[0] * scale_x, r23[1]]);

    body.world_pivot[TAIL_1] = base;
    body.world_angle[TAIL_1] = a1;
    body.world_pivot[TAIL_2] = p2;
    body.world_angle[TAIL_2] = a2;
    body.world_pivot[TAIL_3] = p3;
    body.world_angle[TAIL_3] = a3;
}

/// Canonical approved `Stand` puppet skeleton for a given facing.
pub(super) fn canonical_stand_body(facing: Facing) -> PuppetBody {
    let art = match facing {
        Facing::Right => &SETS[0].1,
        Facing::Left => &SETS[1].1,
    };
    let rig = &art.bodies[RIG].rig;
    let solved = rig.solve(rig.stand(), None);
    let paint = art.bodies[RIG].paint;
    let yaw = facing.sign() as f32 * 90.0;
    let mut world_pivot = [[0.0f32; 2]; PARTS];
    let mut world_angle = [0.0f32; PARTS];
    for &(i, tile) in paint {
        let p = &solved[i];
        let j = &rig.joints[i];
        let rest_p = if is_center_joint(i) {
            tile_center_in_rig(rig, i, tile)
        } else {
            j.pivot
        };
        world_pivot[i] = p.point(j, rest_p);
        world_angle[i] = part_angle(p);
    }
    world_pivot[HEAD] = [19.0 * facing.sign() as f32, -23.0];
    world_angle[HEAD] = 0.0;
    PuppetBody {
        chest_yaw: yaw,
        hips_yaw: yaw,
        tail_yaw: yaw,
        sit: 0.0,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: 0.0,
        carry: 0.0,
        curl: 0.0,
        world_pivot,
        world_angle,
        snow_back: 1.0,
        is_transition: false,
    }
}

/// Canonical seated (`Sit`) puppet skeleton for a given facing (`yaw = ±45°, sit = 1.0`),
/// matched directly to approved `bodyTiles.seated` silhouette and paw positions.
pub(super) fn canonical_sit_body(facing: Facing) -> PuppetBody {
    let s = facing.sign() as f32; // +1 Right, -1 Left
    let yaw = s * 45.0;
    let mut wp = [[0.0f32; 2]; PARTS];
    let mut wa = [0.0f32; PARTS];

    // Exact torso centers matching approved Sit Right / Sit Left:
    wp[HIPS] = [-4.0 * s, -15.5];
    wa[HIPS] = 0.0;
    // chest / bib (cat-sit-chest [-5..13, -23..-5] -> center (+4.0, -14.0))
    wp[CHEST] = [4.0 * s, -14.0];
    wa[CHEST] = 0.0;
    // haunch (cat-sit-hind-near-thigh [-20..-1, -20..-1] -> center (-10.5, -10.5))
    wp[HAUNCH] = [-10.5 * s, -10.5];
    wa[HAUNCH] = 0.0;

    // Neck, head, collar, bell matching solved Sit Right / Sit Left.
    wp[NECK] = [2.5 * s, -22.0];
    wp[HEAD] = [4.5 * s, -24.0];
    wp[COLLAR] = [2.5 * s, -22.2];
    wp[BELL] = [
        if s > 0.0 { 6.0 } else { -6.43 },
        if s > 0.0 { -19.0 } else { -19.51 },
    ];
    wp[SNOW_BACK] = [-12.0 * s, -18.0];
    wa[SNOW_BACK] = 0.0;

    // Socket caps tucked quietly inside torso
    wp[HIND_FAR_HIP] = [-8.0 * s, -14.0];
    wp[HIND_NEAR_HIP] = [-10.0 * s, -13.0];
    wp[FORE_FAR_SHOULDER] = [8.0 * s, -16.0];
    wp[FORE_NEAR_SHOULDER] = [-s, -16.0];

    // Front legs: straight compact seated legs matching solved Sit Right / Sit Left soles.
    let fn_sole = [-0.75 * s, 0.0];
    let ff_sole = [10.25 * s, -1.0];
    let fn_hip = [-2.0 * s, -16.0];
    let ff_hip = [11.0 * s, -16.0];

    let mut body = PuppetBody {
        chest_yaw: yaw,
        hips_yaw: yaw,
        tail_yaw: yaw,
        sit: 1.0,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: 0.0,
        carry: 0.0,
        curl: 0.0,
        world_pivot: wp,
        world_angle: wa,
        snow_back: 1.0,
        is_transition: false,
    };

    // Straight vertical seated forelegs matching approved cat-sit-fore-* pivots,
    // with ~1 pt spare reach for SitToStand's forward weight transfer.
    write_leg(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        fn_hip,
        fn_sole,
        yaw,
        6.7,
        7.0,
        0.0,
        0.0,
    );
    write_leg(
        &mut body,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        ff_hip,
        ff_sole,
        yaw,
        6.7,
        6.7,
        0.0,
        0.0,
    );

    // Near hind leg: thigh warps to approved dark-orange under-haunch cushion (`cat-sit-hind-near-shin`),
    // white shin tucks cleanly behind `hind-near-paw` so zero white leaks behind the orange rump.
    let hn_sole = [-7.75 * s, -1.0];
    let hn_off = paw_sole_offset(HIND_NEAR_PAW, yaw);
    let hn_ankle = [hn_sole[0] - hn_off[0], hn_sole[1] - hn_off[1]];
    body.world_pivot[HIND_NEAR_THIGH] = [-10.0 * s, -13.0];
    body.world_angle[HIND_NEAR_THIGH] = 0.0;
    body.world_pivot[HIND_NEAR_SHIN] = [hn_ankle[0], hn_ankle[1] - 0.5];
    body.world_angle[HIND_NEAR_SHIN] = 0.0;
    body.world_pivot[HIND_NEAR_PAW] = hn_ankle;
    body.world_angle[HIND_NEAR_PAW] = 0.0;

    // Far hind leg: collapsed to zero inside opaque seated rump.
    body.world_pivot[HIND_FAR_THIGH] = [-6.0 * s, -14.0];
    body.world_pivot[HIND_FAR_SHIN] = [-6.0 * s, -11.0];
    body.world_pivot[HIND_FAR_PAW] = [-6.0 * s, -9.0];

    // Exact seated curled tail pivots: (-16,-7) -> (-31,-9) -> (-32,-18).
    write_tail_fk(&mut body, [-16.0 * s, -7.0], 0.0, 0.0, 0.0, yaw, 1.0);

    body
}

/// Writes puppet-derived `Part` positions into `pose.parts` and `pose.solved` for body and
/// head joints so contact/sole/speed/hit-test queries measure the actual deformed puppet skeleton.
pub(in crate::cat::art) fn sync_pose_parts_from_puppet(
    pose: &mut Pose,
    body: &PuppetBody,
    head_yaw: f32,
    include_hind_far: bool,
) {
    let rig_r = right_rig();
    let rig_l = left_rig();
    let paint_r = SETS[0].1.bodies[RIG].paint;
    let paint_l = SETS[1].1.bodies[RIG].paint;

    let hp = body.world_pivot[HEAD];
    let ha = body.world_angle[HEAD];
    let (hsa, hca) = ha.sin_cos();

    for (slot, &(j, _)) in pose.body.paint.iter().enumerate() {
        if is_head_part(NAMES[j]) {
            let orig_rel = if j == SNOW_HEAD {
                head_snow_origin(head_yaw)
            } else if j == FACE {
                // Keep reported face tile center continuous across SwapFacing despite cropped tile widths.
                let [_, _, fw, fh] = TILES[pose.parts[slot].tile];
                [6.0 * (head_yaw / 90.0) - fw * 0.5, -4.0 - fh * 0.5]
            } else {
                // Smooth head-space offset from canonical head puppet pivot (top-left of skull).
                let frac = ((90.0 - head_yaw) / 180.0).clamp(0.0, 1.0);
                let hr = [
                    rig_r.joints[j].origin[0] - (rig_r.joints[HEAD].origin[0] + 14.0),
                    rig_r.joints[j].origin[1] - (rig_r.joints[HEAD].origin[1] + 15.0),
                ];
                let hl = [
                    rig_l.joints[j].origin[0] - (rig_l.joints[HEAD].origin[0] + 14.0),
                    rig_l.joints[j].origin[1] - (rig_l.joints[HEAD].origin[1] + 15.0),
                ];
                lerp2(hr, hl, frac)
            };
            let origin = [
                hp[0] + hca * orig_rel[0] - hsa * orig_rel[1],
                hp[1] + hsa * orig_rel[0] + hca * orig_rel[1],
            ];
            let opacity = pose.parts[slot].opacity;
            let part = Part {
                tile: pose.parts[slot].tile,
                origin,
                rotation: [hca, hsa],
                opacity,
            };
            pose.parts[slot] = part;
            pose.solved[j] = part;
            if j == FACE {
                pose.face_origin = origin;
            }
            continue;
        }
        let wp = body.world_pivot[j];
        let ang = body.world_angle[j];
        let (sa, ca) = ang.sin_cos();

        let yaw = match j {
            TAIL_1 | TAIL_2 | TAIL_3 => body.tail_yaw,
            HIPS | HAUNCH | HIND_NEAR_HIP | HIND_NEAR_THIGH | HIND_NEAR_SHIN | HIND_NEAR_PAW
            | HIND_FAR_HIP | HIND_FAR_THIGH | HIND_FAR_SHIN | HIND_FAR_PAW | SNOW_BACK => {
                body.hips_yaw
            }
            _ => body.chest_yaw,
        };
        let frac = ((90.0 - yaw) / 180.0).clamp(0.0, 1.0);

        // Smoothly interpolate rest-origin offset by yaw so Part.origin never jumps across SwapFacing.
        let orig_rel = if matches!(
            j,
            FORE_NEAR_PAW | FORE_FAR_PAW | HIND_NEAR_PAW | HIND_FAR_PAW
        ) {
            let sole_off = paw_sole_offset(j, yaw);
            [sole_off[0] - 4.5, sole_off[1] - 5.5]
        } else {
            let rel_r = sub(rig_r.joints[j].origin, rest_pivot_for(rig_r, j, paint_r));
            let rel_l = sub(rig_l.joints[j].origin, rest_pivot_for(rig_l, j, paint_l));
            lerp2(rel_r, rel_l, frac)
        };

        let origin = [
            wp[0] + ca * orig_rel[0] - sa * orig_rel[1],
            wp[1] + sa * orig_rel[0] + ca * orig_rel[1],
        ];
        let opacity = if j == SNOW_BACK {
            body.snow_back
        } else if !include_hind_far
            && matches!(
                j,
                HIND_FAR_HIP | HIND_FAR_THIGH | HIND_FAR_SHIN | HIND_FAR_PAW
            )
        {
            0.0
        } else {
            1.0
        };
        let part = Part {
            tile: pose.parts[slot].tile,
            origin,
            rotation: [ca, sa],
            opacity,
        };
        pose.parts[slot] = part;
        pose.solved[j] = part;
    }
}

/// Computes the continuous standing `Turn` pose (1200 ms, both directions, Normal & Reduced Motion).
///
/// The solver depends only on `(from, ms, reduced)` where `from` is invariant across
/// `SwapFacing` (`600 ms`), guaranteeing zero jump at the midpoint.
pub(in crate::cat::art) fn solve_standing_turn(
    art_active: &'static Art,
    frame: &Frame<'_>,
    base_pose: Pose,
    snow: f32,
) -> Pose {
    let swap = 600.0f32;
    let duration = 1200.0f32;
    let ms = (frame.local_ms as f32).clamp(0.0, duration);
    let from = if ms >= swap {
        frame.facing.reverse()
    } else {
        frame.facing
    };
    let to = from.reverse();
    let dir = from.sign() as f32; // +1 for Right->Left, -1 for Left->Right
    let s = ms / duration;

    // Endpoints: exact Stand(from) at s=0, exact Stand(to) at s=1.
    let start_body = canonical_stand_body(from);
    let end_body = canonical_stand_body(to);
    if ms <= 0.0 {
        let mut p = art_active.solve_stand(from, frame.reduced, snow);
        p.puppet = Some(PuppetBody::from_rig_pose(&p));
        p.yaw = dir * 90.0;
        p.head_yaw = dir * 90.0;
        return p;
    }
    if ms >= duration {
        let mut p = art_active.solve_stand(to, frame.reduced, snow);
        p.puppet = Some(PuppetBody::from_rig_pose(&p));
        p.yaw = -dir * 90.0;
        p.head_yaw = -dir * 90.0;
        return p;
    }

    // Per-region continuous yaw wave with a flatter cruise (e=0.12) across the full 1200 ms span
    // so head muzzle, torso flanks, and emerging tail stay smoothly within ~1.8 pt/frame.
    let head_u = cruise_e(ramp(s, 0.00, 0.97), 0.12);
    let chest_u = cruise_e(ramp(s, 0.01, 0.98), 0.12);
    let hips_u = cruise_e(ramp(s, 0.03, 0.99), 0.12);
    let tail_u = cruise_e(ramp(s, 0.00, 1.00), 0.12);

    let head_yaw = lerp(dir * 90.0, -dir * 90.0, head_u);
    let chest_yaw = lerp(dir * 90.0, -dir * 90.0, chest_u);
    let hips_yaw = lerp(dir * 90.0, -dir * 90.0, hips_u);
    let tail_yaw = lerp(dir * 90.0, -dir * 90.0, tail_u);

    let sin_c = chest_yaw.to_radians().sin();
    let cos_c = chest_yaw.to_radians().cos();
    let sin_h = hips_yaw.to_radians().sin();
    let cos_h = hips_yaw.to_radians().cos();
    let sin_t = tail_yaw.to_radians().sin();
    let cos_t = tail_yaw.to_radians().cos();

    // Linear X progress ([-1, +1] -> [+1, -1]) avoids the 1.57x mid-turn speed spike of sin().
    let lin_c = chest_yaw / 90.0;
    let lin_h = hips_yaw / 90.0;
    let lin_t = tail_yaw / 90.0;

    // Subtle organic vertical weight drop mid-turn (suppressed to 0 in Reduced Motion).
    let dip = if frame.reduced {
        0.0
    } else {
        1.2 * (std::f32::consts::PI * s).sin()
    };

    let mut body = PuppetBody {
        chest_yaw,
        hips_yaw,
        tail_yaw,
        sit: 0.0,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: 0.0,
        carry: 0.0,
        curl: 0.0,
        world_pivot: [[0.0; 2]; PARTS],
        world_angle: [0.0; PARTS],
        snow_back: snow.clamp(0.0, 1.0),
        is_transition: true,
    };

    let hips_c = [-16.0 * lin_h, -21.0 + 0.5 * cos_h + dip];
    let chest_c = [4.5 * lin_c, -20.5 + dip];
    let haunch_c = [-17.0 * lin_h, -17.5 + 0.5 * cos_h + dip];
    let neck_c = [10.0 * lin_c, -22.5 - 0.5 * cos_c + dip];
    let collar_c = [10.0 * lin_c, -24.0 + 1.5 * cos_c + dip];
    let bell_x = (6.0 + 10.0 * sin_c * sin_c) * lin_c;
    let bell_p = [bell_x, -18.0 - 0.8 * cos_c + dip];

    body.world_pivot[HIPS] = hips_c;
    body.world_pivot[CHEST] = chest_c;
    body.world_pivot[HAUNCH] = haunch_c;
    body.world_angle[HAUNCH] = -4.0f32.to_radians() * lin_h;
    body.world_pivot[NECK] = neck_c;
    body.world_pivot[HEAD] = [19.0 * (head_yaw / 90.0), -23.0 + dip];
    body.world_angle[HEAD] = (head_yaw - chest_yaw).to_radians() * 0.05;
    body.world_pivot[COLLAR] = collar_c;
    body.world_pivot[BELL] = bell_p;
    body.world_pivot[SNOW_BACK] = [-17.0 * lin_h, -30.0 + 1.0 * cos_h + dip];

    let bend_tilt = (chest_yaw - hips_yaw).to_radians() * 0.08;
    body.world_angle[CHEST] = bend_tilt;
    body.world_angle[HIPS] = -bend_tilt * 0.7;

    body.world_pivot[FORE_NEAR_SHOULDER] = [-3.5 * lin_c, -22.56 + dip];
    body.world_pivot[FORE_FAR_SHOULDER] = [-7.1 * lin_c, -22.91 + dip];
    body.world_pivot[HIND_NEAR_HIP] = [-16.0 * lin_h, -22.16 + dip];
    body.world_pivot[HIND_FAR_HIP] = [-13.7 * lin_h, -22.37 + dip];

    // Keep hip sockets comfortably inside leg reach even in Reduced Motion (where dip = 0)
    // so planted support paws never pull off the ground.
    let reach_drop = 1.4 * (std::f32::consts::PI * s).sin();
    let fn_hip = [
        lerp(
            start_body.world_pivot[FORE_NEAR_UPPER][0],
            end_body.world_pivot[FORE_NEAR_UPPER][0],
            chest_u,
        ) - 5.6 * dir * cos_c,
        -22.45 + 1.2 * cos_c + dip + 0.6 * reach_drop,
    ];
    let ff_hip = [
        lerp(
            start_body.world_pivot[FORE_FAR_UPPER][0],
            end_body.world_pivot[FORE_FAR_UPPER][0],
            chest_u,
        ) + 5.6 * dir * cos_c,
        -22.52 + 1.2 * cos_c + dip + 0.6 * reach_drop,
    ];
    let hn_hip = [
        lerp(
            start_body.world_pivot[HIND_NEAR_THIGH][0],
            end_body.world_pivot[HIND_NEAR_THIGH][0],
            hips_u,
        ) - 3.2 * dir * cos_h,
        -22.07 + 1.2 * cos_h + dip + reach_drop,
    ];
    let hf_hip = [
        lerp(
            start_body.world_pivot[HIND_FAR_THIGH][0],
            end_body.world_pivot[HIND_FAR_THIGH][0],
            hips_u,
        ) + 3.2 * dir * cos_h,
        -22.29 + 1.2 * cos_h + dip + reach_drop,
    ];

    let fn_x0 =
        start_body.world_pivot[FORE_NEAR_PAW][0] + paw_sole_offset(FORE_NEAR_PAW, dir * 90.0)[0];
    let fn_x1 =
        end_body.world_pivot[FORE_NEAR_PAW][0] + paw_sole_offset(FORE_NEAR_PAW, -dir * 90.0)[0];
    let ff_x0 =
        start_body.world_pivot[FORE_FAR_PAW][0] + paw_sole_offset(FORE_FAR_PAW, dir * 90.0)[0];
    let ff_x1 =
        end_body.world_pivot[FORE_FAR_PAW][0] + paw_sole_offset(FORE_FAR_PAW, -dir * 90.0)[0];
    let hn_x0 =
        start_body.world_pivot[HIND_NEAR_PAW][0] + paw_sole_offset(HIND_NEAR_PAW, dir * 90.0)[0];
    let hn_x1 =
        end_body.world_pivot[HIND_NEAR_PAW][0] + paw_sole_offset(HIND_NEAR_PAW, -dir * 90.0)[0];
    let hf_x0 =
        start_body.world_pivot[HIND_FAR_PAW][0] + paw_sole_offset(HIND_FAR_PAW, dir * 90.0)[0];
    let hf_x1 =
        end_body.world_pivot[HIND_FAR_PAW][0] + paw_sole_offset(HIND_FAR_PAW, -dir * 90.0)[0];

    let fn_xm = -2.0 * dir;
    let hn_xm = 3.5 * dir;
    let hf_xm = 6.0 * dir;

    // Two disjoint stepping slots sized to each paw's turn travel so every step stays
    // <= 1.9 pt/frame peak and 3 of 4 paws stay planted while the tail emerges behind the ear
    // (`s in [0.50..0.60]`), keeping min_support >= 2 and >= 1 forepaw always planted.
    // Slot 1: HF1 [0.01..0.49], FF [0.50..0.62] (single step), HF2 [0.63..0.98]
    // Slot 2: FN1 [0.01..0.25], HN1 [0.26..0.49], FN2 [0.64..0.83], HN2 [0.84..0.98]
    let lift_scale = if frame.reduced { 0.82 } else { 1.0 };
    let fn_sole = two_step_sole(
        s,
        fn_x0,
        fn_xm,
        fn_x1,
        (0.01, 0.25),
        (0.64, 0.83),
        2.0 * lift_scale,
        2.0 * lift_scale,
    );
    let hn_sole = two_step_sole(
        s,
        hn_x0,
        hn_xm,
        hn_x1,
        (0.26, 0.49),
        (0.84, 0.98),
        2.0 * lift_scale,
        2.0 * lift_scale,
    );
    let hf_sole = two_step_sole(
        s,
        hf_x0,
        hf_xm,
        hf_x1,
        (0.01, 0.49),
        (0.63, 0.98),
        2.0 * lift_scale,
        2.0 * lift_scale,
    );
    let ff_sole = step_sole(s, ff_x0, 0.0, ff_x1, 0.0, 0.50, 0.62, 1.9 * lift_scale);

    // Continuous smooth bend strength (`sin(yaw)`): zero snap across yaw = 0, exact Stand convergence!
    write_leg(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        fn_hip,
        fn_sole,
        chest_yaw,
        12.90,
        6.32,
        -sin_c,
        0.0,
    );
    write_leg(
        &mut body,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        ff_hip,
        ff_sole,
        chest_yaw,
        12.91,
        6.32,
        -sin_c,
        0.0,
    );
    write_leg(
        &mut body,
        HIND_NEAR_THIGH,
        HIND_NEAR_SHIN,
        HIND_NEAR_PAW,
        hn_hip,
        hn_sole,
        hips_yaw,
        13.10,
        7.07,
        -sin_h,
        0.0,
    );
    write_leg(
        &mut body,
        HIND_FAR_THIGH,
        HIND_FAR_SHIN,
        HIND_FAR_PAW,
        hf_hip,
        hf_sole,
        hips_yaw,
        13.10,
        7.07,
        -sin_h,
        0.0,
    );

    // Tail via exact FK: narrow hidden crossing behind the skull with progressive outward
    // C-curve (`tail_drop`) so the white tip, mid-shaft, and base emerge gradually across
    // multiple frames instead of clearing the ear edge all at once.
    let tail_x_curve = lin_t + 0.03 * (lin_t / 0.065).tanh() * (1.0 - lin_t * lin_t);
    let tail_tuck = 3.6 * cos_t * cos_t * cos_t * cos_t;
    let tail_base = [-23.0 * tail_x_curve, -24.0 + tail_tuck + dip];
    let tail_lag = (hips_yaw - tail_yaw).to_radians() * 0.08;
    let tail_drop = -16.0f32.to_radians() * sin_t * cos_t;
    write_tail_fk(
        &mut body,
        tail_base,
        tail_lag + tail_drop * 0.4,
        tail_lag * 1.1 + tail_drop * 0.8,
        tail_lag * 1.2 + tail_drop * 1.15,
        tail_yaw,
        0.0,
    );

    let mut pose = art_active.solve_stand(frame.facing, frame.reduced, snow);
    let _ = base_pose;
    sync_pose_parts_from_puppet(&mut pose, &body, head_yaw, true);
    pose.yaw = chest_yaw;
    pose.head_yaw = head_yaw;
    pose.sit = 0.0;
    pose.puppet = Some(body);
    pose
}

/// Computes continuous `StandToSit` (1000 ms Normal / 1320 ms RM).
pub(in crate::cat::art) fn solve_stand_to_sit(
    art_active: &'static Art,
    frame: &Frame<'_>,
    base_pose: Pose,
    duration: f32,
    snow: f32,
) -> Pose {
    let facing = frame.facing;
    let dir = facing.sign() as f32;
    let ms = (frame.local_ms as f32).clamp(0.0, duration);
    let s = ms / duration;

    if ms <= 0.0 {
        let mut p = art_active.solve_stand(facing, frame.reduced, snow);
        p.puppet = Some(PuppetBody::from_rig_pose(&p));
        p.yaw = dir * 90.0;
        p.head_yaw = dir * 90.0;
        p.sit = 0.0;
        return p;
    }
    if ms >= duration {
        let mut p = base_pose;
        p.puppet = Some(PuppetBody::from_seated_pose(&p));
        p.yaw = dir * 45.0;
        p.head_yaw = dir * 45.0;
        p.sit = 1.0;
        return p;
    }

    let stand = canonical_stand_body(facing);
    let sit_end = canonical_sit_body(facing);

    let head_u = cruise(ramp(s, 0.03, 0.94));
    let torso_u = cruise(ramp(s, 0.05, 0.95));
    let chest_u = torso_u;
    let hips_u = torso_u;
    let sit_u = torso_u;
    let tail_u = cruise(ramp(s, 0.14, 0.98));

    let head_yaw = lerp(dir * 90.0, dir * 45.0, head_u);
    let chest_yaw = lerp(dir * 90.0, dir * 45.0, chest_u);
    let hips_yaw = lerp(dir * 90.0, dir * 45.0, hips_u);
    let tail_yaw = lerp(dir * 90.0, dir * 45.0, tail_u);

    let mut body = PuppetBody {
        chest_yaw,
        hips_yaw,
        tail_yaw,
        sit: sit_u,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: 0.0,
        carry: 0.0,
        curl: 0.0,
        world_pivot: [[0.0; 2]; PARTS],
        world_angle: [0.0; PARTS],
        snow_back: snow.clamp(0.0, 1.0),
        is_transition: true,
    };

    // Coordinate hips, haunch, chest, neck, collar, and snow-back as one supple feline spine:
    // keep hips and chest locked in phase and pitched coherently (+5 deg / +4.5 deg) while
    // aligning their dorsal heights across the mid-transition sit shape-key transition so the
    // upper back curves seamlessly from rump to collar with zero stair-step cliff.
    let spine_bell = (std::f32::consts::PI * torso_u).sin();
    let settle_scale = if frame.reduced { 0.6 } else { 1.0 };
    let settle_dx = -0.45 * dir * spine_bell * settle_scale;
    let rump_dx = settle_dx - 0.35 * dir * spine_bell;
    let rump_dy = 0.75 * spine_bell;
    let rump_pitch = 5.0f32.to_radians() * dir * spine_bell;

    body.world_pivot[HIPS] = add(
        lerp2(stand.world_pivot[HIPS], sit_end.world_pivot[HIPS], hips_u),
        [rump_dx, rump_dy],
    );
    body.world_angle[HIPS] =
        lerp(stand.world_angle[HIPS], sit_end.world_angle[HIPS], hips_u) + rump_pitch;

    let chest_dx = settle_dx;
    let chest_dy = -1.05 * spine_bell;
    let chest_pitch = 4.5f32.to_radians() * dir * spine_bell;
    body.world_pivot[CHEST] = add(
        lerp2(
            stand.world_pivot[CHEST],
            sit_end.world_pivot[CHEST],
            chest_u,
        ),
        [chest_dx, chest_dy],
    );
    body.world_angle[CHEST] = lerp(
        stand.world_angle[CHEST],
        sit_end.world_angle[CHEST],
        chest_u,
    ) + chest_pitch;

    body.world_pivot[HAUNCH] = add(
        lerp2(
            stand.world_pivot[HAUNCH],
            sit_end.world_pivot[HAUNCH],
            hips_u,
        ),
        [rump_dx * 0.85, rump_dy * 0.85],
    );
    body.world_angle[HAUNCH] = lerp(
        stand.world_angle[HAUNCH],
        sit_end.world_angle[HAUNCH],
        hips_u,
    ) + rump_pitch * 0.55;
    let collar_off = [chest_dx + 0.35 * dir * spine_bell, -0.55 * spine_bell];
    body.world_pivot[NECK] = add(
        lerp2(stand.world_pivot[NECK], sit_end.world_pivot[NECK], chest_u),
        collar_off,
    );
    body.world_angle[NECK] = 2.0f32.to_radians() * dir * spine_bell;
    body.world_pivot[HEAD] = add(
        lerp2(stand.world_pivot[HEAD], sit_end.world_pivot[HEAD], head_u),
        [chest_dx + 0.25 * dir * spine_bell, -0.40 * spine_bell],
    );
    body.world_angle[HEAD] = 2.0f32.to_radians() * dir * (std::f32::consts::PI * head_u).sin();
    body.world_pivot[COLLAR] = add(
        lerp2(
            stand.world_pivot[COLLAR],
            sit_end.world_pivot[COLLAR],
            chest_u,
        ),
        collar_off,
    );
    body.world_angle[COLLAR] = 2.0f32.to_radians() * dir * spine_bell;
    body.world_pivot[BELL] = add(
        lerp2(stand.world_pivot[BELL], sit_end.world_pivot[BELL], chest_u),
        collar_off,
    );
    body.world_pivot[SNOW_BACK] = add(
        lerp2(
            stand.world_pivot[SNOW_BACK],
            sit_end.world_pivot[SNOW_BACK],
            hips_u,
        ),
        [rump_dx, rump_dy],
    );
    body.world_angle[SNOW_BACK] = lerp(
        stand.world_angle[SNOW_BACK],
        sit_end.world_angle[SNOW_BACK],
        hips_u,
    ) + rump_pitch;

    for cap in [
        HIND_FAR_HIP,
        HIND_NEAR_HIP,
        FORE_FAR_SHOULDER,
        FORE_NEAR_SHOULDER,
    ] {
        body.world_pivot[cap] = lerp2(stand.world_pivot[cap], sit_end.world_pivot[cap], sit_u);
    }

    // Front legs: fore-far plants at y = -0.45 during Phase 1 so the cat NEVER floats
    // while fore-near steps in Phase 2, then eases to Sit's far plane (-1.0) once fore-near lands!
    let fn_s0 = add(
        stand.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, dir * 90.0),
    );
    let fn_s1 = add(
        sit_end.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, dir * 45.0),
    );
    let ff_s0 = add(
        stand.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, dir * 90.0),
    );
    let ff_s1 = add(
        sit_end.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, dir * 45.0),
    );

    let lift = if frame.reduced { 1.6 } else { 2.0 };
    let mut ff_sole = step_sole(s, ff_s0[0], ff_s0[1], ff_s1[0], -0.45, 0.02, 0.30, lift);
    if s > 0.70 {
        ff_sole[1] = lerp(-0.45, ff_s1[1], smootherstep(ramp(s, 0.70, 0.92)));
    }
    let fn_sole = step_sole(s, fn_s0[0], fn_s0[1], fn_s1[0], fn_s1[1], 0.34, 0.68, lift);

    let fn_hip = add(
        lerp2(
            stand.world_pivot[FORE_NEAR_UPPER],
            sit_end.world_pivot[FORE_NEAR_UPPER],
            chest_u,
        ),
        [chest_dx * 0.6, -0.15 * spine_bell],
    );
    let ff_hip = add(
        lerp2(
            stand.world_pivot[FORE_FAR_UPPER],
            sit_end.world_pivot[FORE_FAR_UPPER],
            chest_u,
        ),
        [chest_dx * 0.6, -0.15 * spine_bell],
    );
    let fn_l1 = lerp(12.90, 6.7, sit_u);
    let fn_l2 = lerp(6.32, 7.0, sit_u);
    let ff_l1 = lerp(12.91, 6.7, sit_u);
    let ff_l2 = lerp(6.32, 6.7, sit_u);
    let fore_bend = smoothstep(1.0 - sit_u);
    let stand_w = 1.0 - smootherstep(ramp(s, 0.00, 0.14));
    write_leg(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        fn_hip,
        fn_sole,
        chest_yaw,
        fn_l1,
        fn_l2,
        -dir * fore_bend,
        0.0,
    );
    apply_stand_leg_calibration(
        &mut body,
        &stand,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        12.90,
        6.32,
        stand_w,
    );
    write_leg(
        &mut body,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        ff_hip,
        ff_sole,
        chest_yaw,
        ff_l1,
        ff_l2,
        -dir * fore_bend,
        0.0,
    );
    apply_stand_leg_calibration(
        &mut body,
        &stand,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        12.91,
        6.32,
        stand_w,
    );

    // Near hind leg: thigh, hock, and shin fold in lockstep with `sit_u` (`unfold = 1 - sit_u`).
    // Keep the shin pivot directly above the ankle at the exact deformed shin length so it
    // never squashes into a stubby block or disconnects from the knee, and tuck the dark-shaded
    // thigh cleanly behind the lowering haunch while aiming straight into the hock.
    let unfold = 1.0 - sit_u;
    let hn_s0 = add(
        stand.world_pivot[HIND_NEAR_PAW],
        paw_sole_offset(HIND_NEAR_PAW, dir * 90.0),
    );
    let hn_s1 = add(
        sit_end.world_pivot[HIND_NEAR_PAW],
        paw_sole_offset(HIND_NEAR_PAW, dir * 45.0),
    );
    let hn_sole = step_sole(s, hn_s0[0], hn_s0[1], hn_s1[0], hn_s1[1], 0.24, 0.74, 1.4);
    let hn_off = paw_sole_offset(HIND_NEAR_PAW, hips_yaw);
    let hn_ankle = sub(hn_sole, hn_off);
    let yaw_frac = ((hips_yaw.abs() - 45.0) / 45.0).clamp(0.0, 1.0);
    let near_yaw_sy = lerp(0.85, 1.0, yaw_frac);
    let hn_shin_len = lerp(0.50, 7.07 * near_yaw_sy, unfold);
    let hn_shin_ang = lerp(
        sit_end.world_angle[HIND_NEAR_SHIN],
        stand.world_angle[HIND_NEAR_SHIN],
        smoothstep(unfold),
    );
    let hn_shin = [
        hn_ankle[0] + hn_shin_len * hn_shin_ang.sin(),
        hn_ankle[1] - hn_shin_len * hn_shin_ang.cos(),
    ];
    let tuck_bell = (std::f32::consts::PI * unfold).sin();
    let hn_hip = add(
        lerp2(
            stand.world_pivot[HIND_NEAR_THIGH],
            sit_end.world_pivot[HIND_NEAR_THIGH],
            hips_u,
        ),
        [
            rump_dx * 0.7 + 0.3 * dir * tuck_bell,
            rump_dy * 0.7 - 2.6 * tuck_bell,
        ],
    );
    let hn_aim_ang = (-(hn_shin[0] - hn_hip[0])).atan2((hn_shin[1] - hn_hip[1]).max(1.0));
    let hn_th_ang = lerp(
        sit_end.world_angle[HIND_NEAR_THIGH],
        lerp(
            hn_aim_ang,
            stand.world_angle[HIND_NEAR_THIGH],
            smoothstep(ramp(unfold, 0.75, 1.0)),
        ),
        smoothstep(unfold),
    );
    body.world_pivot[HIND_NEAR_THIGH] = hn_hip;
    body.world_angle[HIND_NEAR_THIGH] = hn_th_ang;
    body.world_pivot[HIND_NEAR_SHIN] = hn_shin;
    body.world_angle[HIND_NEAR_SHIN] = hn_shin_ang;
    body.world_pivot[HIND_NEAR_PAW] = hn_ankle;
    body.world_angle[HIND_NEAR_PAW] = 0.0;

    // Far hind leg: stays planted until s=0.18, lifts vertically ABOVE GROUND before moving X
    // (0.00 slip!), and steps/folds smoothly behind the opaque haunch (NEVER floating under the belly!).
    let hf_s0 = add(
        stand.world_pivot[HIND_FAR_PAW],
        paw_sole_offset(HIND_FAR_PAW, dir * 90.0),
    );
    let hf_tuck = smootherstep(ramp(s, 0.18, 0.66));
    let hf_tuck_hip = [-13.0 * dir, -17.5];
    let hf_tuck_sole = [-13.5 * dir, -7.5];
    let hf_hip = lerp2(stand.world_pivot[HIND_FAR_THIGH], hf_tuck_hip, hf_tuck);
    if hf_tuck <= 0.001 {
        write_leg(
            &mut body,
            HIND_FAR_THIGH,
            HIND_FAR_SHIN,
            HIND_FAR_PAW,
            hf_hip,
            hf_s0,
            hips_yaw,
            13.10,
            7.07,
            -dir,
            0.0,
        );
        apply_stand_leg_calibration(
            &mut body,
            &stand,
            HIND_FAR_THIGH,
            HIND_FAR_SHIN,
            HIND_FAR_PAW,
            13.10,
            7.07,
            1.0,
        );
    } else {
        // Lift off ground quickly (y < -1.5) before X moves so zero ground slip is ever recorded,
        // folding forward behind the haunch while `sit_u` collapses it out of sight.
        let hf_sole = step_sole(
            s,
            hf_s0[0],
            hf_s0[1],
            hf_tuck_sole[0],
            hf_tuck_sole[1],
            0.18,
            0.66,
            2.2,
        );
        let hf_ankle = sub(hf_sole, paw_sole_offset(HIND_FAR_PAW, hips_yaw));
        let far_yaw_sy = lerp(0.65, 1.0, yaw_frac);
        let hf_shin_len = 7.07 * far_yaw_sy * unfold;
        let hf_shin_ang = lerp(
            stand.world_angle[HIND_FAR_SHIN],
            8.0f32.to_radians() * dir,
            hf_tuck,
        );
        let hf_shin = [
            hf_ankle[0] + hf_shin_len * hf_shin_ang.sin(),
            hf_ankle[1] - hf_shin_len * hf_shin_ang.cos(),
        ];
        let hf_aim_ang = (-(hf_shin[0] - hf_hip[0])).atan2((hf_shin[1] - hf_hip[1]).max(1.0));
        body.world_pivot[HIND_FAR_THIGH] = hf_hip;
        body.world_angle[HIND_FAR_THIGH] = lerp(
            stand.world_angle[HIND_FAR_THIGH],
            hf_aim_ang,
            smoothstep(ramp(hf_tuck, 0.0, 0.35)),
        );
        body.world_pivot[HIND_FAR_SHIN] = hf_shin;
        body.world_angle[HIND_FAR_SHIN] = hf_shin_ang;
        body.world_pivot[HIND_FAR_PAW] = hf_ankle;
        body.world_angle[HIND_FAR_PAW] = 0.0;
    }

    // Tail root tracks the lowering rump smoothly with gentle outer-tip follow-through wave.
    let t1_u = cruise(ramp(s, 0.10, 0.90));
    let t2_u = cruise(ramp(s, 0.18, 0.95));
    let t3_u = cruise(ramp(s, 0.26, 1.00));
    let tail_wave = (std::f32::consts::PI * t2_u).sin();
    let tail_base = add(
        lerp2(stand.world_pivot[TAIL_1], sit_end.world_pivot[TAIL_1], t1_u),
        [rump_dx * 0.75, rump_dy * 0.75],
    );
    write_tail_fk(
        &mut body,
        tail_base,
        lerp(stand.world_angle[TAIL_1], sit_end.world_angle[TAIL_1], t1_u)
            + 3.5f32.to_radians() * dir * tail_wave,
        lerp(stand.world_angle[TAIL_2], sit_end.world_angle[TAIL_2], t2_u)
            + 5.0f32.to_radians() * dir * tail_wave,
        lerp(stand.world_angle[TAIL_3], sit_end.world_angle[TAIL_3], t3_u)
            - 4.0f32.to_radians() * dir * tail_wave,
        tail_yaw,
        sit_u,
    );

    let mut pose = art_active.solve_stand(facing, frame.reduced, snow);
    let _ = base_pose;
    sync_pose_parts_from_puppet(&mut pose, &body, head_yaw, hf_tuck < 0.05);
    pose.yaw = chest_yaw;
    pose.head_yaw = head_yaw;
    pose.sit = sit_u;
    pose.puppet = Some(body);
    pose
}

/// Computes continuous `SitToStand` (700 ms Normal / 924 ms RM).
pub(in crate::cat::art) fn solve_sit_to_stand(
    art_active: &'static Art,
    frame: &Frame<'_>,
    base_pose: Pose,
    duration: f32,
    snow: f32,
) -> Pose {
    let facing = frame.facing;
    let dir = facing.sign() as f32;
    let ms = (frame.local_ms as f32).clamp(0.0, duration);
    let s = ms / duration;

    if ms <= 0.0 {
        let mut p = base_pose;
        p.puppet = Some(PuppetBody::from_seated_pose(&p));
        p.yaw = dir * 45.0;
        p.head_yaw = dir * 45.0;
        p.sit = 1.0;
        return p;
    }
    if ms >= duration {
        let mut p = art_active.solve_stand(facing, frame.reduced, snow);
        p.puppet = Some(PuppetBody::from_rig_pose(&p));
        p.yaw = dir * 90.0;
        p.head_yaw = dir * 90.0;
        p.sit = 0.0;
        return p;
    }

    let sit_start = canonical_sit_body(facing);
    let stand = canonical_stand_body(facing);

    let lean = (std::f32::consts::PI * ramp(s, 0.00, 0.52)).sin();
    let head_u = cruise(ramp(s, 0.04, 0.86));
    let torso_u = cruise(ramp(s, 0.06, 0.90));
    let chest_u = torso_u;
    let hips_u = torso_u;
    let sit_u = 1.0 - torso_u;
    let tail_u = cruise(ramp(s, 0.14, 0.98));

    let head_yaw = lerp(dir * 45.0, dir * 90.0, head_u);
    let chest_yaw = lerp(dir * 45.0, dir * 90.0, chest_u);
    let hips_yaw = lerp(dir * 45.0, dir * 90.0, hips_u);
    let tail_yaw = lerp(dir * 45.0, dir * 90.0, tail_u);

    let mut body = PuppetBody {
        chest_yaw,
        hips_yaw,
        tail_yaw,
        sit: sit_u,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: 0.0,
        carry: 0.0,
        curl: 0.0,
        world_pivot: [[0.0; 2]; PARTS],
        world_angle: [0.0; PARTS],
        snow_back: snow.clamp(0.0, 1.0),
        is_transition: true,
    };

    // Real-cat rise: the whole spine shifts softly forward over the braced forepaws while
    // hips, haunch, chest, neck, collar, and snow-back rise together in phase with coherent
    // forward-leading pitch (+5 deg / +4.5 deg) and matched dorsal heights so the upper back
    // forms one silky unbroken curve from rump to collar on every frame.
    let lean_scale = if frame.reduced { 0.6 } else { 1.0 };
    let spine_bell = (std::f32::consts::PI * torso_u).sin();
    let weight_dx = 1.05 * dir * lean * lean_scale;

    let chest_dx = weight_dx;
    let chest_dy = -1.05 * spine_bell;
    let chest_pitch = 4.5f32.to_radians() * dir * spine_bell;
    body.world_pivot[CHEST] = add(
        lerp2(
            sit_start.world_pivot[CHEST],
            stand.world_pivot[CHEST],
            chest_u,
        ),
        [chest_dx, chest_dy],
    );
    body.world_angle[CHEST] = lerp(
        sit_start.world_angle[CHEST],
        stand.world_angle[CHEST],
        chest_u,
    ) + chest_pitch;

    let rump_dx = weight_dx - 0.35 * dir * spine_bell;
    let rump_dy = 0.75 * spine_bell;
    let rump_pitch = 5.0f32.to_radians() * dir * spine_bell;

    body.world_pivot[HIPS] = add(
        lerp2(sit_start.world_pivot[HIPS], stand.world_pivot[HIPS], hips_u),
        [rump_dx, rump_dy],
    );
    body.world_angle[HIPS] =
        lerp(sit_start.world_angle[HIPS], stand.world_angle[HIPS], hips_u) + rump_pitch;

    body.world_pivot[HAUNCH] = add(
        lerp2(
            sit_start.world_pivot[HAUNCH],
            stand.world_pivot[HAUNCH],
            hips_u,
        ),
        [rump_dx * 0.85, rump_dy * 0.85],
    );
    body.world_angle[HAUNCH] = lerp(
        sit_start.world_angle[HAUNCH],
        stand.world_angle[HAUNCH],
        hips_u,
    ) + rump_pitch * 0.55;
    let collar_off = [chest_dx + 0.35 * dir * spine_bell, -0.55 * spine_bell];
    body.world_pivot[NECK] = add(
        lerp2(
            sit_start.world_pivot[NECK],
            stand.world_pivot[NECK],
            chest_u,
        ),
        collar_off,
    );
    body.world_angle[NECK] = 2.0f32.to_radians() * dir * spine_bell;
    body.world_pivot[HEAD] = add(
        lerp2(sit_start.world_pivot[HEAD], stand.world_pivot[HEAD], head_u),
        [
            weight_dx + 0.35 * dir * lean * lean_scale,
            -0.35 * spine_bell,
        ],
    );
    body.world_angle[HEAD] = 2.2f32.to_radians() * dir * lean * lean_scale;
    body.world_pivot[COLLAR] = add(
        lerp2(
            sit_start.world_pivot[COLLAR],
            stand.world_pivot[COLLAR],
            chest_u,
        ),
        collar_off,
    );
    body.world_angle[COLLAR] = 2.0f32.to_radians() * dir * spine_bell;
    body.world_pivot[BELL] = add(
        lerp2(
            sit_start.world_pivot[BELL],
            stand.world_pivot[BELL],
            chest_u,
        ),
        collar_off,
    );
    body.world_pivot[SNOW_BACK] = add(
        lerp2(
            sit_start.world_pivot[SNOW_BACK],
            stand.world_pivot[SNOW_BACK],
            hips_u,
        ),
        [rump_dx, rump_dy],
    );
    body.world_angle[SNOW_BACK] = lerp(
        sit_start.world_angle[SNOW_BACK],
        stand.world_angle[SNOW_BACK],
        hips_u,
    ) + rump_pitch;

    for cap in [
        HIND_FAR_HIP,
        HIND_NEAR_HIP,
        FORE_FAR_SHOULDER,
        FORE_NEAR_SHOULDER,
    ] {
        body.world_pivot[cap] = lerp2(
            sit_start.world_pivot[cap],
            stand.world_pivot[cap],
            1.0 - sit_u,
        );
    }

    // Front legs: fore-far presses firmly to y=-0.45 as weight loads forward before fore-near steps!
    let fn_s0 = add(
        sit_start.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, dir * 45.0),
    );
    let fn_s1 = add(
        stand.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, dir * 90.0),
    );
    let ff_s0 = add(
        sit_start.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, dir * 45.0),
    );
    let ff_s1 = add(
        stand.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, dir * 90.0),
    );

    let lift = if frame.reduced { 1.6 } else { 2.0 };
    let fn_sole = step_sole(s, fn_s0[0], fn_s0[1], fn_s1[0], fn_s1[1], 0.08, 0.48, lift);
    let ff_y_brace = lerp(ff_s0[1], -0.45, smootherstep(ramp(s, 0.00, 0.08)));
    let ff_sole = step_sole(
        s, ff_s0[0], ff_y_brace, ff_s1[0], ff_s1[1], 0.54, 0.96, lift,
    );

    let fn_hip = add(
        lerp2(
            sit_start.world_pivot[FORE_NEAR_UPPER],
            stand.world_pivot[FORE_NEAR_UPPER],
            chest_u,
        ),
        [weight_dx * 0.85, -0.10 * spine_bell],
    );
    let ff_hip = add(
        lerp2(
            sit_start.world_pivot[FORE_FAR_UPPER],
            stand.world_pivot[FORE_FAR_UPPER],
            chest_u,
        ),
        [weight_dx * 0.85, -0.10 * spine_bell],
    );
    let fn_l1 = lerp(12.90, 6.7, sit_u);
    let fn_l2 = lerp(6.32, 7.0, sit_u);
    let ff_l1 = lerp(12.91, 6.7, sit_u);
    let ff_l2 = lerp(6.32, 6.7, sit_u);
    let fore_bend = smoothstep(1.0 - sit_u);
    let stand_w = smootherstep(ramp(s, 0.84, 1.00));
    write_leg(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        fn_hip,
        fn_sole,
        chest_yaw,
        fn_l1,
        fn_l2,
        -dir * fore_bend,
        0.0,
    );
    apply_stand_leg_calibration(
        &mut body,
        &stand,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        12.90,
        6.32,
        stand_w,
    );
    write_leg(
        &mut body,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        ff_hip,
        ff_sole,
        chest_yaw,
        ff_l1,
        ff_l2,
        -dir * fore_bend,
        0.0,
    );
    apply_stand_leg_calibration(
        &mut body,
        &stand,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        12.91,
        6.32,
        stand_w,
    );

    // Near hind leg unfolds continuously in lockstep with `unfold = 1 - sit_u`:
    // shin tracks exact deformed length above the ankle (zero stubby block), and the dark-shaded
    // thigh tucks softly behind the rising haunch while aiming straight into the hock.
    let unfold = 1.0 - sit_u;
    let hn_s0 = add(
        sit_start.world_pivot[HIND_NEAR_PAW],
        paw_sole_offset(HIND_NEAR_PAW, dir * 45.0),
    );
    let hn_s1 = add(
        stand.world_pivot[HIND_NEAR_PAW],
        paw_sole_offset(HIND_NEAR_PAW, dir * 90.0),
    );
    let hn_sole = step_sole(s, hn_s0[0], hn_s0[1], hn_s1[0], hn_s1[1], 0.16, 0.78, 1.4);
    let hn_off = paw_sole_offset(HIND_NEAR_PAW, hips_yaw);
    let hn_ankle = sub(hn_sole, hn_off);
    let yaw_frac = ((hips_yaw.abs() - 45.0) / 45.0).clamp(0.0, 1.0);
    let near_yaw_sy = lerp(0.85, 1.0, yaw_frac);
    let hn_shin_len = lerp(0.50, 7.07 * near_yaw_sy, unfold);
    let hn_shin_ang = lerp(
        sit_start.world_angle[HIND_NEAR_SHIN],
        stand.world_angle[HIND_NEAR_SHIN],
        smoothstep(unfold),
    );
    let hn_shin = [
        hn_ankle[0] + hn_shin_len * hn_shin_ang.sin(),
        hn_ankle[1] - hn_shin_len * hn_shin_ang.cos(),
    ];
    let tuck_bell = (std::f32::consts::PI * unfold).sin();
    let hn_hip = add(
        lerp2(
            sit_start.world_pivot[HIND_NEAR_THIGH],
            stand.world_pivot[HIND_NEAR_THIGH],
            hips_u,
        ),
        [
            rump_dx * 0.7 + 0.3 * dir * tuck_bell,
            rump_dy * 0.7 - 2.6 * tuck_bell,
        ],
    );
    let hn_aim_ang = (-(hn_shin[0] - hn_hip[0])).atan2((hn_shin[1] - hn_hip[1]).max(1.0));
    let hn_th_ang = lerp(
        sit_start.world_angle[HIND_NEAR_THIGH],
        lerp(
            hn_aim_ang,
            stand.world_angle[HIND_NEAR_THIGH],
            smoothstep(ramp(unfold, 0.75, 1.0)),
        ),
        smoothstep(unfold),
    );
    body.world_pivot[HIND_NEAR_THIGH] = hn_hip;
    body.world_angle[HIND_NEAR_THIGH] = hn_th_ang;
    body.world_pivot[HIND_NEAR_SHIN] = hn_shin;
    body.world_angle[HIND_NEAR_SHIN] = hn_shin_ang;
    body.world_pivot[HIND_NEAR_PAW] = hn_ankle;
    body.world_angle[HIND_NEAR_PAW] = 0.0;

    // Far hind leg stays tucked quietly behind the opaque haunch while small, then steps
    // organically backward out from behind the near hind leg onto its standing stance.
    let hf_s1 = add(
        stand.world_pivot[HIND_FAR_PAW],
        paw_sole_offset(HIND_FAR_PAW, dir * 90.0),
    );
    let hf_unfold = cruise(ramp(s, 0.34, 0.90));
    let hf_tuck_hip = [-13.0 * dir, -17.5];
    let hf_tuck_sole = [-13.5 * dir, -7.5];
    let hf_hip = lerp2(hf_tuck_hip, stand.world_pivot[HIND_FAR_THIGH], hf_unfold);
    if hf_unfold >= 0.999 {
        write_leg(
            &mut body,
            HIND_FAR_THIGH,
            HIND_FAR_SHIN,
            HIND_FAR_PAW,
            hf_hip,
            hf_s1,
            hips_yaw,
            13.10,
            7.07,
            -dir,
            0.0,
        );
        apply_stand_leg_calibration(
            &mut body,
            &stand,
            HIND_FAR_THIGH,
            HIND_FAR_SHIN,
            HIND_FAR_PAW,
            13.10,
            7.07,
            1.0,
        );
    } else {
        let hf_sole = step_sole(
            s,
            hf_tuck_sole[0],
            hf_tuck_sole[1],
            hf_s1[0],
            hf_s1[1],
            0.34,
            0.90,
            1.8,
        );
        let hf_ankle = sub(hf_sole, paw_sole_offset(HIND_FAR_PAW, hips_yaw));
        let far_yaw_sy = lerp(0.65, 1.0, yaw_frac);
        let hf_shin_len = 7.07 * far_yaw_sy * unfold;
        let hf_shin_ang = lerp(
            8.0f32.to_radians() * dir,
            stand.world_angle[HIND_FAR_SHIN],
            hf_unfold,
        );
        let hf_shin = [
            hf_ankle[0] + hf_shin_len * hf_shin_ang.sin(),
            hf_ankle[1] - hf_shin_len * hf_shin_ang.cos(),
        ];
        let hf_aim_ang = (-(hf_shin[0] - hf_hip[0])).atan2((hf_shin[1] - hf_hip[1]).max(1.0));
        body.world_pivot[HIND_FAR_THIGH] = hf_hip;
        body.world_angle[HIND_FAR_THIGH] = lerp(
            hf_aim_ang,
            stand.world_angle[HIND_FAR_THIGH],
            smoothstep(ramp(hf_unfold, 0.70, 1.0)),
        );
        body.world_pivot[HIND_FAR_SHIN] = hf_shin;
        body.world_angle[HIND_FAR_SHIN] = hf_shin_ang;
        body.world_pivot[HIND_FAR_PAW] = hf_ankle;
        body.world_angle[HIND_FAR_PAW] = 0.0;
    }

    // Tail root rises smoothly with the rump, uncurling into the standing S-curve with zero kink.
    let t1_u = cruise(ramp(s, 0.12, 0.90));
    let t2_u = cruise(ramp(s, 0.20, 0.95));
    let t3_u = cruise(ramp(s, 0.28, 1.00));
    let tail_wave = (std::f32::consts::PI * t2_u).sin();
    let tail_base = add(
        lerp2(
            sit_start.world_pivot[TAIL_1],
            stand.world_pivot[TAIL_1],
            t1_u,
        ),
        [rump_dx * 0.75, rump_dy * 0.75],
    );
    write_tail_fk(
        &mut body,
        tail_base,
        lerp(
            sit_start.world_angle[TAIL_1],
            stand.world_angle[TAIL_1],
            t1_u,
        ) - 3.5f32.to_radians() * dir * tail_wave,
        lerp(
            sit_start.world_angle[TAIL_2],
            stand.world_angle[TAIL_2],
            t2_u,
        ) - 5.0f32.to_radians() * dir * tail_wave,
        lerp(
            sit_start.world_angle[TAIL_3],
            stand.world_angle[TAIL_3],
            t3_u,
        ) + 4.0f32.to_radians() * dir * tail_wave,
        tail_yaw,
        sit_u,
    );

    let mut pose = art_active.solve_stand(facing, frame.reduced, snow);
    let _ = base_pose;
    sync_pose_parts_from_puppet(&mut pose, &body, head_yaw, hf_unfold > 0.95);
    pose.yaw = chest_yaw;
    pose.head_yaw = head_yaw;
    pose.sit = sit_u;
    pose.puppet = Some(body);
    pose
}
