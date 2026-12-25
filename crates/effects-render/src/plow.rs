//! What the snowplow is drawn from: nine rigid parts.

use bytemuck::{Pod, Zeroable};
use effects_core::plow::{Frame, Pose};

/// How much of the snow solver's state `granular.wgsl` keeps, and its map of packed snow.
pub const STATE_BYTES: usize = 256 * 32 + 16;
pub const DENSITY_BYTES: usize = 256 * 128 * size_of::<u32>();

pub const PARTS: usize = 9;
/// From the anchor to the tip of the lowered blade.
const TIP: f32 = 100.;
/// From the tip back to the rear axle.
const AXLE: f32 = 133.;

/// Mirrors `PlowSprite` in `plow.wgsl`. Everything but `origin` is in the art's own points.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Sprite {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    pub tile: [f32; 2],
    pub pivot: [f32; 2],
    pub angle: f32,
    pub glow: f32,
    pub clip: [f32; 2],
}

/// Whether any of it shows between the ends of its lane.
pub fn shows(pose: &Pose, scale: f32) -> bool {
    let [left, right] = pose.clip;
    let tip = pose.anchor[0] + TIP;
    pose.opacity > 0. && left < right && tip + 4. * scale > left && tip - 160. * scale < right
}

/// `frame` for a plow of `scale`: its back wheel presses the snow closer to the blade.
pub fn scaled(frame: Frame, scale: f32) -> Frame {
    let shift = AXLE * (1. - scale);
    let [left, right] = frame.pose.clip;
    let tire = frame.tire.filter(|_| left < right).and_then(|path| {
        let [from, to] = path.map(|x| (x + shift).clamp(left, right));
        (from < to).then_some([from, to])
    });
    Frame { tire, ..frame }
}

/// The parts back to front, `scale` times their size about the tip of the blade, which is where
/// the snow meets it.
pub fn sprites(pose: &Pose, scale: f32) -> [Sprite; PARTS] {
    let bob = pose.bob.clamp(0., 1.5);
    let lift = (-16_f32).to_radians() * pose.lift.clamp(0., 1.);
    let tip = pose.anchor[0] + TIP;
    let part = |[x, y]: [f32; 2], [u, v, w, h]: [f32; 4], pivot, angle| Sprite {
        origin: [tip + (x - TIP) * scale, pose.anchor[1] + y * scale],
        size: [w, h],
        tile: [u, v],
        pivot,
        angle,
        glow: 0.,
        clip: pose.clip,
    };
    // A smaller wheel turns faster on the same road.
    let turn = pose.wheel / scale;
    let rotor = |x| part([x, -34.], [149., 62., 34., 34.], [17., 17.], turn);
    let shade = |x| part([x, -34.], [185., 62., 34., 34.], [17., 17.], 0.);
    let (beacon, lamp, glow) = if pose.reduced {
        (183., 183., 0.)
    } else {
        (123., 153., pose.beacon.clamp(0., 1.))
    };
    // Only the chassis and what is fixed to it ride the suspension.
    [
        part([-60., -70. - bob], [1., 1., 120., 59.], [60., 53.], 0.),
        part([-58., -72. - bob], [1., 62., 94., 17.], [68., 4.], 0.),
        part([50., -40.], [97., 62., 50., 40.], [7., 21.], lift),
        rotor(-50.),
        shade(-50.),
        rotor(16.),
        shade(16.),
        Sprite {
            glow,
            ..part([-4., -88. - bob], [beacon, 1., 28., 28.], [14., 14.], 0.)
        },
        part([41., -47. - bob], [lamp, 31., 28., 26.], [14., 13.], 0.),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSE: Pose = Pose {
        anchor: [300., 900.],
        clip: [100., 1300.],
        wheel: 2.,
        lift: 0.,
        bob: 0.,
        beacon: 1.,
        opacity: 1.,
        reduced: false,
    };

    #[test]
    fn a_smaller_plow_keeps_its_blade_where_the_snow_is() {
        for scale in [1., 0.5] {
            let blade = sprites(&POSE, scale)[2];
            let right = blade.origin[0] + blade.size[0] * scale;
            let bottom = blade.origin[1] + blade.size[1] * scale;
            assert_eq!([right, bottom], [400., 900.], "at {scale}");
        }
        let [whole, half] = [1., 0.5].map(|s| sprites(&POSE, s)[0].origin[1]);
        assert_eq!([900. - whole, 900. - half], [70., 35.]);
    }

    #[test]
    fn the_track_starts_under_the_back_wheel_and_ends_with_the_lane() {
        let track = |tire| {
            let frame = Frame {
                pose: POSE,
                sweep: Some([395., 400.]),
                tire,
                on_dock: true,
                stage: None,
            };
            let wheel = &sprites(&POSE, 0.5)[3];
            let axle = wheel.origin[0] + 0.5 * wheel.pivot[0];
            assert_eq!(scaled(frame, 1.).tire, tire);
            (scaled(frame, 0.5).tire, axle)
        };
        let (path, axle) = track(Some([262., 267.]));
        assert_eq!(path, Some([328.5, 333.5]));
        assert_eq!(axle, 333.5);
        assert_eq!(track(Some([1230., 1240.])).0, Some([1296.5, 1300.]));
        assert_eq!(track(Some([1240., 1250.])).0, None);
        assert_eq!(track(None).0, None);
    }

    #[test]
    fn it_shows_only_between_the_ends_of_its_lane() {
        let at = |x| Pose {
            anchor: [x, 900.],
            ..POSE
        };
        assert!(shows(&at(300.), 1.));
        assert!(!shows(&at(-10.), 1.), "still to come");
        assert!(!shows(&at(1361.), 1.), "gone");
        assert!(shows(&at(1240.), 1.) && !shows(&at(1300.), 0.5));
        assert!(!shows(
            &Pose {
                opacity: 0.,
                ..POSE
            },
            1.
        ));
    }
}
