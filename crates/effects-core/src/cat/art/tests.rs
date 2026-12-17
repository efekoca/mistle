use super::*;
use crate::cat::CatTiming;
use serde_json::Value;
use std::{collections::HashSet, sync::LazyLock};

#[path = "../../../build/contract.rs"]
mod contract;
mod walk;

static ART: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../assets/art/cat-parts.json")).unwrap()
});
const SVG: &str = include_str!("../../../../../assets/art/cat.svg");

fn frame(state: State, facing: Facing, reduced: bool) -> Frame<'static> {
    Frame {
        state,
        stage: Stage::Clip,
        local_ms: 0.,
        facing,
        travel: 0.,
        stride: 0.,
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
    static LEFT: LazyLock<Option<Value>> = LazyLock::new(|| contract::left(&ART));
    match facing {
        Facing::Right => &ART,
        Facing::Left => LEFT.as_ref().unwrap(),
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

fn refs<'a>(text: &'a str, prefix: &str, end: char) -> impl Iterator<Item = &'a str> {
    text.split(prefix)
        .skip(1)
        .map(move |tail| tail.split_once(end).unwrap().0)
}

#[test]
fn symbols_boxes_paints_and_atlas_tiles_resolve() {
    let mut ids = HashSet::new();
    for id in refs(SVG, " id=\"", '"') {
        assert!(id.starts_with("cat-") && ids.insert(id), "{id}");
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
    assert_eq!(atlas["scale"], 3);
    assert_eq!(atlas["tileCount"], TILES.len());
    assert_eq!(atlas["bytesPerCoat"], ATLAS_SIZE[0] * ATLAS_SIZE[1] * 4);
    assert!(atlas["bytesPerCoat"].as_u64().unwrap() <= 2_000_000);
    let mut used = HashSet::new();
    for (facing, art) in SETS {
        let data = source(*facing);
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
                assert_eq!(
                    &TILES[tile][2..],
                    &[number(&view["viewBox"][2]), number(&view["viewBox"][3])]
                );
                if i == FACE {
                    for &(face, tile) in body.faces {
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
                        assert_eq!(
                            TILES[tile][2..],
                            [number(&view["viewBox"][2]), number(&view["viewBox"][3])]
                        );
                    }
                }
            }
        }
    }
    assert_eq!(used.len(), TILES.len());
}

