use super::*;
use crate::cat::CatTiming;
use serde_json::Value;
use std::{collections::HashSet, sync::LazyLock};

#[path = "../../../build/contract.rs"]
mod contract;
mod paw_rigidity;
mod transitions;
mod walk;

static ART: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../assets/art/cat-parts.json")).unwrap()
});
static PUPPET_HEAD: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../assets/art/cat-puppet-head.json"
    ))
    .unwrap()
});
const SVG: &str = include_str!("../../../../../assets/art/cat.svg");

fn frame(state: State, facing: Facing, reduced: bool) -> Frame<'static> {
    Frame {
        state,
        stage: Stage::Clip,
        local_ms: 0.,
        facing,
        seated_turn: false,
        travel: 0.,
        stride: 0.,
        root_scale: 1.,
        glance: 1.,
        x: 0.,
        on_dock: false,
        reduced,
        beat: None,
        next_change_ms: None,
        events: &[],
    }
}

fn number(value: &Value) -> f32 {
    value.as_f64().unwrap() as f32
}

fn xy(value: &Value) -> [f32; 2] {
    [number(&value[0]), number(&value[1])]
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.00005, "{a} != {b}");
}

fn source(facing: Facing) -> &'static Value {
    static LEFT: LazyLock<Value> = LazyLock::new(|| contract::left(&ART));
    match facing {
        Facing::Right => &ART,
        Facing::Left => &LEFT,
    }
}

fn names(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
}

fn symbol(id: &str, view: &Value) {
    let [x, y, w, h] = [0, 1, 2, 3].map(|i| &view[i]);
    let tag = format!(r#"<symbol id="{id}" viewBox="{x} {y} {w} {h}">"#);
    assert!(SVG.contains(&tag), "{tag}");
}

fn check_crop(id: &Value, tile: usize, part: &Value) {
    let crop = ART["atlas"]["cropPt"]
        .get(id.as_str().unwrap())
        .unwrap_or(&part["viewBox"]);
    assert_eq!(TILES[tile][2..], [number(&crop[2]), number(&crop[3])]);
}

fn refs<'a>(text: &'a str, prefix: &str, end: char) -> impl Iterator<Item = &'a str> {
    text.split(prefix)
        .skip(1)
        .map(move |tail| tail.split_once(end).unwrap().0)
}

