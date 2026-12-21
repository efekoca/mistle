use super::*;
use effects_core::DENSITIES;
use effects_core::cat::Beat;
use effects_core::visit::{Arrival, Plan};

const IDLE: Option<IdleSample> = Some(IdleSample {
    idle_ms: 25_000,
    stale: false,
});
const SIZE: [f64; 2] = [256., 144.];

fn snow() -> Snow {
    Snow::new(256., 144., DENSITIES[0].1, 30.)
}

#[test]
fn horizontal_dock_wins_then_the_remaining_primary_takes_over() {
    let d = |dock, enabled| Display {
        floor: 144.,
        dock,
        enabled,
    };
    let vertical = d(Some(Rect::new(0., 0., 36., 144.)), true);
    let bottom = d(Some(Rect::new(10., 100., 200., 44.)), true);
    let empty = d(None, true);
    assert_eq!(display(None, [vertical, bottom].into_iter()), Some(1));
    assert_eq!(display(None, [vertical, empty].into_iter()), Some(0));
    assert_eq!(display(None, [bottom].into_iter()), Some(0));
    assert_eq!(display(None, std::iter::empty()), None);
    assert_eq!(action(true, false), Action::Advance);
    assert_eq!(action(true, true), Action::Freeze);
    assert_eq!(action(false, true), Action::Remove);
}

#[test]
fn display_ownership_is_sticky_while_connected_and_enabled() {
    let d = |dock, enabled| Display {
        floor: 144.,
        dock,
        enabled,
    };
    let bottom = Some(Rect::new(10., 100., 200., 44.));
    let empty = d(None, true);
    let docked = d(bottom, true);
    let off = d(bottom, false);

    // Auto-hide Dock appearing or hiding on the secondary display does not move a resident on primary.
    assert_eq!(display(Some(0), [empty, docked].into_iter()), Some(0));
    assert_eq!(display(Some(0), [empty, empty].into_iter()), Some(0));
    // Auto-hide Dock hiding on a secondary owner does not move the resident back to primary.
    assert_eq!(display(Some(1), [empty, empty].into_iter()), Some(1));
    // Turning the owning display off re-selects among remaining enabled displays.
    assert_eq!(display(Some(0), [off, empty].into_iter()), Some(1));
    assert_eq!(display(Some(1), [empty, off].into_iter()), Some(0));
    assert_eq!(display(Some(0), [off, d(None, false)].into_iter()), None);
    // Disconnecting the owning display (out-of-range owner) re-selects.
    assert_eq!(display(Some(1), [empty].into_iter()), Some(0));
}

#[test]
fn clipped_dock_must_fit_both_margins_and_cannot_drift_away() {
    let mut snow = snow();
    let dock = |width, y| Some(Rect::new(-10., y, width, 144. - y));
    for (width, fits) in [(105., false), (106., true)] {
        snow.set_dock(dock(width, 96.));
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        let f = cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
        assert_eq!(f.on_dock, fits);
        if fits {
            assert_eq!(f.x, 48.);
            snow.set_dock(dock(width, 100.));
            assert!(
                cat.step(&snow, IDLE, &Visit::default(), &Plow::default())
                    .on_dock
            );
            snow.set_dock(dock(width, 101.));
            assert_eq!(
                cat.step(&snow, IDLE, &Visit::default(), &Plow::default())
                    .state,
                State::Land
            );
        }
    }
}

#[test]
fn a_greeting_reserves_the_cat_and_the_lantern_prompts_one_slow_blink() {
    let snow = snow();
    let mut cat = Cat::new(1, &snow, CatTiming::default());
    let plow = Plow::default();
    cat.step(&snow, IDLE, &Visit::default(), &plow);
    let space = cat.space();
    let mut visit = Plan::new(SIZE, None, &[], None, Arrival::Invited)
        .unwrap()
        .avoid(space, &[], None)
        .start();
    let mut blink = 0;
    let mut watching = false;
    let mut exiting = false;
    let mut raised = false;
    while visit.running() {
        visit.step(1. / 30., SIZE, None, false);
        if let Some([a, b]) = visit.greeting_span() {
            assert!(b <= space.x || a >= space.x + space.width);
        }
        let f = cat.step(&snow, IDLE, &visit, &plow);
        watching |= f.state == State::SitFront;
        exiting |= f.stage == Stage::Exit;
        if visit.lantern_raised() && !raised {
            assert_eq!(f.beat, Some((Beat::SlowBlink, 0.)));
            raised = true;
        }
        blink += usize::from(f.beat == Some((Beat::SlowBlink, 0.)));
        assert!(cat.visible().is_some());
    }
    assert!(watching && exiting && raised);
    assert_eq!(blink, 1);
}

