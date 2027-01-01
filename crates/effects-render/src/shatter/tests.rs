use super::*;
use crate::piles::Ledger;
use crate::{COL_W, Snow};
use effects_core::objects::{Desk, Desks, Saved};
use effects_core::{DENSITIES, Window};

#[allow(clippy::too_many_arguments)]
fn run_shatter(
    width: f32,
    height: f32,
    x: f64,
    radii: &[f64],
    lift: f64,
    dock: Option<Rect>,
    windows: &[Window],
    style: SnowmanStyle,
    reduce_motion: bool,
    fps: u32,
) -> (Snow, Desk, usize, usize, Vec<(u32, f64)>) {
    let mut snow = Snow::new(width, height, DENSITIES[0].1, fps as f32);
    snow.set_power_scale(0.0);
    snow.set_dock(dock);
    snow.set_reduce_motion(reduce_motion);
    snow.set_snowman_style(style);
    let mut desk = Desk::new(
        f64::from(width),
        f64::from(height),
        &[Saved {
            x,
            radii: radii.to_vec(),
        }],
    );
    let dt = 1.0 / f64::from(fps);
    snow.step_objects(&mut desk, ObjectLayer::Moving, windows, 0.0, None);
    snow.step(windows, &[]);
    let base = desk.balls().next().unwrap();
    assert!(desk.grab([base.x, base.y], 0.0));
    desk.drag([x, base.y - lift], 0.1);
    desk.release(0.5);

    let mut max_chunks = 0usize;
    let mut max_powder = 0usize;
    let mut per_slot: Vec<(u32, f64)> = Vec::new();
    for frame in 1..=(3 * fps) {
        let now = 0.5 + f64::from(frame) * dt;
        snow.step_objects(&mut desk, ObjectLayer::Moving, windows, now, None);
        snow.step(windows, &[]);
        let f = snow.shatter_frame();
        if let Some(c) = f.chunks {
            max_chunks = max_chunks.max(c.count as usize);
        }
        if let Some(p) = f.powder {
            max_powder = max_powder.max(p.count as usize);
        }
        if let Some(d) = f.deposits {
            for item in &d.items[..d.count as usize] {
                let col_w = f64::from(snow.params().surface[item.slot as usize].col_w.max(COL_W));
                let area = f64::from(item.units) * col_w / FIXED;
                if let Some(entry) = per_slot.iter_mut().find(|(s, _)| *s == item.slot) {
                    entry.1 += area;
                } else {
                    per_slot.push((item.slot, area));
                }
            }
        }
        if desk.saved().is_empty()
            && !snow.has_active_shatter()
            && snow.shatter_settled_accessory_count() == snow.shatter_accessory_count()
        {
            break;
        }
    }
    (snow, desk, max_chunks, max_powder, per_slot)
}

#[test]
fn normal_and_reduce_motion_shatter_conserve_snow_volume() {
    let radii = [28.0, 20.0, 13.0];
    let expected: f64 = radii.iter().map(|&r| ball_snow_area(r)).sum();

    let (normal, desk, clumps, powder, slots) = run_shatter(
        800.0,
        500.0,
        400.0,
        &radii,
        240.0,
        None,
        &[],
        SnowmanStyle::TopHat,
        false,
        60,
    );
    assert!(desk.saved().is_empty());
    assert!(!normal.has_active_shatter());
    assert!(clumps >= 8, "expected irregular clumps, got {clumps}");
    assert!(powder >= 20, "expected fine powder burst, got {powder}");
    let ratio = normal.shatter_deposited_area() / expected;
    assert!(
        (0.98..=1.02).contains(&ratio),
        "normal snow volume drift: deposited={} expected={} ratio={ratio}",
        normal.shatter_deposited_area(),
        expected
    );
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].0, 0);
    assert_eq!(normal.shatter_accessory_count(), 8);
    assert_eq!(normal.shatter_settled_accessory_count(), 8);

    let (reduced, r_desk, r_clumps, r_powder, _) = run_shatter(
        800.0,
        500.0,
        400.0,
        &radii,
        240.0,
        None,
        &[],
        SnowmanStyle::Beanie,
        true,
        60,
    );
    assert!(r_desk.saved().is_empty());
    assert!(!reduced.has_active_shatter());
    assert!(r_clumps >= 3);
    assert_eq!(r_powder, 0, "Reduce Motion must emit zero powder");
    let r_ratio = reduced.shatter_deposited_area() / expected;
    assert!(
        (0.98..=1.02).contains(&r_ratio),
        "Reduce Motion snow volume drift: ratio={r_ratio}"
    );
    assert_eq!(reduced.shatter_accessory_count(), 8);
    assert_eq!(reduced.shatter_settled_accessory_count(), 8);
}

#[test]
fn a_single_snowball_breaks_into_its_own_snow_and_nothing_else() {
    for radius in [8.0, 26.0] {
        for reduced in [false, true] {
            let (snow, desk, clumps, powder, _) = run_shatter(
                800.0,
                700.0,
                400.0,
                &[radius],
                320.0,
                None,
                &[],
                SnowmanStyle::TopHat,
                reduced,
                60,
            );
            let case = format!("radius {radius}, Reduce Motion {reduced}");
            assert!(desk.saved().is_empty(), "{case}");
            assert!(!snow.has_active_shatter(), "{case}");
            assert!(clumps > 0, "{case}");
            assert_eq!(powder == 0, reduced, "{case}");
            assert_eq!(snow.shatter_accessory_count(), 0, "{case}");
            let ratio = snow.shatter_deposited_area() / ball_snow_area(radius);
            assert!((0.98..=1.02).contains(&ratio), "{case}: {ratio}");
        }
    }
}

