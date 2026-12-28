//! Renders the snow scene without a window and checks the image. Each still is also written to
//! `target/stills/<name>.bmp`, composited over a dark backdrop the way the compositor blends.

use effects_core::objects::{Ball, Desk, Saved};
use effects_core::screens::Snapshot;
use effects_core::{DEFAULT_WIND, DENSITIES, Rect, WINDS, Window};
use effects_render::piles::Ledger;
use effects_render::{DOCK, Params, Snow};
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLCommandBuffer, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice};

use crate::overlay::Target;
use crate::snow::Scene;

mod dock_edge;
mod object_window;
mod panel;
mod plow;
mod soft_ball;
mod weather;
mod window_edge;
mod window_snow;

const WIDTH: f32 = 800.0;
const HEIGHT: f32 = 500.0;
const SCALE: f64 = 2.0;
/// Seconds of simulation at 30 fps.
const SECONDS: usize = 40;

/// BGRA, premultiplied in encoded space. Point queries assume `SCALE` pixels per point.
struct Image {
    width: usize,
    bgra: Vec<u8>,
}

impl Image {
    fn pixel(&self, x: f64, y: f64) -> [u8; 4] {
        let at = ((y * SCALE) as usize * self.width + (x * SCALE) as usize) * 4;
        self.bgra[at..at + 4].try_into().unwrap()
    }

    /// Pixels of the region whose alpha is at least `alpha`.
    fn covered(&self, r: Rect, alpha: u8) -> usize {
        let mut n = 0;
        for y in (r.y * SCALE) as usize..((r.y + r.height) * SCALE) as usize {
            for x in (r.x * SCALE) as usize..((r.x + r.width) * SCALE) as usize {
                n += usize::from(self.bgra[(y * self.width + x) * 4 + 3] >= alpha);
            }
        }
        n
    }

    /// Encoded colour over alpha, averaged over the channels, and alpha; both 0 to 1.
    fn at(&self, x: f64, y: f64) -> (f64, f64) {
        let [b, g, r, a] = self.pixel(x, y).map(|v| f64::from(v) / 255.0);
        ((r + g + b) / 3.0 / a.max(1e-9) * f64::from(a > 0.0), a)
    }

    /// Encoded brightness of the pixel over a grey `backdrop`, 0 to 1.
    fn over(&self, x: f64, y: f64, backdrop: f64) -> f64 {
        let (c, a) = self.at(x, y);
        c * a + backdrop * (1.0 - a)
    }

    /// The first point from `from` down to `to` at `x` where the image is nearly opaque.
    fn opaque_from(&self, x: f64, from: f64, to: f64) -> Option<f64> {
        (0..((to - from) * SCALE) as usize)
            .map(|i| from + i as f64 / SCALE)
            .find(|&y| self.pixel(x, y)[3] >= 240)
    }

    fn save(&self, name: &str) {
        self.save_on(name, 40.0);
    }

    /// Writes the image composited over a grey `backdrop`, 0 to 255.
    fn save_on(&self, name: &str, backdrop: f64) {
        self.save_over(name, |_, _| backdrop);
    }

    /// Like `save_on`, over the grey at each point.
    fn save_over(&self, name: &str, backdrop: impl Fn(f64, f64) -> f64) {
        let height = self.bgra.len() / 4 / self.width;
        let row = (self.width * 3).next_multiple_of(4);
        let size = 54 + row * height;
        let mut bmp = Vec::with_capacity(size);
        bmp.extend_from_slice(b"BM");
        for v in [size as u32, 0, 54, 40, self.width as u32, height as u32] {
            bmp.extend_from_slice(&v.to_le_bytes());
        }
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&24u16.to_le_bytes());
        bmp.extend_from_slice(&[0; 24]);
        for y in (0..height).rev() {
            let start = bmp.len();
            let line = &self.bgra[y * self.width * 4..(y + 1) * self.width * 4];
            for (x, px) in line.chunks_exact(4).enumerate() {
                let a = f64::from(px[3]) / 255.0;
                let backdrop = backdrop(x as f64 / SCALE, y as f64 / SCALE);
                bmp.extend(
                    px[..3]
                        .iter()
                        .map(|&c| (f64::from(c) + backdrop * (1.0 - a)) as u8),
                );
            }
            bmp.resize(start + row, 0);
        }
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/stills");
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(format!("{dir}/{name}.bmp"), bmp).unwrap();
    }
}

/// How far `at` is from the Dock's glass, in points; negative behind it.
pub(crate) fn off_glass(params: &Params, at: [f64; 2]) -> f64 {
    let [x, y, width, height] = params.rect[0].map(f64::from);
    let [left, right, below, radius] = params.dock_glass.map(f64::from);
    let off = |v: f64, from: f64, to: f64| v - v.clamp(from + radius, to - radius);
    let dx = off(at[0], x + left, x + width - right);
    dx.hypot(off(at[1], y, y + height - below)) - radius
}

/// Renders `frames` frames; `windows(frame)` and `held(frame)` give each frame's window lists.
fn render(
    frames: usize,
    windows: impl Fn(usize) -> Vec<Window>,
    held: impl Fn(usize) -> Vec<u32>,
) -> Image {
    render_at(WIDTH, HEIGHT, frames, windows, held, |_, _| ())
}

/// Like `render`, at any size, and `tweak(frame, params)` may change a frame's parameters.
fn render_at(
    width: f32,
    height: f32,
    frames: usize,
    windows: impl Fn(usize) -> Vec<Window>,
    held: impl Fn(usize) -> Vec<u32>,
    tweak: impl Fn(usize, &mut Params),
) -> Image {
    render_with(width, height, frames, |_, _| (), windows, held, tweak)
}

/// Like `render_at`; `setup(frame, snow)` runs before each step, to set the Dock or the pointer.
fn render_with(
    width: f32,
    height: f32,
    frames: usize,
    setup: impl Fn(usize, &mut Snow),
    windows: impl Fn(usize) -> Vec<Window>,
    held: impl Fn(usize) -> Vec<u32>,
    tweak: impl Fn(usize, &mut Params),
) -> Image {
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().expect("command queue");
    let size = CGSize::new(f64::from(width) * SCALE, f64::from(height) * SCALE);
    let target = Target::new(&device, size, SCALE);
    let mut snow = Snow::new(width, height, DENSITIES[4].1, 30.0);
    let scene = Scene::new(&device);
    // A surface stays in use until the GPU finishes with it; on screen frames are far enough apart.
    let finish = || {
        let done = queue.commandBuffer().expect("command buffer");
        done.commit();
        done.waitUntilCompleted();
    };
    for frame in 0..frames {
        let windows = windows(frame);
        setup(frame, &mut snow);
        let mut params = *snow.step(&windows, &held(frame));
        tweak(frame, &mut params);
        assert!(target.present(|texture| scene.render(&queue, texture, &params, &[])));
        finish();
    }
    let (width, bgra) = target.front_pixels();
    Image { width, bgra }
}

const WINDOW: Window = Window {
    id: 7,
    frame: Rect::new(200.0, 250.0, 400.0, 200.0),
    seen: 0.0,
};

/// The band a pile on `WINDOW` would fill, clear of its rounded corners.
const WINDOW_PILE: Rect = Rect::new(215.0, 238.0, 370.0, 12.0);

#[test]
fn pile_is_encoded_and_premultiplied() {
    let image = render(SECONDS * 30, |_| Vec::new(), |_| Vec::new());
    image.save("bottom_pile");
    let over = image
        .bgra
        .chunks_exact(4)
        .filter(|px| px[..3].iter().any(|&c| c > px[3]))
        .count();
    assert_eq!(over, 0, "colour above alpha");
    let pile = Rect::new(0.0, HEIGHT as f64 - 6.0, WIDTH as f64, 6.0);
    assert!(image.covered(pile, 240) > 1000, "a bottom pile forms");
    // The darkest shaded snow is about linear 0.72, so stored linear it would read below the bound.
    let darkest = image
        .bgra
        .chunks_exact(4)
        .filter(|px| px[3] >= 240)
        .map(|px| f64::from(px[2]) / f64::from(px[3]))
        .fold(1.0, f64::min);
    assert!(
        darkest > 0.78,
        "pile colour is encoded: darkest red/alpha {darkest:.3}"
    );
}

#[test]
fn window_top_catches_snow() {
    let image = render(SECONDS * 30, |_| vec![WINDOW], |_| Vec::new());
    image.save("window_pile");
    let pile = image.covered(WINDOW_PILE, 200);
    assert!(pile > 2000, "pile on the window: {pile} pixels");
    // A point inside the window, well below its top, holds no accumulation.
    assert!(image.pixel(400.0, 300.0)[3] <= 250);
}

