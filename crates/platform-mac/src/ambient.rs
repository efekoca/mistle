//! A small, click-through light layer between the wallpaper and Finder's icons.
//! It shares the screen's existing display link and pause gate. The HEIC stays in place.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, Ordering::Relaxed};

use effects_core::MotionLevel;
use effects_core::wallpaper::motion::{MotionClock, due, motion_uniforms};
use effects_core::wallpaper::skein::{self, Sky, Strip, Watch};
use effects_core::wallpaper::{Light, MotionScene};
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPanel, NSScreen};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGWindowLevelKey;
use objc2_foundation::{NSCalendar, NSCalendarUnit, NSDate};
use objc2_metal::{MTLCommandQueue, MTLDevice};
use objc2_quartz_core::CATransaction;

use crate::overlay::{self, Target, Texture};
use crate::{render, snow::Scene, stats, wallpaper::Library};

// A preference change never needs to close the panel or allocate a new surface.
static MOTION_LEVEL: AtomicU8 = AtomicU8::new(1);
static EXTRA_DETAILS: AtomicBool = AtomicBool::new(false);
static MINUTE: AtomicU16 = AtomicU16::new(0);

pub(crate) fn set_motion(level: MotionLevel, details: bool) {
    EXTRA_DETAILS.store(details, Relaxed);
    let value = match level {
        MotionLevel::Gentle => 0,
        MotionLevel::Natural => 1,
        MotionLevel::Vivid => 2,
    };
    if MOTION_LEVEL.swap(value, Relaxed) != value {
        stats::event(format!("scene motion level · {level:?}"));
    }
}

fn local_minute() -> u16 {
    let now = NSCalendar::currentCalendar().components_fromDate(
        NSCalendarUnit::Hour | NSCalendarUnit::Minute,
        &NSDate::date(),
    );
    (now.hour() * 60 + now.minute()) as u16
}

/// Visible rectangle in the original file, measured from its top left.
fn params(screen: CGSize, (w, h): (u32, u32)) -> [f32; 6] {
    let (w, h) = (w as f32, h as f32);
    let (sw, sh) = (screen.width as f32, screen.height as f32);
    let scale = (w / sw).min(h / sh);
    let (x, y) = (sw * scale, sh * scale);
    [(w - x) * 0.5, (h - y) * 0.5, x, y, w, h]
}

pub(crate) struct Motion {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    current: RefCell<Option<Backdrop>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Artwork {
    scene: MotionScene,
    params: [f32; 6],
}

struct Backdrop {
    panel: Retained<NSPanel>,
    gate: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
    artwork: Artwork,
}

impl Motion {
    pub fn new(device: Retained<ProtocolObject<dyn MTLDevice>>) -> Self {
        Self {
            device,
            current: RefCell::default(),
        }
    }

    pub fn hide(&self) {
        let previous = self.current.take();
        if let Some(old) = previous {
            old.active.store(false, Relaxed);
            old.panel.close();
            render::set_ambient(old.gate, None);
            stats::event("scene motion stopped".into());
        }
    }

