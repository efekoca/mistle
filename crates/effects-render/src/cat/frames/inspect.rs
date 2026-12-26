//! 4-coat × 128-track (34,620-frame) visual & metadata audit for MCAT3D18.
use super::*;
use std::{cmp::Reverse, fs, path::PathBuf};

const COATS: [&str; 4] = ["black", "white", "grey", "ginger"];
const AIR: &[&str] = &[
    "lift",
    "hang",
    "hangHalf",
    "hangShut",
    "lower",
    "fallHang",
    "fallLift",
    "scoop",
    "extend",
    "climb",
    "settleOut",
    "settleIn",
    "clingOut",
    "clingIn",
    "passIn",
    "passOut",
    "slideOut",
    "slideIn",
    "alight",
    "slideIn45",
    "slideIn62",
    "slideIn79",
    "slideOut86",
];
const FLOOR_Y: usize = BASE as usize * 2;
const LAYER: usize = WIDTH * HEIGHT * 4;
const SEAMS: &[(&str, isize, &str, isize, bool)] = &[
    ("rest", 0, "shy", 0, false),
    ("stand", 0, "shy", -1, false),
    ("stand", 0, "rub", 0, false),
    ("stand", 0, "rub", -1, false),
    ("stand", 0, "peer", 0, false),
    ("peer", -1, "hop", 0, false),
    ("hop", -1, "settle", 0, false),
    ("settle", -1, "rest", 0, false),
    ("rest", 0, "hopOut", 0, false),
    ("hopOut", -1, "stand", 0, false),
    ("rest", 0, "loaf", 0, false),
    ("rest", 0, "wake", -1, false),
    ("rest", 0, "lift", 0, false),
    ("rest", 0, "wash", 0, false),
    ("rest", 0, "preen", 0, false),
    ("stand", 0, "rise", -1, false),
    ("stand", 0, "scoop", 0, false),
    ("walk", 0, "walk", -1, false),
    ("loaf", -1, "curl", 0, false),
    ("curl", -1, "sleep", 0, false),
    ("spring", -1, "cradle", 0, false),
    ("cradle", -1, "follow", 0, false),
    ("cradle", 90, "unclasp", 0, false),
    ("cradle", 150, "unclasp", 0, false),
    ("cradle", 210, "unclasp", 0, false),
    ("lower", -1, "absorb", 0, false),
    ("flakeLift", -1, "flake", 101, false),
    ("turn", -1, "turnOut", -1, true),
    ("sitTurn", -1, "sitTurnOut", -1, true),
    ("rest", 0, "alarm", 0, false),
    ("stand", 0, "alarmStand", 0, false),
    ("alarm", -1, "alarmStand", -1, false),
    ("alarm", -1, "spin", 0, false),
    ("spin", -1, "spinOut", -1, true),
    ("alarm", -1, "spinOut", 0, false),
    ("alarm", -1, "bolt", 0, false),
    ("bolt", -1, "dash", 0, false),
    ("sleep", 0, "jolt", 0, false),
    ("jolt", -1, "alarm", -1, false),
    ("loaf", -1, "perk", 0, false),
    ("perk", -1, "alarm", -1, false),
    ("alarm", -1, "burst", 0, false),
    ("burst", -1, "dash", 0, false),
    ("dash", -1, "dash", 0, false),
    ("dash", 0, "leap", 0, false),
    ("leap", -1, "climb", 0, false),
    ("climb", -1, "climb", 0, false),
    ("climb", 0, "settleOut", 0, false),
    ("climb", 0, "settleIn", 0, false),
    ("settleOut", -1, "clingOut", 0, false),
    ("settleIn", -1, "clingIn", 0, false),
    ("clingOut", -1, "clingOut", 0, false),
    ("clingIn", -1, "clingIn", 0, false),
    ("clingOut", 0, "passIn", 0, false),
    ("clingIn", 0, "passOut", 0, false),
    ("clingOut", 0, "slideOut", 0, false),
    ("clingIn", 0, "slideIn", 0, false),
    ("passIn", -1, "slideIn", 0, false),
    ("passOut", -1, "slideOut", 0, false),
    ("passIn", 38, "slideIn45", 0, false),
    ("passIn", 52, "slideIn62", 0, false),
    ("passIn", 66, "slideIn79", 0, false),
    ("passOut", 72, "slideOut86", 0, false),
    ("slideIn45", -1, "slideIn", 24, false),
    ("slideIn62", -1, "slideIn", 24, false),
    ("slideIn79", -1, "slideIn", 24, false),
    ("slideOut86", -1, "slideOut", 24, false),
    ("slideOut", -1, "alight", 0, false),
    ("slideIn", -1, "alight", 0, false),
    ("alight", -1, "alightOut", 0, true),
    ("alightOut", -1, "stand", 0, false),
];

