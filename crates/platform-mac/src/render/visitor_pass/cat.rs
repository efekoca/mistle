use super::*;
use effects_core::cat::{Beat, CatTiming, Facing, Frame as CatFrame, IdleSample, State, art};
use effects_core::{CatCoat, plow::Plow};
use effects_render::cat::Cat;

mod video;

const IDLE: Option<IdleSample> = Some(IdleSample {
    idle_ms: 30_000,
    stale: false,
});

fn stroll(snow: &Snow) -> Cat {
    let timing = CatTiming {
        sit_to_loaf: [4000; 2],
        loaf_to_lie_down: [1; 2],
        sleep_to_wake: [1; 2],
        walk_stroll: [4700; 2],
        rise_percent: 100,
        stroll_percent: 100,
        ..CatTiming::default()
    };
    let mut cat = Cat::new(17, snow, timing);
    for _ in 0..1500 {
        if cat
            .step(snow, IDLE, &Visit::default(), &Plow::default())
            .state
            == State::Start
        {
            return cat;
        }
    }
    panic!("no stroll");
}

fn sit(stage: &Stage, coat: CatCoat) {
    stage.scene.update_cat(
        coat,
        || Cat::new(17, &stage.snow, CatTiming::default()),
        |cat| {
            let f = cat.step(&stage.snow, IDLE, &stage.visit, &Plow::default());
            assert_eq!(f.state, State::Sit);
        },
    );
}

#[test]
fn coats_are_premultiplied_at_native_size_and_always_behind_windows() {
    for scale in [1, 2, 3] {
        let mut stage = Stage::new([192, 144], scale, 30, None);
        let mut previous = Vec::new();
        for coat in [
            CatCoat::Ginger,
            CatCoat::Grey,
            CatCoat::Black,
            CatCoat::White,
        ] {
            sit(&stage, coat);
            stage.draw(&[]);
            let image = stage.target.front_pixels().1;
            let (edges, over) = effects_render::premultiplied_check(&image);
            assert!(edges > 100 && over == 0, "{coat:?} {edges} {over}");
            assert!(image != previous);
            let height = (144 * scale - stage.top()) as f32 / scale as f32;
            assert!((41. ..=44.).contains(&height), "{height}");
            sit(&stage, coat);
            stage.draw(&[]);
            assert!(image == stage.target.front_pixels().1);
            previous = image;
        }
        stage.draw_with_windows(
            &[],
            &[Window {
                id: 1,
                frame: Rect::new(0., 0., 192., 144.),
                seen: 0.,
            }],
        );
        assert!(stage.target.front_pixels().1.iter().all(|&c| c == 0));
        stage.scene.remove_cat();
        assert!(stage.scene.cat_space().is_none());
    }
}

#[test]
fn snow_covers_the_paws_on_both_supports_without_a_boot_print() {
    for scale in [1, 2, 3] {
        for dock in [None, Some(Rect::new(8., 96., 176., 48.))] {
            let mut stage = Stage::new([192, 144], scale, 30, dock);
            sit(&stage, CatCoat::Ginger);
            let bare = stage.crown(0);
            let ground = if dock.is_some() { 96 } else { 144 };
            for h in [4, if dock.is_some() { 12 } else { 22 }] {
                let rise = (bare - stage.crown(h)) as f32 / scale as f32;
                let burial = h as f32 - rise;
                let expected = (0.3 * h as f32).min(6.);
                assert!((burial - expected).abs() <= 1., "{scale}x: {h} - {rise}");
                let snow = stage.snow.params();
                assert_eq!((snow.boots, snow.foot_load), ([0.; 4], 0.));
                let both = stage.target.front_pixels().1;
                stage.scene.remove_cat();
                stage.crown(h);
                let bed = stage.target.front_pixels().1;
                let row = (ground - h as usize + 1) * scale * 192 * scale * 4;
                // The bed transmits 3% of the covered paw.
                let mut covered = 0;
                for (a, b) in bed[row..].chunks_exact(4).zip(both[row..].chunks_exact(4)) {
                    if a[3] >= 247 {
                        assert!(
                            a.iter()
                                .zip(b)
                                .all(|(&c, &v)| (c..=c.saturating_add(8)).contains(&v))
                        );
                        covered += usize::from(b[3] > a[3]);
                    }
                }
                if h > 4 {
                    assert!(covered > 0);
                }
                sit(&stage, CatCoat::Ginger);
            }
        }
    }
}

