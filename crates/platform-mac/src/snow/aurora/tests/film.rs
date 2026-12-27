use std::io::Write;

use effects_core::MotionLevel;
use effects_core::wallpaper::motion::{MotionClock, motion_uniforms};
use effects_core::wallpaper::skein::{Sky, Watch};
use effects_core::wallpaper::{Light, MotionScene, SCENES};

use super::Canvas;

/// Raw BGRA frames of the motion layer at 15 fps, 1152 pixels wide, to lay over the wallpaper.
/// One file per scene and hour, about 3 MB a frame: `<scene>-<hour>.raw`.
#[test]
#[ignore]
fn scene_film() {
    let var = |key: &str, default: &str| std::env::var(key).unwrap_or(default.into());
    let folder = std::path::PathBuf::from(var("MISTLE_SCENE_FRAMES", "."));
    let number = |key: &str, default: &str| var(key, default).parse::<f64>().unwrap();
    let (seconds, from, every) = (
        number("MISTLE_SCENE_SECONDS", "1"),
        number("MISTLE_SCENE_FROM", "10"),
        number("MISTLE_SCENE_STEP", "0.06666667"),
    );
    let frames = (seconds / every).round();
    assert!((1. ..=3600.).contains(&frames), "{frames} frames");
    let (only, hours) = (
        var("MISTLE_SCENE", ""),
        var("MISTLE_SCENE_HOURS", "day dusk night"),
    );
    let details = var("MISTLE_SCENE_DETAILS", "") == "1";
    let (w, h) = match var("MISTLE_SCENE_SHAPE", "16x9").as_str() {
        "21x9" => (5120.0, 2160.0),
        "16x10" => (3840.0, 2400.0),
        _ => (3840.0, 2160.0),
    };
    let canvas = Canvas::new(1152, (1152.0 * h / w) as usize);
    for id in SCENES.into_iter().filter(|id| id.contains(&only)) {
        let scene = MotionScene::from_id(id).unwrap();
        for hour in hours.split(' ') {
            let light = Light::at(match hour {
                "dawn" => 480,
                "day" => 780,
                "dusk" => 1200,
                _ => 0,
            });
            let mut file = std::fs::File::create(folder.join(format!("{id}-{hour}.raw"))).unwrap();
            let mut clock = None;
            for frame in 0..frames as usize {
                let now = from + frame as f64 * every;
                let next = MotionClock {
                    arrival: number("MISTLE_SCENE_AIR", "1"),
                    ..MotionClock::sample(clock, now, MotionLevel::Natural, 1, details)
                };
                let artwork = [0.0, 0.0, w, h, w, h];
                let params = motion_uniforms(artwork, scene, light, now, &next, false);
                file.write_all(&canvas.draw_mix(params, next.detail_mix as f32))
                    .unwrap();
                clock = Some(next);
            }
        }
    }
}

/// One flight of the geese as raw BGRA strips at 30 fps for a screen of `MISTLE_SKEIN_SIZE`.
/// `skein-<flight>-<top>-<height>.raw`
#[test]
#[ignore]
fn skein_film() {
    let var = |key: &str, default: &str| std::env::var(key).unwrap_or(default.into());
    let folder = std::path::PathBuf::from(var("MISTLE_SCENE_FRAMES", "."));
    let size = var("MISTLE_SKEIN_SIZE", "3024x1890");
    let (w, h) = size.split_once('x').unwrap();
    let screen = [w.parse::<f32>().unwrap(), h.parse::<f32>().unwrap()];
    let step = std::env::var("MISTLE_SKEIN_STEP").map_or(1.0 / 30.0, |s| s.parse::<f64>().unwrap());
    assert!(
        step >= 1.0 / 30.0,
        "the geese have no more than 30 frames a second"
    );
    let daylight: f32 = var("MISTLE_SKEIN_DAYLIGHT", "1").parse().unwrap();
    let artwork = [0.0, 0.0, 3840.0, 2400.0, 3840.0, 2400.0];
    for number in var("MISTLE_SKEIN", "0 1 2 3").split(' ') {
        let number: u64 = number.parse().unwrap();
        let mut now = number as f64 * 240.0;
        let mut watch = Watch::default();
        let mut film = None;
        loop {
            let (strip, params) = match watch.look(now, artwork, screen, daylight, false) {
                Sky::Empty => break,
                Sky::Unchanged => unreachable!(),
                Sky::Frame(strip, params) => (strip, params),
            };
            let (canvas, file) = film.get_or_insert_with(|| {
                let name = format!("skein-{number}-{}-{}.raw", strip.top, strip.height);
                (
                    Canvas::new(screen[0] as usize, strip.height as usize),
                    std::fs::File::create(folder.join(name)).unwrap(),
                )
            });
            assert!(canvas.target.present_if(|tex| canvas.scene.draw_skein(
                &canvas.queue,
                tex,
                params,
                || true
            )));
            file.write_all(&canvas.pixels()).unwrap();
            now += step;
        }
    }
}
