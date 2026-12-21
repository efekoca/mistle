use super::*;

const PAWS: [&str; 4] = [
    "hind-near-paw",
    "fore-near-paw",
    "hind-far-paw",
    "fore-far-paw",
];

struct Range(f32, f32);

impl Range {
    fn empty() -> Self {
        Self(f32::INFINITY, f32::NEG_INFINITY)
    }
    fn add(&mut self, y: f32) {
        self.0 = self.0.min(y);
        self.1 = self.1.max(y);
    }
    fn check(&self, v: &Value) {
        close(self.0, number(&v[0]));
        close(self.1, number(&v[1]));
    }
}

fn points(pose: &Pose, paw: &str, art: &Value) -> [[f32; 2]; 3] {
    let data = &art["parts"][paw];
    let [ax, ay] = xy(&art["anchor"]);
    [&data["contactPoint"], &data["sole"][0], &data["sole"][1]].map(|point| {
        let [x, y] = pose.point(paw, xy(point)).unwrap();
        [x + ax, y + ay]
    })
}

pub(super) fn check_joints(pose: &Pose, reduced: bool) {
    // Continuous IK/FK puppet transitions (`Turn`, `StandToSit`, `SitToStand`) foreshorten
    // 3D limbs across yaw and sit rather than holding rigid 2D parent-pivot offsets.
    if !pose.is_puppet_transition() {
        for &(i, _) in pose.body.paint {
            let j = &pose.body.rig.joints[i];
            if j.parent != PARTS {
                let child = pose.point(NAMES[i], j.pivot).unwrap();
                let parent = pose.point(NAMES[j.parent], j.pivot).unwrap();
                close(child[0], parent[0]);
                close(child[1], parent[1]);
            }
        }
    }
    if reduced {
        if let Some(bell) = pose.part("bell") {
            assert_eq!(bell.rotation, [1., 0.]);
        }
    }
}

#[test]
fn walk_matches_each_paws_stance_slip_and_clearance() {
    for &(facing, _) in SETS {
        let art = source(facing);
        for reduced in [false, true] {
            let mode = |v: &'static Value| if reduced { &v["reduceMotion"] } else { v };
            let walk = mode(&art["walk"]);
            let verify = mode(&art["verification"]);
            assert_eq!(verify["samplesPerCycle"], 64);
            assert_eq!(walk["phaseCount"], 8);
            assert_eq!(walk["cycleDistance"], CYCLE as u64);
            assert_eq!(2. * number(&walk["stepLength"]), CYCLE as f32);
            let mut support = [0; 64];
            let ground = number(&art["anchor"][1]);
            let mut duty = 0.;
            for paw in PAWS {
                let [start, end] = xy(&walk["stance"][paw]);
                let fraction = (end - start) / number(&walk["phaseCount"]);
                close(
                    fraction,
                    number(&walk["dutyFactorByPair"][paw.split_once('-').unwrap().0]),
                );
                duty += fraction;
                let mut stance = Range::empty();
                let mut edges = Range::empty();
                let (mut slip, mut clearance, mut edge_clearance) = (0_f32, 0_f32, 0_f32);
                let mut first = 0.;
                let mut f = frame(State::Walk, facing, reduced);
                for n in 0..64 {
                    let phase = start + n as f32 / 8.;
                    let travel = n as f64 * CYCLE / 64.;
                    f.stride = f64::from(start) * CYCLE / 8. + travel;
                    let pose = sample(&f, 1.).unwrap();
                    check_joints(&pose, reduced);
                    let [[x, y], [_, l], [_, r]] = points(&pose, paw, art);
                    close(y, (l + r) * 0.5);
                    if n == 0 {
                        first = x;
                    }
                    if phase < end {
                        support[(phase * 8.) as usize % 64] += 1;
                    }
                    if phase <= end {
                        slip = slip.max(((travel * facing.sign()) as f32 + x - first).abs());
                        stance.add(y);
                        edges.add(l);
                        edges.add(r);
                    } else {
                        clearance = clearance.max(ground - y);
                        edge_clearance = edge_clearance.max(ground - l.max(r));
                    }
                }
                println!(
                    "{facing:?} reduced={reduced} {paw} slip={slip:.6} y=[{:.6},{:.6}] clearance={clearance:.6} edge=[{:.6},{:.6}] edge clearance={edge_clearance:.6}",
                    stance.0, stance.1, edges.0, edges.1
                );
                let expected = &verify[paw];
                close(slip, number(&expected["maxSlip"]));
                stance.check(&expected["stanceY"]);
                edges.check(&expected["stanceEdgeY"]);
                close(clearance, number(&expected["swingClearance"]));
                close(
                    edge_clearance,
                    number(&expected["swingClearanceAtLowestSoleEdge"]),
                );
                assert!(slip <= 0.75 && stance.0 >= ground - 0.5 && stance.1 <= ground + 0.5);
            }
            close(duty / PAWS.len() as f32, number(&walk["dutyFactor"]));
            let counts = &verify["supportCountRange"];
            assert_eq!(counts[0], *support.iter().min().unwrap());
            assert_eq!(counts[1], *support.iter().max().unwrap());
        }
    }
}