#[test]
fn dock_window_top_and_window_closing_mid_burst_preserve_snow_and_accessories() {
    let radii = [22.0, 15.0, 10.0];
    let expected: f64 = radii.iter().map(|&r| ball_snow_area(r)).sum();

    // Horizontal Dock landing.
    let dock = Some(Rect::new(150.0, 440.0, 500.0, 60.0));
    let (dock_snow, _, _, _, dock_slots) = run_shatter(
        800.0,
        500.0,
        400.0,
        &radii,
        235.0,
        dock,
        &[],
        SnowmanStyle::TopHat,
        false,
        60,
    );
    assert!(
        dock_slots.iter().any(|&(s, a)| s == DOCK as u32 && a > 0.0),
        "expected snow on Dock slot {DOCK}: {dock_slots:?}"
    );
    assert!((0.98..=1.02).contains(&(dock_snow.shatter_deposited_area() / expected)));

    // Window top landing, then window closes mid-burst!
    let window = Window {
        id: 77,
        frame: Rect::new(220.0, 300.0, 360.0, 140.0),
        seen: 0.0,
    };
    let mut snow = Snow::new(800.0, 500.0, DENSITIES[0].1, 60.0);
    snow.set_power_scale(0.0);
    snow.set_snowman_style(SnowmanStyle::TopHat);
    let mut desk = Desk::new(
        800.0,
        500.0,
        &[Saved {
            x: 400.0,
            radii: radii.to_vec(),
        }],
    );
    snow.step_objects(&mut desk, ObjectLayer::Moving, &[window], 0.0, None);
    snow.step(&[window], &[]);
    let base = desk.balls().next().unwrap();
    assert!(desk.grab([base.x, base.y], 0.0));
    desk.drag([400.0, 40.0], 0.1);
    desk.release(0.5);

    let mut shattered_frame = None;
    let mut on_window = 0.0;
    let mut on_floor = 0.0;
    for frame in 1..=240 {
        let now = 0.5 + f64::from(frame) / 60.0;
        let closed = shattered_frame.is_some_and(|at| frame >= at + 5);
        let live: &[Window] = if closed { &[] } else { &[window] };
        snow.step_objects(&mut desk, ObjectLayer::Moving, live, now, None);
        snow.step(live, &[]);
        if shattered_frame.is_none() && desk.saved().is_empty() {
            shattered_frame = Some(frame);
        }
        if let Some(d) = snow.shatter_frame().deposits {
            for item in &d.items[..d.count as usize] {
                let col_w = f64::from(snow.params().surface[item.slot as usize].col_w.max(COL_W));
                let area = f64::from(item.units) * col_w / FIXED;
                if item.slot == 0 {
                    on_floor += area;
                } else if item.slot == 1 {
                    on_window += area;
                }
            }
        }
    }
    assert!(shattered_frame.is_some());
    assert!(on_window > 0.0, "initial shatter should hit window slot 1");
    assert!(
        on_floor > 0.0,
        "closing window mid-burst must drop remaining snow to floor"
    );
    assert!(
        (0.98..=1.02).contains(&(snow.shatter_deposited_area() / expected)),
        "mid-burst window close must still conserve snow: ratio={}",
        snow.shatter_deposited_area() / expected
    );
    assert_eq!(snow.shatter_accessory_count(), 8);
    assert_eq!(snow.shatter_settled_accessory_count(), 8);
}

#[test]
fn display_edges_and_cross_display_window_pile_transfer() {
    let radii = [22.0, 15.0, 10.0];
    let expected: f64 = radii.iter().map(|&r| ball_snow_area(r)).sum();

    for x in [24.0, 776.0] {
        let (snow, _, _, _, _) = run_shatter(
            800.0,
            500.0,
            x,
            &radii,
            235.0,
            None,
            &[],
            SnowmanStyle::TopHat,
            false,
            60,
        );
        let ratio = snow.shatter_deposited_area() / expected;
        assert!(
            (0.98..=1.02).contains(&ratio),
            "display edge x={x} lost snow: ratio={ratio}"
        );
    }

    // Shatter onto a window on Display A, then move that window to Display B via Ledger.
    let window = Window {
        id: 55,
        frame: Rect::new(200.0, 300.0, 360.0, 140.0),
        seen: 0.0,
    };
    let (left, _, _, _, left_slots) = run_shatter(
        800.0,
        500.0,
        380.0,
        &radii,
        420.0,
        None,
        &[window],
        SnowmanStyle::Plain,
        false,
        60,
    );
    assert!(left_slots.iter().any(|&(s, a)| s == 1 && a > 0.0));
    let mut right = Snow::new(800.0, 500.0, DENSITIES[0].1, 60.0);
    let mut ledger = Ledger::default();
    ledger.after(0, &left, "display-a-heights", 1.0);
    let incoming = ledger.before(1, &mut right, &[55]);
    right.step(&[window], &[]);
    assert!(left.params().heap[0][1] > 0.);
    assert_eq!(right.params().heap[0][1], left.params().heap[0][1]);
    assert_eq!(
        Ledger::copies(&incoming, &right),
        vec![("display-a-heights", 1, 1)]
    );
}