#[test]
fn dock_turn_keeps_clearance_and_loss_starts_landing_on_the_next_frame() {
    let dock = Rect::new(32., 96., 224., 48.);
    for scale in [1, 2, 3] {
        let mut stage = Stage::new([288, 144], scale, 15, Some(dock));
        let mut turn = false;
        let mut left = false;
        let mut landed = false;
        let mut top = 0;
        let mut drop = None;
        let touchdown = (CatTiming::fall_ms(144. - dock.y) * 15).div_ceil(1000);
        for i in 0..300 {
            if left && drop.is_none() {
                top = stage.top();
                stage.snow.set_dock(None);
                drop = Some(i);
            }
            stage.scene.update_cat(
                CatCoat::Grey,
                || stroll(&stage.snow),
                |cat| {
                    let f = cat.step(&stage.snow, IDLE, &stage.visit, &Plow::default());
                    assert!((80. ..=208.).contains(&f.x));
                    assert_eq!(f.on_dock, drop.is_none());
                    turn |= f.state == State::Turn;
                    left |= f.facing == Facing::Left && f.state == State::Walk;
                    if drop == Some(i) {
                        assert_eq!((f.state, f.local_ms), (State::Land, 0.));
                    }
                    landed |= drop.is_some() && f.state == State::Stand;
                },
            );
            stage.draw(&[]);
            if drop.is_some_and(|start| i == start + touchdown) {
                assert!(stage.top() > top + 12 * scale);
            }
            if landed {
                break;
            }
        }
        assert!(turn && left && landed);
        assert!(stage.top() >= 96 * scale);
    }
}

#[test]
fn hesper_and_plow_cross_in_front_of_the_cat() {
    for scale in [1, 2, 3] {
        for visiting in [false, true] {
            let size = [256., 144.];
            let mut stage = Stage::new([256, 144], scale, 30, None);
            sit(&stage, CatCoat::Ginger);
            stage.draw(&[]);
            let back = stage.target.front_pixels().1;
            let mut plow = Plow::default();
            if visiting {
                stage.visit.start(size, None, &[]);
                while stage
                    .visit
                    .step(1. / 30., size, None, false)
                    .unwrap()
                    .anchor[0]
                    < 86.
                {}
                advance_visit(&stage.scene, &mut stage.snow, &mut stage.visit, None, false);
            } else {
                plow.start(size, None);
                let frame = plow.step(1.55, size, None, false, false).unwrap();
                stage.scene.set_plow(Some(frame.pose));
            }
            stage.scene.update_cat(
                CatCoat::Ginger,
                || unreachable!(),
                |cat| {
                    let f = cat.step(&stage.snow, IDLE, &stage.visit, &plow);
                    assert_eq!(
                        f.state,
                        if visiting {
                            State::SitFront
                        } else {
                            State::Sit
                        }
                    );
                },
            );
            stage.draw(&[]);
            let both = stage.target.front_pixels().1;
            stage.scene.remove_cat();
            stage.draw(&[]);
            let front = stage.target.front_pixels().1;
            let mut overlap = 0;
            for ((a, b), p) in front
                .chunks_exact(4)
                .zip(back.chunks_exact(4))
                .zip(both.chunks_exact(4))
            {
                if a[3] == 255 && b[3] == 255 {
                    overlap += 1;
                    assert!(a.iter().zip(p).all(|(x, y)| x.abs_diff(*y) <= 3));
                }
            }
            assert!(overlap > 100 * scale * scale, "{overlap} at {scale}x");
        }
    }
}

