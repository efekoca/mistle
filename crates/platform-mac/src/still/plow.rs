//! Follow the bed and the moving snow separately, with no flakes landing during a pass.

use super::*;
use crate::snow::Buffer;
use effects_core::plow::BLADE_RUNOUT;
use effects_render::{COLS, HEIGHT_BYTES, SLOTS};
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLBlitCommandEncoder, MTLBuffer, MTLCommandEncoder, MTLResourceOptions};

const FIXED: u32 = 256;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Grain {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    radius: f32,
    mass: f32,
    lateral: f32,
    age: f32,
}

#[repr(C)]
struct Load {
    grains: [Grain; 256],
    taken: u32,
    spilled: u32,
    pending: u32,
    serial: u32,
}

const _: () = assert!(size_of::<Load>() == 8208);

impl Load {
    fn live(&self) -> impl Iterator<Item = &Grain> {
        self.grains.iter().filter(|g| g.mass != 0.0)
    }
}

#[repr(C)]
struct Frame {
    heights: [u32; SLOTS * COLS],
    load: Load,
}

#[derive(Default)]
struct Mass {
    taken: u32,
    spilled: u32,
    pending: u32,
    moving: i64,
}

impl Mass {
    /// Only the first two counters are monotone. A new grain can consume an earlier remainder.
    fn advance(&mut self, load: &Load) -> u32 {
        let mut moving = 0;
        for g in load.live() {
            assert!(
                g.mass > 0.0 && g.mass <= load.taken as f32 && g.mass.fract() == 0.0,
                "{g:?}"
            );
            assert!(
                g.radius > 0.0 && g.radius.is_finite() && g.y >= 0.0,
                "{g:?}"
            );
            assert!(
                [g.x, g.y, g.vx, g.vy, g.lateral, g.age]
                    .into_iter()
                    .all(f32::is_finite),
                "{g:?}"
            );
            moving += g.mass as i64;
        }
        let taken = load
            .taken
            .checked_sub(self.taken)
            .expect("pickup counter went backwards");
        let spilled = load
            .spilled
            .checked_sub(self.spilled)
            .expect("spill counter went backwards");
        let pending = i64::from(load.pending) - i64::from(self.pending);
        assert_eq!(
            i64::from(taken),
            moving - self.moving + i64::from(spilled) + pending,
            "frame pickup {taken}, spill {spilled}, change in remainder {pending}"
        );
        assert_eq!(
            i64::from(load.taken),
            moving + i64::from(load.spilled) + i64::from(load.pending)
        );
        *self = Self {
            taken: load.taken,
            spilled: load.spilled,
            pending: load.pending,
            moving,
        };
        taken
    }
}

struct Readback(Buffer);

impl Readback {
    fn new(device: &ProtocolObject<dyn MTLDevice>) -> Self {
        Self(
            device
                .newBufferWithLength_options(
                    size_of::<Frame>(),
                    MTLResourceOptions::StorageModeShared,
                )
                .unwrap(),
        )
    }

    fn finish(&mut self, queue: &ProtocolObject<dyn MTLCommandQueue>, scene: &Scene) -> &Frame {
        let state = scene.plow_state();
        assert_eq!(state.length(), size_of::<Load>());
        let done = queue.commandBuffer().unwrap();
        let blit = done.blitCommandEncoder().unwrap();
        unsafe {
            blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                &scene.piles(),
                0,
                &self.0,
                0,
                HEIGHT_BYTES,
            );
            blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                &state,
                0,
                &self.0,
                HEIGHT_BYTES,
                size_of::<Load>(),
            );
        }
        blit.endEncoding();
        done.commit();
        done.waitUntilCompleted();
        // Both copies are complete, all fields are 32-bit words, and the next blit
        // requires an exclusive borrow of the shared buffer.
        unsafe { self.0.contents().cast::<Frame>().as_ref() }
    }
}

fn seed<T>(device: &ProtocolObject<dyn MTLDevice>, data: &T) -> Buffer {
    unsafe {
        device.newBufferWithBytes_length_options(
            std::ptr::NonNull::from(data).cast(),
            size_of::<T>(),
            MTLResourceOptions::StorageModeShared,
        )
    }
    .unwrap()
}

fn packed_bed(heights: &[u32], depth: f32) -> f32 {
    let expected = (depth * 0.23).min(2.2);
    let mean = heights.iter().sum::<u32>() as f32 / heights.len() as f32 / FIXED as f32;
    assert!(
        (mean - expected).abs() < 0.25 * expected,
        "bed {mean} pt after cutting {depth} pt"
    );
    assert!(
        heights
            .iter()
            .all(|&h| h > 0 && (h as f32) < 0.5 * depth * FIXED as f32)
    );
    mean
}