#[test]
fn accessories_plain_style_sweep_dismiss_undo_and_idle_zero_work() {
    let radii = [22.0, 15.0, 10.0];
    // Fresh Snow is completely idle.
    let idle = Snow::new(800.0, 500.0, DENSITIES[0].1, 60.0);
    assert!(idle.shatter_frame().is_empty());
    assert!(!idle.has_active_shatter());

    // Plain style spawns zero accessories.
    let (mut plain, _, _, _, _) = run_shatter(
        800.0,
        500.0,
        400.0,
        &radii,
        235.0,
        None,
        &[],
        SnowmanStyle::Plain,
        false,
        60,
    );
    assert_eq!(plain.shatter_accessory_count(), 0);
    // One idle frame after the final closing deposit must emit zero GPU work.
    plain.step(&[], &[]);
    assert!(plain.shatter_frame().is_empty());

    // TopHat settles 8 accessories; sweeping across them dismisses them cleanly.
    let (mut dressed, mut desk, _, _, _) = run_shatter(
        800.0,
        500.0,
        400.0,
        &radii,
        235.0,
        None,
        &[],
        SnowmanStyle::TopHat,
        false,
        60,
    );
    assert_eq!(dressed.shatter_settled_accessory_count(), 8);
    dressed.set_pointer(10.0, [100.0, 490.0]);
    dressed.step(&[], &[]);
    dressed.set_pointer(10.05, [700.0, 490.0]);
    dressed.step(&[], &[]);
    assert!(
        dressed.shatter_accessory_count() < 8,
        "sweeping over resting accessories should clear them"
    );
    desk.clear();
    dressed.step_objects(&mut desk, ObjectLayer::Moving, &[], 10.1, None);
    dressed.step(&[], &[]);
    assert_eq!(dressed.shatter_accessory_count(), 0);
    assert!(dressed.shatter_frame().is_empty());

    // Undo clears active burst & accessories immediately.
    let mut desks = Desks::default();
    let mut snow = Snow::new(800.0, 500.0, DENSITIES[0].1, 60.0);
    snow.set_power_scale(0.0);
    snow.set_snowman_style(SnowmanStyle::TopHat);
    desks.desk("A", [800.0, 500.0], |d| {
        *d = Desk::new(
            800.0,
            500.0,
            &[Saved {
                x: 400.0,
                radii: radii.to_vec(),
            }],
        );
        let b = d.balls().next().unwrap();
        assert!(d.grab([b.x, b.y], 0.0));
        d.drag([400.0, b.y - 240.0], 0.1);
        d.release(0.5);
    });
    for frame in 1..=60 {
        let now = 0.5 + f64::from(frame) / 60.0;
        desks.desk("A", [800.0, 500.0], |d| {
            snow.step_objects(d, ObjectLayer::Moving, &[], now, None);
        });
        snow.step(&[], &[]);
        if snow.has_active_shatter() {
            break;
        }
    }
    assert!(snow.has_active_shatter());
    assert_eq!(snow.shatter_accessory_count(), 8);
    // Set a dummy path via load/temp so undo_removal can commit via closure.
    let mut saved_desks = Desks::load(Some(std::env::temp_dir().join("mistle-shatter-undo.json")));
    saved_desks.desk("A", [800.0, 500.0], |d| {
        *d = Desk::new(
            800.0,
            500.0,
            &[Saved {
                x: 400.0,
                radii: radii.to_vec(),
            }],
        );
        let b = d.balls().next().unwrap();
        assert!(d.grab([b.x, b.y], 0.0));
        d.drag([400.0, b.y - 240.0], 0.1);
        d.release(0.5);
    });
    let mut snow2 = Snow::new(800.0, 500.0, DENSITIES[0].1, 60.0);
    snow2.set_power_scale(0.0);
    snow2.set_snowman_style(SnowmanStyle::TopHat);
    for frame in 1..=60 {
        let now = 0.5 + f64::from(frame) / 60.0;
        saved_desks.desk("A", [800.0, 500.0], |d| {
            snow2.step_objects(d, ObjectLayer::Moving, &[], now, None);
        });
        snow2.step(&[], &[]);
        if snow2.has_active_shatter() {
            break;
        }
    }
    saved_desks
        .undo_removal(&[("A".into(), [800.0, 500.0])], |_| Ok(()))
        .unwrap();
    saved_desks.desk("A", [800.0, 500.0], |d| {
        snow2.step_objects(d, ObjectLayer::Moving, &[], 2.0, None);
        assert_eq!(d.snowballs().snowmen, 1);
    });
    snow2.step(&[], &[]);
    assert!(!snow2.has_active_shatter());
    assert_eq!(snow2.shatter_accessory_count(), 0);
    assert!(snow2.shatter_frame().is_empty());
}

#[test]
fn shatter_stability_and_volume_conservation_at_15_30_60_hz() {
    let radii = [26.0, 18.0, 12.0];
    let expected: f64 = radii.iter().map(|&r| ball_snow_area(r)).sum();
    for fps in [15, 30, 60] {
        let (snow, desk, clumps, powder, _) = run_shatter(
            800.0,
            500.0,
            400.0,
            &radii,
            240.0,
            None,
            &[],
            SnowmanStyle::TopHat,
            false,
            fps,
        );
        assert!(desk.saved().is_empty(), "{fps} Hz");
        assert!(!snow.has_active_shatter(), "{fps} Hz did not settle");
        assert!(clumps >= 6, "{fps} Hz clumps={clumps}");
        assert!(powder >= 16, "{fps} Hz powder={powder}");
        assert_eq!(snow.shatter_settled_accessory_count(), 8, "{fps} Hz");
        let ratio = snow.shatter_deposited_area() / expected;
        assert!(
            (0.98..=1.02).contains(&ratio),
            "{fps} Hz volume drift: ratio={ratio}"
        );
    }
}