fn stride(t: &str) -> Option<usize> {
    match t {
        "plantStart" | "plantWalk" | "plantStop" => Some(PLANT_SAMPLES),
        "fallHang" => Some(13),
        "fallLift" => Some(10),
        _ => fall::steps(t),
    }
}

fn near(m: &[bool], x: isize, y: isize, r: isize) -> bool {
    let (x0, x1) = (
        (x - r).max(0) as usize,
        (x + r).min(WIDTH as isize - 1) as usize,
    );
    let (y0, y1) = (
        (y - r).max(0) as usize,
        (y + r).min(HEIGHT as isize - 1) as usize,
    );
    (y0..=y1).any(|ny| m[ny * WIDTH + x0..=ny * WIDTH + x1].contains(&true))
}

fn diff(a: &[u8], b: &[u8], flip: bool) -> (u64, usize) {
    let (mut l1, mut xor) = (0u64, 0usize);
    for (i, pa) in a.chunks_exact(4).enumerate() {
        let bx = if flip {
            WIDTH - 1 - i % WIDTH
        } else {
            i % WIDTH
        };
        let pb = &b[4 * (i / WIDTH * WIDTH + bx)..];
        for k in 0..4 {
            l1 += u64::from(pa[k].abs_diff(pb[k]));
        }
        xor +=
            usize::from((pa[3] >= 128 && pa[..3] != [0; 3]) != (pb[3] >= 128 && pb[..3] != [0; 3]));
    }
    (l1, xor)
}

fn islands(m: &[bool], body: &[u8]) -> (usize, f32, u8) {
    let (mut seen, mut groups, mut st) = ([false; WIDTH * HEIGHT], Vec::new(), Vec::new());
    for i in 0..WIDTH * HEIGHT {
        if !m[i] || seen[i] {
            continue;
        }
        let mut pts = Vec::new();
        seen[i] = true;
        st.push((i % WIDTH, i / WIDTH));
        while let Some((cx, cy)) = st.pop() {
            pts.push((cx, cy));
            for ny in cy.saturating_sub(1)..=(cy + 1).min(HEIGHT - 1) {
                for nx in cx.saturating_sub(1)..=(cx + 1).min(WIDTH - 1) {
                    if m[ny * WIDTH + nx] && !seen[ny * WIDTH + nx] {
                        seen[ny * WIDTH + nx] = true;
                        st.push((nx, ny));
                    }
                }
            }
        }
        groups.push(pts);
    }
    let Some(main) = (0..groups.len()).max_by_key(|&i| groups[i].len()) else {
        return (0, 0., 0);
    };
    let (mut px, mut dist, mut alpha) = (0, 0f32, 0u8);
    for (gi, pts) in groups.iter().enumerate().filter(|(i, _)| *i != main) {
        let _ = gi;
        let (mut d2, mut ma) = (usize::MAX, 0u8);
        for &(x, y) in pts {
            ma = ma.max(body[4 * (y * WIDTH + x) + 3]);
            for &(mx, my) in &groups[main] {
                d2 = d2.min(x.abs_diff(mx).pow(2) + y.abs_diff(my).pow(2));
            }
        }
        let d = (d2 as f32).sqrt();
        if d >= 2. {
            (px, dist, alpha) = (px.max(pts.len()), dist.max(d), alpha.max(ma));
        }
    }
    (px, dist, alpha)
}

#[test]
fn the_joint_between_chest_and_hips_stays_inside_the_fur() {
    let dir = testing::require_cat_frames!();
    let mut set = testing::load_coat(&dir, effects_core::CatCoat::Ginger);
    for &track in TRACKS {
        for idx in set.tracks[track].clone().step_by(12) {
            let phase = set.poses[idx].phase;
            let c = set.select((track, phase), false).unwrap();
            let [_, chest, hips] = c.parts(c.centers, [1., 0.]);
            let joint = chest.joined(hips);
            let ([cos, sin], [rx, ry]) = (joint.rotation, joint.axes);
            for (i, p) in set.pixels[..LAYER].chunks_exact(4).enumerate() {
                let x = (i % WIDTH) as f64 * 0.5 - WIDTH as f64 * 0.25 - joint.center[0];
                let y = (i / WIDTH) as f64 * 0.5 - f64::from(BASE) - joint.center[1];
                let inside = ((cos * x + sin * y) / rx).hypot((cos * y - sin * x) / ry) < 0.95;
                assert!(p[3] >= 192 || !inside, "{track}:{phase} [{x}, {y}]");
            }
        }
    }
}