#[test]
fn plow_blocks_waking_only_on_the_same_lane() {
    let mut snow = snow();
    // A 128 pt shelf fits the cat but the truck has to take the floor.
    for (width, same_lane) in [(128., false), (192., true)] {
        snow.set_dock(Some(Rect::new(32., 96., width, 48.)));
        let mut cat = Cat::new(
            1,
            &snow,
            CatTiming {
                sit_to_loaf: [1; 2],
                loaf_to_lie_down: [1; 2],
                sleep_to_wake: [100; 2],
                ..CatTiming::default()
            },
        );
        let visit = Visit::default();
        let mut plow = Plow::default();
        while cat.step(&snow, IDLE, &visit, &plow).state != State::Sleep {}
        plow.start(SIZE, snow.dock());
        for _ in 0..5 {
            cat.step(&snow, IDLE, &visit, &plow);
        }
        assert_eq!(
            cat.state,
            if same_lane {
                State::Sleep
            } else {
                State::WakeUp
            }
        );
        plow.cancel();
        assert_eq!(cat.step(&snow, IDLE, &visit, &plow).state, State::WakeUp);
    }
}

#[test]
fn dock_height_changes_stay_on_dock_without_teleporting_and_floor_cat_turns_before_dock() {
    let mut snow = Snow::new(600., 144., DENSITIES[0].1, 30.);
    let dock = |y| Some(Rect::new(100., y, 400., 144. - y));
    snow.set_dock(dock(96.));
    let mut cat = Cat::new(17, &snow, CatTiming::default());
    let f = cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
    assert!(f.on_dock);
    assert_eq!(cat.drawing.uniforms.anchor[1], 96.);

    // Dock lowers 6 pt: cat lands smoothly from 96 to 102 while staying on the Dock.
    snow.set_dock(dock(102.));
    let f = cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
    assert_eq!((f.state, f.on_dock), (State::Land, true));
    assert_eq!(cat.drawing.uniforms.anchor[1], 96.);
    let mut prev_y = cat.drawing.uniforms.anchor[1];
    let mut settled = false;
    for _ in 0..45 {
        let (on_dock, state) = {
            let f = cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
            (f.on_dock, f.state)
        };
        let y = cat.drawing.uniforms.anchor[1];
        assert!(on_dock, "must stay on Dock while lowering");
        assert!(y >= prev_y && y <= 102., "prev={prev_y} y={y}");
        prev_y = y;
        settled |= state == State::Stand;
    }
    assert!(settled);
    assert_eq!(cat.drawing.uniforms.anchor[1], 102.);

    // Dock raises 6 pt: cat follows to 96 immediately and never teleports later.
    snow.set_dock(dock(96.));
    for _ in 0..30 {
        let f = cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
        assert!(f.on_dock && f.state != State::Land);
        assert_eq!(cat.drawing.uniforms.anchor[1], 96.);
    }

    // A floor cat walking toward an existing Dock turns at its edge and never jumps onto it.
    let mut snow = Snow::new(600., 144., DENSITIES[0].1, 30.);
    let timing = CatTiming {
        sit_to_loaf: [1; 2],
        loaf_to_lie_down: [1; 2],
        sleep_to_wake: [1; 2],
        walk_stroll: [8000; 2],
        rise_percent: 100,
        stroll_percent: 100,
        ..CatTiming::default()
    };
    let mut cat = Cat::new(17, &snow, timing);
    let f = cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
    assert!(!f.on_dock && f.x < 250.);
    snow.set_dock(Some(Rect::new(320., 96., 240., 48.)));
    let mut turned = false;
    for _ in 0..600 {
        let (on_dock, x, state) = {
            let f = cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
            (f.on_dock, f.x, f.state)
        };
        assert!(!on_dock);
        assert_eq!(cat.drawing.uniforms.anchor[1], 144.);
        assert!(x <= 320. - 48., "x={x}");
        turned |= state == State::Turn;
    }
    assert!(turned);

    // When a Dock appears directly over a floor cat, it moves onto the Dock once.
    let mut snow = Snow::new(600., 144., DENSITIES[0].1, 30.);
    let mut cat = Cat::new(17, &snow, CatTiming::default());
    let f = cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
    assert!(!f.on_dock);
    let x = f.x;
    snow.set_dock(Some(Rect::new(x - 100., 96., 200., 48.)));
    let f = cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
    assert_eq!((f.state, f.on_dock), (State::Sit, true));
    assert_eq!(cat.drawing.uniforms.anchor[1], 96.);
}

