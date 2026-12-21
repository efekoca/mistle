//! Real Metal regression tests for desktop pointer curiosity on the 3D resident.
use super::*;
use effects_core::cat::Stage as Phase;
use std::ops::RangeInclusive as Span;

const SIZE: [usize; 2] = [384, 216];
const FPS: usize = 30;
const ACTIVE: Option<IdleSample> = Some(IdleSample {
    idle_ms: 0,
    stale: false,
});

fn draw_ok(s: &mut Stage) -> Vec<u8> {
    s.draw(&[]);
    let (w, px) = s.target.front_pixels();
    assert_eq!((w, effects_render::premultiplied_check(&px).1), (768, 0));
    px
}

fn head_of(s: &Stage) -> [f64; 2] {
    s.scene.with_cat(|c| {
        let t = c
            .unwrap()
            .hit_target(&s.snow, &[], &s.visit, &Plow::default(), None);
        t.unwrap().parts()[0].center
    })
}

fn put(s: &Stage, facing: Facing, ms: f64, g: f32, beat: Option<(Beat, f64)>) -> usize {
    let mut f = video::frame(State::Sit, facing);
    (f.stage, f.x, f.local_ms, f.glance, f.beat) = (Phase::Hold, 120., ms, g, beat);
    s.scene.with_cat(|c| {
        let d = &mut c.unwrap().drawing;
        d.update(&f, SIZE[1] as f32);
        d.preview_frame().expect("3D preview").0
    })
}

fn refs() -> ([Span<usize>; 5], [Vec<u8>; 2]) {
    let mut s = Stage::new(SIZE, 2, FPS, None);
    resident(&s, CatCoat::Black, CatTiming::desktop());
    let (g, b) = (Beat::HeadGlance, Beat::SlowBlink);
    let id = |ms, dir, beat| put(&s, Facing::Right, ms, dir, beat);
    let spans = [
        id(0., 0., None)..=id(3199., 0., None),
        id(0., 1., Some((g, 0.)))..=id(0., 1., Some((g, 500.))),
        id(0., -1., Some((g, 0.)))..=id(0., -1., Some((g, 500.))),
        id(0., 0., Some((b, 0.)))..=id(0., 0., Some((b, 1050.))),
        id(0., 0., Some((b, 420.)))..=id(0., 0., Some((b, 600.))),
    ];
    let px = [1., -1.].map(|dir| {
        put(&s, Facing::Right, 0., dir, Some((g, 500.)));
        draw_ok(&mut s)
    });
    (spans, px)
}

fn face(px: &[u8], [hx, hy]: [f64; 2]) -> (f64, usize) {
    let (cx, cy) = ((hx * 2.) as usize, (hy * 2.) as usize);
    let (mut n, mut sum, mut eyes) = (0usize, 0., 0usize);
    for y in cy - 20..=cy + 24 {
        for x in cx - 30..=cx + 30 {
            let p = &px[(y * 768 + x) * 4..];
            if p[3] <= 180 {
                continue;
            }
            let (b, g, r) = (p[0], p[1], p[2]);
            if y >= cy - 2 && r > g.saturating_add(35) && r > b.saturating_add(20) {
                (n, sum) = (n + 1, sum + x as f64);
            }
            if y <= cy + 14 && r > b.saturating_add(45) && g > b.saturating_add(25) {
                eyes += 1;
            }
        }
    }
    assert!(n >= 10, "missing nose pixels: {n}");
    (sum / n as f64, eyes)
}

fn step(s: &mut Stage, d: &mut Desk, i: usize, at: [f64; 2]) -> usize {
    let now = (i + 1) as f64 / FPS as f64;
    s.snow.set_pointer(now, at);
    assert_eq!(s.step_cat_with_idle(d, now, ACTIVE), State::Sit);
    s.scene
        .with_cat(|c| c.unwrap().drawing.preview_frame().unwrap().0)
}

fn fresh(out: [f64; 2]) -> (Stage, Desk, [f64; 2]) {
    let mut s = Stage::new(SIZE, 2, FPS, None);
    let mut d = Desk::new(SIZE[0] as f64, SIZE[1] as f64, &[]);
    resident(&s, CatCoat::Black, CatTiming::desktop());
    step(&mut s, &mut d, 0, out);
    draw_ok(&mut s);
    let head = head_of(&s);
    (s, d, head)
}