struct Pass {
    bed: f32,
    vx: f32,
}

fn pass(width: usize, fps: usize, slot: usize, depth: u32, speed: usize) -> Pass {
    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let size = CGSize::new(width as f64 * SCALE, 240.0 * SCALE);
    let target = Target::new(&device, size, SCALE);
    let mut snow = Snow::new(width as f32, 240.0, DENSITIES[1].1, fps as f32);
    snow.set_power_scale(0.0);
    let scene = Scene::new(&device, &queue, snow.params());

    // Three visible piles share x coordinates, even beyond 2048 pt on a wide floor.
    let x = width as f64 - 720.5;
    let dock = Rect::new(x, 140.0, 684.0, 60.0);
    let window = Window {
        frame: Rect::new(x, 50.0, dock.width, 70.0),
        ..WINDOW
    };
    snow.set_dock(Some(dock));
    snow.step(&[window], &[]);
    let col_w = (width as f32 / COLS as f32).max(2.0);
    let mut initial = [0u32; SLOTS * COLS];
    for (s, n) in [(0, width.div_ceil(2).min(COLS)), (1, 342), (DOCK, 342)] {
        for c in 0..n {
            // Stay at the angle of repose at both ends so unplowed piles are bitwise stable.
            let ramp = (c + 1).min(n - c) as u32 * FIXED / 2;
            initial[s * COLS + c] = (depth * FIXED).min(ramp);
        }
    }
    let seed = seed(&device, &initial);
    let copies = [0, 1, DOCK].map(|s| (seed.clone(), s, s));
    let mut readback = Readback::new(&device);
    let mut mass = Mass::default();
    let begin = slot * COLS;
    let end = begin + COLS;
    let original = &initial[begin..end];
    let initial_mass = original.iter().sum::<u32>();
    let (origin, step, y) = if slot == DOCK {
        (x as f32, 2.0, dock.y)
    } else {
        (0.0, col_w, 240.0)
    };
    let column = |at: f32| ((at - origin) / step) as usize;
    let center = |c: usize| origin + (c as f32 + 0.5) * step;
    // Both speeds and frame rates end at exactly the same blade position.
    let frames = 280 * fps / speed;
    assert_eq!(frames * speed, 280 * fps);
    let tip = |i: usize| x as f32 + 112.0 + (speed * i) as f32 / fps as f32;
    let mut next = (0..COLS).find(|&c| center(c) >= tip(0)).unwrap();
    let mut result = Pass { bed: 0.0, vx: 0.0 };
    let mut rising = false;
    let mut falling = false;
    let mut momentum = 0.0;
    let mut weight = 0.0;
    for i in 1..=frames {
        let to = tip(i);
        snow.set_plow(Some([tip(i - 1), to]), slot == DOCK);
        let p = snow.step(&[window], &[]);
        assert_eq!((p.count, p.debris), (0, 0));
        let incoming = if i == 1 { &copies[..] } else { &[] };
        assert!(target.present(|texture| scene.render(&queue, texture, p, incoming)));
        let Frame { heights, load } = readback.finish(&queue, &scene);
        let taken = mass.advance(load);
        assert_eq!(scene.scooped(), 0);
        assert!(heights[..begin] == initial[..begin] && heights[end..] == initial[end..]);
        let h = &heights[begin..end];
        assert_eq!(
            h.iter().sum::<u32>() + load.taken,
            initial_mass,
            "frame {i}"
        );
        // Only newly crossed centres supply the blade. Some 60 fps frames
        // on the wide floor cross no column centre at all.
        let mut cut = 0;
        while center(next) < to {
            assert!(
                depth == 0 || h[next] < original[next],
                "missed column {next}"
            );
            cut += original[next] - h[next];
            next += 1;
        }
        assert_eq!(taken, cut, "frame {i}, blade at {to}");
        assert!(
            h[next..] == original[next..],
            "snow stored ahead of the blade at {to}"
        );

        if depth > 0 && i > frames / 2 {
            assert!(
                mass.moving > 0,
                "empty load at {to}, slot {slot}, {fps} fps"
            );
            for g in load.live() {
                momentum += g.mass * g.vx;
                weight += g.mass;
                rising |= g.vy > 1.0;
                falling |= g.vy < -1.0;
            }
        }
        if i != frames / 2 && i != frames {
            continue;
        }
        let (width_px, bgra) = target.front_pixels();
        let image = Image {
            width: width_px,
            bgra,
        };
        if depth == 0 {
            assert!(image.bgra.iter().all(|&v| v == 0));
            continue;
        }
        assert_eq!(h[column(tip(0) - 30.0)], depth * FIXED);
        let swept = &h[column(tip(0) + 20.0)..column(to - 16.0)];
        result.bed = packed_bed(swept, depth as f32);

        // No vehicle pose is installed. Check actual grain centres above the
        // untouched snow, where the static surface alone cannot colour a pixel.
        let visible = load
            .live()
            .filter(|g| {
                (g.x - to).abs() < 60.0
                    && g.y > depth as f32 + 1.0
                    && f64::from(g.y) < y
                    && image.pixel(f64::from(g.x), y - f64::from(g.y))[3] > 180
            })
            .count();
        assert!(
            visible > 1,
            "missing moving snow at {to}, slot {slot}, {fps} fps"
        );
        if i == frames && depth == 10 {
            let name = format!("plow_{width}_{slot}_{fps}");
            if fps == 30 {
                image.save(&format!("{name}_{speed}"));
            } else {
                image.save(&name);
            }
        }
    }
    if depth > 0 {
        assert!(mass.spilled > 0, "no sideways spill in 280 pt");
        assert!(
            rising && falling,
            "missing vertical motion, {fps} fps, slot {slot}"
        );
        result.vx = momentum / weight;
        assert!(
            result.vx > speed as f32 * 0.25,
            "bank velocity {} pt/s",
            result.vx
        );
    }
    result
}