#[test]
fn symbols_boxes_paints_and_atlas_tiles_resolve() {
    let mut ids = HashSet::new();
    for id in refs(SVG, " id=\"", '"') {
        assert!(
            (id.starts_with("cat-") || id.starts_with("turn-")) && ids.insert(id),
            "{id}"
        );
    }
    let paints = ART["coats"].to_string();
    for id in refs(SVG, "href=\"#", '"')
        .chain(refs(SVG, "url(#", ')'))
        .chain(refs(&paints, "url(#", ')'))
        .chain(names(&ART["paint"]["applyTo"]))
    {
        assert!(ids.contains(id), "{id}");
    }
    assert_eq!(ART["paint"]["resolved"]["winter"]["color"], "#20C69F");
    assert_eq!(ART["paint"]["resolved"]["winter"]["fill"], "#FFD064");
    assert!(ART.get("faceSources").is_none());
    let atlas = &ART["atlas"];
    assert_eq!(atlas["format"], "BGRA8");
    assert_eq!(
        source(Facing::Left)["verification"]["stage2b"]["variant"],
        "A"
    );
    assert_eq!(TILES.len(), 279);
    assert_eq!(ATLAS_SIZE, [606, 1587]);
    assert_eq!(atlas["scale"], 3);
    assert_eq!(atlas["tileCount"], TILES.len());
    assert_eq!(atlas["bytesPerCoat"], ATLAS_SIZE[0] * ATLAS_SIZE[1] * 4);
    assert!(atlas["bytesPerCoat"].as_u64().unwrap() <= 3_850_000);
    let mut used = HashSet::new();
    for (facing, art) in SETS {
        let data = source(*facing);
        assert!(data.get("faceSources").is_none());
        used.extend(art.flakes.iter().map(|f| f.0));
        for field in ["stand", "sit", "snowStand", "snowSit"] {
            if let Some(id) = data["assembly"][field].as_str() {
                symbol(id, &ART["viewBox"]);
            }
        }
        for field in ["walk", "snowWalk"] {
            if data["assembly"][field].is_array() {
                for id in names(&data["assembly"][field]) {
                    symbol(id, &ART["viewBox"]);
                }
            }
        }
        for (key, draw) in data["drawingKeys"].as_object().into_iter().flatten() {
            symbol(
                data["assembly"]["drawingKeys"][key].as_str().unwrap(),
                &ART["viewBox"],
            );
            assert!(data["bodyTiles"][draw["bodyTile"].as_str().unwrap()].is_object());
            for key in names(&draw["hidden"]).chain(
                draw["rotationDeg"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(String::as_str),
            ) {
                assert!(NAMES.contains(&key));
            }
            for (name, part) in draw["parts"].as_object().unwrap() {
                assert!(NAMES.contains(&name.as_str()));
                if let Some(parent) = part["parent"].as_str() {
                    assert!(parent == "root" || NAMES.contains(&parent));
                }
                if let Some(id) = part["symbol"].as_str() {
                    symbol(id, &part["viewBox"]);
                }
            }
        }
        for (body, tile) in art
            .bodies
            .iter()
            .zip(data["bodyTiles"].as_object().unwrap().values())
        {
            let parts = contract::parts(data, tile);
            for &(i, tile) in body.paint {
                used.insert(tile);
                let id = &atlas["tileOrder"][tile];
                let view = &parts[NAMES[i]];
                assert_eq!(view["symbol"], *id);
                symbol(id.as_str().unwrap(), &view["viewBox"]);
                check_crop(id, tile, view);
                if i == FACE {
                    for &(face, tile, _) in body.faces {
                        let id = &atlas["tileOrder"][tile];
                        used.insert(tile);
                        assert!(
                            data["faceStates"]
                                .as_object()
                                .unwrap()
                                .values()
                                .any(|set| set[FACES[face]] == *id)
                        );
                        symbol(id.as_str().unwrap(), &view["viewBox"]);
                        check_crop(id, tile, view);
                    }
                }
            }
        }
    }
    let tile_order: Vec<&str> = names(&atlas["tileOrder"]).collect();
    for mesh in PUPPET_HEAD["meshes"].as_array().unwrap() {
        let tile_id = mesh["tile"].as_str().unwrap();
        let tile_idx = tile_order
            .iter()
            .position(|&id| id == tile_id)
            .unwrap_or_else(|| panic!("puppet tile missing from tileOrder: {tile_id}"));
        used.insert(tile_idx);
        symbol(tile_id, &mesh["viewBox"]);
        let w = number(&mesh["viewBox"][2]);
        let h = number(&mesh["viewBox"][3]);
        assert_eq!(TILES[tile_idx][2..], [w, h]);
        let verts = mesh["vertices"].as_array().unwrap();
        let weights = mesh["weights"].as_array().unwrap();
        assert_eq!(weights.len(), verts.len());
        for (v, wlist) in verts.iter().zip(weights) {
            let [vx, vy] = xy(v);
            assert!(vx >= 0. && vx <= w && vy >= 0. && vy <= h, "{tile_id}");
            let entries = wlist.as_array().unwrap();
            assert!((1..=4).contains(&entries.len()));
            let mut sum = 0.0f32;
            for entry in entries {
                let joint = entry[0].as_str().unwrap();
                assert!(NAMES.contains(&joint), "unknown joint {joint}");
                let weight = number(&entry[1]);
                assert!(weight > 0.);
                sum += weight;
            }
            assert!((sum - 1.0).abs() < 1e-4, "{tile_id} weight sum {sum}");
        }
        for tri in mesh["triangles"].as_array().unwrap() {
            for i in 0..3 {
                assert!((tri[i].as_u64().unwrap() as usize) < verts.len());
            }
        }
        for track in mesh["shapeKeys"].as_array().unwrap() {
            let keys = track["keys"].as_array().unwrap();
            assert!(!keys.is_empty());
            for pair in keys.windows(2) {
                assert!(number(&pair[0]["at"]) < number(&pair[1]["at"]));
            }
            for key in keys {
                assert_eq!(key["offsets"].as_array().unwrap().len(), verts.len());
            }
        }
    }
    assert_eq!(used.len(), TILES.len());
}

#[test]
fn facings_share_channels_and_each_body_solves_before_painting() {
    assert_eq!(ART["direction"], "right");
    assert_eq!(ART["mirror"], false);
    assert_eq!(source(Facing::Left)["direction"], "left");
    assert_eq!(SETS[0].0, Facing::Right);
    assert_eq!(SETS[1].0, Facing::Left);
    let all: HashSet<_> = NAMES.into_iter().collect();
    assert_eq!(all.len(), PARTS);
    for &(facing, ref art) in SETS {
        let data = source(facing);
        for set in [
            &data["parts"],
            &data["stand"]["rotationDeg"],
            &data["walk"]["rotationDeg"],
            &data["walk"]["reduceMotion"]["rotationDeg"],
        ] {
            assert_eq!(
                set.as_object()
                    .unwrap()
                    .keys()
                    .map(String::as_str)
                    .collect::<HashSet<_>>(),
                all
            );
        }
        for walk in [&data["walk"], &data["walk"]["reduceMotion"]] {
            assert_eq!(
                walk["interpolation"]["type"],
                "periodic uniform Catmull-Rom"
            );
            for (key, stance) in walk["stance"].as_object().unwrap() {
                assert!(all.contains(key.as_str()));
                assert!(number(&stance[0]) < number(&stance[1]));
            }
            for foot in walk["footfallOrder"].as_array().unwrap() {
                let paw = foot["paw"].as_str().unwrap();
                let [start, end] = xy(&walk["stance"][paw]);
                assert_eq!(number(&foot["touchdownPhase"]), start);
                assert_eq!(number(&foot["liftoffPhase"]), end % 8.);
            }
            for near in NAMES.into_iter().filter(|s| s.contains("near")) {
                let far = near.replace("near", "far");
                for i in 0..8 {
                    assert_eq!(
                        walk["rotationDeg"][&far][i],
                        walk["rotationDeg"][near][(i + 4) % 8]
                    );
                }
            }
        }
        for (i, key) in names(&data["paintOrder"]).enumerate() {
            let part = &data["parts"][key];
            assert_eq!(part["paintOrder"], i);
            if let Some(socket) = part["socket"].as_str() {
                assert!(names(&data["sockets"][socket]).any(|child| child == key));
            }
        }
        for (id, v) in data["bodyTiles"]["rig"]["sockets"].as_object().unwrap() {
            assert_eq!(data["sockets"][id], *v);
        }
        for body in art.bodies {
            let mut solved = HashSet::new();
            for &i in &body.rig.order[..body.paint.len()] {
                let p = body.rig.joints[i].parent;
                assert!(p == PARTS || solved.contains(&p));
                assert!(solved.insert(i));
            }
            assert_eq!(solved, body.paint.iter().map(|&(i, _)| i).collect());
            assert!(body.sockets.iter().all(|&(_, i, _)| i < body.paint.len()));
        }
        assert_eq!(
            art.bodies[RIG]
                .paint
                .iter()
                .map(|&(i, _)| NAMES[i])
                .collect::<Vec<_>>(),
            names(&data["paintOrder"]).collect::<Vec<_>>()
        );
    }
}

fn state<'a>(art: &'a Value, name: &str) -> &'a Value {
    match name {
        "start" | "stop" | "walk" | "walk[0]" => &art[name.trim_end_matches("[0]")],
        _ => &art["states"][name],
    }
}