#[test]
fn a_wide_floor_has_its_own_snow_past_2048_points() {
    // The first window covers the floor where its own columns would appear if the floor
    // read past its slot. Move it away on the last frame to reveal the bare strip.
    let last = 300;
    let image = render_with(
        2560.0,
        160.0,
        last + 1,
        |f, snow| {
            if f == last - 1 {
                snow.set_pointer(0.0, [2460.0, 158.0]);
            } else if f == last {
                snow.set_pointer(0.1, [2500.0, 158.0]);
            }
        },
        |f| {
            let x = if f == last { 200.0 } else { 2048.0 };
            vec![Window {
                frame: Rect::new(x, 60.0, 400.0, 100.0),
                ..WINDOW
            }]
        },
        |_| Vec::new(),
        |f, p| {
            p.deposit *= 2.5;
            if f == last {
                (p.count, p.debris) = (0, 0);
            }
        },
    );
    let window = pile_on(&image, 60.0, 230.0, 570.0);
    let bare = pile_on(&image, 160.0, 2078.0, 2418.0);
    let swept = pile_on(&image, 160.0, 2460.0, 2500.0);
    let right = pile_on(&image, 160.0, 2520.0, 2560.0);
    assert!(window > 1.0, "window pile {window}");
    assert_eq!(bare, 0.0, "window snow leaked onto the floor");
    assert_eq!(swept, 0.0, "the pointer missed the floor");
    assert!(right > 1.0, "floor pile at the right edge {right}");
}

#[test]
fn a_wide_dock_keeps_snow_and_scoops_past_2048_points() {
    let last = 300;
    let dock = Rect::new(0.0, 110.0, 2560.0, 50.0);
    let image = render_with(
        2560.0,
        160.0,
        last + 1,
        |f, snow| {
            snow.set_dock(Some(dock));
            if f == last - 1 {
                snow.set_pointer(0.0, [2240.0, 108.0]);
            } else if f == last {
                snow.set_pointer(0.1, [2320.0, 108.0]);
            }
        },
        |_| Vec::new(),
        |_| Vec::new(),
        |f, p| {
            p.deposit *= 2.5;
            if f == last {
                (p.count, p.debris) = (0, 0);
            }
        },
    );
    let before = pile_on(&image, dock.y, 1800.0, 2000.0);
    let swept = pile_on(&image, dock.y, 2245.0, 2315.0);
    let far = pile_on(&image, dock.y, 2380.0, 2520.0);
    assert!(before > 1.0, "dock pile before 2048: {before}");
    assert_eq!(swept, 0.0, "pointer missed wide dock: {swept}");
    assert!(far > 1.0, "dock pile past 2048: {far}");

    // Rolling past 2048 pt scoops the full scaled column area.
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().expect("command queue");
    let size = CGSize::new(2560.0 * SCALE, 160.0 * SCALE);
    let target = Target::new(&device, size, SCALE);
    let mut snow = Snow::new(2560.0, 160.0, DENSITIES[4].1, 30.0);
    let scene = Scene::new(&device);
    snow.set_dock(Some(dock));
    snow.step(&[], &[]);
    snow.set_dock_scoop(Some([2100.0, 2300.0]));
    let heights = [10 * 256u32; effects_render::COLS];
    let pile = unsafe {
        device.newBufferWithBytes_length_options(
            std::ptr::NonNull::from(&heights).cast(),
            size_of_val(&heights),
            objc2_metal::MTLResourceOptions::StorageModeShared,
        )
    }
    .expect("pile buffer");
    let copies = [(pile, 0, DOCK)];
    let mut params = *snow.step(&[], &[]);
    params.count = 0;
    assert!(target.present(|texture| scene.render(&queue, texture, &params, &copies)));
    let done = queue.commandBuffer().expect("command buffer");
    done.commit();
    done.waitUntilCompleted();
    let area = effects_render::scooped_area(scene.scooped());
    assert!((area - 200.0 * 8.5).abs() < 1e-3, "wide dock scoop {area}");
}

#[test]
fn a_window_in_front_of_a_taller_one_still_catches_snow() {
    let back = Window {
        id: 9,
        frame: Rect::new(0.0, 30.0, f64::from(WIDTH), f64::from(HEIGHT) - 30.0),
        seen: 0.0,
    };
    let alone = |w: Window| render(SECONDS * 30, move |_| vec![w], |_| Vec::new());
    let (front_alone, back_alone) = (alone(WINDOW), alone(back));
    let image = render(SECONDS * 30, |_| vec![WINDOW, back], |_| Vec::new());
    image.save("front_window");
    let panel = render_with(
        WIDTH,
        HEIGHT,
        SECONDS * 30,
        |_, snow| snow.set_panels(&[WINDOW.id]),
        |_| vec![WINDOW, back],
        |_| Vec::new(),
        |_, _| (),
    );
    let front = |image: &Image| pile_height(image, 230.0, 570.0);
    let (above, beside) = (
        |image: &Image| pile_on(image, 30.0, 230.0, 570.0),
        |image: &Image| pile_on(image, 30.0, 640.0, 760.0),
    );
    let shares = [
        front(&image) / front(&front_alone),
        above(&image) / above(&back_alone),
        beside(&image) / beside(&back_alone),
        above(&panel) / above(&back_alone),
    ];
    println!(
        "piles as shares of each window's alone: the front window {:.2}, the one behind above it {:.2} and beside it {:.2}, above a panel {:.2}",
        shares[0], shares[1], shares[2], shares[3]
    );
    // Above the front window the two share the window layer; beside it the edge behind catches
    // as if alone.
    assert!(shares[0] > 0.5 && shares[0] < 0.9);
    assert!(shares[1] > 0.2 && shares[1] < 0.7);
    assert!((shares[2] - 1.0).abs() < 0.15);
    assert!((shares[3] - 1.0).abs() < 0.05, "a panel catches no snow");
}

#[test]
fn a_pile_waits_out_a_hidden_window_and_goes_with_a_closed_one() {
    let frames = SECONDS * 30;
    // Snows on the window, hides it for 10 s, then shows it again at the same place.
    let hidden = |f: usize| (frames..frames + 300).contains(&f);
    let back = render(
        frames + 330,
        |f| if hidden(f) { Vec::new() } else { vec![WINDOW] },
        |f| {
            if hidden(f) {
                vec![WINDOW.id]
            } else {
                Vec::new()
            }
        },
    );
    back.save("window_pile_after_hiding");
    // The same, but the window closes and a new one opens in its place.
    let reopened = Window { id: 8, ..WINDOW };
    let new = render(
        frames + 330,
        |f| match f {
            f if f < frames => vec![WINDOW],
            f if hidden(f) => Vec::new(),
            _ => vec![reopened],
        },
        |_| Vec::new(),
    );
    new.save("window_pile_after_closing");
    let (kept, fresh) = (
        back.covered(WINDOW_PILE, 200),
        new.covered(WINDOW_PILE, 200),
    );
    assert!(kept > 2000, "hidden window kept its pile: {kept} pixels");
    assert!(
        fresh < kept / 4,
        "a new window starts bare: {fresh} pixels against {kept}"
    );
}

/// `WINDOW` closes after `SECONDS` with a pile, between a window behind it and one that came in
/// front of the left of its pile a second before; renders `after` frames past the close. `unseen`
/// takes it off screen for a frame first, so that its pile goes without dropping.
fn closing(after: usize, unseen: bool) -> Image {
    let close = SECONDS * 30;
    let front = Window {
        id: 5,
        frame: Rect::new(100.0, 200.0, 200.0, 150.0),
        seen: 0.0,
    };
    let below = Window {
        id: 9,
        frame: Rect::new(300.0, 380.0, 400.0, 100.0),
        seen: 0.0,
    };
    render(
        close + after,
        |f| match f {
            f if f + 30 < close => vec![WINDOW, below],
            f if f < close => vec![front, WINDOW, below],
            _ => vec![front, below],
        },
        |f| {
            if unseen && f == close {
                vec![WINDOW.id]
            } else {
                Vec::new()
            }
        },
    )
}

#[test]
fn a_closed_window_drops_its_pile_where_it_was() {
    let (falling, gone) = (closing(5, false), closing(5, true));
    let (landed, lost) = (closing(45, false), closing(45, true));
    falling.save("closed_window_spilling");
    landed.save("closed_window_spilled");
    let extra = |a: &Image, b: &Image, r: Rect| a.covered(r, 128) as i64 - b.covered(r, 128) as i64;
    let below = Rect::new(320.0, 252.0, 260.0, 48.0);
    let above = Rect::new(320.0, 190.0, 260.0, 46.0);
    let behind = Rect::new(225.0, 252.0, 60.0, 80.0);
    let edge = Rect::new(320.0, 238.0, 260.0, 12.0);
    let on_below = Rect::new(310.0, 366.0, 270.0, 14.0);
    let (drop, up, hidden) = (
        extra(&falling, &gone, below),
        extra(&falling, &gone, above),
        extra(&falling, &gone, behind),
    );
    let left = extra(&falling, &gone, edge);
    let had = extra(&closing(0, false), &gone, edge);
    let caught = extra(&landed, &lost, on_below);
    println!(
        "pixels over a closed window's pile going unseen, after 0.13 s: {drop} below its old edge, {up} above, {hidden} behind the front window, {left} on the edge ({had} before); after 1.5 s {caught} on the window below"
    );
    assert!(had > 1500 && left.abs() < 300, "the pile left its edge");
    assert!(drop > 1000, "and is falling");
    assert!(up.abs() < 300, "nothing thrown up");
    assert!(
        hidden.abs() < 300,
        "snow hidden behind the front window stays hidden"
    );
    assert!(caught > 1000, "the window below caught it");
}