#[test]
fn five_eased_samples_each_way_match_the_blend_soles() {
    for &(facing, _) in SETS {
        let art = source(facing);
        let v = &art["verification"];
        for reduced in [false, true] {
            let blend = &if reduced { &v["reduceMotion"] } else { v }["blend"];
            assert_eq!(blend["intermediateSamplesEachWay"], 5);
            let mut all = Range::empty();
            let mut planted = Range::empty();
            for (state, field) in [(State::Start, "startSoleY"), (State::Stop, "stopSoleY")] {
                let mut soles = Range::empty();
                let mut f = frame(state, facing, reduced);
                let duration = CatTiming::default().clip(state).duration[reduced as usize];
                for n in 1..=5 {
                    f.local_ms = duration as f64 * n as f64 / 6.;
                    let pose = sample(&f, 1.).unwrap();
                    check_joints(&pose, reduced);
                    for paw in PAWS {
                        let [_, l, r] = points(&pose, paw, art);
                        for y in [l[1], r[1]] {
                            soles.add(y);
                            all.add(y);
                            if paw != "fore-near-paw" {
                                planted.add(y);
                            }
                        }
                    }
                }
                println!(
                    "{facing:?} reduced={reduced} {state:?} sole=[{:.6},{:.6}]",
                    soles.0, soles.1
                );
                soles.check(&blend[field]);
            }
            all.check(&blend["soleY"]);
            planted.check(&blend["supportSoleY"]);
        }
    }
}

#[test]
fn standing_breath_keeps_all_four_soles_grounded() {
    for &(facing, _) in SETS {
        let art = source(facing);
        for reduced in [false, true] {
            let mut soles = Range::empty();
            let (period, _) = BREATH_CYCLE[reduced as usize];
            for i in 0..=40 {
                let pose = stand(facing, reduced, period * i as f32 / 40., 1., 1.).unwrap();
                check_joints(&pose, reduced);
                for paw in PAWS {
                    let [_, a, b] = points(&pose, paw, art);
                    soles.add(a[1]);
                    soles.add(b[1]);
                }
            }
            let v = &art["verification"];
            let mode = if reduced { &v["reduceMotion"] } else { v };
            soles.check(&mode["stand"]["soleY"]);
        }
    }
}

fn joint_idx(name: &str) -> usize {
    NAMES.iter().position(|&n| n == name).unwrap()
}

fn sole_world(pose: &Pose, name: &str) -> [f32; 2] {
    let paw = pose.part(name).unwrap();
    let [c, s] = paw.rotation;
    let [x, y] = paw.origin;
    [x + 4.5 * c - 5.5 * s, y + 4.5 * s + 5.5 * c]
}

fn part_deg(pose: &Pose, name: &str) -> f32 {
    let [c, s] = pose.part(name).unwrap().rotation;
    s.atan2(c).to_degrees()
}

fn angle_delta_deg(a: f32, b: f32) -> f32 {
    let mut d = (b - a) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d.abs()
}