fn check_keys(art: &Value, clip: &Value, initial: &str) {
    for mode in [clip, &clip["reduceMotion"]] {
        for field in ["keyframes", "entryKeyframes", "exitKeyframes"] {
            let mut body = initial;
            for key in mode[field].as_array().into_iter().flatten() {
                let easing = key["easing"].as_str().unwrap();
                assert!(art["easings"][easing].is_object());
                if let Some(b) = key["bodyTile"].as_str() {
                    body = b;
                }
                let tile = &art["bodyTiles"][body];
                assert!(tile.is_object(), "{body}");
                if let Some(face) = key["face"].as_str() {
                    let states = tile["parts"]["face"]
                        .get("states")
                        .unwrap_or(&art["parts"]["face"]["states"]);
                    assert!(states[face].is_string(), "{body} {face}");
                }
                if let Some(facing) = key["facing"].as_str() {
                    assert!(matches!(facing, "old" | "new" | "left" | "right"));
                }
                if ["face", "bodyTile", "facing"]
                    .iter()
                    .any(|field| key.get(field).is_some())
                {
                    assert_eq!(key["discreteEasing"].as_str().unwrap_or(easing), "step-end");
                }
                for part in key["channels"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(k, _)| k)
                {
                    assert!(art["parts"][part].is_object(), "{part}");
                }
            }
        }
    }
}

#[test]
fn states_beats_and_schedule_match_both_motion_modes() {
    for &(facing, _) in SETS {
        let art = source(facing);
        check_schedule(art);
        check_keys(art, &art["states"]["turn"]["seated"], "seated");
    }
}