#[test]
fn toggling_reduce_motion_mid_landing_never_steps_backward() {
    let mut snow = snow();
    snow.set_dock(Some(Rect::new(32., 96., 192., 48.)));
    let mut cat = Cat::new(17, &snow, CatTiming::default());
    cat.step(&snow, IDLE, &Visit::default(), &Plow::default());

    snow.set_dock(None);
    let mut prev_y = 96.0_f32;
    let mut prev_t = 0.0_f32;
    let mut saw_mid = false;
    for i in 0..40 {
        if i == 2 {
            assert!(prev_t > 0. && prev_t < 1., "prev_t={prev_t}");
            saw_mid = true;
            snow.set_reduce_motion(true);
        } else if i == 6 {
            snow.set_reduce_motion(false);
        } else if i == 10 {
            snow.set_reduce_motion(true);
        }
        let state = cat
            .step(&snow, IDLE, &Visit::default(), &Plow::default())
            .state;
        let y = cat.drawing.uniforms.anchor[1];
        let t = cat.drawing.uniforms.land_t;
        assert!(y >= prev_y, "frame {i}: y moved back {prev_y} -> {y}");
        assert!(t >= prev_t, "frame {i}: t moved back {prev_t} -> {t}");
        prev_y = y;
        prev_t = t;
        if state == State::Sit {
            assert_eq!(y, 144.);
            break;
        }
    }
    assert!(saw_mid);
    assert_eq!(prev_y, 144.);

    // Toggling Reduce Motion after touchdown (during landing recovery) must not lift the cat.
    let mut snow = self::snow();
    snow.set_dock(Some(Rect::new(32., 96., 192., 48.)));
    let mut cat = Cat::new(17, &snow, CatTiming::default());
    cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
    snow.set_dock(None);
    for _ in 0..=(CatTiming::fall_ms(144. - 96.) * 30).div_ceil(1000) {
        cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
    }
    assert_eq!(cat.state, State::Land);
    assert_eq!(cat.drawing.uniforms.anchor[1], 144.);
    snow.set_reduce_motion(true);
    for _ in 0..25 {
        let state = cat
            .step(&snow, IDLE, &Visit::default(), &Plow::default())
            .state;
        assert_eq!(cat.drawing.uniforms.anchor[1], 144.);
        assert_eq!(cat.drawing.uniforms.land_t, 1.);
        if state == State::Sit {
            break;
        }
    }
}

#[test]
fn cat_uniforms_match_wgsl_layout() {
    let source = [
        crate::SNOW_WGSL,
        include_str!("../../../../shaders/tree.wgsl"),
        include_str!("../../../../shaders/star-gate.wgsl"),
        include_str!("../../../../shaders/star-path.wgsl"),
        include_str!("../../../../shaders/plow.wgsl"),
        &crate::character::shader(),
    ]
    .join("\n");
    let module = naga::front::wgsl::parse_str(&source).expect("WGSL");
    let mut layouter = naga::proc::Layouter::default();
    layouter.update(module.to_ctx()).unwrap();
    let (handle, ty) = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some("Cat"))
        .expect("Cat struct");
    let naga::TypeInner::Struct { members, span } = &ty.inner else {
        panic!("Cat is not a struct");
    };
    let _ = layouter[handle];
    assert_eq!(*span as usize, size_of::<Uniforms>());
    let wgsl: Vec<(&str, usize)> = members
        .iter()
        .map(|m| (m.name.as_deref().unwrap(), m.offset as usize))
        .collect();
    let rust = vec![
        ("anchor", std::mem::offset_of!(Uniforms, anchor)),
        ("slot", std::mem::offset_of!(Uniforms, slot)),
        ("from_slot", std::mem::offset_of!(Uniforms, from_slot)),
        ("land_t", std::mem::offset_of!(Uniforms, land_t)),
        ("from_dock_x0", std::mem::offset_of!(Uniforms, from_dock_x0)),
        (
            "from_dock_width",
            std::mem::offset_of!(Uniforms, from_dock_width),
        ),
        ("dusting", std::mem::offset_of!(Uniforms, dusting)),
        ("paws", std::mem::offset_of!(Uniforms, paws)),
        ("weights", std::mem::offset_of!(Uniforms, weights)),
    ];
    assert_eq!(wgsl, rust);

    let (vh, vty) = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some("CatVertex"))
        .expect("CatVertex struct");
    let naga::TypeInner::Struct {
        members: vmembers,
        span: vspan,
    } = &vty.inner
    else {
        panic!("CatVertex is not a struct");
    };
    let _ = layouter[vh];
    assert_eq!(*vspan as usize, size_of::<DeformedVertex>());
    let vwgsl: Vec<(&str, usize)> = vmembers
        .iter()
        .map(|m| (m.name.as_deref().unwrap(), m.offset as usize))
        .collect();
    let vrust = vec![
        ("world", std::mem::offset_of!(DeformedVertex, world)),
        ("atlas", std::mem::offset_of!(DeformedVertex, atlas)),
        ("opacity", std::mem::offset_of!(DeformedVertex, opacity)),
        ("feather", std::mem::offset_of!(DeformedVertex, feather)),
    ];
    assert_eq!(vwgsl, vrust);
}