#[test]
fn walk_is_mirror_symmetric_and_keeps_natural_limb_angles_in_both_directions() {
    let timing = CatTiming::default();
    for reduced in [false, true] {
        // Check mirror symmetry and natural joint angles across all 64 cycle phases.
        for n in 0..64 {
            let stride = n as f64 * CYCLE / 64.0;
            let mut fr = frame(State::Walk, Facing::Right, reduced);
            let mut fl = frame(State::Walk, Facing::Left, reduced);
            fr.stride = stride;
            fl.stride = stride;
            let pr = sample(&fr, 1.).unwrap();
            let pl = sample(&fl, 1.).unwrap();

            let hind_thigh = joint_idx("hind-near-thigh");
            let fore_upper = joint_idx("fore-near-upper");
            let hip_yr = pr
                .point("hind-near-thigh", pr.body.rig.joints[hind_thigh].pivot)
                .unwrap()[1];
            let hip_yl = pl
                .point("hind-near-thigh", pl.body.rig.joints[hind_thigh].pivot)
                .unwrap()[1];
            assert!(
                (hip_yr - hip_yl).abs() <= 0.35,
                "reduced={reduced} n={n}: left/right hip Y mismatch ({hip_yr:.3} vs {hip_yl:.3})"
            );

            let sh_yr = pr
                .point("fore-near-upper", pr.body.rig.joints[fore_upper].pivot)
                .unwrap()[1];
            let sh_yl = pl
                .point("fore-near-upper", pl.body.rig.joints[fore_upper].pivot)
                .unwrap()[1];
            assert!(
                (sh_yr - sh_yl).abs() <= 0.35,
                "reduced={reduced} n={n}: left/right shoulder Y mismatch ({sh_yr:.3} vs {sh_yl:.3})"
            );

            for (facing, pose) in [(Facing::Right, &pr), (Facing::Left, &pl)] {
                let sign = facing.sign() as f32;
                let knee_bend =
                    (part_deg(pose, "hind-near-shin") - part_deg(pose, "hind-near-thigh")) * sign;
                assert!(
                    (-54.0..=-8.0).contains(&knee_bend),
                    "{facing:?} reduced={reduced} n={n}: unnatural hind-near knee flexion {knee_bend:.2} deg"
                );
                let elbow_bend =
                    (part_deg(pose, "fore-near-fore") - part_deg(pose, "fore-near-upper")) * sign;
                assert!(
                    (-34.0..=-4.0).contains(&elbow_bend),
                    "{facing:?} reduced={reduced} n={n}: unnatural fore-near elbow flexion {elbow_bend:.2} deg"
                );
            }

            let haunch_r = part_deg(&pr, "haunch");
            let haunch_l = part_deg(&pl, "haunch");
            assert!(
                haunch_r.abs() <= 5.0
                    && haunch_l.abs() <= 5.0
                    && (haunch_r + haunch_l).abs() <= 1.0,
                "reduced={reduced} n={n}: haunch jump or asymmetry ({haunch_r:.2} vs {haunch_l:.2})"
            );
        }

        // Verify tight foot-slip ceiling in Walk and tight planted shift in Start/Stop.
        for &(facing, _) in SETS {
            let art = source(facing);
            let mode = |v: &'static Value| if reduced { &v["reduceMotion"] } else { v };
            let verify = mode(&art["verification"]);
            for paw in PAWS {
                let slip = number(&verify[paw]["maxSlip"]);
                assert!(
                    slip <= 0.35,
                    "{facing:?} reduced={reduced} {paw}: walk slip {slip:.4} > 0.35"
                );
            }

            for state in [State::Start, State::Stop] {
                let dur = timing.clip(state).duration[reduced as usize];
                let mut f = frame(state, facing, reduced);
                let p0 = sample(&f, 1.).unwrap();
                let mut max_shift = 0.0f32;
                for ms in (0..=dur).step_by(10) {
                    f.local_ms = ms as f64;
                    let pose = sample(&f, 1.).unwrap();
                    for paw in ["hind-near-paw", "hind-far-paw", "fore-far-paw"] {
                        let dx = (sole_world(&pose, paw)[0] - sole_world(&p0, paw)[0]).abs();
                        max_shift = max_shift.max(dx);
                    }
                }
                assert!(
                    max_shift <= 0.55,
                    "{state:?} {facing:?} reduced={reduced}: planted paw shift {max_shift:.3} > 0.55"
                );
            }
        }
    }
}