/// A tall pile on `WINDOW` that the pointer sweeps after `SECONDS`, read at `path` on successive
/// frames for at most a second; with no path, it stays away. `front` stands in front of the pile
/// from a second before and is off screen on the last frame, a second and a half after the sweep
/// starts, which leaves out flakes and clumps.
fn swept(path: &[[f64; 2]], front: Option<Window>) -> Image {
    let start = SECONDS * 30;
    let last = start + 45;
    render_with(
        WIDTH,
        HEIGHT,
        last + 1,
        |f, snow| {
            if let Some(&at) = f.checked_sub(start).and_then(|i| path.get(i)) {
                snow.set_pointer(f as f64 / 30.0, at);
            }
        },
        |f| {
            let mut windows = vec![WINDOW];
            if let Some(front) = front
                && f + 30 >= start
                && f < last
            {
                windows.insert(0, front);
            }
            windows
        },
        |f| {
            front
                .filter(|_| f == last)
                .map(|w| vec![w.id])
                .unwrap_or_default()
        },
        |frame, params| {
            params.deposit *= 2.5;
            if frame == last {
                (params.count, params.debris) = (0, 0);
            }
        },
    )
}

/// The pointer moving at `y` from x 300 to 420, `step` points a frame.
fn along(y: f64, step: f64) -> Vec<[f64; 2]> {
    (0..=(120.0 / step) as usize)
        .map(|i| [300.0 + step * i as f64, y])
        .collect()
}

/// Mean pile height on `WINDOW` between `from` and `to`, bare columns counting as nothing.
fn pile_height(image: &Image, from: f64, to: f64) -> f64 {
    pile_on(image, WINDOW.frame.y, from, to)
}

/// Mean pile height on a window whose top is at `top`, between `from` and `to`.
fn pile_on(image: &Image, top: f64, from: f64, to: f64) -> f64 {
    mean((0..((to - from) * SCALE) as usize).map(|i| {
        image
            .opaque_from(from + i as f64 / SCALE, top - 14.0, top)
            .map_or(0.0, |y| top - y)
    }))
}

#[test]
fn the_pointer_sweeps_its_path_and_the_snow_falls_off() {
    let control = swept(&[], None);
    let deep = swept(&along(248.0, 4.0), None);
    let skim = swept(&along(242.0, 4.0), None);
    // Across in two frames; and up out of the window through its edge.
    let fast = swept(&along(248.0, 60.0), None);
    let out = swept(&[[300.0, 270.0], [360.0, 230.0]], None);
    deep.save("pointer_swept_deep");
    skim.save("pointer_swept_skim");
    let front = Window {
        id: 5,
        frame: Rect::new(260.0, 200.0, 120.0, 150.0),
        seen: 0.0,
    };
    let behind = swept(&along(248.0, 4.0), Some(front));
    let at = |image: &Image, from, to| pile_height(image, from, to);
    let (path, cleared, skimmed) = (
        at(&control, 310.0, 410.0),
        at(&deep, 310.0, 410.0),
        at(&skim, 310.0, 410.0),
    );
    let rest = at(&control, 440.0, 580.0);
    let (rest_deep, rest_skim) = (at(&deep, 440.0, 580.0), at(&skim, 440.0, 580.0));
    let (hidden, kept, beside) = (
        at(&control, 300.0, 370.0),
        at(&behind, 300.0, 370.0),
        at(&behind, 390.0, 412.0),
    );
    let below = Rect::new(280.0, HEIGHT as f64 - 22.0, 240.0, 22.0);
    let bottom = control.covered(below, 200) as i64;
    let (fell, fell_skim) = (
        deep.covered(below, 200) as i64 - bottom,
        skim.covered(below, 200) as i64 - bottom,
    );
    let quick = at(&fast, 310.0, 410.0);
    let (inside, above) = (at(&out, 300.0, 320.0), at(&out, 328.0, 338.0));
    println!(
        "pile in the path {path:.2} pt, swept down to the window {cleared:.2}, skimmed from 4 pt up {skimmed:.2}, swept in two frames {quick:.2}; past it {rest:.2}, {rest_deep:.2}, {rest_skim:.2}; behind a front window {hidden:.2}, swept behind it {kept:.2}, beside it {beside:.2}; leaving the window, under its path inside {inside:.2}, above the edge {above:.2}; on the bottom below {fell} px more, skimmed {fell_skim}"
    );
    assert!(
        path > 4.0 && cleared < 1.0 && quick < 1.0,
        "the path is swept"
    );
    assert!(
        (skimmed - 4.0).abs() < 0.75,
        "a skim leaves the snow below the pointer"
    );
    assert!(
        (rest_deep - rest).abs() < 0.3 && (rest_skim - rest).abs() < 0.3,
        "the rest is untouched"
    );
    assert!(
        (kept - hidden).abs() < 2.0 && beside < 1.0,
        "a pile behind a window in front is out of reach"
    );
    assert!(
        inside > 4.0 && above < 2.5,
        "the pointer reaches its window's pile only from above the edge"
    );
    assert!(fell > 1000 && fell_skim > 250, "the swept snow falls off");
}

/// A wide window, high up so that clumps fall long, notched at x 380 to 400 by the pointer, then
/// narrowed by 120 pt in 40 frames, 3 pt a frame, from the left or from the right; with neither, it
/// stays as is. `CATCHER` lies below. The last frame, `after` frames from the start, leaves out
/// flakes.
fn narrowed(from_left: Option<bool>, after: usize) -> Image {
    const WIDE: Rect = Rect::new(100.0, 60.0, 600.0, 300.0);
    let start = SECONDS * 30;
    let last = start + after;
    render_with(
        WIDTH,
        HEIGHT,
        last + 1,
        |f, snow| {
            if let Some(i) = f.checked_sub(start - 20).filter(|&i| i <= 10) {
                snow.set_pointer(f as f64 / 30.0, [380.0 + 2.0 * i as f64, WIDE.y - 2.0]);
            }
        },
        |f| {
            let cut = 3.0 * f.saturating_sub(start).min(40) as f64;
            let frame = match from_left {
                Some(true) => Rect::new(WIDE.x + cut, WIDE.y, WIDE.width - cut, WIDE.height),
                Some(false) => Rect::new(WIDE.x, WIDE.y, WIDE.width - cut, WIDE.height),
                None => WIDE,
            };
            vec![Window { frame, ..WINDOW }, CATCHER]
        },
        |_| Vec::new(),
        |frame, params| {
            params.deposit *= 2.5;
            if frame == last {
                params.count = 0;
            }
        },
    )
}

const CATCHER: Window = Window {
    id: 9,
    frame: Rect::new(40.0, 420.0, 720.0, 60.0),
    seen: 0.0,
};

#[test]
fn a_narrowed_window_keeps_its_pile_in_place_and_drops_the_rest() {
    // 1.5 s after the narrowing, and halfway through it.
    let control = narrowed(None, 85);
    let (left, right) = (narrowed(Some(true), 85), narrowed(Some(false), 85));
    let (halfway, still) = (narrowed(Some(true), 20), narrowed(None, 20));
    left.save("narrowed_from_the_left");
    halfway.save("narrowing_from_the_left");
    let flying = |r: Rect| halfway.covered(r, 128) as i64 - still.covered(r, 128) as i64;
    let (up, down) = (
        flying(Rect::new(100.0, 0.0, 60.0, 50.0)),
        flying(Rect::new(100.0, 62.0, 60.0, 300.0)),
    );
    let at = |image: &Image, from, to| pile_on(image, 60.0, from, to);
    let notch = [&control, &left, &right].map(|i| at(i, 384.0, 396.0));
    let rest = [&control, &left, &right].map(|i| (at(i, 260.0, 360.0) + at(i, 420.0, 540.0)) / 2.0);
    let caught = |image: &Image, x| pile_on(image, CATCHER.frame.y, x, x + 120.0);
    let had = (caught(&control, 100.0), caught(&control, 580.0));
    let (fell_left, fell_right) = (caught(&left, 100.0) - had.0, caught(&right, 580.0) - had.1);
    println!(
        "notch {notch:.2?} pt, rest {rest:.2?} (control, from the left, from the right); on the window below the cut {fell_left:.2} pt more from the left, {fell_right:.2} from the right, over {:.2} and {:.2}; halfway, {up} px above the cut and {down} falling below it",
        had.0, had.1
    );
    assert!(
        down > 300 && up.abs() < 30,
        "the cut snow falls, not thrown up"
    );
    assert!(
        notch[0] < 0.7 * rest[0] && notch[1..].iter().all(|&h| (h - notch[0]).abs() < 1.0),
        "the notch stays where it was on screen"
    );
    assert!(
        rest[0] > 4.0 && rest[1..].iter().all(|&h| (h - rest[0]).abs() < 0.3),
        "and so does the rest of the pile"
    );
    assert!(
        fell_left > 1.0 && fell_right > 1.0,
        "the cut off snow falls"
    );
}

