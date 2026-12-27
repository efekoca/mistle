//! The sky while snowfall is switched off and on, and under automatic weather.

use std::io::Write;

use effects_core::weather::{Automatic, Chosen, Weather};

use super::*;

const FPS: f32 = 30.0;

struct Sky {
    queue: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn MTLCommandQueue>>,
    target: Target,
    scene: Scene,
    snow: Snow,
}

fn chosen(snowfall: bool, preview: bool) -> Weather {
    let chosen = Chosen {
        density: 2,
        snowfall,
        preview,
        ..Chosen::DEFAULT
    };
    chosen.at(0.0, 1.0)
}

impl Sky {
    fn new(width: f32, height: f32) -> Self {
        let device = MTLCreateSystemDefaultDevice().expect("Metal device");
        let size = CGSize::new(f64::from(width) * SCALE, f64::from(height) * SCALE);
        Self {
            queue: device.newCommandQueue().expect("command queue"),
            target: Target::new(&device, size, SCALE),
            scene: Scene::new(&device),
            snow: Snow::new(width, height, DENSITIES[2].1, FPS),
        }
    }

    fn run(&mut self, frames: usize) {
        for _ in 0..frames {
            let params = self.snow.step(&[], &[]);
            assert!(
                self.target
                    .present(|tex| self.scene.render(&self.queue, tex, params, &[]))
            );
            let done = self.queue.commandBuffer().expect("command buffer");
            done.commit();
            done.waitUntilCompleted();
        }
    }

    fn frame(&mut self) -> Vec<u8> {
        self.run(1);
        self.target.front_pixels().1
    }

    /// The flakes' summed opacity in the upper and the lower half of the air above the pile, five
    /// frames on.
    fn light(&mut self) -> [f64; 2] {
        self.run(4);
        let row = (WIDTH as f64 * SCALE) as usize * 4;
        let half = ((HEIGHT as f64 - 30.0) * SCALE / 2.0) as usize * row;
        let frame = self.frame();
        [&frame[..half], &frame[half..2 * half]].map(|half| {
            let sum: u64 = half.chunks_exact(4).map(|px| u64::from(px[3])).sum();
            sum as f64
        })
    }

    /// The light each second, as shares of `steady`. It never changes by more than `jump` of the
    /// whole in five frames.
    fn watch(&mut self, steady: [f64; 2], seconds: usize, jump: f64) -> Vec<[f64; 2]> {
        let whole = |light: [f64; 2]| (light[0] + light[1]) / (steady[0] + steady[1]);
        let mut last = self.light();
        (0..seconds)
            .map(|_| {
                for _ in 0..6 {
                    let light = self.light();
                    let change = (whole(light) - whole(last)).abs();
                    assert!(change < jump, "{change:.3} of the snow in five frames");
                    last = light;
                }
                [last[0] / steady[0], last[1] / steady[1]]
            })
            .collect()
    }
}

/// A sky long past its first minute, when every kind of flake has taken its place.
fn settled() -> (Sky, [f64; 2]) {
    let mut sky = Sky::new(WIDTH, HEIGHT);
    sky.run(75 * FPS as usize);
    let lights: [_; 6] = std::array::from_fn(|_| {
        sky.run(20);
        sky.light()
    });
    let steady = [0, 1].map(|half| lights.iter().map(|l| l[half]).sum::<f64>() / 6.0);
    (sky, steady)
}

#[test]
fn snow_stops_and_starts_from_above_without_a_jump() {
    let (mut sky, steady) = settled();
    sky.snow.follow(&chosen(false, false));
    let off = sky.watch(steady, 45, 0.06);
    println!("off {off:.2?}");
    assert!(off[2][0] > 0.6 && off[2][1] > 0.75, "{:?}", off[2]);
    assert!(off[11][0] < off[11][1] - 0.2, "{:?}", off[11]);
    assert!(off[44][0] + off[44][1] < 0.01, "{:?}", off[44]);
    sky.snow.follow(&chosen(true, false));
    let on = sky.watch(steady, 45, 0.06);
    println!("on {on:.2?}");
    assert!(on[4][0] > 0.05 && on[4][1] < 0.02, "{:?}", on[4]);
    assert!(on.iter().flatten().all(|&share| share < 1.3), "a wave");
    assert!(on[30..].iter().flatten().all(|&share| share > 0.7));
}

#[test]
fn a_preview_fades_a_whole_sky_in_and_out() {
    let (mut sky, steady) = settled();
    for (on, wanted) in [(false, 0.0), (true, 1.0)] {
        sky.snow.follow(&chosen(on, true));
        let shown = sky.watch(steady, 2, 0.5);
        for share in shown[1] {
            assert!((share - wanted).abs() < 0.5, "{share:.3} of the snow");
        }
    }
}

#[test]
fn a_preview_fills_a_sky_that_is_still_filling_from_above() {
    let previewed = |seconds: usize| {
        let mut sky = Sky::new(WIDTH, HEIGHT);
        sky.snow.follow(&chosen(false, true));
        sky.run(45);
        sky.snow.follow(&chosen(false, false));
        sky.snow.follow(&chosen(true, false));
        sky.run(seconds * FPS as usize);
        sky.snow.follow(&chosen(true, true));
        sky.run(50);
        sky.light()[1]
    };
    let whole = previewed(0);
    // While the density still rises, and once it has but the first flakes are on their way down.
    for seconds in [7, 10] {
        let share = previewed(seconds) / whole;
        assert!((0.7..1.4).contains(&share), "{seconds} s: {share:.3}");
    }
}

/// Raw frames for a preview: snowfall off and on in real time, then an hour of automatic weather
/// in 40 seconds.
#[test]
#[ignore]
fn weather_film() {
    let path = std::env::var_os("MISTLE_WEATHER_FRAMES").expect("MISTLE_WEATHER_FRAMES");
    let mut file = std::fs::File::create(path).unwrap();
    let mut sky = Sky::new(1440.0, 810.0);
    for _ in 0..300 {
        sky.frame();
    }
    for frame in 0..86 * FPS as usize {
        match frame {
            60 => sky.snow.follow(&chosen(false, false)),
            1320 => sky.snow.follow(&chosen(true, false)),
            _ => {}
        }
        file.write_all(&sky.frame()).unwrap();
    }
    let weather = Automatic::new(0.0, 11);
    for frame in 0..1200 {
        sky.snow.follow(&weather.at(f64::from(frame) * 3.0));
        file.write_all(&sky.frame()).unwrap();
    }
}