#[test]
fn standing_turn_leads_with_head_separates_paws_and_tucks_shoulder_caps() {
    for &(from, _) in SETS {
        let dir = from.sign() as f32;
        for (mode, swap) in TURN_SWAP.into_iter().enumerate() {
            let reduced = mode != 0;
            let dur = 2 * swap;
            let sample_at = |ms: u64| {
                let mut f = frame(State::Turn, from, reduced);
                f.facing = if ms >= swap { from.reverse() } else { from };
                f.local_ms = ms as f64;
                sample(&f, 0.).unwrap()
            };

            // Natural feline yaw progression: head leads chest, chest leads hips, hips lead tail.
            for pct in (18..=82).step_by(4) {
                let ms = dur * pct / 100;
                let pose = sample_at(ms);
                let body = pose.puppet.expect("standing turn uses unified puppet");
                let prog = |yaw: f32| (dir * 90.0 - yaw) / (dir * 180.0);
                let ph = prog(pose.head_yaw);
                let pc = prog(body.chest_yaw);
                let pi = prog(body.hips_yaw);
                let pt = prog(body.tail_yaw);
                assert!(
                    ph > pc && pc > pi && pi > pt,
                    "{from:?} reduced={reduced} s={pct}%: expected head>chest>hips>tail progress, got ({ph:.3}, {pc:.3}, {pi:.3}, {pt:.3})"
                );
            }

            // Mid-turn front-paw separation (midpoint and immediately after FF lands).
            for ms in [swap, dur * 62 / 100] {
                let pose = sample_at(ms);
                let fn_x = sole_world(&pose, "fore-near-paw")[0];
                let ff_x = sole_world(&pose, "fore-far-paw")[0];
                assert!(
                    (fn_x - ff_x).abs() >= 1.8,
                    "{from:?} reduced={reduced} ms={ms}: front paws stacked ({fn_x:.2} vs {ff_x:.2})"
                );
            }

            // Negative-yaw shoulder cap tuck & tail crown tuck across the full turn.
            for ms in (0..=dur).step_by(10) {
                let pose = sample_at(ms);
                let body = pose.puppet.unwrap();
                if (-78.0..=-68.0).contains(&body.chest_yaw) {
                    let lin_c = body.chest_yaw / 90.0;
                    let fn_cap_x = body.world_pivot[joint_idx("fore-near-shoulder")][0];
                    let ff_cap_x = body.world_pivot[joint_idx("fore-far-shoulder")][0];
                    assert!(
                        fn_cap_x <= -3.5 * lin_c - 2.0 && ff_cap_x <= -7.1 * lin_c - 3.0,
                        "{from:?} reduced={reduced} ms={ms} yaw={:.1}: shoulder cap not tucked away from haunch-l (fn={fn_cap_x:.2}, ff={ff_cap_x:.2})",
                        body.chest_yaw
                    );
                }
                if body.tail_yaw.abs() < 5.0 {
                    let tail3_y = body.world_pivot[joint_idx("tail-3")][1];
                    let head_y = body.world_pivot[joint_idx("head")][1];
                    assert!(
                        tail3_y >= head_y - 7.5,
                        "{from:?} reduced={reduced} ms={ms}: tail-3 too high behind crown (tail3_y={tail3_y:.2}, head_y={head_y:.2})"
                    );
                }
            }

            // Smooth Stand endpoint leg continuity: zero boundary jump at s=0/1 (2 ms step)
            // and gentle acceleration into the first/last paw takeoff (17 ms / 60 Hz frame).
            for (a, b, max_deg) in [
                (0, 2, 1.5),
                (dur - 2, dur, 1.5),
                (0, 17, 11.0),
                (dur - 17, dur, 11.0),
            ] {
                let pa = sample_at(a);
                let pb = sample_at(b);
                for limb in [
                    "fore-near-upper",
                    "fore-near-fore",
                    "fore-far-upper",
                    "fore-far-fore",
                    "hind-near-thigh",
                    "hind-near-shin",
                    "hind-far-thigh",
                    "hind-far-shin",
                ] {
                    let d = angle_delta_deg(part_deg(&pa, limb), part_deg(&pb, limb));
                    assert!(
                        d <= max_deg,
                        "{from:?} reduced={reduced} {a}->{b} ms {limb}: endpoint angle snap {d:.2} deg > {max_deg}"
                    );
                }
            }
        }
    }
}