fn snow_on(dock: Option<Rect>) -> Snow {
    let mut s = snow();
    s.set_dock(dock);
    let _ = s.step(&[], &[]);
    s
}

#[test]
fn hit_target_occluded_by_window_dock_snow_and_drag_fade_but_in_front_of_hesper_and_plow() {
    let mut snow = snow_on(None);
    let mut desk = effects_core::objects::Desk::new(SIZE[0], SIZE[1], &[]);
    snow.set_desktop(&mut desk, effects_core::ObjectLayer::Behind);
    let mut visit = Visit::default();
    let mut plow = Plow::default();
    let mut cat = Cat::new(13, &snow, CatTiming::default());
    let rows = |h| [[h * crate::FIXED as u32; COLS], [0; COLS]];
    cat.set_bed(&rows(0), snow.params().into());

    cat.step(&snow, IDLE, &visit, &plow);
    let clear = cat
        .hit_target(&snow, &[], &visit, &plow, None)
        .expect("visible cat has target");
    let head = clear.parts()[0].center;
    assert!(clear.hit_rect(head).is_some());

    // Window covering the cat blocks clicks.
    let cover = Rect::new(head[0] - 40.0, head[1] - 40.0, 80.0, 80.0);
    let win = [effects_core::Window {
        id: 1,
        frame: cover,
        seen: 0.0,
    }];
    assert!(
        cat.hit_target(&snow, &win, &visit, &plow, None)
            .unwrap()
            .hit_rect(head)
            .is_none()
    );

    // Dock covering the cat blocks clicks.
    let mut with_dock = snow_on(Some(cover));
    with_dock.set_desktop(&mut desk, effects_core::ObjectLayer::Behind);
    cat.set_bed(&rows(0), with_dock.params().into());
    assert!(
        cat.hit_target(&with_dock, &[], &visit, &plow, None)
            .unwrap()
            .hit_rect(head)
            .is_none()
    );

    // Deep snow covers the cat and masks clicks; moderate snow lifts the hit box up.
    cat.set_bed(&rows(80), snow.params().into());
    assert!(
        cat.hit_target(&snow, &[], &visit, &plow, None)
            .unwrap()
            .hit_rect(head)
            .is_none()
    );
    cat.set_bed(&rows(12), snow.params().into());
    let lifted = cat.hit_target(&snow, &[], &visit, &plow, None).unwrap();
    assert!(lifted.parts()[0].center[1] < clear.parts()[0].center[1] - 5.0);

    // Unreliable snow sample shrinks hit parts and trims the bottom 6 pt.
    for _ in 0..3 {
        snow.step(&[], &[]);
    }
    let cautious = cat.hit_target(&snow, &[], &visit, &plow, None).unwrap();
    assert!(cautious.parts()[0].axes[0] < clear.parts()[0].axes[0]);
    assert!(
        cautious
            .hit_rect([clear.anchor[0], clear.anchor[1] - 2.0])
            .is_none()
    );

    // Window-drag fade >= 1.0 over the cat blocks clicks.
    cat.set_bed(&rows(0), snow.params().into());
    snow.params.fade = 1.0;
    snow.params.fade_rect = [
        cover.x as f32,
        cover.y as f32,
        cover.width as f32,
        cover.height as f32,
    ];
    assert!(
        cat.hit_target(&snow, &[], &visit, &plow, None)
            .unwrap()
            .hit_rect(head)
            .is_none()
    );
    snow.params.fade = 0.0;

    // Passing Hesper stays behind the cat, so clicks on the cat still hit.
    visit.start(SIZE, None, &[]);
    let mut hesper_overlapped = false;
    for _ in 0..400 {
        visit.step(1.0 / 30.0, SIZE, None, false);
        if let Some(b) = visit.bounds()
            && b.contains(head)
        {
            assert!(
                cat.hit_target(&snow, &[], &visit, &plow, None)
                    .unwrap()
                    .hit_rect(head)
                    .is_some()
            );
            hesper_overlapped = true;
            break;
        }
    }
    assert!(hesper_overlapped, "Hesper should pass behind the cat");

    // Passing snowplow stays behind the cat, so clicks on the cat still hit.
    plow.start(SIZE, None);
    let mut plow_overlapped = false;
    for _ in 0..300 {
        plow.step(1.0 / 30.0, SIZE, None, false, false);
        if let Some(b) = plow.bounds()
            && b.contains(head)
        {
            assert!(
                cat.hit_target(&snow, &[], &Visit::default(), &plow, None)
                    .unwrap()
                    .hit_rect(head)
                    .is_some()
            );
            plow_overlapped = true;
            break;
        }
    }
    assert!(plow_overlapped, "snowplow should pass behind the cat");
}