fn first_frame_soft_share(reduced: bool, power: f32) -> f64 {
    // Same seeded Retina frame with and without the soft layer. Count pixels where
    // that layer contributes at least half its peak opacity over the other flakes.
    let frame = |alpha| {
        render_with(
            1512.0,
            982.0,
            1,
            |_, snow| {
                snow.set_reduce_motion(reduced);
                snow.set_power_scale(power);
            },
            |_| Vec::new(),
            |_| Vec::new(),
            |_, p| p.front_alpha = alpha,
        )
    };
    let alpha = DENSITIES.last().unwrap().1.front_alpha;
    let (all, sharp) = (frame(alpha), frame(0.0));
    let pixels = all
        .bgra
        .chunks_exact(4)
        .zip(sharp.bgra.chunks_exact(4))
        .filter(|(a, b)| f32::from(a[3].saturating_sub(b[3])) >= 0.5 * alpha * 255.0)
        .count();
    pixels as f64 / (all.bgra.len() / 4) as f64
}

#[test]
fn soft_foreground_flakes_stay_sparse_even_in_very_heavy_snow() {
    let share = first_frame_soft_share(false, 1.);
    assert!(share > 0.001, "keep a hint of depth");
    assert!(share < 0.005, "keep the soft layer clear of text");
}

#[test]
fn first_frame_uses_the_motion_and_power_settings_at_resume() {
    let full = first_frame_soft_share(false, 1.);
    let reduced = first_frame_soft_share(true, 1.) / full;
    let saving = first_frame_soft_share(false, 0.5) / full;
    // Reduce Motion scales the share to 30%. Battery halves both share and count.
    println!("relative soft coverage on the first frame: reduced {reduced:.3}, saving {saving:.3}");
    assert!((0.15..0.5).contains(&reduced));
    assert!((0.1..0.4).contains(&saving));
}

#[test]
fn power_saving_halves_falling_snow() {
    let bright = |scale| {
        let image = render_with(
            WIDTH,
            HEIGHT,
            30,
            |_, snow| snow.set_power_scale(scale),
            |_| Vec::new(),
            |_| Vec::new(),
            |_, _| (),
        );
        let sky = (f64::from(HEIGHT - 50.0) * SCALE) as usize;
        image
            .bgra
            .chunks_exact(4)
            .take(sky * image.width)
            .filter(|px| px[2] >= 96)
            .count()
    };
    let (full, saving, none) = (bright(1.0), bright(0.5), bright(0.0));
    println!("bright flake pixels in the sky: {full} -> {saving} -> {none}");
    assert!(full > 1000);
    assert!((0.4..0.6).contains(&(saving as f64 / full as f64)));
    assert_eq!(none, 0);
}

#[test]
fn snow_is_even_across_the_width() {
    // The test scene and the development machine's screen, then a blizzard, whose drift is what
    // thinned the left edge before.
    let blizzard = WINDS.len() - 1;
    for (width, height, wind) in [
        (WIDTH, HEIGHT, DEFAULT_WIND),
        (1512.0, 982.0, DEFAULT_WIND),
        (1512.0, 982.0, blizzard),
    ] {
        let image = render_with(
            width,
            height,
            SECONDS * 30,
            |_, snow| snow.set_wind(WINDS[wind].1),
            |_| Vec::new(),
            |_| Vec::new(),
            |_, _| (),
        );
        image.save(&format!("even_{width}_{}", WINDS[wind].0));
        // Flake pixels per 40 pt band, above the pile.
        let bands: Vec<usize> = (0..(width / 40.0) as usize)
            .map(|b| image.covered(Rect::new(b as f64 * 40.0, 50.0, 40.0, 200.0), 60))
            .collect();
        let mut sorted = bands.clone();
        sorted.sort();
        let median = sorted[sorted.len() / 2];
        let weakest = sorted[0] as f64 / median as f64;
        let name = WINDS[wind].0;
        println!("{width} pt, {name}: weakest band {weakest:.2} of the median");
        assert!(
            weakest >= 0.5,
            "{width} pt, {name}: bands {bands:?} against median {median}"
        );
    }
}

#[test]
fn far_flakes_fade_inside_the_fade_rect() {
    let frames = SECONDS * 30;
    let plain = render(frames, |_| Vec::new(), |_| Vec::new());
    // The same run, with the left half faded in its last frame only.
    let faded = render_at(
        WIDTH,
        HEIGHT,
        frames,
        |_| Vec::new(),
        |_| Vec::new(),
        |frame, params| {
            if frame == frames - 1 {
                params.fade = 1.0;
                params.fade_rect = [0.0, 0.0, WIDTH / 2.0, HEIGHT];
            }
        },
    );
    faded.save("fade");
    let left = Rect::new(0.0, 50.0, 380.0, 400.0);
    let right = Rect::new(420.0, 50.0, 380.0, 400.0);
    let (before, after) = (plain.covered(left, 30), faded.covered(left, 30));
    let (kept, beside) = (plain.covered(right, 30), faded.covered(right, 30));
    println!("faded half {before} -> {after} px, other half {kept} -> {beside} px");
    assert!(
        after < before * 9 / 10,
        "far flakes faded: {before} -> {after}"
    );
    assert!(
        after > before / 2,
        "nearer flakes stay: {before} -> {after}"
    );
    assert!(kept.abs_diff(beside) < kept / 50, "{kept} -> {beside}");
}

/// Snows for `SECONDS` on a window at `at(0.0)`, moves it to `at(1.0)` over `steps` frames, then
/// renders `wait` more frames; with throws, or with them switched off.
fn moved(width: f32, at: impl Fn(f64) -> Rect, steps: usize, wait: usize, throws: bool) -> Image {
    let frames = SECONDS * 30;
    render_at(
        width,
        HEIGHT,
        frames + steps + wait,
        |f| {
            let share = (f + 1).saturating_sub(frames).min(steps) as f64 / steps as f64;
            vec![Window {
                frame: at(share),
                seen: f as f64 / 30.0,
                ..WINDOW
            }]
        },
        |_| Vec::new(),
        |_, params| {
            if !throws {
                params.surface.iter_mut().for_each(|s| s.shed = 0.0);
            }
        },
    )
}

#[test]
fn a_window_lifted_and_stopped_short_throws_its_pile_up_in_pieces() {
    let frames = SECONDS * 30;
    let low = 450.0;
    let lift = |share: f64| Rect {
        y: low - 200.0 * share,
        ..WINDOW.frame
    };
    // Lifts the window 200 pt in `steps` frames, then waits 6 frames.
    let run = |steps, throws| moved(WIDTH, lift, steps, 6, throws);
    // 1500 pt/s and a dead stop, with and without throws; and 100 pt/s, under any throw.
    let (thrown, kept, carried) = (run(4, true), run(4, false), run(60, true));
    thrown.save("throw");
    kept.save("throw_off");
    let start = render(
        frames,
        |_| {
            vec![Window {
                frame: Rect {
                    y: low,
                    ..WINDOW.frame
                },
                ..WINDOW
            }]
        },
        |_| Vec::new(),
    );
    // Bands of 8 columns tear off together; their inner 12 pt, clear of the rounded corners.
    let bands = |image: &Image, top: f64| -> Vec<usize> {
        (1..24)
            .map(|k| {
                image.covered(
                    Rect::new(202.0 + 16.0 * k as f64, top - 12.0, 12.0, 12.0),
                    200,
                )
            })
            .collect()
    };
    let before: usize = bands(&start, low).iter().sum();
    let sum = |image: &Image| bands(image, 250.0).iter().sum::<usize>();
    let (torn, moved) = (bands(&thrown, 250.0), sum(&carried));
    let (left, all) = (torn.iter().sum::<usize>(), sum(&kept));
    let mean = all / torn.len();
    println!(
        "pile {before} px before, {moved} after a slow lift, {all} after a fast one without throws, \
         {left} with; bands {torn:?}"
    );
    assert!(
        moved * 10 > before * 9,
        "a slow lift carries the pile: {before} -> {moved}"
    );
    assert!(left < all * 4 / 5 && left > all / 10, "{all} -> {left}");
    let empty = torn.iter().filter(|&&b| b < mean / 6).count();
    let whole = torn.iter().filter(|&&b| b > mean * 3 / 5).count();
    assert!(
        empty >= 3 && whole >= 3,
        "pieces, not a line: {torn:?} against {mean}"
    );
    // The clumps are on their way up, opaque where flakes are not.
    let sky = Rect::new(200.0, 20.0, 400.0, 180.0);
    let (clumps, flakes) = (thrown.covered(sky, 235), kept.covered(sky, 235));
    println!("opaque pixels above the window: {clumps} with throws, {flakes} without");
    assert!(clumps > flakes + 100, "{clumps} against {flakes}");
}

#[test]
fn clumps_thrown_up_fall_back_onto_the_window_two_seconds_later() {
    // Thrown up at the window's 1500 pt/s, the clumps leave the top of the screen.
    let lift = |share: f64| Rect {
        y: 450.0 - 200.0 * share,
        ..WINDOW.frame
    };
    let (away, back, kept) = (
        moved(WIDTH, lift, 4, 30, true),
        moved(WIDTH, lift, 4, 90, true),
        moved(WIDTH, lift, 4, 90, false),
    );
    back.save("throw_back");
    let pile = |image: &Image| pile_on(image, 250.0, 210.0, 590.0);
    let sky = |image: &Image| image.covered(Rect::new(200.0, 20.0, 400.0, 180.0), 235);
    let (away_pile, back_pile, kept_pile) = (pile(&away), pile(&back), pile(&kept));
    println!(
        "pile after 1 s {away_pile:.2} pt, after 3 s {back_pile:.2} pt, without throws {kept_pile:.2} pt; \
         opaque sky after 3 s {} px, without throws {} px",
        sky(&back),
        sky(&kept)
    );
    assert!(away_pile < kept_pile / 2.0, "still away after 1 s");
    assert!(back_pile > kept_pile * 0.75, "most is back after 3 s");
    assert!(sky(&back) < sky(&kept) + 100, "no clumps left in the air");
}