#[test]
fn a_sweep_across_ambient_snow_clears_the_coal_and_carrot_but_empty_air_stays_idle() {
    for dock in [None, Some(Rect::new(0., 460., 800., 40.))] {
        let (mut snow, _, _, _, _) = run_shatter(
            800.,
            500.,
            400.,
            &[26., 18., 12.],
            250.,
            dock,
            &[],
            SnowmanStyle::TopHat,
            false,
            30,
        );
        let (slot, y) = dock.map_or((0, 500.), |d| (DOCK, d.y));
        assert_eq!(snow.shatter_settled_accessory_count(), 8);
        snow.params.heap[slot / 4][slot % 4] = 0.;
        snow.set_pointer(5., [40., 50.]);
        snow.step(&[], &[]);
        let before = snow.shatter.airborne_time;
        snow.set_pointer(5.05, [760., 50.]);
        snow.step(&[], &[]);
        assert_eq!(snow.shatter.airborne_time, before);
        assert_eq!(snow.shatter_accessory_count(), 8);
        snow.set_pointer(5.1, [40., y]);
        snow.step(&[], &[]);
        assert_eq!(
            snow.shatter_accessory_count(),
            8,
            "diagonal misses the outfit"
        );
        snow.hide_pointer();
        let height = y - f64::from(crate::max_height(slot));
        snow.set_pointer(5.2, [760., height]);
        snow.step(&[], &[]);
        snow.set_pointer(6., [40., height]);
        snow.step(&[], &[]);
        assert_eq!(
            snow.shatter_accessory_count(),
            8,
            "no sweep across a long gap"
        );
        snow.set_pointer(6.05, [760., height]);
        snow.step(&[], &[]);
        assert_eq!(snow.shatter_accessory_count(), 0);
        assert!(snow.shatter_frame().accessories.is_none());
    }
}

#[test]
fn dry_outfit_stays_put_and_snowfall_resumes_without_a_jump() {
    let (mut snow, _, _, _, _) = run_shatter(
        800.,
        500.,
        400.,
        &[26., 18., 12.],
        250.,
        None,
        &[],
        SnowmanStyle::TopHat,
        false,
        60,
    );
    let snapshot = |s: &Snow| *s.shatter_frame().accessories.unwrap();
    let dry = snapshot(&snow);
    for _ in 0..600 {
        snow.step(&[], &[]);
    }
    assert_eq!(snapshot(&snow), dry);
    assert!(!snow.has_active_shatter());
    snow.set_density(DENSITIES[1].1);
    snow.set_power_scale(1.);
    for _ in 0..900 {
        snow.step(&[], &[]);
    }
    let dusted = snapshot(&snow);
    assert_eq!(dusted.count, 8);
    for (before, after) in dry.items[..8].iter().zip(&dusted.items) {
        assert!(after.world_scale[1] > before.world_scale[1]);
        assert!((0. ..1.).contains(&after.pose[3]));
    }
    snow.set_power_scale(0.);
    for _ in 0..120 {
        snow.step(&[], &[]);
    }
    assert_eq!(snapshot(&snow), dusted);
    snow.set_power_scale(1.);
    let mut alpha = dusted.items[7].pose[3];
    for _ in 0..(70 * 60) {
        snow.step(&[], &[]);
        let next = snow
            .shatter_frame()
            .accessories
            .map_or(0., |a| a.items[a.count as usize - 1].pose[3]);
        assert!((0. ..0.001).contains(&(alpha - next)));
        alpha = next;
    }
    assert!(snow.shatter_frame().is_empty());
    assert!(snow.shatter.is_idle());
}

#[test]
fn turning_off_snowfall_stops_burying_the_outfit() {
    let (mut snow, _, _, _, _) = run_shatter(
        800.,
        500.,
        400.,
        &[26., 18.],
        250.,
        None,
        &[],
        SnowmanStyle::Beanie,
        false,
        30,
    );
    snow.set_power_scale(1.);
    let dry = effects_core::weather::Chosen {
        snowfall: false,
        ..Default::default()
    };
    snow.follow(&dry.at(0., 1.));
    for _ in 0..9 * 30 {
        snow.step(&[], &[]);
    }
    assert_eq!(snow.falling(), 0);
    assert!(snow.params().count > 0);
    let before = *snow.shatter_frame().accessories.unwrap();
    for _ in 0..60 {
        snow.step(&[], &[]);
    }
    assert_eq!(snow.shatter_frame().accessories, Some(&before));
}

fn dry_outfit(layer: ObjectLayer) -> Snow {
    let mut snow = Snow::new(800., 500., DENSITIES[1].1, 30.);
    snow.set_snowman_style(SnowmanStyle::TopHat);
    let dry = effects_core::weather::Chosen {
        snowfall: false,
        ..Default::default()
    };
    snow.follow(&dry.at(0., 1.));
    for _ in 0..9 * 30 {
        snow.step(&[], &[]);
    }
    assert_eq!(snow.falling(), 0);
    assert!(snow.params().count > 0);
    let mut desk = Desk::new(
        800.,
        500.,
        &[Saved {
            x: 400.,
            radii: vec![26., 18., 12.],
        }],
    );
    let b = desk.balls().next().unwrap();
    assert!(desk.grab([b.x, b.y], 0.));
    desk.drag([400., b.y - 250.], 0.1);
    desk.release(0.5);
    for i in 1..=90 {
        let now = 0.5 + f64::from(i) / 30.;
        snow.step_objects(&mut desk, layer, &[], now, None);
        snow.step(&[], &[]);
    }
    assert_eq!(snow.shatter_settled_accessory_count(), 8);
    snow
}