#[test]
fn a_sleeping_cat_breathes_between_sighs_without_resampling_every_frame() {
    let snow = snow();
    let mut cat = Cat::new(17, &snow, CatTiming::default());
    for reduced in [false, true] {
        let mut f = Frame {
            state: State::Sleep,
            stage: Stage::Hold,
            local_ms: 0.,
            beat: None,
            reduced,
            ..cat.step(&snow, IDLE, &Visit::default(), &Plow::default())
        };
        let mut drawing = Drawing::default();
        drawing.update(&f, 136.);
        let rest = drawing.vertices().to_vec();
        f.local_ms = 33.;
        drawing.update(&f, 136.);
        assert_eq!(drawing.samples, 1);
        f.local_ms = 1400.;
        drawing.update(&f, 136.);
        let lift = rest
            .iter()
            .zip(drawing.vertices())
            .map(|(a, b)| a.world[1] - b.world[1])
            .fold(0.0_f32, f32::max);
        if reduced {
            assert_eq!(drawing.samples, 1);
            assert_eq!(lift, 0.);
        } else {
            assert!((0.1..0.5).contains(&lift), "quiet inhale {lift}");
        }
        f.local_ms = 3200.;
        drawing.update(&f, 136.);
        assert!(
            rest.iter()
                .zip(drawing.vertices())
                .all(|(a, b)| a.world == b.world)
        );
    }
}

#[test]
fn folding_the_paws_keeps_support_on_the_same_snowbank() {
    use State::*;
    let snow = snow();
    let t = CatTiming::default();
    let mut cat = Cat::new(17, &snow, CatTiming::default());
    let base = cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
    // A drift under one side turns an abrupt contact swap into a visible hop.
    let mut bed = Bed::default();
    bed.rows[0][(128. / COL_W) as usize..].fill(10 * crate::FIXED as u32);
    for facing in [Facing::Right, Facing::Left] {
        for reduced in [false, true] {
            let mut draw = Drawing::default();
            let mut prev: Option<(f32, f32)> = None;
            for (state, stage) in [
                (Sit, Stage::Hold),
                (Loaf, Stage::Clip),
                (Loaf, Stage::Hold),
                (LieDown, Stage::Clip),
                (Sleep, Stage::Hold),
                (WakeUp, Stage::Clip),
                (Sit, Stage::Hold),
                (Loaf, Stage::Clip),
                (Loaf, Stage::Exit),
                (Sit, Stage::Hold),
            ] {
                let clip = t.clip(state);
                let dur = match stage {
                    Stage::Clip => clip.duration[reduced as usize],
                    Stage::Exit => clip.exit[reduced as usize],
                    _ => 0,
                };
                for i in 0..=(dur * 60).div_ceil(1000) {
                    let ms = (i as f64 * 1000. / 60.).min(dur as f64);
                    draw.update(
                        &Frame {
                            state,
                            stage,
                            local_ms: ms,
                            beat: None,
                            reduced,
                            facing,
                            x: 128.,
                            ..base
                        },
                        144.,
                    );
                    let u = &draw.uniforms;
                    let x: f32 = u.paws.into_iter().zip(u.weights).map(|(x, w)| x * w).sum();
                    let height = bed.cat_lift(u, &snow);
                    assert!((u.weights.iter().sum::<f32>() - 1.).abs() < 1e-5);
                    if let Some((px, ph)) = prev {
                        assert!(
                            (px - x).abs() < 0.5 && (ph - height).abs() < 0.75,
                            "{state:?} {stage:?} {facing:?} {ms}ms: support {px}->{x}, lift {ph}->{height}"
                        );
                    }
                    prev = Some((x, height));
                }
            }
        }
    }
}