#[test]
fn a_window_flung_sideways_throws_clumps_along_itself() {
    // A 1000 pt window moved 200 pt right at 1500 pt/s, then still for 2 s.
    let fling = |share: f64| Rect::new(100.0 + 200.0 * share, 300.0, 1000.0, 150.0);
    let (thrown, kept) = (
        moved(1400.0, fling, 4, 60, true),
        moved(1400.0, fling, 4, 60, false),
    );
    thrown.save("fling_sideways");
    let thirds = |image: &Image| {
        [0.0, 1.0, 2.0].map(|n| pile_on(image, 300.0, 315.0 + 325.0 * n, 615.0 + 325.0 * n))
    };
    let (t, k) = (thirds(&thrown), thirds(&kept));
    let kept_share = [0, 1, 2].map(|n| t[n] / k[n]);
    println!("pile by third, back to front: {t:.2?} pt with throws, {k:.2?} without");
    // The back third keeps about what does not tear; what tears lands further along the window.
    assert!(kept_share[0] < 0.6, "{kept_share:.2?}");
    assert!(
        kept_share[1..]
            .iter()
            .all(|&ahead| ahead > kept_share[0] + 0.3),
        "{kept_share:.2?}"
    );
}

/// A light title bar, as encoded grey.
const LIGHT: f64 = 235.0 / 255.0;

/// A pile on `WINDOW` after 40 s with `deposit` times the usual snow per landing; the last frame is
/// drawn without flakes.
/// 40 s of snow on a 600 pt window, then `frames` frames with it at `x(seconds)`, read twice a frame
/// as during a press; the last frame is drawn without flakes.
fn sliding(x: impl Fn(f64) -> f64, frames: usize) -> Image {
    let start = SECONDS * 30;
    let last = start + frames - 1;
    let at = |t: f64| Window {
        frame: Rect::new(
            100.0 + x((t - start as f64 / 30.0).max(0.0)),
            300.0,
            600.0,
            150.0,
        ),
        seen: t,
        ..WINDOW
    };
    render_with(
        1400.0,
        HEIGHT,
        last + 1,
        |f, snow| snow.track(&[at((f as f64 - 0.5) / 30.0)]),
        |f| vec![at(f as f64 / 30.0)],
        |_| Vec::new(),
        |frame, params| {
            if frame == last {
                params.count = 0;
            }
        },
    )
}

#[test]
fn a_window_jerked_away_leaves_its_snow_sliding_off_the_back() {
    let jerk = |t: f64| 1200.0 * t;
    // Speeding up less hard than the snow can follow, it rides along.
    let gentle = |t: f64| 1500.0 * t * t;
    for n in [3, 6, 9, 12] {
        sliding(jerk, n).save(&format!("slide_jerk_{n}"));
    }
    let (jerked, carried) = (sliding(jerk, 12), sliding(gentle, 12));
    let at = |image: &Image, from: f64, to: f64, x: f64| {
        pile_on(image, 300.0, 100.0 + x + from, 100.0 + x + to)
    };
    let (x1, x2) = (jerk(11.0 / 30.0), gentle(11.0 / 30.0));
    let lead = (
        at(&jerked, 545.0, 580.0, x1),
        at(&carried, 545.0, 580.0, x2),
    );
    let middle = (
        at(&jerked, 150.0, 450.0, x1),
        at(&carried, 150.0, 450.0, x2),
    );
    println!("leading end {lead:.2?} pt, middle {middle:.2?} (jerked, carried)");
    assert!(
        lead.0 < 0.3 * middle.0,
        "the snow slid back off the leading end"
    );
    assert!(lead.1 > 0.6 * middle.1, "a gentle start carries it");
    assert!(
        (middle.0 - middle.1).abs() < 0.25 * middle.1,
        "the rest rides along"
    );
}

#[test]
fn a_window_kept_clean_drops_its_pile_and_lets_the_snow_by() {
    // 40 s of snow on a window, then 4 s more with it kept clean or not.
    let start = SECONDS * 30;
    let last = start + 4 * 30 - 1;
    let run = |clean: bool| {
        render_with(
            WIDTH,
            HEIGHT,
            last + 1,
            |f, snow| snow.set_clean_windows(clean && f >= start),
            |_| vec![WINDOW],
            |_| Vec::new(),
            |f, params| {
                if f == last {
                    (params.count, params.debris) = (0, 0);
                }
            },
        )
    };
    let (kept, clean) = (run(false), run(true));
    clean.save("clean_windows");
    let on = |image: &Image| pile_on(image, 250.0, 215.0, 585.0);
    let below = |image: &Image| pile_on(image, f64::from(HEIGHT), 215.0, 585.0);
    println!(
        "on the window {:.2} pt kept clean, {:.2} not; below it {:.2} and {:.2}",
        on(&clean),
        on(&kept),
        below(&clean),
        below(&kept)
    );
    assert!(on(&clean) < 0.1 * on(&kept));
    assert!(below(&clean) > below(&kept) + 0.3);
}

fn pile(deposit: f32) -> Image {
    let last = SECONDS * 30 - 1;
    render_at(
        WIDTH,
        HEIGHT,
        last + 1,
        |_| vec![WINDOW],
        |_| Vec::new(),
        |frame, params| {
            params.deposit *= deposit;
            if frame == last {
                (params.count, params.debris) = (0, 0);
            }
        },
    )
}

/// Every pixel column from `from` to `to` with snow on a surface at `top`, and the top of the
/// snow there.
fn snow_tops(image: &Image, from: f64, to: f64, top: f64) -> Vec<(f64, f64)> {
    (0..((to - from) * SCALE) as usize)
        .map(|i| from + i as f64 / SCALE)
        .filter_map(|x| Some((x, image.opaque_from(x, top - 14.0, top)?)))
        .collect()
}

/// Snow tops along `WINDOW`, clear of its rounded corners.
fn window_tops(image: &Image) -> Vec<(f64, f64)> {
    snow_tops(image, 220.0, 580.0, WINDOW.frame.y)
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (sum, n) = values.fold((0.0, 0), |(s, n), v| (s + v, n + 1));
    sum / f64::from(n.max(1))
}

/// Median over columns of the brightness step across the snow's upper edge on a light backdrop.
fn edge_contrast(image: &Image, tops: &[(f64, f64)]) -> f64 {
    let mut steps: Vec<f64> = tops
        .iter()
        .map(|&(x, s)| {
            let at = |dy: f64| image.over(x, s + dy, LIGHT);
            let inside = (0..4).map(|i| at(f64::from(i) * 0.5)).fold(0.0, f64::max);
            let outside = (1..5).map(|i| at(-f64::from(i) * 0.5)).fold(1.0, f64::min);
            inside - outside
        })
        .collect();
    steps.sort_by(f64::total_cmp);
    steps[steps.len() / 2]
}

#[test]
fn a_tall_pile_is_shaded_and_sits_on_its_window() {
    let image = pile(2.5);
    image.save("pile_tall");
    image.save_on("pile_tall_light", LIGHT * 255.0);
    let top = WINDOW.frame.y;
    let tops = window_tops(&image);
    let tall: Vec<(f64, f64)> = tops
        .iter()
        .copied()
        .filter(|&(_, s)| top - s >= 4.0)
        .collect();
    let highest = tops.iter().map(|&(_, s)| top - s).fold(0.0, f64::max);
    println!(
        "{} of {} columns at least 4 pt tall, highest {highest:.1} pt",
        tall.len(),
        tops.len()
    );
    assert!(highest < 11.0, "a pile short of the cap");
    assert!(tall.len() > tops.len() / 4);

    let crest = mean(tall.iter().map(|&(x, s)| image.at(x, s + 0.5).0));
    let base = mean(tall.iter().map(|&(x, _)| image.at(x, top - 0.5).0));
    // Height rising to the right faces the light, up and to the left.
    let facing = |toward: bool| {
        mean(tops.windows(9).filter_map(|w| {
            let (x, s) = w[4];
            let rise = (w[0].1 - w[8].1) / (w[8].0 - w[0].0);
            (top - s >= 3.0 && rise.abs() > 0.1 && (rise > 0.0) == toward)
                .then(|| image.at(x, s + 0.75).0)
        }))
    };
    let (lit, away) = (facing(true), facing(false));
    // Neighbouring opaque pixels along each row of the upper half of the pile.
    let jump = tops
        .windows(2)
        .flat_map(|w| (0..10).map(move |i| (w[0].0, w[1].0, top - 10.5 + f64::from(i) * 0.5)))
        .filter(|&(x0, x1, y)| image.at(x0, y).1 > 0.96 && image.at(x1, y).1 > 0.96)
        .map(|(x0, x1, y)| (image.at(x1, y).0 - image.at(x0, y).0).abs())
        .fold(0.0, f64::max);
    let shadow: Vec<(f64, f64)> = tall.iter().map(|&(x, _)| image.at(x, top + 0.75)).collect();
    let deep = tall
        .iter()
        .map(|&(x, _)| image.at(x, top + 4.5).1)
        .fold(0.0, f64::max);
    let contrast = edge_contrast(&image, &tall);
    println!(
        "crest {crest:.3}, base {base:.3}, facing the light {lit:.3}, away {away:.3}, largest step \
         {jump:.3}, shadow {:.3}..{:.3} alpha, 4.5 pt down {deep:.3}, edge on light {contrast:.3}",
        shadow.iter().map(|s| s.1).fold(1.0, f64::min),
        shadow.iter().map(|s| s.1).fold(0.0, f64::max),
    );
    assert!(crest > base + 0.04, "crest {crest:.3}, base {base:.3}");
    assert!(lit > away + 0.01, "facing {lit:.3}, away {away:.3}");
    assert!(jump < 0.03, "facets: {jump:.3}");
    assert!(
        shadow
            .iter()
            .all(|&(c, a)| (0.08..0.6).contains(&a) && c < 0.25),
        "contact shadow: {shadow:?}"
    );
    assert!(deep < 0.01, "shadow 4.5 pt down: {deep:.3}");
    assert!(contrast > 0.15, "edge on a light title bar: {contrast:.3}");
}