#[test]
fn paused_ticker_with_a_cat_never_acquires_or_submits() {
    for scale in [1, 2, 3] {
        let mut stage = Stage::new([192, 144], scale, 30, None);
        sit(&stage, CatCoat::Ginger);
        stage.draw(&[]);
        let ticker = Ticker::new(stage.display(0, Windows::default()));
        let s = ticker.ivars();
        s.paused.store(true, Relaxed);
        for i in 0..60 {
            ticker.frame(i as f64);
        }
        assert_eq!(s.target.acquisitions.get(), 1);
        assert_eq!(s.scene.submissions.get(), 1);
        assert_eq!(s.last_commit.get(), 0.);
    }
}

#[test]
fn landing_blends_snow_height_smoothly_without_an_initial_jump() {
    let dock = Rect::new(32., 96., 224., 48.);
    let run = |dock_snow: u32, floor_snow: u32, reduced: bool| {
        let mut stage = Stage::new([288, 144], 2, 30, Some(dock));
        stage.snow.set_reduce_motion(reduced);
        sit(&stage, CatCoat::Ginger);
        let floor_pile = {
            let buf = unsafe {
                stage.queue.device().newBufferWithBytes_length_options(
                    NonNull::from(&[floor_snow * 256; COLS]).cast(),
                    size_of::<[u32; COLS]>(),
                    MTLResourceOptions::StorageModeShared,
                )
            }
            .unwrap();
            (buf, 0, 0)
        };
        let dock_pile = stage.pile([dock_snow * 256; COLS]);
        stage.draw(&[floor_pile, dock_pile]);
        let before = stage.top();

        stage.snow.set_dock(None);
        let mut tops = Vec::new();
        let mut landed = false;
        let timeout = CatTiming::fall_ms(144. - dock.y)
            + CatTiming::default().clip(State::Land).duration[reduced as usize];
        for i in 0..=(timeout * 30).div_ceil(1000) {
            let mut state = State::Sit;
            stage.scene.update_cat(
                CatCoat::Ginger,
                || unreachable!(),
                |cat| {
                    let f = cat.step(&stage.snow, IDLE, &stage.visit, &Plow::default());
                    state = f.state;
                    if i == 0 {
                        assert_eq!(f.state, State::Land);
                    }
                },
            );
            stage.draw(&[]);
            tops.push(stage.top());
            if state == State::Stand {
                landed = true;
                break;
            }
        }
        assert!(landed);
        (before, tops)
    };

    for reduced in [false, true] {
        let (_, bare_tops) = run(0, 0, reduced);
        let (bare_before, snowy_floor_tops) = run(0, 22, reduced);
        let (snowy_before, snowy_dock_tops) = run(12, 0, reduced);

        // At t=0 floor snow has zero weight: bare Dock -> snowy floor starts at the exact bare height.
        assert_eq!(snowy_floor_tops[0], bare_tops[0]);
        // At t=0 held Dock snow still lifts the cat (~8.4 pt = ~17 px at 2x above bare Dock).
        assert!(snowy_dock_tops[0] + 12 < bare_tops[0]);
        assert!(snowy_dock_tops[0].abs_diff(snowy_before) <= 4);
        assert!(snowy_floor_tops[0].abs_diff(bare_before) <= 4);

        // The landing pose moves the silhouette on its own, so judge the snow lift
        // against the bare run frame by frame: floor lift only grows, Dock lift only fades.
        for (tops, grows) in [(&snowy_floor_tops, true), (&snowy_dock_tops, false)] {
            assert_eq!(tops.len(), bare_tops.len());
            let lift: Vec<i64> = bare_tops
                .iter()
                .zip(tops)
                .map(|(&b, &t)| b as i64 - t as i64)
                .collect();
            for pair in lift.windows(2) {
                let step = if grows {
                    pair[1] - pair[0]
                } else {
                    pair[0] - pair[1]
                };
                assert!(
                    step >= -2,
                    "reduced={reduced}: lift steps back {} -> {}",
                    pair[0],
                    pair[1]
                );
            }
            assert!(*tops.last().unwrap() > tops[0] + 40);
        }
    }
}