#[test]
fn the_pointer_cannot_sweep_an_outfit_through_a_window() {
    let window = Window {
        id: 77,
        frame: Rect::new(0., 0., 800., 500.),
        seen: 0.,
    };
    for layer in [ObjectLayer::Behind, ObjectLayer::Front] {
        let mut snow = dry_outfit(layer);
        snow.set_pointer(10., [100., 490.]);
        snow.step(&[window], &[]);
        snow.set_pointer(10.05, [700., 490.]);
        snow.step(&[window], &[]);
        assert_eq!(
            snow.shatter_accessory_count() == 8,
            layer == ObjectLayer::Behind
        );
        snow.set_pointer(10.1, [100., 490.]);
        snow.step(&[], &[]);
        assert!(snow.shatter_accessory_count() < 8);
    }
}

#[test]
fn an_outfit_landing_after_snowfall_stops_stays_dry() {
    let snow = dry_outfit(ObjectLayer::Moving);
    for item in &snow.shatter_frame().accessories.unwrap().items[..8] {
        assert_eq!(item.pose[3], 1.);
    }
}

#[test]
fn plow_and_roller_clear_settled_outfits_without_snowfall() {
    for roller in [true, false] {
        let (mut snow, _, _, _, _) = run_shatter(
            800.,
            500.,
            400.,
            &[26., 18.],
            250.,
            None,
            &[],
            SnowmanStyle::Beanie,
            false,
            30,
        );
        assert_eq!(snow.shatter_settled_accessory_count(), 8);
        if roller {
            snow.set_objects(std::iter::empty(), Some([200., 600.]));
        } else {
            snow.set_plow(Some([200., 600.]), false);
        }
        snow.step(&[], &[]);
        assert!(snow.shatter_frame().is_empty());
    }
}

#[test]
fn matched_instants_have_the_same_chunks_outfit_and_deposit_ticks() {
    let trajectory = |fps: u32| {
        let mut snow = Snow::new(800., 500., DENSITIES[0].1, fps as f32);
        snow.set_power_scale(0.);
        snow.set_snowman_style(SnowmanStyle::TopHat);
        let mut desk = Desk::new(
            800.,
            500.,
            &[Saved {
                x: 400.,
                radii: vec![26., 18., 12.],
            }],
        );
        snow.step_objects(&mut desk, ObjectLayer::Moving, &[], 0., None);
        snow.step(&[], &[]);
        let b = desk.balls().next().unwrap();
        assert!(desk.grab([b.x, b.y], 0.));
        desk.drag([400., b.y - 250.], 0.1);
        desk.release(0.5);
        let mut trajectory = Vec::new();
        let mut deposits = Vec::new();
        for frame in 1..=fps * 2 {
            snow.step_objects(
                &mut desk,
                ObjectLayer::Moving,
                &[],
                0.5 + f64::from(frame) / f64::from(fps),
                None,
            );
            snow.step(&[], &[]);
            let f = snow.shatter_frame();
            if let Some(d) = f.deposits {
                deposits.extend_from_slice(&d.items[..d.count as usize]);
            }
            if frame % (fps / 15) == 0 {
                let chunks = f.chunks.map(|c| c.items[..c.count as usize].to_vec());
                let accessories = f.accessories.map(|a| a.items[..a.count as usize].to_vec());
                trajectory.push((chunks, accessories, std::mem::take(&mut deposits)));
            }
        }
        trajectory
    };
    let reference = trajectory(60);
    assert!(
        reference
            .iter()
            .any(|(c, _, d)| c.is_some() && !d.is_empty())
    );
    for fps in [15, 30] {
        for (i, (actual, expected)) in trajectory(fps).iter().zip(&reference).enumerate() {
            assert_eq!(actual, expected, "frame {i} at {fps} Hz");
        }
    }
}