#[test]
fn approaching_plow_triggers_startle_watch_and_recovery_on_same_lane() {
    let snow = snow();
    let mut cat = Cat::new(7, &snow, CatTiming::default());
    let visit = Visit::default();
    let mut plow = Plow::default();
    let working = Some(IdleSample {
        idle_ms: 0,
        stale: false,
    });

    cat.step(&snow, working, &visit, &plow);
    plow.start(SIZE, snow.dock());

    let mut saw_startled = false;
    let mut saw_watch = false;
    let mut saw_exit = false;
    let mut recovered = false;

    for _ in 0..420 {
        plow.step(1.0 / 30.0, SIZE, snow.dock(), false, false);
        let f = cat.step(&snow, working, &visit, &plow);
        if f.state == State::Startled {
            saw_startled = true;
        }
        if saw_startled && f.state == State::SitFront {
            saw_watch = true;
            if f.stage == Stage::Exit {
                saw_exit = true;
            }
        }
        if saw_exit && f.state == State::Sit {
            recovered = true;
            break;
        }
    }

    assert!(
        saw_startled,
        "cat should startle as the snowplow approaches"
    );
    assert!(saw_watch, "cat should watch the snowplow pass in SitFront");
    assert!(
        saw_exit && recovered,
        "cat should relax back to Sit after the snowplow clears"
    );
}

#[test]
fn approaching_plow_with_desktop_timing_triggers_3d_startle_watch_and_recovery() {
    let snow = snow();
    let mut cat = Cat::new(7, &snow, CatTiming::desktop());
    let capture = captures().join("ginger.mcat");
    let has_frames = capture.exists();
    if has_frames {
        let bytes = std::fs::read(&capture).unwrap();
        cat.set_frames(Some(FrameSet::parse(bytes).unwrap()));
    }
    let visit = Visit::default();
    let mut plow = Plow::default();
    let working = Some(IdleSample {
        idle_ms: 0,
        stale: false,
    });

    cat.step(&snow, working, &visit, &plow);
    if has_frames {
        assert!(cat.drawing.preview_frame().is_some());
    }
    plow.start(SIZE, snow.dock());

    let mut saw_startled = false;
    let mut saw_watch_clip = false;
    let mut saw_watch_hold = false;
    let mut saw_exit = false;
    let mut recovered = false;

    for _ in 0..420 {
        plow.step(1.0 / 30.0, SIZE, snow.dock(), false, false);
        let f = cat.step(&snow, working, &visit, &plow);
        if f.state == State::Startled {
            saw_startled = true;
        }
        if saw_startled && f.state == State::SitFront {
            match f.stage {
                Stage::Clip => saw_watch_clip = true,
                Stage::Hold => saw_watch_hold = true,
                Stage::Exit => saw_exit = true,
                Stage::ClearSnow => {}
            }
        }
        if saw_exit && f.state == State::Sit {
            recovered = true;
            break;
        }
    }

    assert!(
        saw_startled,
        "3D cat should startle as the snowplow approaches"
    );
    assert!(
        saw_watch_clip && saw_watch_hold,
        "3D cat should enter and hold SitFront while the snowplow passes"
    );
    assert!(
        saw_exit && recovered,
        "3D cat should exit SitFront back to Sit after the snowplow clears"
    );
}

fn stroll_timing(walk_ms: u64) -> CatTiming {
    CatTiming {
        sit_to_loaf: [1; 2],
        loaf_to_lie_down: [1; 2],
        sleep_to_wake: [1; 2],
        stand_hold: [1; 2],
        after_stop: [1; 2],
        after_turn: [1; 2],
        walk_stroll: [walk_ms; 2],
        rise_percent: 100,
        stroll_percent: 100,
        ..CatTiming::desktop()
    }
}