#[test]
fn secondary_auto_hide_dock_does_not_move_or_recreate_the_cat() {
    let windows = Windows::default();
    let dock = Rect::new(32., 96., 192., 48.);
    let screens = [0, 1].map(|i| Stage::new([256, 144], 1, 30, None).display(i, windows.clone()));
    let tick = |i: usize| {
        let s = &screens[i];
        let dock = *s.dock.lock().unwrap();
        let mut snow = s.snow.borrow_mut();
        crate::dock::set_snow_dock(&mut snow, dock);
        s.update_cat_in(screens.iter(), &snow, dock, CatCoat::Ginger);
        // The ticker steps the resident with the desk, after ownership is settled.
        s.scene.with_cat(|cat| {
            if let Some(cat) = cat {
                cat.step(&snow, IDLE, &s.visit.borrow(), &Plow::default());
            }
        });
    };

    // Place a walking cat on primary so any recreation (which starts in Sit) would shrink space().
    screens[0].scene.update_cat(
        CatCoat::Ginger,
        || stroll(&screens[0].snow.borrow()),
        |cat| {
            while cat
                .step(
                    &screens[0].snow.borrow(),
                    IDLE,
                    &screens[0].visit.borrow(),
                    &Plow::default(),
                )
                .state
                != State::Walk
            {}
        },
    );
    assert!(screens[0].scene.cat_space().unwrap().width > 120.);

    // Auto-hide Dock opens on secondary, then closes: primary keeps the same walking cat.
    *screens[1].dock.lock().unwrap() = Some(dock);
    tick(1);
    tick(0);
    assert!(screens[0].scene.has_cat() && !screens[1].scene.has_cat());
    assert!(screens[0].scene.cat_space().unwrap().width > 120.);
    *screens[1].dock.lock().unwrap() = None;
    tick(1);
    tick(0);
    assert!(screens[0].scene.has_cat() && !screens[1].scene.has_cat());
    assert!(screens[0].scene.cat_space().unwrap().width > 120.);

    // Turning primary off moves the cat to secondary; hiding secondary's Dock keeps it on secondary.
    screens[0].enabled.store(false, Relaxed);
    *screens[1].dock.lock().unwrap() = Some(dock);
    tick(1);
    assert!(!screens[0].scene.has_cat() && screens[1].scene.has_cat());
    let on_dock_y = screens[1].scene.cat_space().unwrap().y;
    screens[0].enabled.store(true, Relaxed);
    *screens[1].dock.lock().unwrap() = None;
    tick(0);
    for _ in 0..5 {
        tick(1);
    }
    assert!(!screens[0].scene.has_cat() && screens[1].scene.has_cat());
    assert!(screens[1].scene.cat_space().unwrap().y > on_dock_y);
}

#[test]
fn changing_displays_and_disabling_the_cat_both_discard_the_dusting() {
    let windows = Windows::default();
    let screens = [0, 1].map(|i| Stage::new([256, 144], 1, 30, None).display(i, windows.clone()));
    let tick = |i: usize, idle| {
        let s = &screens[i];
        let mut snow = s.snow.borrow_mut();
        snow.set_density(DENSITIES[4].1);
        snow.set_power_scale(1.);
        s.update_cat_in(screens.iter(), &snow, None, CatCoat::Ginger);
        s.scene.with_cat(|resident| {
            resident
                .unwrap()
                .step(&snow, idle, &s.visit.borrow(), &Plow::default())
                .state
        })
    };

    // At 8x density the first full coat takes 225 active intervals. Keep it pending.
    for i in 0..=225 {
        assert_eq!(tick(0, if i < 225 { IDLE } else { None }), State::Sit);
    }
    screens[0].enabled.store(false, Relaxed);
    for _ in 0..225 {
        assert_eq!(tick(1, IDLE), State::Sit);
    }
    assert!(!screens[0].scene.has_cat());
    assert_eq!(tick(1, None), State::Sit);
    screens[1].scene.remove_cat();
    for _ in 0..225 {
        assert_eq!(tick(1, IDLE), State::Sit);
    }
    assert_eq!(tick(1, IDLE), State::Shake);
}

