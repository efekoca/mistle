use super::*;

fn variant(id: &str) -> String {
    id.split('-')
        .map(|s| s[..1].to_ascii_uppercase() + &s[1..])
        .collect()
}

fn duration(clip: &Value, field: &str, reduced: bool) -> u64 {
    let normal = clip[field].as_u64().unwrap_or(0);
    let rm = &clip["reduceMotion"];
    if !reduced {
        normal
    } else if rm["disabled"] == true && rm["play"].is_null() {
        0
    } else {
        rm[field].as_u64().unwrap_or(normal)
    }
}

fn entry(clip: &Value) -> (&str, &str) {
    if clip["entryKeyframes"].is_array() {
        ("entryKeyframes", "entryDurationMs")
    } else {
        ("keyframes", "durationMs")
    }
}

pub(super) fn timing(art: &Value, out: &mut String) {
    let states = &art["states"];
    let pounce = &states["pounce"];
    let branch = key_at(pounce, art["interaction"]["branchMs"].as_u64().unwrap());
    for (key, value) in [
        (
            "JUMP_PEAK",
            &key_at(pounce, pounce["overshootMs"].as_u64().unwrap())["root"]["dx"],
        ),
        ("BRANCH_DX", &branch["root"]["dx"]),
        ("JUMP", &pounce["referenceJumpDistancePt"]),
        ("MAX_JUMP", &pounce["maxJumpDistancePt"]),
        (
            "GRASP",
            &states["hug"]["ballSocket"]["maxGraspableRadiusPt"],
        ),
        (
            "STARTLE_DX",
            &states["startled"]["keyframes"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()["root"]["dx"],
        ),
    ] {
        writeln!(
            out,
            "pub(super) const {key}:f64={:?};",
            value.as_f64().unwrap()
        )
        .unwrap();
    }
    for (key, value) in [
        (
            "TAIL_TIP",
            &states["crouch"]["subBeats"]["tail-tip"]["durationMs"],
        ),
        ("SWAY", &states["petted"]["sustainSwayCycleMs"]),
        ("CLEAR", &states["shake"]["reduceMotion"]["durationMs"]),
        ("RELEASE", &art["interaction"]["releaseMs"]),
    ] {
        writeln!(out, "pub(super) const {key}:Ms={value};").unwrap();
    }
    let turn = &states["turn"];
    for (id, track) in [("TURN_SWAP", turn), ("SEATED_TURN_SWAP", &turn["seated"])] {
        let swaps = [track, &track["reduceMotion"]].map(|mode| {
            let swap = mode["swapFacingMs"].as_u64().unwrap();
            assert_eq!(mode["durationMs"], 2 * swap);
            swap
        });
        writeln!(out, "pub const {id}:Times={swaps:?};").unwrap();
    }
    let front = &states["sit-front"];
    let glance = &states["sit"]["subBeats"]["head-glance"];
    for (front, glance) in [
        (front, glance),
        (&front["reduceMotion"], &glance["reduceMotion"]),
    ] {
        assert_eq!(front["headTrackRangeDeg"], glance["headTargetRangeDeg"]);
    }
    let crouch = &states["crouch"];
    let holds = [&crouch["holdMs"], &crouch["reduceMotion"]["holdMs"]];
    writeln!(
        out,
        "pub(super) const CROUCH_HOLD:Times=[{},{}];",
        holds[0], holds[1]
    )
    .unwrap();
    assert_eq!(crouch["wiggleWindowMs"][0], crouch["holdMs"]);
    assert_eq!(crouch["wiggleWindowMs"][1], crouch["durationMs"]);
    for mode in [crouch, &crouch["reduceMotion"]] {
        assert!(names(&mode["branch"][mode["holdMs"].to_string()]).contains(&"bat"));
    }
    assert!(names(&crouch["branch"][crouch["durationMs"].to_string()]).contains(&"pounce"));
    for id in ["pounce", "startled"] {
        assert_eq!(states[id]["handoverAxis"], "dx");
    }
    let puff = &states["shake"]["events"][0]["ms"];
    writeln!(out, "pub const PUFF:Ms={puff};").unwrap();
    let gap = &art["idleSchedule"]["minGapBetweenBeatsMs"];
    let cycle = number(&art["walk"]["cycleDistance"]);
    writeln!(
        out,
        "pub(super) const GAP:Ms={gap}; pub const CYCLE:f64={cycle:?};"
    )
    .unwrap();
    for key in ["start", "stop", "walk"] {
        let field = if key == "walk" {
            "cycleTimeMs"
        } else {
            "durationMs"
        };
        let times = [false, true].map(|rm| duration(&art[key], field, rm));
        writeln!(
            out,
            "pub(super) const {}:Times={times:?};",
            key.to_ascii_uppercase()
        )
        .unwrap();
    }
    writeln!(
        out,
        "pub(super) const fn clips(mut c:[Clip;25])->[Clip;25] {{"
    )
    .unwrap();
    for (id, clip) in art["states"].as_object().unwrap() {
        for (events, field) in [("events", "markers"), ("exitEvents", "exit_markers")] {
            let Some(list) = clip[events].as_array() else {
                continue;
            };
            let mut markers = String::new();
            for event in list {
                let kind = name(&event["event"]);
                let cue = match kind {
                    "swap-tile" => {
                        let tile = name(&event["tile"]);
                        let keys = if events == "events" {
                            "keyframes"
                        } else {
                            "exitKeyframes"
                        };
                        for mode in [clip, &clip["reduceMotion"]] {
                            for e in mode[events]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter(|e| e["tile"] == tile)
                            {
                                assert!(
                                    mode[keys]
                                        .as_array()
                                        .unwrap()
                                        .iter()
                                        .any(|k| k["ms"] == e["ms"] && k["bodyTile"] == tile)
                                );
                            }
                        }
                        // Other layout swaps are purely visual and step with their keys.
                        match (id.as_str(), tile) {
                            ("sit-front", "sit-front") => "FrontTile",
                            ("lie-down", "sleep-curl") => "CurlTile",
                            ("hug", "hug-back") => "HugTile",
                            ("sit-front", "seated") => "SeatedTile",
                            ("wake-up", "tucked") => "TuckedTile",
                            ("loaf" | "crouch" | "hug", "folding") => "FoldingTile",
                            _ => continue,
                        }
                    }
                    "ball-contact" => "BallContact",
                    "pounce-catch" => "PounceCatch",
                    "hug-branch" => "HugBranch",
                    "ball-attach" => "BallAttach",
                    "ball-release" => "BallRelease",
                    "snow-puff-emit" => "SnowPuff",
                    "land-fore-contact" => "LandFore",
                    "land-hind-contact" => "LandHind",
                    _ => panic!("unknown event {kind}"),
                };
                let reduced = clip["reduceMotion"][events]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|e| e["event"] == kind && e["tile"] == event["tile"])
                    .map_or(0, |e| e["ms"].as_u64().unwrap());
                write!(markers, "Marker([{},{}],Cue::{cue}),", event["ms"], reduced).unwrap();
            }
            if !markers.is_empty() {
                writeln!(
                    out,
                    "c[State::{} as usize].{field}=&[{markers}];",
                    variant(id)
                )
                .unwrap();
            }
        }
        for (field, target) in [(entry(clip).1, "duration"), ("exitDurationMs", "exit")] {
            if clip[field].is_number() {
                let times = [false, true].map(|rm| duration(clip, field, rm));
                writeln!(
                    out,
                    "c[State::{} as usize].{target}={times:?};",
                    variant(id)
                )
                .unwrap();
            }
        }
    }
    writeln!(out, "c }}").unwrap();
    writeln!(
        out,
        "pub(super) const BEATS:[BeatTiming;super::BEAT_COUNT]={{
        let mut b=[BeatTiming{{beat:Beat::TailTip,states:&[],working_states:&[],
            interval:[0;2],working:None,reduced:None,duration:[TAIL_TIP,0]}};super::BEAT_COUNT];"
    )
    .unwrap();
    for (id, beat) in art["idleSchedule"]["beats"].as_object().unwrap() {
        let optional = |key: &str| {
            if beat[key].is_array() {
                format!("Some({})", beat[key])
            } else {
                "None".into()
            }
        };
        let normal = &beat["durationMs"];
        let reduced = beat["reduceMotionDurationMs"].as_u64().unwrap_or(0);
        let states = |key: &str| {
            names(&beat[key])
                .into_iter()
                .map(|id| format!("State::{}", variant(id)))
                .collect::<Vec<_>>()
                .join(",")
        };
        let id = variant(id);
        writeln!(
            out,
            "b[Beat::{id} as usize]=BeatTiming{{
            beat:Beat::{id},states:&[{}],working_states:&[{}],interval:{},
            working:{},reduced:{},duration:[{normal},{reduced}]}};",
            states("states"),
            states("workingStates"),
            beat["intervalMs"],
            optional("workingIntervalMs"),
            optional("reduceMotionIntervalMs")
        )
        .unwrap();
    }
    writeln!(out, "b }};").unwrap();
}