#[test]
#[ignore = "decodes all 4 coats x 128 tracks (34620 frames) for artistic & polish invariants"]
fn inspect_all_four_coats() {
    let dir = testing::require_cat_frames!(true);
    let mut sets =
        COATS.map(|c| FrameSet::parse(fs::read(dir.join(format!("{c}.mcat"))).unwrap()).unwrap());
    let n = sets[0].poses.len();
    assert!(sets.iter().all(|s| {
        s.tracks.len() == TRACKS.len()
            && s.poses.len() == n
            && TRACKS.iter().all(|&t| s.tracks[t] == sets[0].tracks[t])
    }));
    let out = std::env::var_os("MISTLE_INSPECT_OUT").map(PathBuf::from);
    let want = std::env::var("MISTLE_INSPECT_FRAMES").unwrap_or_default();
    let keys: std::collections::BTreeSet<_> = want.split(',').map(str::trim).collect();
    if let Some(d) = &out {
        fs::create_dir_all(d).unwrap();
    }

    let (mut dark, mut empty_snow, mut fg_zero, mut whiskers) = (0, 0, 0, 0);
    let (mut worst_isl, mut peak_foot) = ((0, 0f32, String::new()), (0f32, String::new()));
    let (mut top_snow, mut xor_spikes) = ((0, 0f32, String::new()), Vec::new());
    let (mut pb, mut ps) = (vec![0u8; LAYER], vec![0u8; LAYER]);

    for &track in TRACKS {
        let (range, st, air) = (
            sets[0].tracks[track].clone(),
            stride(track),
            AIR.contains(&track) || fall::airborne(track),
        );
        // In a gallop the paws pass the body faster than it moves.
        let foot_limit = if running(track) { 8. } else { 4. };
        let mut deltas = Vec::with_capacity(range.len());
        for (local, idx) in range.enumerate() {
            let phase = sets[0].poses[idx].phase;
            for (coat, set) in COATS.iter().zip(&mut sets) {
                assert!(set.select((track, phase), false).is_some());
                assert_eq!(set.current, Some(idx), "{coat}:{track}:{local}");
                if let Some(d) = &out
                    && keys.contains(format!("{coat}:{track}:{local}").as_str())
                {
                    let f = format!("raw_{coat}_{track}_{local}.bin");
                    fs::write(d.join(f), &set.pixels).unwrap();
                }
            }
            let (c, rpx) = (&sets[0].poses[idx], sets[0].pixels.as_slice());
            let k0 = (
                c.feet, c.weights, c.centers, c.fit, c.shift, c.travel, c.socket,
            );
            for (coat, set) in COATS.iter().zip(&sets) {
                let b = &set.poses[idx];
                assert_eq!(
                    k0,
                    (
                        b.feet, b.weights, b.centers, b.fit, b.shift, b.travel, b.socket
                    )
                );
                assert_eq!(set.pixels.len(), rpx.len());
                // Snow arrival thresholds as well as its outline follow the
                // same rig. Only the fur colours can vary between coats.
                assert!(
                    set.pixels[LAYER..2 * LAYER] == rpx[LAYER..2 * LAYER],
                    "snow drift {coat}:{track}:{local}"
                );
                for (i, (p, r)) in set
                    .pixels
                    .chunks_exact(4)
                    .zip(rpx.chunks_exact(4))
                    .enumerate()
                {
                    assert!(
                        p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3],
                        "premul {coat}"
                    );
                    assert_eq!(p[3], r[3], "alpha drift {coat}:{track}:{local} at {i}");
                    if i < WIDTH * HEIGHT
                        && p[3] > 0
                        && p[..3] == [0; 3]
                        && (air
                            || (p[3] >= 64 && !(FLOOR_Y - 4..FLOOR_Y + 4).contains(&(i / WIDTH))))
                    {
                        assert!(p[3] < 128, "solid black {coat}:{track}:{local}");
                        dark += 1;
                    }
                }
            }
            let (body, snow) = (&rpx[..LAYER], &rpx[LAYER..LAYER * 2]);
            let fg = (rpx.len() == WITH_FOREGROUND).then(|| &rpx[LAYER * 2..]);
            let (mut solid, mut faint) = ([false; WIDTH * HEIGHT], [false; WIDTH * HEIGHT]);
            let (mut solid_n, mut sh_n, mut sn_n, mut fg_n) = (0, 0, 0, 0);
            let (sx, sy) = (
                WIDTH as f32 / 2. + c.socket[0] * 2.,
                FLOOR_Y as f32 + c.socket[1] * 2.,
            );
            for (i, p) in body.chunks_exact(4).enumerate() {
                let (x, y) = (i % WIDTH, i / WIDTH);
                sn_n += usize::from(snow[i * 4 + 3] >= 8);
                assert!(p[3] < 8 || ((2..WIDTH - 2).contains(&x) && (2..HEIGHT - 2).contains(&y)));
                if let Some(f) = fg
                    && f[i * 4 + 3] >= 8
                {
                    fg_n += 1;
                    assert!((x as f32 + 0.5 - sx).hypot(y as f32 + 0.5 - sy) <= 29.);
                }
                if p[3] > 0 && p[..3] == [0; 3] {
                    sh_n += 1;
                } else {
                    (faint[i], solid[i]) = (p[3] >= 8, p[3] >= 128);
                    solid_n += usize::from(solid[i]);
                }
            }
            let flying = matches!(track, "leap" | "alightOut" | "hop" | "hopOut" | "burst");
            assert!(solid_n >= 100 && (air || flying || sh_n > 0));
            empty_snow += usize::from(sn_n == 0);
            fg_zero += usize::from(fg.is_some() && fg_n == 0);
            assert!(snow.chunks_exact(4).enumerate().all(|(i, s)| {
                s[3] < 8 || near(&faint, (i % WIDTH) as isize, (i / WIDTH) as isize, 2)
            }));
            if !air {
                let play = matches!(track, "spring" | "cradle" | "follow" | "unclasp" | "miss");
                for (&[fx, fy], &w) in c.feet.iter().zip(&c.weights) {
                    let px = (WIDTH as f32 / 2. + 2. * fx).floor() as isize;
                    let py = (FLOOR_Y as f32 + 2. * fy).floor() as isize;
                    assert!(w <= 0.05 || (near(&solid, px, py, 1) && (play || fy.abs() <= 5.)));
                }
            }
            if track != "flake" {
                let (px, d, ma) = islands(&solid, body);
                assert!(px < 4 && (ma < 192 || d < 3.), "detached {track}:{local}");
                if px > 0 {
                    whiskers += 1;
                    if (px, d.to_bits()) > (worst_isl.0, worst_isl.1.to_bits()) {
                        worst_isl = (px, d, format!("{track}:{local}"));
                    }
                }
            }
            if local > 0 && st.is_none_or(|s| local % s != 0) {
                let pc = &sets[0].poses[idx - 1];
                let ((_, xor), (sl1, _)) = (diff(&pb, body, false), diff(&ps, snow, false));
                let fstep = c
                    .feet
                    .iter()
                    .zip(pc.feet)
                    .fold(0f32, |m, ([ax, ay], [bx, by])| {
                        m.max(((ax - c.shift) - (bx - pc.shift)).hypot(ay - by))
                    });
                assert!(fstep < foot_limit, "foot jump {track}:{local} {fstep:.2}");
                if fstep > peak_foot.0 {
                    peak_foot = (fstep, format!("{track}:{local}"));
                }
                deltas.push((local, xor, sl1));
            }
            pb.copy_from_slice(body);
            ps.copy_from_slice(snow);
        }
        for (k, &(local, xor, sl1)) in deltas.iter().enumerate() {
            let med = |snow: bool| {
                let mut v: Vec<_> = [-2isize, -1, 1, 2]
                    .into_iter()
                    .filter_map(|o| deltas.get(k.checked_add_signed(o)?))
                    .filter(|d| st.is_none_or(|s| d.0 / s == local / s))
                    .map(|d| if snow { d.2 } else { d.1 as u64 })
                    .collect();
                v.sort_unstable();
                v.get(v.len() / 2).copied().unwrap_or(0)
            };
            if xor >= 30 && xor as f32 / med(false).max(10) as f32 >= 2.5 {
                xor_spikes.push((xor, format!("{track}:{local}")));
            }
            let rs = sl1 as f32 / med(true).max(1000) as f32;
            if sl1 >= 15_000 && rs >= 3. {
                top_snow.0 += 1;
                if rs > top_snow.1 {
                    top_snow = (top_snow.0, rs, format!("{track}:{local}"));
                }
            }
        }
    }

    let mut seams = Vec::new();
    for &(ta, ia, tb, ib, flip) in SEAMS {
        let at = |t: &str, i: isize| {
            let r = &sets[0].tracks[t];
            if i < 0 {
                (r.end as isize + i) as usize
            } else {
                r.start + i as usize
            }
        };
        let (a, b) = (at(ta, ia), at(tb, ib));
        sets[0].select((ta, sets[0].poses[a].phase), false).unwrap();
        let pa = sets[0].pixels[..LAYER].to_vec();
        sets[0].select((tb, sets[0].poses[b].phase), false).unwrap();
        let (l1, xor) = diff(&pa, &sets[0].pixels[..LAYER], flip);
        let (ca, cb) = (&sets[0].poses[a], &sets[0].poses[b]);
        let step = ca
            .centers
            .iter()
            .zip(cb.centers)
            .fold(0f32, |m, ([ax, ay], [bx, by])| {
                let bx = if flip {
                    -(bx - cb.shift)
                } else {
                    bx - cb.shift
                };
                m.max(((ax - ca.shift) - bx).hypot(ay - by))
            });
        assert!(step < 0.5, "seam {ta}@{ia}<->{tb}@{ib}: {step:.2}");
        if l1 > 0 {
            let tag = if flip { "(flip)" } else { "" };
            seams.push((l1, xor, format!("{ta}@{ia}<->{tb}@{ib}{tag}")));
        }
    }
    seams.sort_by_key(|x| Reverse(x.0));
    println!(
        "Audited {}x{}={} frames: 0 coat/premul/clip/empty/paw-miss; whiskers={whiskers} worst={worst_isl:?}; dark_fringe={dark}",
        COATS.len(),
        n,
        COATS.len() * n
    );
    println!(
        "  empty_snow={empty_snow} snow_spikes={top_snow:?} fg_zero={fg_zero} peak_foot={peak_foot:?} xor_spikes={xor_spikes:?}"
    );
    println!(
        "  non-zero seams ({}): {:?}",
        seams.len(),
        &seams[..seams.len().min(6)]
    );
}

