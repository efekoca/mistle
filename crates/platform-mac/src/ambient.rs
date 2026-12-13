//! A small, click-through light layer between the wallpaper and Finder's icons.
//! It shares the screen's existing display link and pause gate. The HEIC stays in place.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};

use effects_core::wallpaper::MotionScene;
use effects_core::{MotionLevel, WINDS};
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPanel, NSScreen};
use objc2_core_foundation::CGSize;
use objc2_core_graphics::CGWindowLevelKey;
use objc2_foundation::{NSCalendar, NSCalendarUnit, NSDate};
use objc2_metal::{MTLCommandQueue, MTLDevice};

use crate::overlay::{self, Target};
use crate::{render, snow::Scene, stats, wallpaper::Library};

// A preference change never needs to close the panel or allocate a new surface.
static MOTION_LEVEL: AtomicU8 = AtomicU8::new(1);
static EXTRA_DETAILS: AtomicBool = AtomicBool::new(false);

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

fn local_strength(scene: MotionScene) -> Option<f32> {
    let now = NSCalendar::currentCalendar().components_fromDate(
        NSCalendarUnit::Hour | NSCalendarUnit::Minute,
        &NSDate::date(),
    );
    scene.strength((now.hour() * 60 + now.minute()) as u16)
}

/// Visible rectangle in the original file, measured from its top left.
fn params(screen: CGSize, (w, h): (u32, u32), light: f32) -> [f32; 8] {
    let (w, h) = (w as f32, h as f32);
    let (sw, sh) = (screen.width as f32, screen.height as f32);
    let scale = (w / sw).min(h / sh);
    let (x, y) = (sw * scale, sh * scale);
    [(w - x) * 0.5, (h - y) * 0.5, x, y, w, h, 0.0, light]
}