fn key_at(clip: &Value, ms: u64) -> &Value {
    clip["keyframes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["ms"] == ms)
        .unwrap_or_else(|| panic!("missing pose at {ms} ms"))
}

impl Tables<'_> {
    pub(super) fn ease(&self, name_key: &Value) -> String {
        let ease = &self.art["easings"][name(name_key)];
        match name(&ease["type"]) {
            "linear" => "Ease::Linear".into(),
            "step-end" => "Ease::StepEnd".into(),
            "sine-in-out" => "Ease::SineInOut".into(),
            "expo-out" => "Ease::ExpoOut".into(),
            "cubic-bezier" => format!("Ease::Bezier({:?})", array::<4>(&ease["p"])),
            other => panic!("unsupported easing {other}"),
        }
    }

    fn changes(&self, key: &Value, scale: f32) -> String {
        let mut changes = Vec::new();
        for field in ["rotationDeg", "channels"] {
            if let Some(angles) = key[field].as_object() {
                for (id, v) in angles {
                    changes.push(format!(
                        "Change::Angle({}, {:?})",
                        self.part(id),
                        number(v) * scale
                    ));
                }
            }
        }
        if let Some(root) = key["root"].as_object() {
            for (axis, v) in root {
                changes.push(format!(
                    "Change::Root({}, {:?})",
                    index(&["dx", "dy"], axis),
                    number(v)
                ));
            }
        }
        if let Some(opacity) = key["opacity"].as_object() {
            for (id, v) in opacity {
                changes.push(format!(
                    "Change::Opacity({}, {:?})",
                    self.part(id),
                    number(v)
                ));
            }
        }
        if let Some(alpha) = key["snowOpacity"].as_f64() {
            for id in names(&self.art["snow"]["parts"]) {
                changes.push(format!("Change::Opacity({}, {alpha:?})", self.part(id)));
            }
        }
        if let Some(face) = key["face"].as_str() {
            changes.push(format!("Change::Face({})", index(&self.faces, face)));
        }
        if let Some(body) = key["bodyTile"].as_str() {
            changes.push(format!("Change::Body({})", index(&self.bodies, body)));
        }
        changes.join(",")
    }

    fn track(&self, clip: &Value, (field, time): (&str, &str), reduced: bool) -> String {
        let rm = &clip["reduceMotion"];
        if reduced && rm["disabled"] == true && rm["play"].is_null() {
            return "&[]".into();
        }
        let rescale = reduced && !rm[field].is_array();
        let source = if reduced && !rescale { rm } else { clip };
        let Some(keys) = source[field].as_array() else {
            return "&[]".into();
        };
        let mut scale = 1.;
        let mut rate = 1.;
        if rescale {
            rate = duration(clip, time, true) as f32 / duration(clip, time, false).max(1) as f32;
            if let Some(s) = rm.get("amplitudeScale").or_else(|| rm.get("channelsScale")) {
                scale = number(s);
            } else if let (Some(target), Some(range)) =
                (rm.get("peakHeadDeg"), clip.get("headTargetRangeDeg"))
            {
                scale = number(target) / number(&range[1]);
            }
        }
        let mut out = String::from("&[");
        let mut last = 0.;
        for (i, key) in keys.iter().enumerate() {
            let ms = number(&key["ms"]) * rate;
            assert!(ms >= last && ms <= duration(clip, time, reduced) as f32 + 0.001);
            last = ms;
            let ease = self.ease(&key["easing"]);
            let mut key = key.clone();
            let mut correction = [0.; 2];
            if key["bodyTile"].is_string() && key["root"].is_object() {
                // Adjacent keys register two layouts at the same travel position.
                if let Some(other) = [i.checked_sub(1), Some(i + 1)]
                    .into_iter()
                    .flatten()
                    .filter_map(|j| keys.get(j))
                    .find(|k| k["bodyTile"] != key["bodyTile"])
                {
                    assert!((number(&key["ms"]) - number(&other["ms"])).abs() <= 2.);
                    for (axis, id) in ["dx", "dy"].into_iter().enumerate() {
                        let x = number(&key["root"][id]);
                        let travel = (x + number(&other["root"][id])) * 0.5;
                        correction[axis] = x - travel;
                        key["root"][id] = travel.into();
                    }
                }
            }
            let mut changes = self.changes(&key, scale);
            if key["bodyTile"].is_string() {
                for (axis, v) in correction.iter().enumerate() {
                    write!(changes, ",Change::Registration({axis},{v:?})").unwrap();
                }
            }
            write!(out, "Key {{ms:{ms:?},ease:{ease},changes:&[{changes}]}},").unwrap();
        }
        out.push(']');
        out
    }

    fn tracks(&self, clip: &Value, field: (&str, &str)) -> String {
        format!(
            "[{},{}]",
            self.track(clip, field, false),
            self.track(clip, field, true)
        )
    }

    fn base(&self, clip: &Value, reduced: bool) -> String {
        let mode = if reduced { &clip["reduceMotion"] } else { clip };
        let rest = mode["basePose"]
            .as_str()
            .unwrap_or_else(|| name(&clip["basePose"]));
        let mut changes = Vec::new();
        if rest != "stand" && !self.bodies.contains(&rest) {
            let (id, at) = rest
                .split_once('@')
                .map_or((rest, None), |(id, t)| (id, Some(t)));
            let target = &self.art["states"][id];
            let target = if reduced && target["reduceMotion"]["keyframes"].is_array() {
                &target["reduceMotion"]
            } else {
                target
            };
            let ms = match at {
                Some("hold") => target["holdMs"].as_u64().unwrap(),
                Some(t) => t.parse().unwrap(),
                None => target["durationMs"].as_u64().unwrap(),
            };
            let key = key_at(target, ms);
            assert!(
                key["channels"].is_object(),
                "expected full base pose {rest}"
            );
            changes.push(self.changes(key, 1.));
        }
        if !rest.contains('@') {
            changes.push(self.changes(clip, 1.));
        }
        format!(
            "&[Key {{ms:0.,ease:Ease::StepEnd,changes:&[{}]}}]",
            changes.join(",")
        )
    }

    fn blends(&self, clip: &Value, field: &str) -> String {
        let modes = [clip, &clip["reduceMotion"]].map(|v| {
            let b = &v[field];
            if b.is_null() {
                return "None".to_owned();
            }
            assert_eq!(b["fromPose"], "lastPresented");
            let duration = number(&b["durationMs"]);
            if b["swapMs"].is_number() {
                assert_eq!(number(&b["swapMs"]), duration);
            }
            format!("Some(({duration:?},{}))", self.ease(&b["easing"]))
        });
        format!("[{}]", modes.join(","))
    }

    pub(super) fn animations(&self, out: &mut String) {
        let states = &self.art["states"];
        let clips = states
            .as_object()
            .unwrap()
            .iter()
            .map(|(id, clip)| (id.as_str(), clip));
        for (id, clip) in clips.chain([("turn", &states["turn"]["seated"])]) {
            assert!(self.bodies.contains(&name(&clip["bodyTile"])));
            let base = [false, true].map(|rm| self.base(clip, rm)).join(",");
            let main = self.tracks(clip, entry(clip));
            let exit = self.tracks(clip, ("exitKeyframes", "exitDurationMs"));
            let sustain = if let Some(field) = clip["loopSection"].as_str() {
                assert_eq!(clip["reduceMotion"]["omitSustainSway"], true);
                self.track(clip, (field, "sustainSwayCycleMs"), false)
            } else {
                "&[]".into()
            };
            let hold =
                [clip, &clip["reduceMotion"]].map(|v| v["holdMs"].as_u64().unwrap_or(u64::MAX));
            let standing = clip["basePose"] == "stand";
            let state = variant(id);
            let enter_blend = self.blends(clip, "entryBlend");
            let exit_blend = self.blends(clip, "exitBlend");
            writeln!(
                out,
                "Animation {{
                state:State::{state}, standing:{standing},
                base:[{base}], hold:{hold:?}, sustain:{sustain},
                enter_blend:{enter_blend}, exit_blend:{exit_blend},
                entry:{main}, exit:{exit}, beats:&["
            )
            .unwrap();
            if let Some(beats) = clip["subBeats"].as_object() {
                for (beat, data) in beats {
                    let scope: Vec<_> = data["scope"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|v| self.part(name(v)))
                        .collect();
                    writeln!(
                        out,
                        "(Beat::{},{},&{scope:?}),",
                        variant(beat),
                        self.tracks(data, entry(data))
                    )
                    .unwrap();
                }
            }
            writeln!(out, "] }},").unwrap();
        }
    }
}