#[test]
fn a_thin_pile_stays_white_and_reads_on_a_light_title_bar() {
    let image = pile(1.0);
    image.save("pile_thin");
    image.save_on("pile_thin_light", LIGHT * 255.0);
    let top = WINDOW.frame.y;
    let tops = window_tops(&image);
    let white = mean(tops.iter().flat_map(|&(x, s)| {
        (0..((top - s) * SCALE) as usize)
            .map(move |i| (x, s + i as f64 / SCALE))
            .map(|(x, y)| image.at(x, y))
            .filter(|&(_, a)| a >= 0.94)
            .map(|(c, _)| c)
    }));
    let contrast = edge_contrast(&image, &tops);
    println!(
        "{} columns, white {white:.3}, edge on light {contrast:.3}",
        tops.len()
    );
    assert!(white > 0.975, "thin pile colour {white:.3}");
    assert!(contrast > 0.15, "edge on a light title bar: {contrast:.3}");
}

#[test]
fn a_bare_window_gets_no_shadow_or_rim() {
    let image = pile(0.0);
    let band = Rect::new(
        WINDOW.frame.x,
        WINDOW.frame.y - 16.0,
        WINDOW.frame.width,
        22.0,
    );
    assert_eq!(image.covered(band, 1), 0);
}

/// A Dock 200 pt wide standing on the screen bottom, its top at `y`.
fn dock_at(x: f64, width: f64) -> Rect {
    Rect::new(x, 420.0, width, f64::from(HEIGHT) - 420.0)
}

/// 40 s of snow with `dock` and `windows`, then `after` frames with `later`; the last frame is
/// drawn without flakes.
fn with_dock(dock: Rect, later: Rect, after: usize, windows: Vec<Window>, shift: bool) -> Image {
    let last = SECONDS * 30 + after - 1;
    render_with(
        WIDTH,
        HEIGHT,
        last + 1,
        |f, snow| snow.set_dock(Some(if f < SECONDS * 30 { dock } else { later })),
        |_| windows.clone(),
        |_| Vec::new(),
        |frame, params| {
            if !shift {
                params.surface[DOCK].shift = 0;
            }
            if frame == last {
                (params.count, params.debris) = (0, 0);
            }
        },
    )
}

#[test]
fn the_dock_catches_snow_that_passes_windows_and_hides_what_is_behind_it() {
    let dock = dock_at(450.0, 200.0);
    let window = Window {
        id: 7,
        frame: Rect::new(100.0, 420.0, 200.0, 80.0),
        seen: 0.0,
    };
    let image = with_dock(dock, dock, 1, vec![window], true);
    image.save("dock");
    let pile = |x: f64| image.covered(Rect::new(x + 12.0, 405.0, 176.0, 15.0), 200);
    let (on_dock, on_window) = (pile(dock.x), pile(window.frame.x));
    let behind = image.covered(
        Rect::new(dock.x, dock.y + 7.0, dock.width, dock.height - 7.0),
        1,
    );
    let beside = image.covered(Rect::new(700.0, 490.0, 90.0, 10.0), 200);
    println!(
        "pile on the Dock {on_dock} px, on a window as wide {on_window}, inside the Dock {behind}, bottom beside it {beside}"
    );
    assert!(
        on_dock as f64 > 1.5 * on_window as f64,
        "the Dock catches flakes in front of windows too"
    );
    assert_eq!(behind, 0, "nothing is drawn inside the Dock");
    assert!(beside > 500, "the bottom pile goes on beside the Dock");
}

#[test]
fn a_dock_on_the_side_catches_snow_on_its_top_end_only() {
    // A Dock on the left edge, as Accessibility places it: the strip and the gap to the edge.
    let dock = Rect::new(0.0, 150.0, 80.0, 250.0);
    let image = with_dock(dock, dock, 1, Vec::new(), true);
    image.save("dock_left");
    let on_top = image.covered(Rect::new(4.0, dock.y - 14.0, 72.0, 14.0), 200);
    let inside = image.covered(
        Rect::new(0.0, dock.y + 7.0, dock.width, dock.height - 7.0),
        1,
    );
    let below = image.covered(Rect::new(0.0, HEIGHT as f64 - 10.0, 80.0, 10.0), 200);
    println!("on top of the Dock {on_top} px, inside it {inside}, bottom pile below it {below}");
    assert!(on_top > 300, "snow settles on the Dock's top end");
    assert_eq!(inside, 0, "nothing is drawn inside the Dock");
    assert!(
        below > 300,
        "the bottom pile goes on under a Dock that stops short of it"
    );
}

/// How far the snow top on a surface at `top` moved from `before` to `image` at each pixel column,
/// `width` pt from `from`: the median, and the share within 1 pt. A column that gained or lost all
/// its snow counts as far.
fn pile_moved(before: &Image, image: &Image, top: f64, from: f64, width: f64) -> (f64, f64) {
    let at = |image: &Image, x: f64| image.opaque_from(x, top - 14.0, top);
    let mut d: Vec<f64> = (0..(width * SCALE) as usize)
        .map(|i| from + i as f64 / SCALE)
        .map(|x| match (at(before, x), at(image, x)) {
            (Some(a), Some(b)) => (a - b).abs(),
            (None, None) => 0.0,
            _ => f64::INFINITY,
        })
        .collect();
    d.sort_by(f64::total_cmp);
    (
        d[d.len() / 2],
        d.iter().filter(|&&v| v <= 1.0).count() as f64 / d.len() as f64,
    )
}

#[test]
fn a_dock_that_widens_keeps_its_pile_in_place() {
    let dock = dock_at(400.0, 200.0);
    // A tile 61 pt wide, half on each side.
    let wider = dock_at(369.5, 261.0);
    let before = with_dock(dock, dock, 1, Vec::new(), true);
    let after = with_dock(dock, wider, 3, Vec::new(), true);
    let unshifted = with_dock(dock, wider, 3, Vec::new(), false);
    after.save("dock_widened");
    let moved = |image: &Image| pile_moved(&before, image, dock.y, 412.0, 176.0);
    let new_end = after.covered(Rect::new(375.0, 405.0, 20.0, 15.0), 200);
    let old_end = after.covered(Rect::new(420.0, 405.0, 20.0, 15.0), 200);
    let (median, within, unshifted_within) =
        (moved(&after).0, moved(&after).1, moved(&unshifted).1);
    println!(
        "pile top moved: median {median:.2} pt, {:.0}% within 1 pt (without the shift {:.0}%); new end {new_end} px, as wide inside {old_end} px",
        within * 100.0,
        unshifted_within * 100.0
    );
    assert!(median <= 0.5 && within >= 0.9, "the pile stays put");
    assert!(
        unshifted_within < 0.85,
        "the test can tell a pile that slid"
    );
    assert!(new_end * 4 < old_end, "the new end starts nearly empty");
}

#[test]
fn a_dock_that_narrows_drops_the_snow_of_its_ends() {
    let dock = dock_at(400.0, 200.0);
    // A tile 61 pt wide gone, half on each side.
    let narrower = dock_at(430.5, 139.0);
    let before = with_dock(dock, dock, 1, Vec::new(), true);
    let at_once = with_dock(dock, narrower, 1, Vec::new(), true);
    let after = with_dock(dock, narrower, 30, Vec::new(), true);
    after.save("dock_narrowed");
    let ends = |image: &Image| {
        image.covered(Rect::new(402.0, 405.0, 26.0, 15.0), 200)
            + image.covered(Rect::new(572.0, 405.0, 26.0, 15.0), 200)
    };
    let (_, in_place) = pile_moved(&before, &after, dock.y, 440.0, 120.0);
    let floor = |image: &Image| {
        pile_on(image, f64::from(HEIGHT), 402.0, 428.0)
            + pile_on(image, f64::from(HEIGHT), 572.0, 598.0)
    };
    println!(
        "ends {} px before, {} px 1 s after; the rest {:.0}% within 1 pt; floor beside {:.2} -> {:.2} pt",
        ends(&before),
        ends(&after),
        in_place * 100.0,
        floor(&at_once),
        floor(&after)
    );
    assert!(ends(&after) * 10 < ends(&before), "the ends are bare");
    assert!(in_place >= 0.97, "the rest stays put");
    // The clumps take about 0.3 s to fall the 80 pt.
    assert!(
        floor(&after) > floor(&at_once) + 2.0,
        "the snow lands beside the Dock"
    );
}

