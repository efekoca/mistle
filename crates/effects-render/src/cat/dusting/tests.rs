use super::*;
use effects_core::ObjectLayer;

fn shake(bytes: &[u8], fps: usize, amount: f32, facing: Facing, size: f64) -> (usize, usize, f64) {
    let mut snow = Snow::new(400., 240., DENSITIES[0].1, fps as f32);
    snow.set_power_scale(0.);
    let mut cat = Cat::sized(17, &snow, CatTiming::desktop(), size);
    cat.set_frames(Some(
        FrameSet::parse(bytes.to_vec(), CatCoat::Ginger).unwrap(),
    ));
    let mut frame = Frame {
        state: State::Shake,
        stage: Stage::Clip,
        facing,
        events: &[],
        ..cat.step(&snow, None, &Visit::default(), &Plow::default())
    };
    let (mut grains, mut clumps, mut lost) = (0, 0, 0.);
    let mut throws = Vec::new();
    for i in 0..2 * fps {
        frame.local_ms = i as f64 * 1000. / fps as f64;
        let before = cat.coat();
        cat.drawing.update_with(
            &frame,
            [200., 240.].map(|v| v / size as f32),
            None,
            0.,
            amount,
        );
        let after = cat.coat().0;
        let existing = snow.shatter.coat_motion().count();
        cat.shed(&mut snow, before, ObjectLayer::Moving);
        if after < before.0 {
            // Independently integrate the entire mask, including texels outside
            // the optimized joint bounds.
            let mask = cat.drawing.preview_frame().unwrap().1;
            let [hi, lo] = [before.0, after].map(front);
            for m in mask.chunks_exact(4) {
                let a = f32::from(m[3]);
                let cover = |t: f32| ((t * a - f32::from(m[2])) / EDGE).clamp(0., a);
                lost += size * size * f64::from(cover(hi) - cover(lo)) / 1020.;
            }
        }
        let mut count = 0;
        for (vx, r) in snow.shatter.coat_motion().skip(existing) {
            assert!(after < before.0);
            if r >= 1.2 * size {
                assert!(r <= 2.6 * size);
                clumps += 1;
            } else {
                grains += 1;
            }
            let phase = frame.local_ms * 144. / 1120.;
            if phase >= 23. && amount == 1. {
                let j = throws.len();
                let turn = [23., 34., 46., 57., 69., 82.][j];
                assert!((turn..turn + 144. / (1.12 * fps as f64)).contains(&phase));
                let side = if j % 2 == 0 { 1. } else { -1. };
                assert!(
                    vx * facing.sign() * side > 0.,
                    "{fps} Hz turn {turn} vx {vx}"
                );
                count += 1;
            }
        }
        if count > 0 {
            throws.push(count);
        }
        if frame.local_ms < 150. {
            assert!(grains <= 5 && clumps == 0);
        }
        if frame.local_ms >= 650. {
            assert_eq!(after, 0.);
        }
        let prev = snow.shatter_deposited_area();
        snow.step(&[], &[]);
        assert!(snow.shatter_deposited_area() >= prev);
    }
    if amount == 1. {
        assert_eq!(throws.len(), 6, "{fps}: {throws:?}");
        assert_eq!(throws[0], *throws.iter().max().unwrap());
    }
    assert!(snow.shatter.is_idle() && snow.shatter_frame().is_empty());
    let deposited = snow.shatter_deposited_area();
    println!(
        "{fps} Hz {facing:?} coat {amount} size {size}: {grains} grains {clumps} clumps, area {deposited:.3}/{lost:.3}, throws {throws:?}"
    );
    assert!((deposited - lost).abs() < 0.5 * size * size + 0.03 * lost);
    (grains, clumps, deposited)
}

