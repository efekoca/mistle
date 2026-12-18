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