fn dwell(pts: [[f64; 2]; 2], spans: [&Span<usize>; 3], shut: bool) -> ([f64; 2], Vec<u8>) {
    let ([start, off], [rest, allow, goal]) = (pts, spans);
    let (mut s, mut d, head) = fresh(start);
    let dst = [head[0] + off[0], head[1] + off[1]];
    let mut peak: Option<(usize, Vec<u8>)> = None;
    for i in 1..=63usize {
        let t = (i.saturating_sub(4) as f64 / 4.).min(1.);
        let at = [
            start[0] + (dst[0] - start[0]) * t,
            start[1] + (dst[1] - start[1]) * t,
        ];
        let idx = step(&mut s, &mut d, i, at);
        assert!(
            rest.contains(&idx) || (i > 9 && allow.contains(&idx)),
            "f{i}: {idx}"
        );
        if goal.contains(&idx) && peak.as_ref().is_none_or(|&(b, _)| !shut && idx > b) {
            peak = Some((idx, draw_ok(&mut s)));
        } else {
            s.snow.step(&[], &[]);
        }
    }
    (
        head,
        peak.expect("dwell never reached expected curiosity pose").1,
    )
}

#[test]
fn reference_gaze_tracks_match_screen_direction_on_metal() {
    if !source().is_dir() {
        return;
    }
    let ([rest, right, left, blink, shut], _) = refs();
    assert!(rest.end() < blink.start() && blink.end() < left.start() && left.end() < right.start());
    assert!(blink.contains(shut.start()) && blink.contains(shut.end()));
    let mut s = Stage::new(SIZE, 2, FPS, None);
    resident(&s, CatCoat::Black, CatTiming::desktop());
    let (g, b) = (Beat::HeadGlance, Beat::SlowBlink);
    for f in [Facing::Right, Facing::Left] {
        let m = [
            (0., None),
            (1., Some((g, 500.))),
            (-1., Some((g, 500.))),
            (0., Some((b, 520.))),
        ]
        .map(|(dir, beat)| {
            put(&s, f, 0., dir, beat);
            face(&draw_ok(&mut s), head_of(&s))
        });
        assert!((m[1].0 - m[0].0) * f.sign() > 1.5 && (m[2].0 - m[0].0) * f.sign() < -4.);
        assert!(m[0].1 > 30 && m[3].1 == 0);
    }
}

#[test]
fn pointer_dwell_glances_and_slow_blinks_on_metal() {
    if !source().is_dir() {
        return;
    }
    let ([rest, right, left, blink, shut], [ref_r, ref_l]) = refs();
    let (rg, lg) = (
        (*right.start() + 1)..=*right.end(),
        (*left.start() + 1)..=*left.end(),
    );
    let (hr, px_r) = dwell([[372., 16.], [55., 0.]], [&rest, &right, &rg], false);
    let (hl, px_l) = dwell([[12., 16.], [-55., 0.]], [&rest, &left, &lg], false);
    let (hb, px_b) = dwell([[372., 16.], [1., -2.]], [&rest, &blink, &shut], true);
    let diff = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum::<u64>()
    };
    assert!(diff(&px_r, &ref_r) < diff(&px_r, &ref_l) && diff(&px_l, &ref_l) < diff(&px_l, &ref_r));
    assert!(face(&px_r, hr).0 > face(&px_l, hl).0 && face(&px_b, hb).1 == 0);
}

#[test]
fn fast_pointer_pass_does_not_trigger_curiosity() {
    if !source().is_dir() {
        return;
    }
    let ([rest, ..], _) = refs();
    let (mut s, mut d, head) = fresh([12., 16.]);
    for i in 1..=51usize {
        let x = 12. + 360. * (i as f64 / 6.).min(1.);
        let idx = step(&mut s, &mut d, i, [x, head[1]]);
        assert!(
            rest.contains(&idx),
            "fast pass triggered at frame {i}: idx={idx}"
        );
        if i == 51 {
            assert!(face(&draw_ok(&mut s), head).1 > 30);
        } else {
            s.snow.step(&[], &[]);
        }
    }
}