#[test]
fn apply_peaks_respects_heap_generation_clears_bounds_and_stops_empty_air_sweeps() {
    let radii = [24.0, 16.0, 11.0];
    let dock = Some(Rect::new(150.0, 440.0, 500.0, 60.0));
    let window = Window {
        id: 88,
        frame: Rect::new(200.0, 260.0, 360.0, 120.0),
        seen: 0.0,
    };

    // Shatter on floor and verify stale readbacks cannot shrink newer deposits.
    let (mut snow, mut desk, _, _, _) = run_shatter(
        800.0,
        500.0,
        400.0,
        &radii,
        240.0,
        None,
        &[],
        SnowmanStyle::Plain,
        false,
        60,
    );
    let inflated = snow.params().heap[0][0];
    assert!(inflated > 0.0);
    assert!(crate::has_heap(snow.params()));
    let generation = snow.heap_generation();
    assert!(generation > 0);

    // Stale readback from an earlier generation must be ignored for slot 0.
    snow.apply_peaks(&[0; SLOTS], generation - 1);
    assert_eq!(snow.params().heap[0][0], inflated);

    // Current-generation readback tightens to exact excess + cushion.
    let mut peaks = [0u32; SLOTS];
    peaks[0] = (34.0 * FIXED) as u32;
    snow.apply_peaks(&peaks, generation);
    assert!((snow.params().heap[0][0] - (34.0 - 22.0 + 2.0)).abs() < 1e-4);

    // Ambient overshoot within HEAP_THRESHOLD returns heap to exactly 0.0.
    peaks[0] = (22.25 * FIXED) as u32;
    snow.apply_peaks(&peaks, generation);
    assert_eq!(snow.params().heap, [[0.0; 4]; SLOTS / 4]);
    assert!(!crate::has_heap(snow.params()));

    // Once back to 0.0, pointer motion high in empty air triggers neither gather nor sweep.
    for (x1, dt) in [(330.0, 0.1), (450.0, 0.1)] {
        snow.hide_pointer();
        snow.step(&[], &[]);
        snow.set_pointer(10.0, [300.0, 460.0]);
        snow.step_objects(&mut desk, ObjectLayer::Behind, &[], 10.0, Some(0));
        snow.step(&[], &[]);
        snow.set_pointer(10.0 + dt, [x1, 460.0]);
        snow.step_objects(&mut desk, ObjectLayer::Behind, &[], 10.0 + dt, Some(0));
        let p = snow.step(&[], &[]);
        assert_eq!(p.sweep_mask, 0);
        assert_eq!(p.gather_slot, SLOTS as u32);
    }

    // Cross-display transfer copies heap=0 once the source slot has shrunk back to 0.
    let (mut win_snow, _, _, _, _) = run_shatter(
        800.0,
        500.0,
        380.0,
        &radii,
        420.0,
        dock,
        &[window],
        SnowmanStyle::Plain,
        false,
        60,
    );
    assert!(win_snow.params().heap[0][1] > 0.0);
    win_snow.apply_peaks(&[0; SLOTS], win_snow.heap_generation());
    assert_eq!(win_snow.params().heap[0][1], 0.0);

    let mut right = Snow::new(800.0, 500.0, DENSITIES[0].1, 60.0);
    let mut ledger = Ledger::default();
    ledger.after(0, &win_snow, "left", 1.0);
    let incoming = ledger.before(1, &mut right, &[88]);
    right.step(&[window], &[]);
    assert_eq!(right.params().heap[0][1], 0.0);
    assert_eq!(Ledger::copies(&incoming, &right), vec![("left", 1, 1)]);
}

#[test]
fn a_ball_breaking_on_the_cat_sheds_powder_away_from_it_that_dies_out() {
    let splat = Splat {
        at: [200., 150.],
        normal: [1., 0.],
        speed: 700.,
        radius: 8.,
    };
    for fps in [15., 30., 60.] {
        let mut snow = Snow::new(400., 200., DENSITIES[0].1, fps);
        snow.shatter.splat(splat, ObjectLayer::Moving, true);
        assert!(snow.shatter.is_idle(), "Reduce Motion stays quiet");

        snow.shatter.splat(splat, ObjectLayer::Moving, false);
        let mut peak = 0;
        for i in 0..fps as usize {
            snow.step(&[], &[]);
            let frame = snow.shatter_frame();
            assert!(frame.deposits.is_none());
            let Some(powder) = frame.powder else { continue };
            let items = &powder.items[..powder.count as usize];
            peak = peak.max(items.len());
            if i == 1 {
                let mean = items.iter().map(|p| p.pos_size[0]).sum::<f32>() / items.len() as f32;
                assert!(mean > 200., "{mean}");
            }
        }
        assert!(peak >= 20, "{fps} {peak}");
        assert!(snow.shatter.is_idle(), "{fps}");
        assert!(snow.shatter_frame().powder.is_none());
    }
}

impl ShatterState {
    pub(crate) fn coat_motion(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.coat
            .grains
            .iter()
            .filter(|g| !g.mist)
            .map(|g| (g.vx, g.radius))
    }
}

fn loose(at: [f64; 2], speed: f64, area: f64) -> Loose {
    Loose {
        at,
        carried: [0.; 2],
        speed,
        delay: 0.,
        area,
        size: 1.,
    }
}

#[test]
fn shed_snow_crosses_only_surfaces_under_its_flight() {
    let windows = [Window {
        id: 7,
        frame: Rect::new(100., 80., 140., 85.),
        seen: 0.,
    }];
    for fps in [15., 30., 60.] {
        let mut snow = Snow::new(500., 240., DENSITIES[0].1, fps);
        snow.set_power_scale(0.);
        snow.set_dock(Some(Rect::new(300., 180., 140., 60.)));
        snow.step(&windows, &[]);
        snow.shatter.settled = true;
        // The last two leave the right edges before they reach the lip.
        for (i, (x, speed)) in [
            (150., 0.),
            (350., 0.),
            (55., 0.),
            (238., 180.),
            (438., 180.),
        ]
        .into_iter()
        .enumerate()
        {
            snow.shatter.shed(loose([x, 40.], speed, 0.45), i as u64);
        }
        assert!(snow.has_active_shatter());
        let mut area = [0.; SLOTS];
        for _ in 0..2 * fps as usize {
            snow.step(&windows, &[]);
            if let Some(d) = snow.shatter_frame().deposits {
                for item in &d.items[..d.count as usize] {
                    assert!(item.units > 0);
                    let slot = item.slot as usize;
                    area[slot] += f64::from(item.units)
                        * f64::from(snow.params().surface[slot].col_w)
                        / FIXED;
                }
            }
        }
        for (slot, expected) in [(0, 1.35), (1, 0.45), (DOCK, 0.45)] {
            assert!((area[slot] - expected).abs() < 0.01, "{fps}: {area:?}");
        }
        assert!(snow.shatter.is_idle() && snow.shatter.settled);
        assert!(!snow.has_active_shatter());
        assert!(snow.shatter_frame().is_empty());
    }
}