fn check_schedule(art: &Value) {
    let timing = CatTiming::default();
    assert_eq!(timing.beat_gap, art["idleSchedule"]["minGapBetweenBeatsMs"]);
    assert_eq!(timing.cycle_distance, CYCLE);
    let mut clips: Vec<_> = art["states"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    clips.extend(["walk", "start", "stop"]);
    for name in clips {
        let data = state(art, name);
        if let Some(body) = data["bodyTile"].as_str() {
            let tile = &art["bodyTiles"][body];
            assert!(tile.is_object());
            if let Some(face) = data["face"].as_str() {
                let states = tile["parts"]["face"]
                    .get("states")
                    .unwrap_or(&art["parts"]["face"]["states"]);
                assert!(states[face].is_string());
            }
        }
        for from in names(&data["from"]).chain(data["to"].as_str()) {
            assert!(state(art, from).is_object(), "{from}");
        }
        let timing = timing
            .clips
            .iter()
            .find(|t| format!("{:?}", t.state).to_ascii_lowercase() == name.replace('-', ""))
            .unwrap();
        for (mode, values) in [data, &data["reduceMotion"]].iter().enumerate() {
            for key in ["durationMs", "entryDurationMs", "cycleTimeMs"] {
                if let Some(ms) = values[key].as_u64() {
                    assert_eq!(timing.duration[mode], ms);
                }
            }
            if let Some(ms) = values["exitDurationMs"].as_u64() {
                assert_eq!(timing.exit[mode], ms);
            }
            for event in values["events"].as_array().into_iter().flatten() {
                if let Some(socket) = event["socket"].as_str() {
                    assert!(
                        art["bodyTiles"]
                            .as_object()
                            .unwrap()
                            .values()
                            .any(|b| b["sockets"].get(socket).is_some())
                    );
                }
                if let Some(tile) = event["tile"].as_str() {
                    assert!(art["bodyTiles"][tile].is_object());
                }
            }
        }
        if let Some(body) = data["bodyTile"].as_str() {
            check_keys(art, data, body);
            for (beat, sub) in data["subBeats"].as_object().into_iter().flatten() {
                check_keys(art, sub, body);
                let schedule = &art["idleSchedule"]["beats"][beat];
                if beat == "tail-tip" {
                    assert!(schedule.is_null());
                    continue;
                }
                assert_eq!(schedule["durationMs"], sub["durationMs"]);
                assert_eq!(
                    schedule["reduceMotionDurationMs"].as_u64().unwrap_or(0),
                    sub["reduceMotion"]["durationMs"]
                );
            }
        }
    }
    let beats = &art["idleSchedule"]["beats"];
    for (key, b) in beats.as_object().unwrap() {
        let t = timing
            .beats
            .iter()
            .find(|t| format!("{:?}", t.beat).to_ascii_lowercase() == key.replace('-', ""))
            .unwrap();
        assert_eq!(b["durationMs"], t.duration[0]);
        assert_eq!(
            b["reduceMotionDurationMs"].as_u64().unwrap_or(0),
            t.duration[1]
        );
        for name in names(&b["states"]).chain(names(&b["workingStates"])) {
            assert!(state(art, name).is_object());
        }
    }
    for pair in art["idleSchedule"]["neverOverlap"].as_array().unwrap() {
        for id in names(pair) {
            assert!(beats[id].is_object());
        }
    }
}

#[test]
fn seated_beats_swap_only_the_face_and_respect_reduced_keys() {
    for &(facing, _) in SETS {
        for reduced in [false, true] {
            let mut f = frame(State::Sit, facing, reduced);
            f.stage = Stage::Hold;
            let mut sitting = sample(&f, 0.5).unwrap();
            assert_eq!(
                sitting.parts().len(),
                names(&ART["bodyTiles"]["seated"]["paintOrder"]).count()
            );
            let sign = facing.sign() as f32;
            let [x, y] = sitting.sockets("bail").next().unwrap();
            close(x, 6. * sign);
            close(y, -19.);
            assert_eq!(sitting.sockets("hip").count(), 1);
            assert_eq!(sitting.part("snow").unwrap().opacity, 0.5);
            assert!(sitting.set_opacity("snow", 0.));
            assert_eq!(sitting.part("snow-back").unwrap().opacity, 0.5);
            let face = sitting.part("face").unwrap().tile;
            assert!(sitting.set_face("blink"));
            let blink = sitting.part("face").unwrap().tile;
            assert_ne!(blink, face);
            let end = if reduced { 180. } else { 150. };
            for (time, tile) in [(0., blink), (end - 0.01, blink), (end, face)] {
                f.beat = Some((Beat::Blink, time));
                let pose = sample(&f, 0.).unwrap();
                assert_eq!(pose.part("face").unwrap().tile, tile);
                assert_eq!(
                    pose.part("head").unwrap().origin,
                    sitting.part("head").unwrap().origin
                );
            }
            let local = |beat, time| {
                let mut f = f;
                f.beat = Some((beat, time));
                set(f.facing).local(&f).unwrap().channels
            };
            let ear = NAMES.iter().position(|&s| s == "ear-near").unwrap();
            let twitch = local(Beat::EarTwitch, if reduced { 155. } else { 75. });
            assert_eq!(sign * twitch.angles[ear], if reduced { -7. } else { -13. });
            let tail = local(Beat::TailSwish, if reduced { 1170. } else { 780. });
            let first = NAMES.iter().position(|&s| s == "tail-1").unwrap();
            assert_eq!(sign * tail.angles[first], if reduced { 4. } else { 8. });
            let sigh = local(Beat::SitSigh, if reduced { 2025. } else { 1350. });
            assert_eq!(sign * sigh.angles[BREATH], if reduced { -1. } else { -2. });
            assert_eq!(sigh.root[1], if reduced { 0. } else { -0.4 });
            assert_eq!(sign * local(Beat::SlowBlink, 0.).angles[ear], 0.);
            assert_eq!(
                sign * local(Beat::SlowBlink, 260.).angles[ear],
                if reduced { 0. } else { -6. }
            );
        }
    }
}

#[test]
fn sparse_keys_hold_and_swap_body_face_and_sockets_together() {
    let art = set(Facing::Right);
    let seated = art
        .local(&frame(State::Sit, Facing::Right, false))
        .unwrap()
        .body;
    let face = FACES.iter().position(|&n| n == "happy").unwrap();
    let mut local = art
        .local(&frame(State::Stand, Facing::Right, false))
        .unwrap();
    let keys = [
        Key {
            ms: 0.,
            ease: Ease::Linear,
            changes: &[Change::Root(0, 3.), Change::Root(1, 4.)],
        },
        Key {
            ms: 100.,
            ease: Ease::SineInOut,
            changes: &[Change::Root(1, 8.), Change::Opacity(SNOW[0], 0.)],
        },
        Key {
            ms: 200.,
            ease: Ease::StepEnd,
            changes: &[Change::Root(0, 9.)],
        },
    ];
    local.apply(&keys, 50.);
    assert_eq!(local.channels.root, [3., 6.]);
    close(local.opacity[SNOW[0]], 0.5);
    local.apply(&keys, 199.);
    assert_eq!(local.channels.root, [3., 8.]);
    local.apply(&keys, 200.);
    assert_eq!(local.channels.root, [9., 8.]);
    let mut standing = art.solve(Facing::Right, local, false, 1.);
    assert!(!standing.set_face("happy"));
    assert_eq!(standing.sockets("hip").count(), 2);
    let mut held = art.local(&frame(State::Sit, Facing::Right, false)).unwrap();
    held.body = RIG;
    let swap = [Key {
        ms: 160.,
        ease: Ease::Linear,
        changes: &[Change::Body(seated), Change::Face(face)],
    }];
    held.apply(&swap, 159.99);
    assert_eq!((held.body, held.face), (RIG, OPEN));
    held.apply(&swap, 160.);
    let pose = art.solve(Facing::Right, held, false, 1.);
    assert_eq!(pose.sockets("hip").count(), 1);
    assert_eq!(
        ART["atlas"]["tileOrder"][pose.part("face").unwrap().tile],
        ART["faceStates"]["threeQuarter"]["happy"]
    );
}

fn centre(pose: &Pose) -> [f32; 2] {
    let head = pose.part("head").unwrap();
    let [_, _, w, h] = TILES[head.tile];
    let [x, y] = head.origin;
    let [c, s] = head.rotation;
    [x + (c * w - s * h) * 0.5, y + (s * w + c * h) * 0.5]
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[test]
fn all_clips_keep_registered_heads_roots_and_joints_connected() {
    for &(facing, ref art) in SETS {
        let timing = CatTiming::default();
        let mut swaps = 0;
        let mut worst = 0f32;
        for clip in &timing.clips {
            for reduced in [false, true] {
                let mode = reduced as usize;
                let mut f = frame(clip.state, facing, reduced);
                if clip.state == State::Turn {
                    continue;
                }
                for (stage, duration) in [
                    (Stage::Clip, clip.duration[mode]),
                    (Stage::Exit, clip.exit[mode]),
                    (Stage::Hold, timing.pet_sway * 2),
                ] {
                    if stage == Stage::Exit && duration == 0
                        || stage == Stage::Hold && clip.state != State::Petted
                    {
                        continue;
                    }
                    f.stage = stage;
                    for ms in (0..duration).step_by(8).chain([duration]) {
                        f.local_ms = ms as f64;
                        if clip.state == State::Walk {
                            f.stride = f.local_ms * CYCLE / duration as f64;
                        }
                        let pose = sample(&f, 1.).unwrap();
                        for part in pose.parts() {
                            assert!(part.tile < TILES.len());
                            assert!(
                                part.origin
                                    .into_iter()
                                    .chain(part.rotation)
                                    .chain([part.opacity])
                                    .all(f32::is_finite)
                            );
                        }
                        walk::check_joints(&pose, reduced);
                        for socket in ["carry", "bat", "chest-grasp"] {
                            assert!(
                                pose.sockets(socket)
                                    .next()
                                    .unwrap()
                                    .into_iter()
                                    .all(f32::is_finite)
                            );
                        }
                    }
                    let Some(anim) = art.animations.iter().find(|a| a.state == clip.state) else {
                        continue;
                    };
                    let keys = match stage {
                        Stage::Clip => anim.entry[mode],
                        Stage::Exit => anim.exit[mode],
                        _ => continue,
                    };
                    for pair in keys.windows(2) {
                        let [a, b] = [0, 1].map(|i| Frame {
                            local_ms: f64::from(pair[i].ms),
                            ..f
                        });
                        let [u, v] = [a, b].map(|f| art.local(&f).unwrap());
                        if u.body == v.body {
                            continue;
                        }
                        swaps += 1;
                        let head = distance(
                            centre(&sample(&a, 0.).unwrap()),
                            centre(&sample(&b, 0.).unwrap()),
                        );
                        worst = worst.max(head);
                        assert!(distance(u.channels.root, v.channels.root) <= 1.);
                        assert!(
                            head <= 1.,
                            "{:?} {:?} {} {reduced} {head}",
                            f.state,
                            stage,
                            b.local_ms
                        );
                    }
                }
            }
        }
        let geometry = &ART["verification"]["transitions"];
        assert_eq!(geometry["layoutSwitches"], swaps);
        if facing == Facing::Right {
            close(worst, number(&geometry["maxHeadCentreStepPt"]));
        }
    }
}

#[test]
fn references_resolve_before_the_world_handoff() {
    for &(facing, _) in SETS {
        let art = set(facing);
        for reduced in [false, true] {
            let timing = CatTiming::default();
            let launch = timing.clip(State::Crouch).duration[0] as f64;
            let branch = ART["interaction"]["branchMs"].as_f64().unwrap();
            for (state, source, ms) in [
                (State::Pounce, State::Crouch, launch),
                (State::Hug, State::Pounce, branch),
            ] {
                let mut f = frame(
                    if reduced { State::Crouch } else { source },
                    facing,
                    reduced,
                );
                f.local_ms = if reduced { CROUCH_HOLD[1] as f64 } else { ms };
                let expected = art.local(&f).unwrap();
                let anim = art.animations.iter().find(|a| a.state == state).unwrap();
                let mut base = art.local(&frame(State::Sit, facing, reduced)).unwrap();
                base.apply(anim.base[reduced as usize], 0.);
                assert_eq!(base.body, expected.body);
                assert_eq!(base.face, expected.face);
                assert_eq!(base.channels.root, expected.channels.root);
                for &(i, _) in art.bodies[base.body].paint {
                    assert_eq!(base.channels.angles[i], expected.channels.angles[i]);
                }
            }
        }
    }
}

#[test]
fn ball_rolls_into_the_chest_and_is_released_on_the_marker() {
    for &(facing, _) in SETS {
        let mut f = frame(State::Hug, facing, false);
        let sign = facing.sign() as f32;
        let data = source(facing);
        let capture = number(&data["interaction"]["captureMs"]);
        let branch = number(&data["interaction"]["branchMs"]);
        for (ms, dx) in [(f64::from(capture), 27.), (f64::from(branch), 28.)] {
            let mut pounce = frame(State::Pounce, facing, false);
            pounce.local_ms = ms;
            let pose = sample(&pounce, 0.).unwrap();
            let [x, y] = pose.sockets("chest-grasp").next().unwrap();
            close(x, sign * (dx + 21.));
            close(y, -8.);
        }
        let path = &data["states"]["hug"]["ballSocket"]["path"];
        let roll = 420u64;
        let kick_start = 1660u64;
        for (ms, expected) in [
            (0., [21., -8.]),
            (150., [2.5, -9.5]),
            (420., [-4.5, -22.5]),
            (1440., [-4.5, -22.5]),
        ] {
            f.local_ms = ms;
            let pose = sample(&f, 0.).unwrap();
            let (ball, before) = pose.ball().unwrap();
            assert!(
                distance(ball, [sign * expected[0], expected[1]]) < 0.0005,
                "{ms}: {ball:?}"
            );
            assert_eq!(
                NAMES[pose.body.paint[before].0],
                if ms < roll as f64 {
                    "fore-near-upper"
                } else {
                    "fore-far-paw"
                }
            );
        }
        // Roll-in (`0..=150 ms`) scoops low along the snow under the chin rather than rising over eyes.
        for ms in 0..=150 {
            f.local_ms = ms as f64;
            let (ball, _) = sample(&f, 0.).unwrap().ball().unwrap();
            assert!(
                ball[1] >= -9.6,
                "{facing:?} roll-in ball rose over face at {ms}ms: {ball:?}"
            );
        }
        assert_eq!(
            path.as_array().unwrap().last().unwrap()["ms"]
                .as_u64()
                .unwrap(),
            RELEASE
        );
        let mut previous = None;
        for ms in roll..=RELEASE {
            f.local_ms = ms as f64;
            let pose = sample(&f, 0.).unwrap();
            let ball = pose.sockets("chest-grasp").next().unwrap();
            assert_eq!(pose.ball().map(|b| b.0), (ms < RELEASE).then_some(ball));
            if ms <= 1440 {
                // Cradled snug on the belly between the four paws with gentle kick bounce.
                assert!(
                    distance(ball, [-4.5 * sign, -22.5]) <= 1.5,
                    "{facing:?} cradle drift at {ms}ms: {ball:?}"
                );
            } else if ms > kick_start
                && let Some(last) = previous
            {
                // Playful kick pushes forward (+facing) and upward off the paws, never behind butt.
                assert!(
                    distance(last, ball) < 0.20,
                    "{facing:?} kick step too large at {ms}ms: {last:?} -> {ball:?}"
                );
                assert!(
                    sign * (ball[0] - last[0]) >= -1e-5,
                    "{facing:?} kick moved backward at {ms}ms: {last:?} -> {ball:?}"
                );
                assert!(
                    ball[1] <= last[1] + 1e-5,
                    "{facing:?} kick dipped downward at {ms}ms: {last:?} -> {ball:?}"
                );
            }
            previous = Some(ball);
        }
        let [x0, y0] = previous.unwrap();
        let [vx, vy] = hug_release_velocity(facing);
        // The free flight must continue the last tangent of the actual
        // grasp. A velocity jump makes the ball appear to launch itself.
        f.local_ms = (RELEASE - 1) as f64;
        let [x, y] = sample(&f, 0.)
            .unwrap()
            .sockets("chest-grasp")
            .next()
            .unwrap();
        let dv = (f64::from(x0 - x) * 1000. - vx).hypot(f64::from(y0 - y) * 1000. - vy);
        assert!(
            dv < 0.01,
            "{facing:?} release velocity changed by {dv} pt/s"
        );
        assert!(f64::from(sign) * vx > 0. && vy <= 0.);
        assert!(vx.hypot(vy) < 240.);
        let nominal_r = f64::from(number(
            &data["states"]["hug"]["ballSocket"]["nominalRadiusPt"],
        ));
        let drop = (-nominal_r - f64::from(y0)).max(0.);
        let g = crate::objects::GRAVITY;
        let t_land = (-vy + (vy * vy + 2.0 * g * drop).sqrt()) / g;
        let x_land = (f64::from(x0) + vx * t_land) as f32;
        let sit = sample(&frame(State::Sit, facing, false), 0.).unwrap();
        let radius = number(&data["states"]["hug"]["ballSocket"]["maxGraspableRadiusPt"]);
        for part in sit.parts() {
            let [_, _, w, h] = TILES[part.tile];
            for dx in [0., w] {
                for dy in [0., h] {
                    let [c, s] = part.rotation;
                    let edge = part.origin[0] + c * dx - s * dy;
                    assert!(
                        sign * (x_land - edge) >= radius,
                        "{facing:?} landed ball x={x_land:.2} too close to sit edge {edge:.2}"
                    );
                }
            }
        }
    }
}

#[test]
fn sustain_loops_and_release_starts_at_the_last_presented_pose() {
    for reduced in [false, true] {
        let mut player = Player::default();
        let mut f = frame(State::Petted, Facing::Right, reduced);
        f.stage = Stage::Hold;
        let initial = centre(&player.sample(&f, 0.).unwrap());
        f.local_ms = 175.;
        let peak = centre(&player.sample(&f, 0.).unwrap());
        assert_eq!(peak == initial, reduced);
        f.local_ms += SWAY as f64;
        assert_eq!(centre(&player.sample(&f, 0.).unwrap()), peak);
        f.local_ms = 0.;
        f.stage = Stage::Exit;
        assert_eq!(centre(&player.sample(&f, 0.).unwrap()), peak);
    }
}

#[test]
fn sleeping_sigh_only_moves_the_back_and_its_snow() {
    for reduced in [false, true] {
        let mut f = frame(State::Sleep, Facing::Right, reduced);
        let before = sample(&f, 1.).unwrap();
        f.beat = Some((Beat::SleepSigh, 1400.));
        let peak = sample(&f, 1.).unwrap();
        for &(i, _) in before.body.paint {
            let name = NAMES[i];
            assert_eq!(
                before.part(name).unwrap().origin != peak.part(name).unwrap().origin,
                matches!(name, "chest" | "snow-back"),
                "{name}"
            );
        }
    }
}

#[test]
fn interruptions_keep_the_presented_pose_including_snow_and_scoped_motion() {
    for reduced in [false, true] {
        let mut player = Player::default();
        let mut f = frame(State::Sleep, Facing::Right, reduced);
        f.beat = Some((Beat::SleepSigh, 1400.));
        let sleeping = player.sample(&f, 0.6).unwrap();
        let mut lift = frame(State::Carried, Facing::Right, reduced);
        let start = player.sample(&lift, 0.).unwrap();
        assert_eq!(sleeping.parts().len(), start.parts().len());
        for (a, b) in sleeping.parts().iter().zip(start.parts()) {
            assert_eq!(
                (a.origin, a.rotation, a.tile, a.opacity),
                (b.origin, b.rotation, b.tile, b.opacity)
            );
        }
        let carried = &ART["states"]["carried"];
        let mode = if reduced {
            &carried["reduceMotion"]
        } else {
            carried
        };
        lift.local_ms = mode["entryBlend"]["durationMs"].as_f64().unwrap();
        let end = player.sample(&lift, 0.).unwrap();
        assert_eq!(centre(&end), centre(&sample(&lift, 0.).unwrap()));
        assert_eq!(end.sockets("carry").next(), end.point("chest", [48., 25.]));
    }
}

#[test]
fn shake_after_recoil_starts_on_the_new_anchor_and_clears_only_existing_snow() {
    for &(facing, _) in SETS {
        let mut player = Player::default();
        let mut f = frame(State::Startled, facing, false);
        f.local_ms = CatTiming::default().clip(State::Startled).duration[0] as f64;
        let before = centre(&player.sample(&f, 0.6).unwrap());
        f = frame(State::Shake, facing, false);
        let after = centre(&player.sample(&f, 0.6).unwrap());
        close(before[0], after[0] + (facing.sign() * STARTLE_DX) as f32);
        close(before[1], after[1]);
        assert_eq!(puff(f.facing, -1., 1.).count(), 0);
        assert_eq!(puff(f.facing, 0., 1.).count(), FLAKE_COUNT);
        f.local_ms = PUFF as f64;
        let head = centre(&player.sample(&f, 1.).unwrap());
        let mut spread = [false; 2];
        for (start, later) in puff(facing, 0., 1.).zip(puff(facing, 100., 1.)) {
            let [_, _, w, h] = TILES[start.tile];
            let point = [start.origin[0] + w / 2., start.origin[1] + h / 2.];
            assert!(point[1] < head[1] && distance(point, head) < 18.);
            assert!(later.origin[1] < start.origin[1]);
            let dx = later.origin[0] - start.origin[0];
            spread[0] |= dx < -3.;
            spread[1] |= dx > 3.;
        }
        assert_eq!(spread, [true, true]);
        assert_eq!(puff(f.facing, FADE[1], 1.).count(), 0);
        f.state = State::Sit;
        f.stage = Stage::ClearSnow;
        for (ms, alpha) in [(0., 0.6), (300., 0.3), (600., 0.)] {
            f.local_ms = ms;
            let pose = sample(&f, 0.6).unwrap();
            close(pose.part("snow").unwrap().opacity, alpha);
        }
    }
}

#[test]
fn face_crops_move_in_the_head_frame_without_drift() {
    for &(facing, _) in SETS {
        let mut f = frame(State::Petted, facing, false);
        f.local_ms = 380.;
        let mut pose = sample(&f, 0.).unwrap();
        let happy = *pose.part("face").unwrap();
        let [c, s] = happy.rotation;
        assert!(pose.set_face("blink"));
        let blink = pose.part("face").unwrap();
        close(blink.origin[0], happy.origin[0] - s);
        close(blink.origin[1], happy.origin[1] + c);
        assert!(pose.set_face("happy"));
        assert_eq!(pose.part("face").unwrap().origin, happy.origin);
    }
}

fn same_drawing(a: &Pose, b: &Pose) {
    assert_eq!(a.parts().len(), b.parts().len());
    for (u, v) in a.parts().iter().zip(b.parts()) {
        assert_eq!(u.tile, v.tile);
        close(u.opacity, v.opacity);
        for i in 0..2 {
            close(u.origin[i], v.origin[i]);
            close(u.rotation[i], v.rotation[i]);
        }
    }
}

#[test]
fn turns_keep_the_entry_posture_and_join_at_the_same_front_view() {
    let timing = CatTiming::default();
    let turn = timing.clip(State::Turn);
    assert_eq!(turn.duration, TURN_SWAP.map(|ms| ms * 2));
    for &(from, _) in SETS {
        let data = &source(from)["states"]["turn"];
        for (seated, rest, clip) in [
            (false, State::Stand, data),
            (true, State::Sit, &data["seated"]),
        ] {
            for reduced in [false, true] {
                let mode = reduced as usize;
                let keys = if reduced { &clip["reduceMotion"] } else { clip };
                let turn = turn.for_posture(seated);
                let swap = turn.markers[0].0[mode];
                assert_eq!(keys["durationMs"], turn.duration[mode]);
                assert_eq!(keys["swapFacingMs"], swap);
                assert_eq!(keys["facingEvent"]["ms"], swap);
                assert_eq!(keys["facingEvent"]["event"], "swap-facing");
                for key in keys["keyframes"].as_array().unwrap() {
                    assert_eq!(
                        key["facing"],
                        if key["ms"].as_u64().unwrap() < swap {
                            "old"
                        } else {
                            "new"
                        }
                    );
                }
                let mut f = frame(State::Turn, from, reduced);
                f.seated_turn = seated;
                let mut player = Player::default();
                let mut prev = sample(&frame(rest, from, reduced), 1.).unwrap();
                let mut worst = 0f32;
                for ms in 0..=turn.duration[mode] {
                    f.local_ms = ms as f64;
                    if ms == swap {
                        f.facing = from.reverse();
                    }
                    let pose = player.sample(&f, 1.).unwrap();
                    walk::check_joints(&pose, reduced);
                    if ms == 0 {
                        same_drawing(&prev, &pose);
                    } else if ms == swap {
                        if pose.uses_unified_body() {
                            // Standing puppet Turn moves continuously through swap (never holds
                            // a frozen front frame), so verify smooth continuity across the
                            // facing flip (`swap - 0.001` vs `swap`) plus a 1 ms step bound.
                            let mut before_f = f;
                            before_f.facing = from;
                            before_f.local_ms = swap as f64 - 0.001;
                            let before_swap = sample(&before_f, 1.).unwrap();
                            assert!(
                                (before_swap.yaw() - pose.yaw()).abs() < 0.02,
                                "yaw jumped across swap: {} -> {}",
                                before_swap.yaw(),
                                pose.yaw()
                            );
                            assert!(
                                (before_swap.head_yaw() - pose.head_yaw()).abs() < 0.02,
                                "head_yaw jumped across swap: {} -> {}",
                                before_swap.head_yaw(),
                                pose.head_yaw()
                            );
                            for (j, name) in NAMES.iter().enumerate() {
                                let (pa, aa) = before_swap.puppet_joint(j).unwrap();
                                let (pb, ab) = pose.puppet_joint(j).unwrap();
                                assert!(
                                    distance(pa, pb) < 0.05 && (aa - ab).abs() < 0.02,
                                    "joint {name} jumped across swap: ({pa:?}, {aa}) -> ({pb:?}, {ab})",
                                );
                            }
                            let head_step = distance(
                                prev.puppet_joint(0).unwrap().0,
                                pose.puppet_joint(0).unwrap().0,
                            );
                            assert!(head_step <= 0.5, "1ms step across swap: {head_step}");
                        } else {
                            same_drawing(&prev, &pose);
                        }
                    }
                    if reduced {
                        assert_eq!(set(f.facing).local(&f).unwrap().channels.root[1], 0.);
                    }
                    let step = distance(centre(&prev), centre(&pose));
                    if prev.body.paint != pose.body.paint {
                        worst = worst.max(step);
                        assert!(
                            step <= 1.,
                            "{from:?}, seated={seated}, reduced={reduced}, ms={ms}, step={step}"
                        );
                    }
                    prev = pose;
                }
                println!(
                    "{from:?} seated={seated} reduced={reduced} max head step on layout change={worst}"
                );
                same_drawing(
                    &prev,
                    &sample(&frame(rest, from.reverse(), reduced), 1.).unwrap(),
                );
            }
        }
    }
}

#[test]
fn left_profile_uses_its_own_tiles_and_joint_positions() {
    let [right, left] = [Facing::Right, Facing::Left]
        .map(|facing| sample(&frame(State::Stand, facing, false), 0.).unwrap());
    for name in ["head", "face", "chest"] {
        let tile = left.part(name).unwrap().tile;
        assert_ne!(right.part(name).unwrap().tile, tile);
        assert_eq!(
            ART["atlas"]["tileOrder"][tile],
            source(Facing::Left)["parts"][name]["symbol"]
        );
    }
    assert!(centre(&left)[0] < 0. && centre(&right)[0] > 0.);
    assert!(
        left.contacts()
            .zip(right.contacts())
            .any(|(l, r)| (l[0] + r[0]).abs() > 0.01)
    );
}

#[test]
fn keyed_ear_motion_reaches_the_rendered_tips_and_settles() {
    use crate::rig::puppet::MeshBuffer;
    for facing in [Facing::Right, Facing::Left] {
        for reduced in [false, true] {
            for state in [
                State::Sit,
                State::SitFront,
                State::Loaf,
                State::Crouch,
                State::Sleep,
            ] {
                let mut f = frame(state, facing, reduced);
                f.stage = Stage::Hold;
                let (beat, peak) = if state == State::Sleep {
                    (Beat::DreamTwitch, 70.)
                } else {
                    (Beat::EarTwitch, if reduced { 155. } else { 75. })
                };
                let duration = CatTiming::default().beats[beat as usize].duration[reduced as usize];
                f.beat = Some((beat, peak));
                let mut pose = sample(&f, 0.).unwrap();
                let near = usize::from(facing == Facing::Left);
                let angle = pose.ear_flap[near].to_degrees() * facing.sign() as f32;
                if reduced && state == State::Sleep {
                    assert_eq!(angle, 0.);
                    continue;
                }
                close(
                    angle,
                    if state == State::Sleep || reduced {
                        -7.
                    } else {
                        -13.
                    },
                );
                let mut moved = MeshBuffer::default();
                pose.deform(None, &mut moved);
                pose.ear_flap = [0.; 2];
                let mut still = MeshBuffer::default();
                pose.deform(None, &mut still);
                let travel = moved
                    .vertices
                    .iter()
                    .zip(&still.vertices)
                    .map(|(a, b)| (a.world[0] - b.world[0]).hypot(a.world[1] - b.world[1]))
                    .fold(0.0_f32, f32::max);
                assert!(
                    (0.3..3.0).contains(&travel),
                    "{state:?} {facing:?} {reduced}: {travel}"
                );
                f.beat = Some((beat, duration as f64));
                assert_eq!(sample(&f, 0.).unwrap().ear_flap, [0.; 2]);
            }
        }
    }
}