#[test]
fn seated_turn_leads_with_head_and_finishes_forepaws_in_sync() {
    for &(from, _) in SETS {
        let dir = from.sign() as f32;
        for (mode, swap) in SEATED_TURN_SWAP.into_iter().enumerate() {
            let reduced = mode != 0;
            let dur = 2 * swap;
            let sample_at = |ms: u64| {
                let mut f = frame(State::Turn, from, reduced);
                f.seated_turn = true;
                f.facing = if ms >= swap { from.reverse() } else { from };
                f.local_ms = ms as f64;
                sample(&f, 0.).unwrap()
            };

            // Head leads chest, chest leads hips, hips lead tail across the seated turn.
            for pct in (18..=85).step_by(5) {
                let ms = dur * pct / 100;
                let pose = sample_at(ms);
                let body = pose.puppet.expect("seated turn uses unified puppet");
                let prog = |yaw: f32| (dir * 45.0 - yaw) / (dir * 90.0);
                let ph = prog(pose.head_yaw);
                let pc = prog(body.chest_yaw);
                let pi = prog(body.hips_yaw);
                let pt = prog(body.tail_yaw);
                assert!(
                    ph > pc && pc > pi && pi > pt,
                    "{from:?} reduced={reduced} s={pct}%: expected head>chest>hips>tail, got ({ph:.3}, {pc:.3}, {pi:.3}, {pt:.3})"
                );
            }

            // Half-2 far forepaw finishes horizontal travel by s = 0.95 together with torso.
            let p_end = sample_at(dur);
            let p_95 = sample_at(dur * 95 / 100);
            let ff_rem = (sole_world(&p_95, "fore-far-paw")[0]
                - sole_world(&p_end, "fore-far-paw")[0])
                .abs();
            assert!(
                ff_rem <= 0.15,
                "{from:?} reduced={reduced}: fore-far-paw lags after torso at 95% ({ff_rem:.3} pt left)"
            );

            // Fore-far shoulder remains softly tucked near chest center rather than flaring wide.
            for ms in (swap..=dur).step_by(15) {
                let body = sample_at(ms).puppet.unwrap();
                let ff_hip_x = body.world_pivot[joint_idx("fore-far-upper")][0];
                assert!(
                    ff_hip_x.abs() <= 12.0,
                    "{from:?} reduced={reduced} ms={ms}: fore-far shoulder flared too wide ({ff_hip_x:.2})"
                );
            }
        }
    }
}

#[test]
fn sit_stand_transitions_keep_far_hind_paw_tucked_low_not_floating_behind_rump() {
    let timing = CatTiming::default();
    for &(facing, _) in SETS {
        let sign = facing.sign() as f32;
        for reduced in [false, true] {
            for state in [State::StandToSit, State::SitToStand] {
                let dur = timing.clip(state).duration[reduced as usize];
                let sample_at = |ms: u64| {
                    let mut f = frame(state, facing, reduced);
                    f.local_ms = ms as f64;
                    sample(&f, 0.).unwrap()
                };

                for ms in (0..=dur).step_by(10) {
                    let pose = sample_at(ms);
                    if pose.part("hind-far-paw").is_none_or(|p| p.opacity < 0.5) {
                        continue;
                    }
                    let [x, y] = sole_world(&pose, "hind-far-paw");
                    if x * sign < -11.0 {
                        assert!(
                            y >= -3.2,
                            "{state:?} {facing:?} reduced={reduced} ms={ms}: far hind paw floating behind rump (x={x:.2}, y={y:.2})"
                        );
                    }
                }

                // Stand endpoint continuity for both sitting down and standing up.
                let (a, b) = if state == State::StandToSit {
                    (0, 17)
                } else {
                    (dur - 17, dur)
                };
                let pa = sample_at(a);
                let pb = sample_at(b);
                for limb in ["fore-near-fore", "fore-far-fore", "hind-near-shin"] {
                    let d = angle_delta_deg(part_deg(&pa, limb), part_deg(&pb, limb));
                    assert!(
                        d <= 6.0,
                        "{state:?} {facing:?} reduced={reduced} {a}->{b} ms {limb}: Stand endpoint snap {d:.2} deg"
                    );
                }
            }
        }
    }
}
