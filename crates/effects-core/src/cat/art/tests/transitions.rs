use super::*;
use State::*;

// The four paws share a 9 × 6 tile with the flat sole centred at (4.5, 5.5).
fn sole(pose: &Pose, name: &str) -> [f32; 2] {
    let paw = pose.part(name).unwrap();
    let [c, s] = paw.rotation;
    let [x, y] = paw.origin;
    [x + 4.5 * c - 5.5 * s, y + 4.5 * s + 5.5 * c]
}

fn soles(pose: &Pose) -> [[f32; 2]; 4] {
    [
        "fore-near-paw",
        "fore-far-paw",
        "hind-near-paw",
        "hind-far-paw",
    ]
    .map(|name| sole(pose, name))
}

#[test]
fn land_reaches_the_floor_in_order_and_recovers_to_stand() {
    let timing = CatTiming::default();
    let land = timing.clip(Land);
    for &(facing, _) in SETS {
        for reduced in [false, true] {
            let mode = reduced as usize;
            let [Marker(front, Cue::LandFore), Marker(rear, Cue::LandHind)] = land.markers else {
                panic!("expected two contact cues");
            };
            let (front, rear) = (front[mode], rear[mode]);
            let data = &source(facing)["states"]["land"];
            let data = if reduced { &data["reduceMotion"] } else { data };
            assert_eq!(data["contactMs"], front);
            assert_eq!(data["hindContactMs"], rear);
            assert!((1..=60).contains(&(rear - front)));
            let standing = sample(&frame(Stand, facing, reduced), 1.).unwrap();
            let planted = soles(&standing);
            let mut f = frame(Land, facing, reduced);
            let mut worst = 0f32;
            for ms in 0..=land.duration[mode] {
                f.local_ms = ms as f64;
                let pose = sample(&f, 1.).unwrap();
                for (i, foot) in soles(&pose).into_iter().enumerate() {
                    let contact = if i < 2 { front } else { rear };
                    if ms < contact {
                        assert!(foot[1] < 0., "{f:?} {i} {foot:?}");
                    } else {
                        worst = worst.max(distance(foot, planted[i]));
                    }
                }
            }
            println!("land {facing:?} {reduced} error {worst}");
            assert!(worst < 0.5);
            same_drawing(&sample(&f, 1.).unwrap(), &standing);
        }
    }
}

#[test]
fn stretch_is_supported_through_both_weight_transfers() {
    for &(facing, _) in SETS {
        let stretch = &source(facing)["states"]["stretch"];
        for reduced in [false, true] {
            let data = if reduced {
                &stretch["reduceMotion"]
            } else {
                stretch
            };
            let [start, end] = xy(&data["frontPlantMs"]);
            // The lift windows must use authored keys and may never cover the loaded bow.
            for name in ["fore-near-paw", "fore-far-paw"] {
                let spans = data["swingMs"][name].as_array().unwrap();
                assert_eq!(spans.len(), 2);
                for span in spans {
                    let [up, down] = xy(span);
                    assert!(up < down && (down <= start || up >= end));
                    for time in span.as_array().unwrap() {
                        assert!(
                            data["keyframes"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|k| k["ms"] == *time)
                        );
                    }
                }
            }
            let f = frame(Stretch, facing, reduced);
            let feet_at = |ms| soles(&sample(&Frame { local_ms: ms, ..f }, 0.).unwrap());
            let fore = feet_at(start.into());
            let hind = feet_at(0.);
            let hind_swing = data["swingMs"]
                .get("hind-near-paw")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .map(xy);
            let mut error = [0f32; 4];
            for ms in 0..=data["durationMs"].as_u64().unwrap() {
                let feet = feet_at(ms as f64);
                let ms_f = ms as f32;
                for i in 0..4 {
                    if i == 2
                        && let Some([up, down]) = hind_swing
                        && up < ms_f
                        && ms_f < down
                    {
                        continue;
                    }
                    if i >= 2 {
                        error[i] = error[i].max(distance(feet[i], hind[i]));
                    } else if (start..=end).contains(&ms_f) {
                        error[i] = error[i].max(distance(feet[i], fore[i]));
                    }
                }
            }
            println!("stretch {facing:?} {reduced} {error:?}");
            assert!(fore[..2].iter().all(|p| p[1].abs() <= 0.25));
            assert!(error[..2].iter().all(|&e| e <= 0.05));
            assert!(error[2..].iter().all(|&e| e < 0.5));
        }
    }
}

#[test]
fn every_authored_entry_keeps_the_presented_drawing() {
    let timing = CatTiming::default();
    let resolve = |name: &str| {
        let id = name.replace('-', "");
        timing
            .clips
            .iter()
            .find(|clip| format!("{:?}", clip.state).to_ascii_lowercase() == id)
            .unwrap()
    };
    for &(facing, _) in SETS {
        for reduced in [false, true] {
            let mode = reduced as usize;
            let data = source(facing);
            let states = data["states"]
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str);
            for name in states.chain(["start", "walk", "stop"]) {
                let to = resolve(name).state;
                if reduced && matches!(to, Pounce | Hug) {
                    continue;
                }
                for src in names(&state(data, name)["from"]) {
                    let prev = resolve(src);
                    let from = prev.state;
                    if reduced && matches!(from, Pounce | Hug) {
                        continue;
                    }
                    let mut f = frame(from, facing, reduced);
                    f.seated_turn = from == Turn && to == Sit;
                    f.local_ms = prev.for_posture(f.seated_turn).duration[mode] as f64;
                    if to == Sit && prev.exit[mode] != 0 {
                        f.stage = Stage::Exit;
                        f.local_ms = prev.exit[mode] as f64;
                    } else if from == Pounce && to == Hug {
                        f.local_ms = number(&data["interaction"]["branchMs"]).into();
                    }
                    let mut player = Player::default();
                    let mut end = player.sample(&f, 0.).unwrap();
                    let mut next = frame(to, facing, reduced);
                    next.seated_turn = to == Turn && from == Sit;
                    let start = player.sample(&next, 0.).unwrap();
                    // The next frame already includes the horizontal displacement in its world anchor.
                    if !reduced && matches!(from, Pounce | Startled) {
                        let shift = if from == Pounce { JUMP } else { STARTLE_DX };
                        for part in &mut end.parts {
                            part.origin[0] -= (shift * facing.sign()) as f32;
                        }
                    }
                    assert_eq!(end.parts().len(), start.parts().len(), "{from:?} -> {to:?}");
                    same_drawing(&end, &start);
                }
            }
        }
    }
}