#[test]
fn shake_reversals_shed_only_the_covered_area_at_every_rate() {
    testing::require_cat_frames!();
    let bytes = testing::captured();
    for amount in [0., 0.1, 0.5, 1.] {
        let mut samples = Vec::new();
        for fps in [15, 30, 60] {
            let (grains, clumps, area) = shake(&bytes, fps, amount, Facing::Right, 1.);
            match amount {
                0. => assert_eq!((grains, clumps, area), (0, 0, 0.)),
                0.1 => assert!((1..=12).contains(&grains) && clumps <= 1),
                0.5 => assert!((15..=50).contains(&grains)),
                _ => assert!((40..=60).contains(&grains) && (4..=8).contains(&clumps)),
            }
            samples.push((area, grains + clumps));
        }
        let (area, count) = samples[0];
        for &(a, n) in &samples[1..] {
            assert!((a - area).abs() <= 0.4 + area * 0.1);
            assert!(n.abs_diff(count) <= 3);
        }
    }
    shake(&bytes, 30, 1., Facing::Left, 1.);
    // A large cat throws as many bits, each as much larger.
    let usual = shake(&bytes, 30, 1., Facing::Right, 1.);
    let large = shake(&bytes, 30, 1., Facing::Right, 2.);
    assert_eq!((usual.0, usual.1), (large.0, large.1));
    assert!((large.2 / usual.2 - 4.).abs() < 0.1, "{usual:?} {large:?}");
}

#[test]
fn stroll_lift_and_reduced_motion_let_the_snow_fall_without_a_throw() {
    testing::require_cat_frames!();
    let bytes = testing::captured();
    for (state, stage, duration) in [
        (State::Walk, Stage::Clip, SHED_MS),
        (State::Carried, Stage::Clip, 550),
        (
            State::Sit,
            Stage::ClearSnow,
            CatTiming::desktop().snow_clear,
        ),
    ] {
        for reduced in [false, true] {
            let mut snow = Snow::new(640., 240., DENSITIES[0].1, 30.);
            snow.set_reduce_motion(reduced);
            snow.set_power_scale(0.);
            let mut cat = Cat::new(17, &snow, CatTiming::desktop());
            cat.set_frames(Some(
                FrameSet::parse(bytes.clone(), CatCoat::Ginger).unwrap(),
            ));
            let mut frame = Frame {
                state,
                stage,
                reduced,
                events: &[],
                ..cat.step(&snow, None, &Visit::default(), &Plow::default())
            };
            cat.state = state;
            cat.dusting.amount = cat.dusting.full;
            let mut births = 0;
            for tick in 0..=duration * 30 / 1000 + 1 {
                let ms = tick * 1000 / 30;
                let before = cat.coat();
                frame.local_ms = ms as f64;
                cat.collect_snow(
                    ms,
                    &snow,
                    View {
                        windows: &[],
                        dock: None,
                        fade: None,
                    },
                );
                let anchor = [120. + tick as f32 * 2., 180.];
                cat.drawing
                    .update_with(&frame, anchor, None, 0., cat.dusting.fraction());
                let existing = snow.shatter.coat_motion().count();
                cat.shed(&mut snow, before, ObjectLayer::Moving);
                let count = snow.shatter.coat_motion().skip(existing).count();
                births += usize::from(count > 0);
                if state != State::Walk {
                    for (vx, _) in snow.shatter.coat_motion().skip(existing) {
                        assert!((vx - 60.).abs() < 50.);
                    }
                }
                snow.step(&[], &[]);
            }
            assert_eq!(cat.coat().0, 0.);
            for _ in 0..30 {
                snow.step(&[], &[]);
            }
            assert!(snow.shatter.is_idle());
            assert!(births > 5, "{state:?} {births}");
            assert!(snow.shatter_deposited_area() > 5.);
        }
    }
}

#[test]
fn mask_loss_uses_premultiplied_red_and_the_actual_swinging_quad() {
    let [w, h] = FrameSet::SIZE;
    let mut mask = vec![0; w * h * 4];
    let mut drawing = Drawing::default();
    drawing.release.centers = [[90., 60.], [90., 60.]];
    drawing.vertices[4].world = [2., 3.];
    drawing.vertices[5].world = [2., 3. + w as f32 / 2.];
    drawing.vertices[6].world = [2. + h as f32 / 2., 3.];
    let i = (40 * w + 90) * 4;
    // One lost half-covered texel, one still present, one never covered.
    mask[i..i + 12].copy_from_slice(&[128, 0, 64, 128, 255, 160, 0, 255, 255, 0, 255, 255]);
    let mut drops = vec![];
    drawing.lost_snow(&mask, [20., 50.], 0.7, 0.2, |at, area, head| {
        drops.push((at, area, head))
    });
    assert_eq!(drops, [([42.25, 98.25], 128. / 1020., true)]);
}