fn compare_passes(depth: u32) {
    for (width, slot, speed) in [(800, 0, 120), (4096, 0, 175), (800, DOCK, 120)] {
        let low = pass(width, 15, slot, depth, speed);
        let high = pass(width, 60, slot, depth, speed);
        assert!((low.bed - high.bed).abs() < 0.5);
        assert!(
            (low.vx - high.vx).abs() < 0.25 * speed as f32,
            "15 fps {} vs 60 fps {} pt/s, width {width}, slot {slot}",
            low.vx,
            high.vx
        );
    }
}

#[test]
fn the_blade_carries_snow_and_conserves_mass_at_both_frame_rates() {
    compare_passes(10);
}

#[test]
fn a_light_dusting_builds_a_bank_too() {
    compare_passes(2);
}

#[test]
fn a_faster_blade_transfers_more_horizontal_momentum_per_unit_mass() {
    let slow = pass(800, 30, 0, 10, 120);
    let fast = pass(800, 30, 0, 10, 175);
    assert!((slow.bed - fast.bed).abs() < 0.5);
    assert!(
        fast.vx > slow.vx + 10.0,
        "slow {} vs fast {} pt/s",
        slow.vx,
        fast.vx
    );
}

#[test]
fn a_glancing_collision_transfers_momentum_and_resists_slip_in_free_fall() {
    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let target = Target::new(&device, CGSize::new(256.0 * SCALE, 64.0 * SCALE), SCALE);
    let mut snow = Snow::new(256.0, 64.0, DENSITIES[1].1, 60.0);
    snow.set_power_scale(0.0);
    let scene = Scene::new(&device, &queue, snow.params());
    let mut readback = Readback::new(&device);

    // Start a pass so that the next step continues with our initial conditions.
    snow.set_plow(Some([0.0, 2.0]), false);
    let p = snow.step(&[], &[]);
    assert!(target.present(|texture| scene.render(&queue, texture, p, &[])));
    let mut mass = Mass::default();
    assert_eq!(mass.advance(&readback.finish(&queue, &scene).load), 0);

    // Two identical incoming grains, only one with a neighbour sliding past it.
    // All three are clear of the blade and floor during the collision.
    let free = Grain {
        x: 64.0,
        y: 20.0,
        vx: 60.0,
        radius: 2.0,
        mass: 1608.0,
        ..Grain::default()
    };
    let mut load = Load {
        grains: [Grain::default(); 256],
        taken: 3 * free.mass as u32,
        spilled: 0,
        pending: 0,
        serial: 3,
    };
    load.grains[0] = free;
    load.grains[1] = Grain { x: 96.0, ..free };
    load.grains[2] = Grain {
        x: 100.0,
        vx: 0.0,
        vy: 12.0,
        ..free
    };
    mass.advance(&load);
    let commands = queue.commandBuffer().unwrap();
    let blit = commands.blitCommandEncoder().unwrap();
    unsafe {
        blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
            &seed(&device, &load),
            0,
            &scene.plow_state(),
            0,
            size_of::<Load>(),
        );
    }
    blit.endEncoding();
    commands.commit();

    for i in 1..=15 {
        let x = 2.0 * i as f32;
        snow.set_plow(Some([x, x + 2.0]), false);
        let p = snow.step(&[], &[]);
        assert!(target.present(|texture| scene.render(&queue, texture, p, &[])));
        let load = &readback.finish(&queue, &scene).load;
        assert_eq!(mass.advance(load), 0);
        assert_eq!(load.live().count(), 3);
        let [control, incoming, struck, ..] = &load.grains;
        if i == 1 {
            assert!(control.x > free.x && control.y < free.y && control.vy < 0.0);
            assert!(incoming.vx < control.vx && struck.vx > 0.0);
            assert!((incoming.vx + struck.vx - control.vx).abs() < 1.0);
            let spacing = (struck.x - incoming.x).hypot(struck.y - incoming.y);
            assert!(spacing >= incoming.radius + struck.radius - 0.1);
            // Friction drags the incoming grain upwards relative to the control.
            assert!(incoming.vy > control.vy + 1.0 && (struck.vy - incoming.vy).abs() < 12.0);
        }
        assert!(load.live().all(|g| g.y >= g.radius - 0.1));
        if i == 15 {
            assert!((control.y - control.radius).abs() < 0.25 && control.vy.abs() < 1.0);
        }
    }
}