#[test]
fn lowering_and_rising_keep_both_rear_paws_and_the_bracing_forepaw_planted() {
    let timing = CatTiming::default();
    for &(facing, _) in SETS {
        for reduced in [false, true] {
            let planted = soles(&sample(&frame(Stand, facing, reduced), 0.).unwrap());
            for state in [SitToStand, StandToSit] {
                let mut f = frame(state, facing, reduced);
                let mut worst = 0f32;
                let mut anchors: [Option<f32>; 4] = [None; 4];
                for ms in 0..=timing.clip(state).duration[reduced as usize] {
                    f.local_ms = ms as f64;
                    let pose = sample(&f, 0.).unwrap();
                    if pose.uses_unified_body() {
                        // Continuous puppet transitions keep at least one forepaw braced on the
                        // ground at every millisecond, prevent ground burial, and allow zero
                        // horizontal slip while any paw is planted.
                        let paw_names = [
                            "fore-near-paw",
                            "fore-far-paw",
                            "hind-near-paw",
                            "hind-far-paw",
                        ];
                        let fn_sole = sole(&pose, "fore-near-paw");
                        let ff_sole = sole(&pose, "fore-far-paw");
                        let fore_braced = fn_sole[1].max(ff_sole[1]);
                        assert!(
                            (-1.05..=0.5).contains(&fore_braced),
                            "{state:?} {facing:?} reduced={reduced} ms={ms}: no forepaw braced ({fn_sole:?}, {ff_sole:?})"
                        );
                        for (i, name) in paw_names.into_iter().enumerate() {
                            if pose.part(name).is_none_or(|p| p.opacity < 0.5) {
                                anchors[i] = None;
                                continue;
                            }
                            let [x, y] = sole(&pose, name);
                            assert!(y < 0.5, "{state:?} {facing:?} ms={ms}: buried {name} y={y}");
                            if y.abs() <= 0.5 {
                                let anchor = *anchors[i].get_or_insert(x);
                                worst = worst.max((x - anchor).abs());
                            } else {
                                anchors[i] = None;
                            }
                        }
                    } else if pose.part("hind-far-paw").is_some() {
                        // The far forepaw takes a short step to enter the seated three-quarter view.
                        let feet = soles(&pose);
                        for i in [0, 2, 3] {
                            worst = worst.max(distance(feet[i], planted[i]));
                        }
                    }
                }
                println!("{state:?} {facing:?} {reduced} planted error {worst}");
                assert!(worst < 0.5);
            }
        }
    }
}

#[test]
fn turns_lift_each_paw_and_keep_a_support_pair() {
    for &(from, _) in SETS {
        for (mode, swap) in TURN_SWAP.into_iter().enumerate() {
            let mut f = frame(Turn, from, mode != 0);
            let mut lift = [0f32; 4];
            let mut min_support = 4;
            for ms in 0..=2 * swap {
                if ms == swap {
                    f.facing = from.reverse();
                }
                f.local_ms = ms as f64;
                let feet = soles(&sample(&f, 0.).unwrap());
                let support = feet.iter().filter(|p| p[1].abs() <= 0.5).count();
                min_support = min_support.min(support);
                for (max, [_, y]) in lift.iter_mut().zip(feet) {
                    *max = max.max(-y);
                    assert!(y < 0.5, "{f:?} buried sole {y}");
                }
            }
            println!("turn {from:?} {mode} {lift:?} min support {min_support}");
            assert!(min_support >= 2);
            assert!(lift.into_iter().all(|y| y > 1.5));
        }
    }
}

#[test]
fn seated_turn_steps_one_forepaw_at_a_time() {
    for &(from, _) in SETS {
        for (mode, swap) in SEATED_TURN_SWAP.into_iter().enumerate() {
            let mut f = frame(Turn, from, mode != 0);
            f.seated_turn = true;
            let heights =
                |pose: &Pose| ["fore-near-paw", "fore-far-paw"].map(|name| sole(pose, name)[1]);
            let rest = heights(&sample(&f, 0.).unwrap());
            let mut lift = [[0f32; 2]; 2];
            for ms in 0..=2 * swap {
                let outgoing = ms >= swap;
                f.facing = if outgoing { from.reverse() } else { from };
                f.local_ms = ms as f64;
                let y = heights(&sample(&f, 0.).unwrap());
                // The far paw sits one point above the near ground line in three-quarter view.
                assert!(y.iter().any(|&p| p >= -1.2), "{f:?} {y:?}");
                for (i, peak) in lift[outgoing as usize].iter_mut().enumerate() {
                    *peak = peak.max(rest[i] - y[i]);
                    assert!(y[i] < 0.5, "{f:?} {y:?}");
                }
            }
            let minimum = if f.reduced { 1. } else { 1.5 };
            assert!(
                lift.into_iter().flatten().all(|dy| dy > minimum),
                "{lift:?}"
            );
        }
    }
}