#[test]
fn overlapping_coat_throws_keep_splats_and_fit_beside_a_burst() {
    let mut snow = Snow::new(800., 500., DENSITIES[0].1, 60.);
    snow.set_power_scale(0.);
    snow.step(&[], &[]);
    let splat = Splat {
        at: [200., 100.],
        normal: [1., 0.],
        speed: 700.,
        radius: 8.,
    };
    for _ in 0..MAX_PUFFS {
        snow.shatter.splat(splat, ObjectLayer::Moving, false);
    }
    let balls = [28., 20., 13.]
        .into_iter()
        .enumerate()
        .map(|(i, r)| ShatterBall {
            x: 550.,
            y: 472. - i as f64 * 44.,
            r,
            axes: [r, r],
            spin: 0.,
            seed: i as f64,
            seam_below: None,
        })
        .collect();
    snow.shatter.enqueue(
        ShatterEvent {
            id: 1,
            surface: ShatterSurface::Floor,
            surface_y: 500.,
            impact_x: 550.,
            velocity: [0., 850.],
            impact_speed: 850.,
            remaining_dt: 0.,
            balls,
            plowed: false,
            reduce_motion: false,
        },
        SnowmanStyle::Plain,
        ObjectLayer::Moving,
    );
    let mut peak = 0;
    for i in 0..120 {
        if i < 30 && i % 5 == 0 {
            for j in 0..10 {
                let area = if j == 0 { 1.05 } else { 0.39 };
                snow.shatter
                    .shed(loose([350., 90.], 150., area), i * 10 + j);
            }
            assert_eq!(snow.shatter.puffs.len(), MAX_PUFFS);
            assert_eq!(
                snow.shatter.coat_motion().count(),
                (i as usize / 5 + 1) * 10
            );
        }
        snow.step(&[], &[]);
        let frame = snow.shatter_frame();
        if let Some(p) = frame.powder {
            assert!(p.count as usize <= p.items.len());
            peak = peak.max(p.count);
            if i == 15 {
                assert!(
                    p.items[..p.count as usize]
                        .iter()
                        .any(|g| g.pos_size[0] < 280.)
                );
            }
        }
        if let Some(c) = frame.clumps {
            assert!(c.count as usize <= c.items.len());
        }
    }
    assert_eq!(peak as usize, MAX_SHATTER_POWDER);
    assert!(snow.shatter.is_idle());
}

#[test]
fn a_pass_that_falls_from_the_dock_to_the_floor_has_one_undo() {
    const SIZE: [f64; 2] = [800., 460.];
    let mut dock = Some(Rect::new(200., 400., 500., 60.));
    let mut snow = Snow::new(800., 460., DENSITIES[0].1, 30.);
    let mut desks = Desks::default();
    desks.desk("A", SIZE, |desk| {
        desk.add(300.);
        desk.add(600.);
        desk.step_on_desktop(0., dock, &[]);
    });
    let mut plow = effects_core::plow::Plow::default();
    plow.start(SIZE, dock);
    for frame in 0.. {
        let Some(pass) = plow.step(1. / 30., SIZE, dock, false, false) else {
            break;
        };
        snow.set_dock(dock);
        snow.set_plow_frame(Some(&pass));
        desks.desk("A", SIZE, |desk| {
            snow.step_objects(desk, ObjectLayer::Moving, &[], f64::from(frame) / 30., None);
        });
        snow.step(&[], &[]);
        if pass.sweep.is_some_and(|path| path[1] > 400.) {
            dock = None;
        }
    }
    assert_eq!(desks.desk("A", SIZE, |desk| desk.count()), 0);
    assert_eq!(desks.undo_counts()["A"].loose, 2);
}

#[test]
fn three_snowmen_in_a_row_all_keep_their_bodies_under_the_plow() {
    const SIZE: [f64; 2] = [1920., 800.];
    let mut snow = Snow::new(1920., 800., DENSITIES[0].1, 30.);
    snow.set_power_scale(0.);
    let row = [400., 420., 440.].map(|x| Saved {
        x,
        radii: vec![8.; 3],
    });
    let mut desk = Desk::new(SIZE[0], SIZE[1], &row);
    let mut plow = effects_core::plow::Plow::default();
    plow.start(SIZE, None);
    let mut most = 0;
    for frame in 0..200 {
        let Some(pass) = plow.step(1. / 30., SIZE, None, false, false) else {
            break;
        };
        snow.set_plow_frame(Some(&pass));
        snow.step_objects(
            &mut desk,
            ObjectLayer::Moving,
            &[],
            f64::from(frame) / 30.,
            None,
        );
        snow.step(&[], &[]);
        let bed = Bed {
            coat_bed: None,
            params: snow.params(),
            frame: snow.frame(),
            owners: &snow.owners,
            clean: false,
        };
        let pieces: u32 = (snow.shatter.bursts.iter())
            .map(|burst| {
                let mut chunks = ShatterClumps::default();
                burst.draw(&bed, &mut chunks, &mut ShatterPowders::default());
                chunks.count
            })
            .sum();
        let sent = snow.shatter_frame().chunks.map_or(0, |chunks| chunks.count);
        assert_eq!(sent, pieces, "frame {frame}");
        most = most.max(pieces);
    }
    assert!(most > 32, "{most}");
}