#[test]
fn an_empty_floor_or_dock_stays_empty() {
    for slot in [0, DOCK] {
        pass(800, 15, slot, 0, 120);
    }
}

#[test]
fn reduce_motion_limits_launch_speed_and_a_cancelled_load_cannot_reappear() {
    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let target = Target::new(&device, CGSize::new(256.0 * SCALE, 96.0 * SCALE), SCALE);
    let mut snow = Snow::new(256.0, 96.0, DENSITIES[1].1, 60.0);
    snow.set_power_scale(0.0);
    let scene = Scene::new(&device, &queue, snow.params());
    let mut readback = Readback::new(&device);
    let mut cut = None;
    for reduced in [false, true] {
        snow.set_reduce_motion(reduced);
        let copies = [(seed(&device, &[8 * FIXED; COLS]), 0, 0)];
        let mut peak = 0.0_f32;
        let mut mass = Mass::default();
        for i in 0..48 {
            let x = i as f32 * 2.0;
            snow.set_plow(Some([x, x + 2.0]), false);
            let p = snow.step(&[], &[]);
            let incoming = if i == 0 { &copies[..] } else { &[] };
            assert!(target.present(|texture| scene.render(&queue, texture, p, incoming)));
            let load = &readback.finish(&queue, &scene).load;
            mass.advance(load);
            peak = load.live().map(|g| g.vy).fold(peak, f32::max);
        }
        assert!(mass.moving > 0);
        if reduced {
            assert_eq!(cut, Some(mass.taken));
            assert!(peak < 70.0, "unexpected spray at {peak} pt/s");
        } else {
            cut = Some(mass.taken);
            assert!(peak > 150.0, "no fine spray at {peak} pt/s");
        }

        // Interrupt a loaded blade. The next pass even starts at the same x.
        snow.set_plow(None, false);
        let empty = [(seed(&device, &[0u32; COLS]), 0, 0)];
        let p = snow.step(&[], &[]);
        assert!(target.present(|texture| scene.render(&queue, texture, p, &empty)));
        snow.set_plow(Some([96.0, 98.0]), false);
        let p = snow.step(&[], &[]);
        assert!(target.present(|texture| scene.render(&queue, texture, p, &[])));
        let load = &readback.finish(&queue, &scene).load;
        assert_eq!(Mass::default().advance(load), 0);
        assert!(target.front_pixels().1.iter().all(|&v| v == 0));
    }
}