enum Transfer {
    None,
    Normal,
    Interrupted,
}

/// Two screens side by side under one window list. The last frame draws only piles.
fn two_screens(
    frames: usize,
    windows: impl Fn(usize) -> Vec<Window>,
    transfer: Transfer,
) -> [Image; 2] {
    let share = !matches!(transfer, Transfer::None);
    let mut interrupted = false;
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().expect("command queue");
    let size = CGSize::new(f64::from(WIDTH) * SCALE, f64::from(HEIGHT) * SCALE);
    let screens: Vec<_> = (0..2)
        .map(|i| {
            let target = Target::new(&device, size, SCALE);
            let snow = Snow::new(WIDTH, HEIGHT, DENSITIES[4].1, 30.0);
            let scene = Scene::new(&device);
            let area = Rect::new(
                f64::from(i) * f64::from(WIDTH),
                0.0,
                f64::from(WIDTH),
                f64::from(HEIGHT),
            );
            (target, std::cell::RefCell::new(snow), scene, area)
        })
        .collect();
    let mut ledger = Ledger::default();
    for frame in 0..frames {
        let snapshot = Snapshot {
            windows: windows(frame),
            ..Snapshot::default()
        };
        for (i, (target, snow, scene, area)) in screens.iter().enumerate() {
            let (windows, held) = snapshot.on(area);
            let mut snow = snow.borrow_mut();
            assert!(scene.resume(
                &queue,
                || true,
                || {
                    let copies = ledger.retry(i, &mut snow);
                    (*snow.params(), copies)
                }
            ));
            let incoming = if share {
                let ids: Vec<u32> = windows.iter().map(|w| w.id).collect();
                ledger.before(i, &mut snow, &ids)
            } else {
                Vec::new()
            };
            let mut params = *snow.step(&windows, &held);
            if frame == frames - 1 {
                (params.count, params.debris) = (0, 0);
            }
            let copies = Ledger::copies(&incoming, &snow);
            if matches!(transfer, Transfer::Interrupted) && !copies.is_empty() && !interrupted {
                assert!(!target.present_if(|texture| scene.render_while(
                    &queue,
                    texture,
                    &params,
                    &copies,
                    || {
                        interrupted = true;
                        false
                    }
                )));
                continue;
            }
            assert!(target.present(|texture| scene.render(&queue, texture, &params, &copies)));
            let done = queue.commandBuffer().expect("command buffer");
            done.commit();
            done.waitUntilCompleted();
            if share {
                ledger.after(i, &snow, scene.piles(), frame as f64 / 30.0);
            }
        }
    }
    assert_eq!(interrupted, matches!(transfer, Transfer::Interrupted));
    let image = |target: &Target| {
        let (width, bgra) = target.front_pixels();
        Image { width, bgra }
    };
    [image(&screens[0].0), image(&screens[1].0)]
}

#[test]
fn a_window_moved_to_another_screen_takes_its_pile_along() {
    let settle = SECONDS * 30;
    // On the left screen, then moved at once to the same place on the right one.
    let at = |x: f64| Window {
        id: 7,
        frame: Rect::new(x, 300.0, 300.0, 80.0),
        seen: 0.0,
    };
    let windows = move |frame: usize| vec![at(if frame < settle { 250.0 } else { 1050.0 })];
    let before = two_screens(settle, windows, Transfer::Normal);
    let moved = two_screens(settle + 3, windows, Transfer::Normal);
    let alone = two_screens(settle + 3, windows, Transfer::None);
    let resumed = two_screens(settle + 3, windows, Transfer::Interrupted);
    moved[1].save("moved_to_the_right_screen");
    let pile = |image: &Image| pile_on(image, 300.0, 262.0, 538.0);
    let (was, took, fresh, left) = (
        pile(&before[0]),
        pile(&moved[1]),
        pile(&alone[1]),
        pile(&moved[0]),
    );
    println!(
        "pile before {was:.2} pt; on the new screen {took:.2} pt, {fresh:.2} without sharing; left behind {left:.2}"
    );
    assert!(was > 1.5, "a pile to carry");
    assert!((took - was).abs() < 0.3, "the pile arrives whole");
    assert!(
        (pile(&resumed[1]) - took).abs() < 0.1,
        "a pause during the copy preserves the pile"
    );
    assert!(fresh < 1.0, "without sharing the window starts bare");
    assert!(left < 0.1, "nothing stays where the window was");
}

#[test]
fn a_replacement_window_masks_the_desktop_while_the_old_pile_spills() {
    let mut desk = Desk::new(288., 128., &[]);
    assert!(desk.add(64.) && desk.add(224.));
    let mut windows: Vec<_> = (1..DOCK as u32)
        .map(|id| Window {
            id,
            frame: Rect::new(0., 0., 128., 64.),
            seen: 0.,
        })
        .collect();
    let old = windows.clone();
    windows[0] = Window {
        id: 99,
        frame: Rect::new(152., 60., 136., 68.),
        seen: 0.1,
    };
    let image = render_with(
        288.,
        128.,
        2,
        |_, snow| snow.set_objects(desk.balls(), None),
        |i| if i == 0 { old.clone() } else { windows.clone() },
        |_| vec![],
        |i, p| {
            p.count = 0;
            if i == 1 {
                assert_eq!(p.surface[1].shed, 1.);
                assert_eq!(p.surface[2].order, 1);
            }
        },
    );
    assert!(image.at(64., 120.).1 > 0.94);
    assert_eq!(image.at(224., 120.).1, 0.);
}

#[test]
fn snowball_shapes_at_retina_scales() {
    let (w, h, floor) = (716., 240., 216.);
    let objects = [
        (32., vec![8.]),
        (76., vec![12.]),
        (132., vec![20.]),
        (206., vec![30.]),
        (305., vec![45.]),
        (434., vec![60.]),
        (568., vec![50., 36., 24.]),
        (666., vec![20., 12.]),
    ]
    .map(|(x, radii)| Saved { x, radii });
    let desk = Desk::new(w, floor, &objects);
    let mut snow = Snow::new(w as f32, h as f32, DENSITIES[0].1, 30.);
    snow.set_power_scale(0.);
    snow.set_objects(desk.balls(), None);
    let params = snow.step(&[], &[]);
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().expect("command queue");
    let scene = Scene::new(&device);
    for scale in [2., 3.] {
        let target = Target::new(&device, CGSize::new(w * scale, h * scale), scale);
        assert!(target.present(|texture| scene.render(&queue, texture, params, &[])));
        let done = queue.commandBuffer().expect("command buffer");
        done.commit();
        done.waitUntilCompleted();
        let (width, bgra) = target.front_pixels();
        let image = Image { width, bgra };
        image.save(&format!("snowballs-{scale}x-dark"));
        image.save_on(&format!("snowballs-{scale}x-light"), 240.);
        let below = (floor * scale) as usize * width * 4;
        assert!(image.bgra[below..].iter().all(|&v| v == 0));

        let pixels = |a: f64, b: f64| (a * scale) as usize..(b * scale) as usize;
        for (ball, [_, _, down, half]) in desk.balls().zip(params.ball_seams) {
            if half > 0. {
                let join = ball.center_y() + f64::from(down);
                let span = 0.8 * f64::from(half);
                for y in pixels(join - 1., join + 1.) {
                    for x in pixels(ball.x - span, ball.x + span) {
                        assert_eq!(image.bgra[(y * width + x) * 4 + 3], 255, "gap at {x},{y}");
                    }
                }
            }
        }

        // Quad derivatives concentrate the shading changes on alternate rows.
        for ball in desk.balls().take(2) {
            let mut contrast = [0; 2];
            let span = 0.6 * ball.r;
            for y in pixels(ball.center_y(), ball.center_y() + span) {
                for x in pixels(ball.x - span, ball.x + span) {
                    let i = (y * width + x) * 4 + 2;
                    let step = image.bgra[i].abs_diff(image.bgra[i + width * 4]);
                    contrast[y % 2] += u32::from(step).pow(2);
                }
            }
            let [even, odd] = contrast;
            assert!(odd < 2 * even && even < 2 * odd, "{scale}x {contrast:?}");
        }

        // Undo the squeeze and skip the foot so neither can pass for lumps.
        let loose = desk.balls().next().unwrap();
        let head = desk.balls().last().unwrap();
        for (ball, expected) in [(loose, 0.8..1.6), (head, 1.4..2.5)] {
            let [rx, ry] = ball.axes();
            let (mut near, mut far) = (f64::INFINITY, 0.0_f64);
            for y in pixels(ball.center_y() - 1.25 * ry, ball.center_y() + 0.5 * ry) {
                for x in pixels(ball.x - 1.25 * rx, ball.x + 1.25 * rx) {
                    let a = f64::from(image.bgra[(y * width + x) * 4 + 3]) / 255.;
                    if (0.3..0.9).contains(&a) {
                        let dx = ((x as f64 + 0.5) / scale - ball.x) / rx;
                        let dy = ((y as f64 + 0.5) / scale - ball.center_y()) / ry;
                        let r = ball.r * dx.hypot(dy) + (a - 0.5) / scale;
                        near = near.min(r);
                        far = far.max(r);
                    }
                }
            }
            let range = far - near;
            assert!(expected.contains(&range), "{scale}x relief {range} pt");
        }
    }
}

