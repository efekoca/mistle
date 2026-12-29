//! What moves over a still wallpaper, as triangle strips that `effects_core::wallpaper` packs the
//! uniforms for.

use effects_core::wallpaper::MotionScene;
use effects_core::wallpaper::motion::UNIFORM_FLOATS;

/// The light is soft, so it is drawn no larger than this and stretched.
pub const LARGEST: u32 = 1152;

/// The drawing as wide as an ultrawide screen.
const ULTRAWIDE: f32 = 5120.0;
/// Two vertices for each edge of the 64 pieces a curtain of the aurora is made of.
const CURTAIN: u32 = 2 * (64 + 1);

/// The passes, each a vertex and a fragment shader.
pub const SHADERS: [[&str; 2]; 6] = [
    ["air_vs", "air_fs"],
    ["aurora_vs", "aurora_fs"],
    ["cozy_vs", "cozy_fs"],
    ["water_detail_vs", "water_detail_fs"],
    ["snow_detail_vs", "snow_detail_fs"],
    ["skein_vs", "skein_fs"],
];
const AIR: usize = 0;
const AURORA: usize = 1;
const COZY: usize = 2;
const WATER: usize = 3;
const SNOW: usize = 4;
/// The geese: a bird is an instance of four vertices.
pub const SKEIN: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strips {
    /// An index into `SHADERS`.
    pub shaders: usize,
    pub vertices: u32,
    pub instances: u32,
    /// Drawn with the uniforms that `dimmed` gives.
    pub dimmed: bool,
}

/// What to draw for a frame's uniforms, back to front; `details` is how far those have come, from
/// 0 to 1.
pub fn strips(uniforms: &[f32; UNIFORM_FLOATS], details: f32) -> Vec<Strips> {
    let of = |shaders, vertices, instances| Strips {
        shaders,
        vertices,
        instances,
        dimmed: false,
    };
    let is = |scene: MotionScene| uniforms[10] == f32::from(scene as u8);
    let lit = uniforms[7] > 0.0;
    let mut strips = vec![of(AIR, 4, 126)];
    if is(MotionScene::AuroraFjord) {
        // Nothing shines there by day.
        strips.extend(lit.then(|| of(AURORA, CURTAIN, 6)));
    } else if is(MotionScene::LanternBridge) && uniforms[4] == ULTRAWIDE {
        strips.push(of(COZY, 4, 18));
    } else {
        strips.push(of(COZY, 4, 16));
    }
    if lit && details > 0.0 {
        let water = is(MotionScene::AuroraFjord) || is(MotionScene::PineValley);
        strips.push(Strips {
            dimmed: details < 1.0,
            ..if water {
                of(WATER, 4, 16)
            } else {
                of(SNOW, 4, 48)
            }
        });
    }
    strips
}

/// The uniforms while the details come or go: their lamps are weaker.
pub fn dimmed(mut uniforms: [f32; UNIFORM_FLOATS], details: f32) -> [f32; UNIFORM_FLOATS] {
    uniforms[7] *= details;
    uniforms
}

/// The part of a drawing that a screen shows which it fills, then the size of the drawing.
pub fn artwork(screen: [u32; 2], drawing: [u32; 2]) -> [f32; 6] {
    let [sw, sh] = screen.map(|n| n.max(1) as f32);
    let [w, h] = drawing.map(|n| n as f32);
    let scale = (w / sw).min(h / sh);
    let (x, y) = (sw * scale, sh * scale);
    [(w - x) * 0.5, (h - y) * 0.5, x, y, w, h]
}

/// The pixels to draw the light in for a screen of `size`.
pub fn canvas(size: [u32; 2]) -> [u32; 2] {
    let longest = size[0].max(size[1]).max(1);
    if longest <= LARGEST {
        return size;
    }
    size.map(|n| (u64::from(n) * u64::from(LARGEST)).div_ceil(longest.into()) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::MotionLevel;
    use effects_core::wallpaper::Light;
    use effects_core::wallpaper::motion::{MotionClock, motion_uniforms};

    fn at(scene: MotionScene, minute: u16, width: u32) -> [f32; UNIFORM_FLOATS] {
        let clock = MotionClock::sample(None, 5.0, MotionLevel::Natural, 1, true);
        let artwork = artwork([1920, 1080], [width, 2160]);
        motion_uniforms(artwork, scene, Light::at(minute), 5.0, &clock, false)
    }

    #[test]
    fn a_scene_draws_its_own_lights_when_they_are_on() {
        const NIGHT: u16 = 1400;
        const NOON: u16 = 720;
        use MotionScene::*;
        for (scene, minute, width, expected) in [
            (AuroraFjord, NIGHT, 3840, vec![AIR, AURORA, WATER]),
            (AuroraFjord, NOON, 3840, vec![AIR]),
            (AlpineVillage, NIGHT, 3840, vec![AIR, COZY, SNOW]),
            (PineValley, NIGHT, 3840, vec![AIR, COZY, WATER]),
            (LanternBridge, NIGHT, 5120, vec![AIR, COZY, SNOW]),
            (LanternBridge, NOON, 3840, vec![AIR, COZY]),
        ] {
            let drawn = strips(&at(scene, minute, width), 1.0);
            let shaders: Vec<_> = drawn.iter().map(|s| s.shaders).collect();
            assert_eq!(shaders, expected, "{scene:?} at {minute}");
            assert!(drawn.iter().all(|s| !s.dimmed));
        }
        let wide = strips(&at(LanternBridge, NIGHT, 5120), 0.0);
        assert_eq!((wide.len(), wide[1].instances), (2, 18));

        let uniforms = at(PineValley, NIGHT, 3840);
        assert!(strips(&uniforms, 0.5)[2].dimmed);
        assert_eq!(dimmed(uniforms, 0.5)[7], uniforms[7] / 2.0);
    }

    #[test]
    fn a_screen_shows_the_middle_of_the_drawing() {
        assert_eq!(
            artwork([1920, 1080], [3840, 2160]),
            [0.0, 0.0, 3840.0, 2160.0, 3840.0, 2160.0]
        );
        assert_eq!(
            artwork([1000, 1000], [3840, 2160]),
            [840.0, 0.0, 2160.0, 2160.0, 3840.0, 2160.0]
        );
        for (size, drawn) in [
            ([1000, 700], [1000, 700]),
            ([3840, 2160], [1152, 648]),
            ([1440, 3440], [483, 1152]),
        ] {
            assert_eq!(canvas(size), drawn);
        }
    }
}