#[test]
fn the_cheek_reaches_the_snow_without_burying_the_face_or_ear() {
    use effects_core::objects::{Desk, Saved};
    let dir = testing::require_cat_frames!();
    let mut set = testing::load_coat(&dir, effects_core::CatCoat::Ginger);
    let mut stacks = Vec::new();
    for r in 24..=30 {
        let r = f64::from(r);
        for radii in [vec![r, 1.], vec![r, r, r]] {
            let mut desk = Desk::new(600., 300., &[Saved { x: 300., radii }]);
            desk.step(2.);
            let man = desk
                .snowman(
                    [100., 300.],
                    effects_core::objects::play::View {
                        windows: &[],
                        dock: None,
                        fade: None,
                    },
                )
                .unwrap();
            stacks.push((man.distance(), desk.balls().take(2).collect::<Vec<_>>()));
        }
    }
    for (n, idx) in set.tracks["rub"].clone().enumerate() {
        let c = set.select(("rub", set.poses[idx].phase), false).unwrap();
        let [hx, hy] = c.centers[0];
        // The outside of the opaque fur, including the ear. Mirroring reverses both x axes.
        let edge: Vec<_> = set.pixels[..LAYER]
            .chunks_exact(4 * WIDTH)
            .enumerate()
            .filter_map(|(row, pixels)| {
                let y = f64::from(BASE) - (row as f64 + 0.5) / 2.;
                let last = pixels.chunks_exact(4).rposition(|p| p[3] >= 192)?;
                let x = (last as f64 + 0.5) / 2. - WIDTH as f64 / 4.;
                (x > f64::from(hx) && (y + f64::from(hy)).abs() < 17.).then_some([x, y])
            })
            .collect();
        for (distance, balls) in &stacks {
            for lift in [0., 4., 7.5] {
                for (j, b) in balls.iter().enumerate() {
                    let [rx, ry] = b.axes();
                    let gap = edge
                        .iter()
                        .map(|[x, y]| {
                            let dx = (distance - x) / rx;
                            let dy = (300. - b.center_y() - lift - y) / ry;
                            (dx.hypot(dy) - 1.) * rx
                        })
                        .fold(f64::INFINITY, f64::min);
                    let touches = j == 0 && (87..=157).contains(&n);
                    // Allow another 0.21 pt either way for the last walking sample.
                    assert!(
                        gap >= -2.29 && (!touches || gap <= 0.29),
                        "frame {n} base {} ball {j} lift {lift} gap {gap:.2}",
                        balls[0].r
                    );
                }
            }
        }
    }
}