#[test]
fn balls_are_lit_from_the_upper_left_and_stay_behind_windows() {
    let desk = Desk::new(
        f64::from(WIDTH),
        f64::from(HEIGHT),
        &[
            Saved {
                x: 250.0,
                radii: vec![40.0],
            },
            Saved {
                x: 600.0,
                radii: vec![45.0, 30.0, 20.0],
            },
        ],
    );
    let balls: Vec<Ball> = desk.balls().collect();
    let window = Window {
        id: 9,
        frame: Rect::new(620.0, 300.0, 180.0, 120.0),
        seen: 0.0,
    };
    let image = render_with(
        WIDTH,
        HEIGHT,
        2,
        |_, snow| snow.set_objects(balls.iter().copied(), None),
        |_| vec![window],
        |_| Vec::new(),
        |_, p| p.count = 0,
    );
    image.save("objects");
    let (lit, a) = image.at(230.0, 440.0);
    let (shaded, b) = image.at(270.0, 480.0);
    assert!(a > 0.94 && b > 0.94, "opaque: {a} {b}");
    assert!(lit > shaded + 0.03, "lit {lit}, shaded {shaded}");
    // Past the edge only the faint dark rim, then nothing.
    let top = image.opaque_from(250., 415., 430.).unwrap();
    let (rim, rim_alpha) = image.at(250., top - 2. / SCALE);
    assert!(
        rim_alpha > 0.02 && rim_alpha < 0.3 && rim < 0.3,
        "{rim} {rim_alpha}"
    );
    assert_eq!(image.at(250., top - 4. / SCALE).1, 0.);
    assert_eq!(image.at(288.0, 422.0).1, 0.0);
    // The snowman's middle ball is hidden where the window covers it.
    assert_eq!(image.at(625.0, 384.0).1, 0.0);
    assert!(image.at(590.0, 384.0).1 > 0.94);
    assert!(image.at(605.0, 337.0).1 > 0.94, "the head");
}

#[test]
fn new_balls_show_over_deep_floor_snow_but_stay_behind_windows_and_the_dock() {
    let mut desk = Desk::new(288.0, 64.0, &[]);
    assert!(desk.add(40.0));
    assert!(desk.add(120.0));
    assert!(desk.add(224.0));
    let window = Window {
        frame: Rect::new(160.0, 4.0, 128.0, 60.0),
        ..WINDOW
    };
    let last = 60;
    let image = render_with(
        288.0,
        64.0,
        last + 1,
        |frame, snow| {
            snow.set_dock(Some(Rect::new(80.0, 24.0, 80.0, 40.0)));
            if frame == last {
                snow.set_objects(desk.balls(), None);
            }
        },
        |_| vec![window],
        |_| Vec::new(),
        |frame, p| {
            p.count = if frame == last {
                0
            } else {
                effects_render::MAX_PARTICLES as u32
            };
            p.supply[0] = p.count as f32;
            p.deposit *= 2.5;
        },
    );
    // The pile reaches above the entire 16 pt ball. Compare opposite sides at the same depth.
    assert_eq!(image.covered(Rect::new(32.0, 44.0, 16.0, 0.5), 240), 32);
    let lit = image.at(34.0, 56.0).0;
    let shaded = image.at(46.0, 56.0).0;
    assert!(lit > shaded + 0.03, "lit {lit}, shaded {shaded}");
    assert_eq!(image.at(120.0, 56.0).1, 0.0, "behind the Dock");
    assert_eq!(image.at(224.0, 56.0).1, 0.0, "behind the window");
}

fn rolled(width: f32, height: f32, frames: usize, path: [f64; 2]) -> (Image, f64) {
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().expect("command queue");
    let size = CGSize::new(f64::from(width) * SCALE, f64::from(height) * SCALE);
    let target = Target::new(&device, size, SCALE);
    let mut snow = Snow::new(width, height, DENSITIES[4].1, 30.0);
    let scene = Scene::new(&device);
    let mut picked = 0u32;
    for frame in 0..frames {
        let scoop = (frame == frames - 2).then_some(path);
        snow.set_objects(std::iter::empty(), scoop);
        let params = *snow.step(&[], &[]);
        assert!(target.present(|texture| scene.render(&queue, texture, &params, &[])));
        let done = queue.commandBuffer().expect("command buffer");
        done.commit();
        done.waitUntilCompleted();
        picked = picked.wrapping_add(scene.scooped());
    }
    let (width, bgra) = target.front_pixels();
    (Image { width, bgra }, effects_render::scooped_area(picked))
}

#[test]
fn a_rolling_ball_picks_up_the_floor_snow_it_passes() {
    let (image, area) = rolled(WIDTH, HEIGHT, SECONDS * 30, [200.0, 400.0]);
    image.save("scooped");
    let floor = f64::from(HEIGHT);
    let track = pile_on(&image, floor, 220.0, 380.0);
    let beside = pile_on(&image, floor, 450.0, 750.0);
    println!("floor pile {beside:.2} pt beside the track, {track:.2} in it");
    assert!(beside > 1.0, "{beside}");
    assert!(track < 0.4 * beside, "track {track}, beside {beside}");
    // What the ball took is what left its 200 pt of the floor.
    let left = 0.85 * beside * 200.0;
    assert!(
        (area / left - 1.0).abs() < 0.35,
        "picked {area}, left {left}"
    );
}

#[test]
fn rolling_on_the_dock_and_floor_leaves_separate_tracks_and_spares_windows() {
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().expect("command queue");
    let size = CGSize::new(f64::from(WIDTH) * SCALE, f64::from(HEIGHT) * SCALE);
    let target = Target::new(&device, size, SCALE);
    let mut snow = Snow::new(WIDTH, HEIGHT, DENSITIES[4].1, 30.0);
    let scene = Scene::new(&device);
    // Leave all three piles visible at the same x, with the Dock's origin away from zero.
    let dock = Rect::new(200.0, 100.0, 400.0, 80.0);
    snow.set_dock(Some(dock));
    snow.step(&[WINDOW], &[]);

    // Start each case with a flat 10 pt pile on every surface. Metal copies the array here.
    let heights = [10 * 256u32; effects_render::COLS];
    let pile = unsafe {
        device.newBufferWithBytes_length_options(
            std::ptr::NonNull::from(&heights).cast(),
            size_of_val(&heights),
            objc2_metal::MTLResourceOptions::StorageModeShared,
        )
    }
    .expect("pile buffer");
    let copies = [0, 1, DOCK].map(|slot| (pile.clone(), 0, slot));
    let floor_path = Some([240.0, 360.0]);
    let dock_path = Some([320.0, 480.0]);
    for (floor, top, length) in [
        (None, dock_path, 160.0),
        (floor_path, None, 120.0),
        (floor_path, dock_path, 280.0),
    ] {
        snow.set_objects(std::iter::empty(), floor);
        snow.set_dock_scoop(top);
        let mut params = *snow.step(&[WINDOW], &[]);
        params.count = 0;
        assert!(target.present(|texture| scene.render(&queue, texture, &params, &copies)));
        let done = queue.commandBuffer().expect("command buffer");
        done.commit();
        done.waitUntilCompleted();
        assert_eq!(effects_render::scooped_area(scene.scooped()), length * 8.5);

        let (width, bgra) = target.front_pixels();
        let image = Image { width, bgra };
        // The paths overlap in the middle. Each pile should lose snow only on its own path.
        for (y, path) in [
            (f64::from(HEIGHT), floor),
            (dock.y, top),
            (WINDOW.frame.y, None),
        ] {
            for x in [280.0, 340.0, 440.0, 520.0] {
                let cut = path.is_some_and(|[lo, hi]| (lo..hi).contains(&x));
                let height = pile_on(&image, y, x - 8.0, x + 8.0);
                assert_eq!(height, if cut { 1.5 } else { 10.0 }, "x={x} y={y}");
            }
        }
    }
}

#[test]
fn a_ball_picks_up_the_full_area_of_wide_floor_columns() {
    // Each column here spans four points, twice the usual area at the same height.
    let (image, area) = rolled(4096.0, 120.0, 540, [2600.0, 3200.0]);
    let track = pile_on(&image, 120.0, 2620.0, 3180.0);
    let beside = pile_on(&image, 120.0, 3300.0, 3900.0);
    assert!(beside > 1.0 && track < 0.4 * beside, "{track} vs {beside}");
    let expected = 0.85 * beside * 600.0;
    assert!(
        (area / expected - 1.0).abs() < 0.25,
        "picked {area}, expected {expected}"
    );
}
