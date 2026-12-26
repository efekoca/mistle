//! Rest coordinates and local angles from visitor-parts.json, checked against the art in tests.

use super::PARTS;
use crate::rig::{Joint, Rig};

pub(crate) const RIG: Rig<PARTS> = Rig {
    joints: JOINTS,
    order: ORDER,
    anchor: ANCHOR,
    scale: 0.92,
    cycle_distance: CYCLE,
    walk_root: [[0.; 8], BOB],
};

pub(super) const ANCHOR: [f32; 2] = [40., 64.];
pub(super) const CYCLE: f32 = 30.;
pub(super) const BOB: [f32; 8] = [0.34, 0.66, 0.12, -0.59, 0.34, 0.66, 0.12, -0.59];
pub(crate) const BREATH_PERIOD: f32 = 3.8;
pub(super) const BREATH_DEG: f32 = 1.;

pub(super) const ROOT: usize = PARTS;
pub(super) const SCARF_TAIL: usize = 0;
pub(super) const ARM_FAR: usize = 1;
pub(super) const LIGHT: usize = 2;
pub(super) const LANTERN: usize = 3;
pub(super) const HAND: usize = 4;
pub(super) const THIGH_FAR: usize = 5;
pub(super) const SHIN_FAR: usize = 6;
pub(super) const BOOT_FAR: usize = 7;
pub(super) const THIGH_NEAR: usize = 8;
pub(super) const SHIN_NEAR: usize = 9;
pub(super) const BOOT_NEAR: usize = 10;
pub(super) const TORSO: usize = 11;
pub(super) const CLOAK: usize = 12;
pub(super) const ARM_NEAR: usize = 13;
pub(super) const HEAD: usize = 14;
pub(super) const HAT: usize = 15;
pub(super) const SNOW: usize = 16;
pub(super) const GLINT: usize = 17;
pub(super) const SCARF: usize = 18;

// Parents must be posed first, even when their children paint behind them.
pub(super) const ORDER: [usize; PARTS] = [
    TORSO, CLOAK, ARM_NEAR, ARM_FAR, LANTERN, LIGHT, HAND, THIGH_FAR, SHIN_FAR, BOOT_FAR,
    THIGH_NEAR, SHIN_NEAR, BOOT_NEAR, HEAD, HAT, SNOW, GLINT, SCARF, SCARF_TAIL,
];

const fn joint(
    parent: usize,
    pivot: [f32; 2],
    origin: [f32; 2],
    stand: f32,
    walk: [f32; 8],
) -> Joint {
    Joint {
        parent,
        pivot,
        origin,
        stand,
        walk,
    }
}

const fn half_cycle([a, b, c, d, e, f, g, h]: [f32; 8]) -> [f32; 8] {
    [e, f, g, h, a, b, c, d]
}

#[rustfmt::skip]
#[expect(clippy::excessive_precision, reason = "Keep the original decimal angles from the artwork")]
pub(super) const JOINTS: [Joint; PARTS] = {
    let thigh = [-25.72672774, -31.086648, -19.5097778, -0.0819956, 8.10610792, -0.5976084, -18.3678684, -31.0222437];
    let shin = [15.25938155, 38.8940961, 33.6335796, 14.620216, 15.25938155, 41.0603333, 59.203029, 31.6544538];
    let boot = [10.46734619, -7.8074481, -14.1238018, -14.5382205, -23.36548947, -30.1744322, -40.5760471, -8.7308096];
    [
        joint(SCARF,      [30., 27.],    [2., 22.],   0., [8.6, 4., -8.6, -4., 8.6, 4., -8.6, -4.]),
        joint(TORSO,      [49., 35.],    [43., 30.],  0., [-10.5, -7.5, 0., 7.5, 10.5, 7.5, 0., -7.5]),
        joint(LANTERN,    [70., 48.],    [59., 37.],  0., [0.; 8]),
        joint(ARM_FAR,    [70., 33.],    [62., 33.],  0., [5.5, -5., -13., -13.5, -5.5, 5., 13., 13.5]),
        joint(ARM_FAR,    [70., 33.],    [63., 29.],  0., [0.; 8]),
        joint(ROOT,       [38.5, 33.5],  [35., 31.],   9.59340463, half_cycle(thigh)),
        joint(THIGH_FAR,  [38.5, 44.5],  [35., 41.],   9.74333317, half_cycle(shin)),
        joint(SHIN_FAR,   [38.5, 59.5],  [34., 54.], -19.3367378,  half_cycle(boot)),
        joint(ROOT,       [38.5, 33.5],  [35., 31.], -20.83924879, thigh),
        joint(THIGH_NEAR, [38.5, 44.5],  [35., 41.],   9.74333317, shin),
        joint(SHIN_NEAR,  [38.5, 59.5],  [34., 54.],  11.09591562, boot),
        joint(ROOT,       [38.5, 33.5],  [29., 25.],  0., [0.; 8]),
        joint(TORSO,      [40., 31.],    [15., 27.],  0., [5.2, 0.55, -5.2, -0.55, 5.2, 0.55, -5.2, -0.55]),
        joint(TORSO,      [34., 34.],    [28., 30.],  0., [18., 12.5, 0., -12.5, -18., -12.5, 0., 12.5]),
        joint(TORSO,      [41., 27.],    [26., 10.],  0., [0., -2.8, 0., 2.8, 0., -2.8, 0., 2.8]),
        joint(HEAD,       [41., 15.],    [13., 0.],   0., [1.9, 0.4, -1.9, -0.4, 1.9, 0.4, -1.9, -0.4]),
        joint(HAT,        [23., 13.],    [13., 7.],   0., [0.; 8]),
        joint(HAT,        [38.5, 4.5],   [36., 2.],   0., [0.; 8]),
        joint(TORSO,      [41., 29.],    [25., 22.],  0., [0.; 8]),
    ]
};

pub(super) struct LiftKey {
    pub ms: f32,
    pub arm: f32,
    pub lantern: f32,
    pub hat: f32,
    pub glint: f32,
    pub happy: bool,
}

#[rustfmt::skip]
pub(super) const LIFT: [LiftKey; 13] = [
    LiftKey { ms:    0., arm:   0., lantern:  0., hat:  0.,    glint: 0., happy: false },
    LiftKey { ms:  100., arm:  -6., lantern: 10., hat: -0.25,  glint: 0., happy: false },
    LiftKey { ms:  220., arm: -23., lantern: 30., hat: -1.5,   glint: 0., happy: false },
    LiftKey { ms:  300., arm: -32., lantern: 35., hat: -2.5,   glint: 0., happy: true  },
    LiftKey { ms:  340., arm: -35., lantern: 36., hat: -3.,    glint: 0., happy: true  },
    LiftKey { ms:  450., arm: -35., lantern: 29., hat: -3.,    glint: 1., happy: true  },
    LiftKey { ms:  590., arm: -35., lantern: 34., hat: -3.,    glint: 0., happy: true  },
    LiftKey { ms:  745., arm: -35., lantern: 38., hat: -3.,    glint: 0., happy: true  },
    LiftKey { ms:  900., arm: -35., lantern: 35., hat: -3.,    glint: 0., happy: false },
    LiftKey { ms: 1030., arm: -29., lantern: 26., hat: -2.5,   glint: 0., happy: false },
    LiftKey { ms: 1220., arm:  -6., lantern:  4., hat: -0.75,  glint: 0., happy: false },
    LiftKey { ms: 1320., arm:   0., lantern:  2., hat:  0.,    glint: 0., happy: false },
    LiftKey { ms: 1480., arm:   0., lantern:  0., hat:  0.,    glint: 0., happy: false },
];