impl Stage {
    fn step_cat(&mut self, desk: &mut Desk, now: f64) -> State {
        self.step_cat_with_idle(desk, now, None)
    }

    fn step_cat_with_idle(&mut self, desk: &mut Desk, now: f64, idle: Option<IdleSample>) -> State {
        self.scene.with_cat(|resident| {
            let cat = resident.unwrap();
            self.snow.step_objects_with_cat(
                desk,
                ObjectLayer::Moving,
                &[],
                now,
                Some(0),
                Some(effects_render::cat::Play {
                    cat,
                    idle,
                    visit: &self.visit,
                    plow: &Plow::default(),
                }),
            );
            cat.state()
        })
    }

    fn cat_target(&self) -> effects_core::objects::CatTarget {
        self.scene
            .cat_hit_target(&self.snow, &[], &self.visit, &Plow::default())
            .unwrap()
    }
}

#[test]
fn cat_hit_target_matches_drawn_pixels_and_respects_snow_readback() {
    use effects_core::objects::HitKind;

    let mut stage = Stage::new([256, 144], 1, 30, None);
    let mut desk = Desk::new(256., 144., &[]);
    sit(&stage, CatCoat::Ginger);
    stage.step_cat(&mut desk, 0.);
    stage.draw(&[]);
    assert!(!stage.scene.copying_cat_bed());
    stage.snow.set_pointer(0.1, [88., 112.]);
    stage.step_cat(&mut desk, 0.1);
    stage.draw(&[]);
    assert!(stage.scene.copying_cat_bed());
    let rgba = stage.target.front_pixels().1;
    let bare = stage.top();
    stage.step_cat(&mut desk, 0.2);
    assert!(!stage.scene.copying_cat_bed());
    let target = stage.cat_target();
    assert!(!target.parts().is_empty());
    desk.set_cat(Some(target));
    for part in target.parts() {
        let px = part.center[0].round() as usize;
        let py = part.center[1].round() as usize;
        let alpha = rgba[(py * 256 + px) * 4 + 3];
        assert!(alpha > 128, "part at ({px}, {py}) has alpha {alpha}");
        let area = desk
            .hit_area(part.center, &[], None, ObjectLayer::Behind, false)
            .unwrap();
        assert_eq!(area.kind, HitKind::Cat);
    }

    let seed = stage.pile([18 * 256; COLS]);
    stage.draw(&[seed]);
    assert!(stage.scene.copying_cat_bed());
    stage.step_cat(&mut desk, 0.3);
    let lifted = stage.cat_target();
    let rise = target.parts()[0].center[1] - lifted.parts()[0].center[1];
    assert!(rise > 5. && (rise - (bare - stage.top()) as f64).abs() < 1.);
    assert!(lifted.hit_rect([lifted.anchor[0], 143.]).is_none());

    let head = lifted.parts()[0].center;
    desk.set_cat(Some(lifted));
    assert!(desk.grab(head, 0.3));
    desk.drag(
        [
            head[0] + 128. - lifted.anchor[0],
            head[1] + 72. - lifted.anchor[1],
        ],
        0.4,
    );
    assert_eq!(stage.step_cat(&mut desk, 0.4), State::Carried);
    stage.draw(&[]);
    assert!(stage.scene.copying_cat_bed());
    assert!(
        stage.top().abs_diff(bare - 72) <= 1,
        "carried top {}",
        stage.top()
    );
    desk.release(0.5);
    assert_eq!(stage.step_cat(&mut desk, 0.5), State::Land);
    let carried = stage.top();
    stage.draw(&[]);
    assert!(stage.top().abs_diff(carried) <= 1, "lift starts at zero");
}