    pub fn update(
        &self,
        gate: &Arc<AtomicBool>,
        screen: &NSScreen,
        library: &Library,
        scene: &str,
    ) {
        let minute = local_minute();
        MINUTE.store(minute, Relaxed);
        let rect = screen.frame();
        let Some(artwork) = MotionScene::from_id(scene).and_then(|effect| {
            let size = library.active_variant(screen, scene)?;
            Some(Artwork {
                scene: effect,
                params: params(rect.size, size),
            })
        }) else {
            self.hide();
            return;
        };
        if self
            .current
            .borrow()
            .as_ref()
            .is_some_and(|old| old.artwork == artwork)
        {
            return;
        }
        self.hide();
        // Only soft lighting goes into this surface. All detail stays at native resolution.
        let ratio = (1152.0 / rect.size.width.max(rect.size.height)).min(1.0);
        let pixels = CGSize::new(
            (rect.size.width * ratio).ceil(),
            (rect.size.height * ratio).ceil(),
        );
        let panel = overlay::bare(
            screen.mtm(),
            rect,
            CGWindowLevelKey::DesktopWindowLevelKey,
            1,
        );
        let target = Target::new(&self.device, pixels, ratio);
        let view = panel.contentView().expect("ambient view");
        view.setLayer(Some(&target.layer));
        view.setWantsLayer(true);
        let active = Arc::new(AtomicBool::new(true));
        let light = Light::at(minute);
        let frame = Frame {
            sky: SkyLayer::new(self.device.clone(), rect.size, screen.backingScaleFactor()),
            target,
            artwork,
            light,
            clock: None,
            active: active.clone(),
        };
        panel.orderFrontRegardless();
        render::set_ambient(gate.clone(), Some(frame));
        stats::event(format!(
            "scene motion · {scene} {}x{} · strength {} · level {}",
            artwork.params[4],
            artwork.params[5],
            light.lamps,
            panel.level()
        ));
        self.current.replace(Some(Backdrop {
            panel,
            gate: gate.clone(),
            active,
            artwork,
        }));
    }
}

/// A strip of sky at the full resolution of the screen. The geese need the pixels, but only
/// there and only while they cross.
struct Band(Target);

impl Band {
    fn new(sky: &SkyLayer, strip: Strip, backdrop: &Target) -> Self {
        let (top, rows) = (f64::from(strip.top), f64::from(strip.height));
        let size = CGSize::new((sky.size.width * sky.scale).ceil(), rows);
        let target = Target::new(&sky.device, size, sky.scale);
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        target.layer.setFrame(CGRect::new(
            CGPoint::new(0.0, sky.size.height - (top + rows) / sky.scale),
            CGSize::new(size.width / sky.scale, rows / sky.scale),
        ));
        backdrop.layer.addSublayer(&target.layer);
        CATransaction::commit();
        stats::event(format!("geese on {rows} rows"));
        Self(target)
    }
}

impl Drop for Band {
    fn drop(&mut self) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.0.layer.removeFromSuperlayer();
        CATransaction::commit();
    }
}

struct SkyLayer {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    size: CGSize,
    /// Pixels in a point, up to a 4K screen's worth.
    scale: f64,
    watch: Watch,
    band: Option<Band>,
}

impl SkyLayer {
    fn new(device: Retained<ProtocolObject<dyn MTLDevice>>, size: CGSize, backing: f64) -> Self {
        Self {
            device,
            size,
            scale: backing.min(3840.0 / size.width),
            watch: Watch::default(),
            band: None,
        }
    }

    fn draw(
        &mut self,
        backdrop: &Target,
        artwork: [f32; 6],
        daylight: f32,
        now: f64,
        power_saving: bool,
        paint: impl FnOnce(&Texture, [f32; skein::UNIFORM_FLOATS]) -> bool,
    ) {
        let screen = [self.size.width, self.size.height].map(|side| (side * self.scale) as f32);
        match self
            .watch
            .look(now, artwork, screen, daylight, power_saving)
        {
            Sky::Empty => self.band = None,
            Sky::Unchanged => {}
            Sky::Frame(strip, uniforms) => {
                if self.band.is_none() {
                    self.band = Some(Band::new(self, strip, backdrop));
                }
                if let Some(Band(target)) = &mut self.band {
                    target.present_if(|surface| paint(surface, uniforms));
                }
            }
        }
    }
}

pub(crate) struct Frame {
    sky: SkyLayer,
    target: Target,
    artwork: Artwork,
    light: Light,
    clock: Option<MotionClock>,
    active: Arc<AtomicBool>,
}

fn level_from_u8(value: u8) -> MotionLevel {
    match value {
        0 => MotionLevel::Gentle,
        2 => MotionLevel::Vivid,
        _ => MotionLevel::Natural,
    }
}

fn motion_enabled(active: bool, paused: bool, reduce_motion: bool) -> bool {
    active && !paused && !reduce_motion
}