#[test]
fn footfalls_emit_one_print_per_plant_across_15_30_60_hz_and_none_in_air_or_resting() {
    let capture = captures().join("ginger.mcat");
    if !capture.exists() {
        return;
    }
    let bytes = std::fs::read(&capture).unwrap();
    let visit = Visit::default();
    let plow = Plow::default();

    let mut counts = Vec::new();
    let mut all_positions = Vec::new();
    for hz in [15u32, 30, 60] {
        let snow = Snow::new(640., 180., DENSITIES[0].1, hz as f32);
        // 1500 ms ensures exactly two full walk cycles (1334 ms each -> stops after 2nd cycle).
        let mut cat = Cat::new(17, &snow, stroll_timing(1500));
        cat.set_frames(Some(FrameSet::parse(bytes.clone()).unwrap()));
        let mut prints = Vec::new();
        let mut walked = false;
        let mut stopped = false;
        for _ in 0..(20 * hz) {
            let state = cat.step(&snow, IDLE, &visit, &plow).state;
            let emitted: Vec<_> = cat.take_paw_prints().into_iter().collect();
            if matches!(
                state,
                State::Sit
                    | State::Loaf
                    | State::LieDown
                    | State::Sleep
                    | State::WakeUp
                    | State::Yawn
                    | State::SitToStand
                    | State::Stretch
                    | State::Turn
                    | State::StandToSit
            ) {
                assert!(
                    emitted.is_empty(),
                    "{hz} Hz emitted paw prints while {state:?}: {emitted:?}"
                );
            }
            for print in emitted {
                assert_eq!(print.slot, PawSlot::Floor);
                assert!(print.x > 100. && print.x < 540., "out of bounds: {print:?}");
                prints.push(print.x);
            }
            walked |= state == State::Walk;
            if walked && state == State::StandToSit {
                stopped = true;
                break;
            }
        }
        assert!(walked && stopped, "{hz} Hz did not complete stroll");
        // start (3 plants) + 2 walk cycles (16 plants) + stop (4 plants) = 23 plants.
        assert_eq!(
            prints.len(),
            23,
            "{hz} Hz expected 23 footfalls, got {}: {prints:?}",
            prints.len()
        );
        counts.push(prints.len());
        all_positions.push(prints);
    }
    assert_eq!(counts, [23, 23, 23]);
    for i in 0..23 {
        let lo = all_positions
            .iter()
            .map(|v| v[i])
            .fold(f32::INFINITY, f32::min);
        let hi = all_positions
            .iter()
            .map(|v| v[i])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            hi - lo <= 1.2,
            "footfall {i} drifted across refresh rates: {:?}",
            all_positions.iter().map(|v| v[i]).collect::<Vec<_>>()
        );
    }

    // Seated life gestures (wash, scratch, preen, watch) and airborne carry/drop never stamp.
    let snow = Snow::new(640., 180., DENSITIES[0].1, 30.);
    let mut cat = Cat::new(17, &snow, CatTiming::desktop());
    cat.set_frames(Some(FrameSet::parse(bytes).unwrap()));
    for i in 0..900 {
        let _ = cat.step(&snow, IDLE, &visit, &plow);
        assert!(
            cat.take_paw_prints().is_empty(),
            "unexpected print while seated/resting on frame {i}"
        );
    }
    let mut desk = effects_core::objects::Desk::new(640., 180., &[]);
    let mut snow_air = Snow::new(640., 180., DENSITIES[0].1, 30.);
    let mut cat_air = Cat::new(17, &snow_air, CatTiming::desktop());
    cat_air.set_frames(Some(
        FrameSet::parse(std::fs::read(&capture).unwrap()).unwrap(),
    ));
    let _ = cat_air.step(&snow_air, IDLE, &visit, &plow);
    let _ = cat_air.take_paw_prints();
    let target = cat_air
        .hit_target(&snow_air, &[], &visit, &plow, None)
        .unwrap();
    let head = target.parts()[0].center;
    desk.set_cat(Some(target));
    assert!(desk.grab(head, 0.0));
    desk.drag([head[0] + 40., head[1] - 60.], 0.1);
    for i in 0..20 {
        snow_air.step_objects_with_cat(
            &mut desk,
            effects_core::ObjectLayer::Moving,
            &[],
            0.1 + f64::from(i) / 30.,
            Some(0),
            Some(Play {
                cat: &mut cat_air,
                idle: IDLE,
                visit: &visit,
                plow: &plow,
            }),
        );
        let p = snow_air.step(&[], &[]);
        assert!(
            !p.has_paw_prints(),
            "airborne carry emitted paw prints on frame {i}"
        );
    }
    desk.release(0.8);
    for i in 0..30 {
        snow_air.step_objects_with_cat(
            &mut desk,
            effects_core::ObjectLayer::Moving,
            &[],
            0.8 + f64::from(i) / 30.,
            Some(0),
            Some(Play {
                cat: &mut cat_air,
                idle: IDLE,
                visit: &visit,
                plow: &plow,
            }),
        );
        let p = snow_air.step(&[], &[]);
        assert!(
            !p.has_paw_prints(),
            "landing emitted paw prints on frame {i}"
        );
    }
}