pub(crate) struct Motion {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    current: RefCell<Option<Backdrop>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Artwork {
    scene: MotionScene,
    params: [f32; 8],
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
        let rect = screen.frame();
        let Some(artwork) = MotionScene::from_id(scene).and_then(|effect| {
            let light = local_strength(effect)?;
            let size = library.active_variant(screen, scene)?;
            Some(Artwork {
                scene: effect,
                params: params(rect.size, size, light),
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
        let frame = Frame {
            target,
            artwork,
            clock: None,
            active: active.clone(),
        };
        panel.orderFrontRegardless();
        render::set_ambient(gate.clone(), Some(frame));
        stats::event(format!(
            "scene motion · {scene} {}x{} · strength {} · level {}",
            artwork.params[4],
            artwork.params[5],
            artwork.params[7],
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

pub(crate) struct Frame {
    target: Target,
    artwork: Artwork,
    clock: Option<MotionClock>,
    active: Arc<AtomicBool>,
}

/// Integrate the phase instead of multiplying uptime by a new speed on every switch.
/// Home runs the same clock in AuroraPreview.swift.
#[derive(Clone, Copy)]
struct MotionClock {
    last: f64,
    seconds: f64,
    amount: f64,
    rate: f64,
    drift: f64,
    detail_mix: f64,
}

impl MotionClock {
    fn sample(previous: Option<Self>, now: f64, level: u8, wind: usize, details: bool) -> Self {
        let drift = wind as f64 / (WINDS.len() - 1) as f64;
        let period = [20.0, 14.0, 10.0][usize::from(level)];
        let rate = 20.0 / period;
        let amount = f64::from(level);
        let Some(old) = previous else {
            return Self {
                last: now,
                seconds: now.rem_euclid(period) * rate,
                amount,
                rate,
                drift,
                detail_mix: if details { 1. } else { 0. },
            };
        };
        let dt = (now - old.last).max(0.);
        let blend = 1. - (-dt / 0.2).exp();
        let fade = dt / 0.35;
        Self {
            last: now,
            seconds: (old.seconds + dt * old.rate).rem_euclid(20.),
            amount: old.amount + blend * (amount - old.amount),
            rate: old.rate + blend * (rate - old.rate),
            drift: old.drift + (1. - (-dt / 0.8).exp()) * (drift - old.drift),
            detail_mix: if details {
                (old.detail_mix + fade).min(1.)
            } else {
                (old.detail_mix - fade).max(0.)
            },
        }
    }
}

fn due(last: Option<f64>, now: f64, saving: bool) -> bool {
    let period = if saving { 2.0 / 15.0 } else { 1.0 / 15.0 };
    last.is_none_or(|t| now - t >= period - 0.001)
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
            self.active.load(Relaxed)
                && !paused.load(Relaxed)
                && !render::REDUCE_MOTION.load(Relaxed)
        };
        if !enabled() || !due(self.clock.map(|c| c.last), now, power < 1.0) {
            return;
        }
        let level = MOTION_LEVEL.load(Relaxed);
        let clock = MotionClock::sample(
            self.clock,
            now,
            level,
            crate::control::WIND.load(Relaxed),
            EXTRA_DETAILS.load(Relaxed),
        );
        let mut params = [0.; 12];
        params[..8].copy_from_slice(&self.artwork.params);
        params[6] = now.rem_euclid(7.0) as f32;
        params[8] = clock.amount as f32;
        params[9] = clock.seconds as f32;
        params[10] = f32::from(self.artwork.scene as u8);
        params[11] = clock.drift as f32;
        if self.target.present_if(|surface| {
            scene.draw_motion(queue, surface, params, clock.detail_mix as f32, enabled) && enabled()
        }) {
            if self.clock.is_none() {
                stats::event(format!("scene motion first frame · motion level {level}"));
            }
            self.clock = Some(clock);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_details_fades_only_the_extra_light() {
        let off = MotionClock::sample(None, 0., 1, 1, false);
        let partial = MotionClock::sample(Some(off), 0.175, 1, 1, true);
        assert_eq!(partial.detail_mix, 0.5);
        let back = MotionClock::sample(Some(partial), 0.35, 1, 1, false);
        assert_eq!(back.detail_mix, 0.);
        let full = MotionClock::sample(Some(back), 1., 1, 1, true);
        assert_eq!(full.detail_mix, 1.);
        assert!((full.seconds - MotionClock::sample(None, 1., 1, 1, false).seconds).abs() < 1e-6);
    }

    #[test]
    fn all_three_speeds_are_independent_of_frame_rate() {
        for (level, period) in [(0, 20), (1, 14), (2, 10)] {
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
        let mut clock = MotionClock::sample(None, 19.98, 0, 1, false);
        for level in [2, 0, 1, 2] {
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
            assert!((clock.amount - f64::from(level)).abs() < 0.001);
        }
    }

    #[test]
    fn chimney_smoke_eases_into_a_wind_change_without_restarting_the_cycle() {
        let calm = MotionClock::sample(None, 1., 1, 0, false);
        let blizzard = WINDS.len() - 1;
        let same = MotionClock::sample(Some(calm), 1., 1, blizzard, false);
        assert_eq!(same.drift, 0.);
        let turning = MotionClock::sample(Some(same), 1.8, 1, blizzard, false);
        assert!((turning.drift - 0.63212).abs() < 0.001);
        let steady = MotionClock::sample(Some(turning), 9., 1, blizzard, false);
        assert!((steady.drift - 1.).abs() < 0.001);
        assert!((steady.seconds - MotionClock::sample(None, 9., 1, 0, false).seconds).abs() < 1e-6);
    }

    #[test]
    fn fill_keeps_the_light_in_the_lantern_across_screen_shapes() {
        for (sw, sh, w, h, x, y) in [
            (1512., 982., 3840, 2400, 1012., 1173.),
            (1920., 1080., 3840, 2160, 1012., 1029.),
            (3440., 1440., 5120, 2160, 1504., 1029.),
            (1920., 800., 5120, 2160, 1504., 1029.),
        ] {
            let [left, top, width, height, ..] = params(CGSize::new(sw, sh), (w, h), 1.);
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
}