impl Frame {
    pub fn draw(
        &mut self,
        scene: &Scene,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        paused: &AtomicBool,
        now: f64,
        power: f32,
    ) {
        let enabled = || {
            motion_enabled(
                self.active.load(Relaxed),
                paused.load(Relaxed),
                render::REDUCE_MOTION.load(Relaxed),
            )
        };
        if !enabled() {
            return;
        }
        self.sky.draw(
            &self.target,
            self.artwork.params,
            self.light.daylight,
            now,
            power < 1.0,
            |surface, params| scene.draw_skein(queue, surface, params, enabled) && enabled(),
        );
        if !due(self.clock.map(|c| c.last), now, power < 1.0) {
            return;
        }
        let level_code = MOTION_LEVEL.load(Relaxed);
        let clock = MotionClock::sample(
            self.clock,
            now,
            level_from_u8(level_code),
            render::weather(now).presets.1,
            EXTRA_DETAILS.load(Relaxed),
        );
        let Artwork {
            scene: effect,
            params,
        } = self.artwork;
        let passed = self.clock.map_or(0.0, |old| now - old.last);
        let light = self.light.toward(Light::at(MINUTE.load(Relaxed)), passed);
        let params = motion_uniforms(params, effect, light, now, &clock, false);
        if self.target.present_if(|surface| {
            scene.draw_motion(queue, surface, params, clock.detail_mix as f32, enabled) && enabled()
        }) {
            if self.clock.is_none() {
                stats::event(format!(
                    "scene motion first frame · motion level {level_code}"
                ));
            }
            self.clock = Some(clock);
            self.light = light;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::WINDS;

    #[test]
    fn changing_details_fades_only_the_extra_light() {
        let off = MotionClock::sample(None, 0., MotionLevel::Natural, 1, false);
        let partial = MotionClock::sample(Some(off), 0.175, MotionLevel::Natural, 1, true);
        assert_eq!(partial.detail_mix, 0.5);
        let back = MotionClock::sample(Some(partial), 0.35, MotionLevel::Natural, 1, false);
        assert_eq!(back.detail_mix, 0.);
        let full = MotionClock::sample(Some(back), 1., MotionLevel::Natural, 1, true);
        assert_eq!(full.detail_mix, 1.);
        assert!(
            (full.seconds - MotionClock::sample(None, 1., MotionLevel::Natural, 1, false).seconds)
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn the_geese_get_a_strip_only_while_they_cross() {
        let device = objc2_metal::MTLCreateSystemDefaultDevice().unwrap();
        let backdrop = Target::new(&device, CGSize::new(1152., 720.), 0.76);
        let mut sky = SkyLayer::new(device, CGSize::new(1512., 945.), 2.);
        let artwork = [0., 0., 3840., 2400., 3840., 2400.];
        let mut bands = |now, daylight| {
            sky.draw(&backdrop, artwork, daylight, now, false, |_, _| true);
            let layers = unsafe { backdrop.layer.sublayers() };
            layers.map_or(Vec::new(), |all| all.iter().map(|l| l.frame()).collect())
        };
        let Sky::Frame(strip, _) = Watch::default().look(0., artwork, [3024., 1890.], 1., false)
        else {
            panic!("no flight at take-off");
        };
        let (top, height) = (f64::from(strip.top) / 2., f64::from(strip.height) / 2.);
        let band = CGRect::new(
            CGPoint::new(0., 945. - top - height),
            CGSize::new(1512., height),
        );
        assert_eq!(bands(0., 1.), [band]);
        assert_eq!(bands(6., 1.), [band]);
        assert_eq!(bands(60., 1.), []);
        assert_eq!(bands(240., 1.).len(), 1);
        assert_eq!(bands(241., 0.), []);
    }

    #[test]
    fn all_three_speeds_are_independent_of_frame_rate() {
        for (level, period) in [
            (MotionLevel::Gentle, 20),
            (MotionLevel::Natural, 14),
            (MotionLevel::Vivid, 10),
        ] {
            for fps in [7, 10, 15] {
                let start = 140_002.;
                let initial = MotionClock::sample(None, start, level, 1, false);
                let mut clock = initial;
                for n in 1..=period * fps {
                    clock = MotionClock::sample(
                        Some(clock),
                        start + f64::from(n) / f64::from(fps),
                        level,
                        1,
                        false,
                    );
                    if n == period * fps / 2 {
                        assert!((clock.seconds - initial.seconds - 10.).abs() < 0.0001);
                    }
                }
                assert!((clock.seconds - initial.seconds).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn changing_level_mid_wave_keeps_the_phase_and_eases_the_height() {
        let mut clock = MotionClock::sample(None, 19.98, MotionLevel::Gentle, 1, false);
        for (level, expected) in [
            (MotionLevel::Vivid, 2.0),
            (MotionLevel::Gentle, 0.0),
            (MotionLevel::Natural, 1.0),
            (MotionLevel::Vivid, 2.0),
        ] {
            let previous = clock;
            clock = MotionClock::sample(Some(clock), clock.last, level, 1, false);
            assert_eq!(previous.seconds, clock.seconds);
            assert_eq!(previous.amount, clock.amount);
            for _ in 0..30 {
                let next = MotionClock::sample(Some(clock), clock.last + 1. / 15., level, 1, false);
                let delta = (next.seconds - clock.seconds).rem_euclid(20.);
                assert!((0.066..0.134).contains(&delta));
                assert!((next.amount - clock.amount).abs() < 0.57);
                clock = next;
            }
            assert!((clock.amount - expected).abs() < 0.001);
        }
    }

    #[test]
    fn chimney_smoke_eases_into_a_wind_change_without_restarting_the_cycle() {
        let calm = MotionClock::sample(None, 1., MotionLevel::Natural, 0, false);
        let blizzard = WINDS.len() - 1;
        let same = MotionClock::sample(Some(calm), 1., MotionLevel::Natural, blizzard, false);
        assert_eq!(same.drift, 0.);
        let turning = MotionClock::sample(Some(same), 1.8, MotionLevel::Natural, blizzard, false);
        assert!((turning.drift - 0.63212).abs() < 0.001);
        let steady = MotionClock::sample(Some(turning), 9., MotionLevel::Natural, blizzard, false);
        assert!((steady.drift - 1.).abs() < 0.001);
        assert!(
            (steady.seconds
                - MotionClock::sample(None, 9., MotionLevel::Natural, 0, false).seconds)
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn fill_keeps_the_light_in_the_lantern_across_screen_shapes() {
        for (sw, sh, w, h, x, y) in [
            (1512., 982., 3840, 2400, 1012., 1173.),
            (1920., 1080., 3840, 2160, 1012., 1029.),
            (3440., 1440., 5120, 2160, 1504., 1029.),
            (1920., 800., 5120, 2160, 1504., 1029.),
        ] {
            let [left, top, width, height, ..] = params(CGSize::new(sw, sh), (w, h));
            let fill = (sw / f64::from(w)).max(sh / f64::from(h));
            let expected_x = sw * 0.5 + (x - f64::from(w) * 0.5) * fill;
            let expected_y = sh * 0.5 + (y - f64::from(h) * 0.5) * fill;
            assert!(((x - f64::from(left)) * sw / f64::from(width) - expected_x).abs() < 0.001);
            assert!(((y - f64::from(top)) * sh / f64::from(height) - expected_y).abs() < 0.001);
        }
    }

    #[test]
    fn light_uses_existing_ticks_and_slows_in_power_saver() {
        for fps in [15, 20, 30, 60] {
            for saving in [false, true] {
                let mut last = None;
                let mut count = 0;
                for i in 0..2 * fps {
                    let now = f64::from(i) / f64::from(fps);
                    if due(last, now, saving) {
                        count += 1;
                        last = Some(now);
                    }
                }
                assert_eq!(
                    count,
                    match (fps, saving) {
                        (20, false) => 20,
                        (20, true) => 14,
                        (_, true) => 15,
                        (_, false) => 30,
                    }
                );
            }
        }
    }

    #[test]
    fn reduce_motion_and_pause_suppress_all_motion_draws() {
        assert!(motion_enabled(true, false, false));
        assert!(!motion_enabled(false, false, false));
        assert!(!motion_enabled(true, true, false));
        assert!(!motion_enabled(true, false, true));
        assert!(!motion_enabled(true, true, true));
    }
}