#[test]
fn facings_share_channels_and_each_body_solves_before_painting() {
    assert_eq!(ART["direction"], "right");
    assert_eq!(ART["mirror"], false);
    assert_eq!(
        set(Facing::Left).is_some(),
        ART["facings"].get("left").is_some()
    );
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
        assert_eq!(data["sockets"], data["bodyTiles"]["rig"]["sockets"]);
        for body in art.bodies {
            let mut solved = HashSet::new();
            for &i in &body.rig.order[..body.paint.len()] {
                let p = body.rig.joints[i].parent;
                assert!(p == PARTS || solved.contains(&p));
                assert!(solved.insert(i));
            }
            assert_eq!(solved, body.paint.iter().map(|&(i, _)| i).collect());
            assert!(body.sockets.iter().all(|&(_, i)| i < body.paint.len()));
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

fn state(name: &str) -> &Value {
    match name {
        "start" | "stop" | "walk" | "walk[0]" => &ART[name.trim_end_matches("[0]")],
        _ => &ART["states"][name],
    }
}

fn check_keys(clip: &Value, initial: &str) {
    for mode in [clip, &clip["reduceMotion"]] {
        for field in ["keyframes", "entryKeyframes", "exitKeyframes"] {
            let mut body = initial;
            for key in mode[field].as_array().into_iter().flatten() {
                let easing = key["easing"].as_str().unwrap();
                assert!(ART["easings"][easing].is_object());
                if let Some(b) = key["bodyTile"].as_str() {
                    body = b;
                }
                let tile = &ART["bodyTiles"][body];
                assert!(tile.is_object(), "{body}");
                if let Some(face) = key["face"].as_str() {
                    let states = tile["parts"]["face"]
                        .get("states")
                        .unwrap_or(&ART["parts"]["face"]["states"]);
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
                    assert!(ART["parts"][part].is_object(), "{part}");
                }
            }
        }
    }
}

#[test]
fn states_beats_and_schedule_match_both_motion_modes() {
    let timing = CatTiming::default();
    assert_eq!(timing.beat_gap, ART["idleSchedule"]["minGapBetweenBeatsMs"]);
    assert_eq!(timing.cycle_distance, CYCLE);
    let mut clips: Vec<_> = ART["states"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    clips.extend(["walk", "start", "stop"]);
    for name in clips {
        let data = state(name);
        if let Some(body) = data["bodyTile"].as_str() {
            let tile = &ART["bodyTiles"][body];
            assert!(tile.is_object());
            if let Some(face) = data["face"].as_str() {
                let states = tile["parts"]["face"]
                    .get("states")
                    .unwrap_or(&ART["parts"]["face"]["states"]);
                assert!(states[face].is_string());
            }
        }
        for from in names(&data["from"]).chain(data["to"].as_str()) {
            assert!(state(from).is_object(), "{from}");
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
                        ART["bodyTiles"]
                            .as_object()
                            .unwrap()
                            .values()
                            .any(|b| b["sockets"].get(socket).is_some())
                    );
                }
                if let Some(tile) = event["tile"].as_str() {
                    assert!(ART["bodyTiles"][tile].is_object());
                }
            }
        }
        if let Some(body) = data["bodyTile"].as_str() {
            check_keys(data, body);
            for (beat, sub) in data["subBeats"].as_object().into_iter().flatten() {
                check_keys(sub, body);
                let schedule = &ART["idleSchedule"]["beats"][beat];
                assert_eq!(schedule["durationMs"], sub["durationMs"]);
                assert_eq!(
                    schedule["reduceMotionDurationMs"],
                    sub["reduceMotion"]["durationMs"]
                );
            }
        }
    }
    let beats = &ART["idleSchedule"]["beats"];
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
            assert!(state(name).is_object());
        }
    }
    for pair in ART["idleSchedule"]["neverOverlap"].as_array().unwrap() {
        for id in names(pair) {
            assert!(beats[id].is_object());
        }
    }
}

#[test]
fn seated_beats_swap_only_the_face_and_respect_reduced_keys() {
    for reduced in [false, true] {
        let mut f = frame(State::Sit, Facing::Right, reduced);
        f.stage = Stage::Hold;
        let mut sitting = sample(&f, 0.5).unwrap();
        assert_eq!(
            sitting.parts().len(),
            names(&ART["bodyTiles"]["seated"]["paintOrder"]).count()
        );
        assert_eq!(sitting.sockets("bail").next(), Some([6., -19.]));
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
            set(f.facing).unwrap().local(&f).unwrap().channels
        };
        let ear = NAMES.iter().position(|&s| s == "ear-near").unwrap();
        let twitch = local(Beat::EarTwitch, if reduced { 155. } else { 75. });
        assert_eq!(twitch.angles[ear], if reduced { -7. } else { -13. });
        let tail = local(Beat::TailSwish, if reduced { 1170. } else { 780. });
        let first = NAMES.iter().position(|&s| s == "tail-1").unwrap();
        assert_eq!(tail.angles[first], if reduced { 4. } else { 8. });
        let sigh = local(Beat::SitSigh, if reduced { 2025. } else { 1350. });
        assert_eq!(sigh.angles[BREATH], if reduced { -1. } else { -2. });
        assert_eq!(sigh.root[1], if reduced { 0. } else { -0.4 });
        assert_eq!(
            local(Beat::SlowBlink, 0.).angles[ear],
            if reduced { 0. } else { -4. }
        );
    }
}

#[test]
fn sparse_keys_hold_and_swap_body_face_and_sockets_together() {
    let art = set(Facing::Right).unwrap();
    let seated = art
        .animations
        .iter()
        .find(|a| a.state == State::Sit)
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
    let mut standing = art.solve(local, false, 1.);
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
    let pose = art.solve(held, false, 1.);
    assert_eq!(pose.sockets("hip").count(), 1);
    assert_eq!(
        ART["atlas"]["tileOrder"][pose.part("face").unwrap().tile],
        ART["faceStates"]["threeQuarter"]["happy"]
    );
}