#[test]
fn snow_resolves_paw_prints_for_floor_dock_and_windows_and_drops_closed_windows() {
    let mut snow = Snow::new(640., 240., DENSITIES[0].1, 30.);
    snow.set_dock(Some(Rect::new(64., 192., 512., 48.)));
    let win = effects_core::Window {
        id: 42,
        frame: Rect::new(80., 96., 300., 80.),
        seen: 0.,
    };
    let _ = snow.step(&[win], &[]);

    snow.set_paw_prints([
        PawPrint {
            x: 150.,
            slot: PawSlot::Floor,
        },
        PawPrint {
            x: 220.,
            slot: PawSlot::Dock,
        },
        PawPrint {
            x: 180.,
            slot: PawSlot::Window(42),
        },
    ]);
    let p = snow.step(&[win], &[]);
    assert!(p.has_paw_prints());
    assert_eq!(p.paw_prints[0], [150., 1., 0., 0.]);
    assert_eq!(p.paw_prints[1], [220., (DOCK + 1) as f32, 0., 0.]);
    assert_eq!(p.paw_prints[2], [180., 2., 0., 0.]);
    assert_eq!(p.paw_prints[3], [0.; 4]);
    assert_ne!(p.track_mask & 1, 0);
    assert_ne!(p.track_mask & (1 << DOCK), 0);
    assert_ne!(p.track_mask & (1 << 1), 0);

    // Next frame clears one-shot paw stamps.
    assert!(!snow.step(&[win], &[]).has_paw_prints());

    // A print queued for a window that closes on the same step is dropped.
    snow.set_paw_prints([PawPrint {
        x: 180.,
        slot: PawSlot::Window(42),
    }]);
    assert!(!snow.step(&[], &[]).has_paw_prints());
}

#[test]
fn snowfall_start_transition_triggers_3d_watch_and_respects_pause_resume_and_cooldown() {
    let capture = captures().join("ginger.mcat");
    if !capture.exists() {
        return;
    }
    let bytes = std::fs::read(&capture).unwrap();
    let visit = Visit::default();
    let plow = Plow::default();
    let working = Some(IdleSample {
        idle_ms: 0,
        stale: false,
    });

    // Startup with snow already falling does not falsely trigger the start glance.
    let mut snow_on = Snow::new(320., 180., DENSITIES[0].1, 30.);
    snow_on.set_power_scale(1.0);
    let mut cat_on = Cat::new(17, &snow_on, CatTiming::desktop());
    cat_on.set_frames(Some(FrameSet::parse(bytes.clone()).unwrap()));
    for _ in 0..90 {
        let f = cat_on.step(&snow_on, working, &visit, &plow);
        assert_ne!(f.beat.map(|(b, _)| b), Some(Beat::Watch));
    }

    // Transitioning from no snowfall (count == 0) to falling snow triggers Watch after 0.6-1.5 s.
    let mut snow = Snow::new(320., 180., DENSITIES[0].1, 30.);
    snow.set_power_scale(0.0);
    let mut cat = Cat::new(17, &snow, CatTiming::desktop());
    cat.set_frames(Some(FrameSet::parse(bytes).unwrap()));
    for _ in 0..10 {
        assert_eq!(cat.step(&snow, working, &visit, &plow).beat, None);
    }
    snow.set_power_scale(1.0);
    let mut saw_watch_at = None;
    let mut watch_frames = 0usize;
    for i in 0..240 {
        let f = cat.step(&snow, working, &visit, &plow);
        if let Some((Beat::Watch, _)) = f.beat {
            saw_watch_at.get_or_insert(i);
            watch_frames += 1;
        }
    }
    let start_frame = saw_watch_at.expect("expected Watch after snowfall started");
    // 0.6..=1.5 s at 30 Hz = frames 18..=46.
    assert!(
        (18..=46).contains(&start_frame),
        "start_frame={start_frame}"
    );
    assert!(
        (150..=160).contains(&watch_frames),
        "watch_frames={watch_frames}"
    );

    // Pausing snow and resuming immediately hits the 5-minute cooldown and does not replay.
    cat.notify_snowfall_stopped();
    for _ in 0..90 {
        let f = cat.step(&snow, working, &visit, &plow);
        assert_ne!(f.beat.map(|(b, _)| b), Some(Beat::Watch));
    }
}