#[test]
fn the_plow_passes_below_what_breaks_on_a_window() {
    let mut snow = Snow::new(1200., 800., DENSITIES[0].1, 30.);
    let window = Window {
        id: 77,
        frame: Rect::new(220., 300., 360., 140.),
        seen: 0.,
    };
    snow.step(&[window], &[]);
    snow.set_plow(Some([400., 410.]), false);
    let mut params = *snow.step(&[window], &[]);
    let mut pushes = |surface, lies, y: f64, top: f32| {
        params.surface[1].y = top;
        let bed = Bed {
            coat_bed: None,
            params: &params,
            frame: 0,
            owners: &snow.owners,
            clean: false,
        };
        bed.blade(surface, lies, [405., y], 6.).is_some()
    };
    let ledge = ShatterSurface::Window(77);
    // A snowman in the lane is taken along up to its head, and what fell there from the window.
    for (surface, lies, y, pushed) in [
        (ShatterSurface::Floor, true, 800., true),
        (ShatterSurface::Floor, false, 600., true),
        (ledge, false, 790., true),
        (ledge, false, 700., false),
        (ledge, false, 300., false),
        (ledge, true, 300., false),
    ] {
        assert_eq!(pushes(surface, lies, y, 300.), pushed, "{surface:?} {y}");
    }
    assert!(
        !pushes(ledge, true, 780., 780.),
        "a ledge lower than the blade"
    );
}

#[test]
fn the_plow_pushes_a_broken_snowman_on_and_leaves_nothing_behind() {
    use effects_core::plow::Plow;
    const SIZE: [f64; 2] = [1200., 500.];
    let dock = Rect::new(250., 420., 700., 80.);
    let radii = [22., 16., 11.];
    for (fps, dock, reduced) in [
        (30, None, false),
        (60, Some(dock), false),
        (120, None, false),
        (60, None, true),
    ] {
        let mut snow = Snow::new(1200., 500., DENSITIES[0].1, fps as f32);
        snow.set_power_scale(0.);
        snow.set_reduce_motion(reduced);
        snow.set_snowman_style(SnowmanStyle::TopHat);
        snow.set_dock(dock);
        let mut desk = Desk::new(
            SIZE[0],
            SIZE[1],
            &[Saved {
                x: 500.,
                radii: radii.to_vec(),
            }],
        );
        let slot = if dock.is_some() { DOCK as u32 } else { 0 };
        let mut plow = Plow::default();
        plow.start(SIZE, dock);
        let (mut gone, mut poured) = (None, 0.);
        for frame in 0.. {
            let now = f64::from(frame) / f64::from(fps);
            let Some(pass) = plow.step(1. / f64::from(fps), SIZE, dock, false, reduced) else {
                break;
            };
            snow.set_plow_frame(Some(&pass));
            snow.step_objects(&mut desk, ObjectLayer::Moving, &[], now, None);
            snow.step(&[], &[]);
            let tip = pass.sweep.map_or(f32::INFINITY, |s| s[1]);
            if desk.count() == 0 && gone.is_none() {
                gone = Some(now);
                assert!((tip - 487.).abs() < 6., "{tip}");
            }
            let f = snow.shatter_frame();
            for d in f.deposits.iter().flat_map(|d| &d.items[..d.count as usize]) {
                assert_eq!(d.slot, slot);
                // Several steps make up a frame.
                assert!(d.x - d.radius > tip - 6., "{fps}: {} at {tip}", d.x);
                poured += f64::from(d.units) * f64::from(COL_W) / FIXED;
            }
            for c in f.chunks.iter().flat_map(|c| &c.items[..c.count as usize]) {
                assert!(
                    c.pos_axes[0] > tip - 6.,
                    "{fps}: {} at {tip}",
                    c.pos_axes[0]
                );
            }
        }
        assert!(gone.is_some() && !snow.has_active_shatter());
        assert_eq!(snow.shatter.accessory_count(), 0, "{fps}");
        let area: f64 = radii.iter().map(|&r| ball_snow_area(r)).sum();
        assert!(
            (0.2..0.5).contains(&(poured / area)),
            "{fps}: {poured} of {area}"
        );
    }
}

#[test]
fn a_ball_broken_at_the_end_of_the_lane_leaves_with_the_plow() {
    use effects_core::plow::Plow;
    const SIZE: [f64; 2] = [1200., 500.];
    for reduced in [false, true] {
        let mut snow = Snow::new(1200., 500., DENSITIES[0].1, 60.);
        snow.set_power_scale(0.);
        snow.set_reduce_motion(reduced);
        let ball = Saved {
            x: 1175.,
            radii: vec![22.],
        };
        let mut desk = Desk::new(SIZE[0], SIZE[1], &[ball]);
        let mut plow = Plow::default();
        plow.start(SIZE, None);
        let mut now = 0.;
        while let Some(pass) = plow.step(1. / 60., SIZE, None, false, reduced) {
            snow.set_plow_frame(Some(&pass));
            snow.step_objects(&mut desk, ObjectLayer::Moving, &[], now, None);
            snow.step(&[], &[]);
            now += 1. / 60.;
        }
        assert_eq!(desk.count(), 0);
        assert!(!snow.has_active_shatter(), "{reduced}");
    }
}