#[test]
fn a_small_load_and_a_full_bank_run_off_without_a_last_column_spike() {
    // The last 2 pt column is only half visible. Its centre is exactly at the end of the sweep.
    const RIGHT: usize = 255;
    const N: usize = RIGHT.div_ceil(2);
    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let size = CGSize::new(RIGHT as f64 * SCALE, 144.0 * SCALE);
    let target = Target::new(&device, size, SCALE);
    let mut readback = Readback::new(&device);
    for (slot, fps) in [(0, 15), (DOCK, 60), (0, 60), (DOCK, 15)] {
        for (start, depth) in [(RIGHT - 40, 2), (0, 10)] {
            let mut snow = Snow::new(RIGHT as f32, 144.0, DENSITIES[1].1, fps as f32);
            snow.set_power_scale(0.0);
            if slot == DOCK {
                snow.set_dock(Some(Rect::new(0.0, 96.0, RIGHT as f64, 48.0)));
            }
            snow.step(&[], &[]);
            let scene = Scene::new(&device, &queue, snow.params());
            let copies = [(seed(&device, &[depth * FIXED; COLS]), 0, slot)];
            let mut mass = Mass::default();
            let mut bed = depth * FIXED * N as u32;
            let mut last = depth * FIXED;
            for x in (start..RIGHT).step_by(120 / fps) {
                let to = (x + 120 / fps).min(RIGHT);
                snow.set_plow(Some([x as f32, to as f32]), slot == DOCK);
                let p = snow.step(&[], &[]);
                let incoming = if x == start { &copies[..] } else { &[] };
                assert!(target.present(|texture| scene.render(&queue, texture, p, incoming)));
                let Frame { heights, load } = readback.finish(&queue, &scene);
                let taken = mass.advance(load);
                let h = &heights[slot * COLS..][..N];
                let total = h.iter().sum::<u32>();
                if slot == DOCK {
                    // An untapered Dock also sheds snow naturally at both ends.
                    assert!(total + taken <= bed);
                } else {
                    assert_eq!(total + taken, bed);
                }
                bed = total;
                assert!(h.iter().all(|&v| v <= depth * FIXED), "spike at {to}");
                if to == RIGHT {
                    assert!(
                        taken > 0 && 2 * h[N - 1] < last,
                        "last half column: {last} -> {}",
                        h[N - 1]
                    );
                    assert!(h[start / 2..].iter().all(|&v| v < depth * FIXED / 2));
                    assert_eq!(load.pending, 0);
                    if depth == 10 {
                        assert!(
                            mass.moving > 0,
                            "load vanished before the curved lip exited"
                        );
                    }
                }
                last = h[N - 1];
            }
            let end = RIGHT + BLADE_RUNOUT as usize;
            for x in (RIGHT..end).step_by(120 / fps) {
                let to = (x + 120 / fps).min(end);
                snow.set_plow(Some([x as f32, to as f32]), slot == DOCK);
                let p = snow.step(&[], &[]);
                assert_eq!(p.plow_slot, slot as u32);
                assert!(target.present(|texture| scene.render(&queue, texture, p, &[])));
                let load = &readback.finish(&queue, &scene).load;
                assert_eq!(mass.advance(load), 0, "last column was cut twice");
            }
            assert_eq!(mass.spilled, mass.taken, "snow stranded at the edge");
        }
    }
}

#[test]
fn an_overlapping_ball_only_gets_its_own_snow_as_the_blade_crosses_the_edge() {
    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let target = Target::new(&device, CGSize::new(256.0 * SCALE, 64.0 * SCALE), SCALE);
    let mut snow = Snow::new(256.0, 64.0, DENSITIES[1].1, 15.0);
    snow.set_power_scale(0.0);
    let scene = Scene::new(&device, &queue, snow.params());
    let seed = seed(&device, &[10 * FIXED; COLS]);
    snow.set_objects(std::iter::empty(), Some([236.0, 248.0]));
    snow.set_plow(Some([246.0, 257.0]), false);
    let p = snow.step(&[], &[]);
    assert!(target.present(|texture| scene.render(&queue, texture, p, &[(seed, 0, 0)])));
    let mut readback = Readback::new(&device);
    let Frame { heights, load } = readback.finish(&queue, &scene);
    let taken = Mass::default().advance(load);
    let scooped = scene.scooped();
    assert_eq!(effects_render::scooped_area(scooped), 12.0 * 8.5);
    let h = &heights[..128];
    assert_eq!(h.iter().sum::<u32>() + scooped + taken, 128 * 10 * FIXED);
    // Only x=247 is shared. The blade cuts the ball's 1.5 pt remnant there.
    packed_bed(&h[123..124], 1.5);
    packed_bed(&h[124..], 10.0);
    let (width, bgra) = target.front_pixels();
    let image = Image { width, bgra };
    assert_eq!(pile_on(&image, 64.0, 0.0, 10.0), 10.0, "no wrap");
    assert_eq!(pile_on(&image, 64.0, 239.0, 243.0), 1.5);
    // The curved face is still in the image at x=257. Check the visible
    // bed after it exits and verify the second frame took no extra snow.
    snow.set_objects(std::iter::empty(), None);
    snow.set_plow(Some([257.0, 256.0 + BLADE_RUNOUT]), false);
    let p = snow.step(&[], &[]);
    assert!(target.present(|texture| scene.render(&queue, texture, p, &[])));
    let load = &readback.finish(&queue, &scene).load;
    assert_eq!((load.taken, load.spilled), (taken, taken));
    let (width, bgra) = target.front_pixels();
    let image = Image { width, bgra };
    assert!((1.5..3.0).contains(&pile_on(&image, 64.0, 250.0, 256.0)));
}
