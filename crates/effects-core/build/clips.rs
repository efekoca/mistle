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
    } else if rm["disabled"] == true {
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
    let gap = &art["idleSchedule"]["minGapBetweenBeatsMs"];
    let cycle = number(&art["walk"]["cycleDistance"]);
    writeln!(
        out,
        "pub(super) const GAP:Ms={gap}; pub(super) const CYCLE:f64={cycle:?};"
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
        "pub(super) const fn beats(mut b:[BeatTiming;8])->[BeatTiming;8] {{"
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
        let id = variant(id);
        writeln!(out, "let i=Beat::{id} as usize;
            b[i]=BeatTiming {{interval:{},working:{},reduced:{},duration:[{normal},{reduced}],..b[i]}};",
            beat["intervalMs"],optional("workingIntervalMs"),optional("reduceMotionIntervalMs")).unwrap();
    }
    writeln!(out, "b }}").unwrap();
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

    fn track(&self, clip: &Value, exit: bool, reduced: bool) -> String {
        let (field, time) = if exit {
            ("exitKeyframes", "exitDurationMs")
        } else {
            entry(clip)
        };
        let rm = &clip["reduceMotion"];
        if reduced && rm["disabled"] == true {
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
        for key in keys {
            let ms = number(&key["ms"]) * rate;
            assert!(ms >= last && ms <= duration(clip, time, reduced) as f32 + 0.001);
            last = ms;
            let ease = self.ease(&key["easing"]);
            let changes = self.changes(key, scale);
            write!(out, "Key {{ms:{ms:?},ease:{ease},changes:&[{changes}]}},").unwrap();
        }
        out.push(']');
        out
    }

    fn tracks(&self, clip: &Value, exit: bool) -> String {
        format!(
            "[{},{}]",
            self.track(clip, exit, false),
            self.track(clip, exit, true)
        )
    }

    pub(super) fn animations(&self, out: &mut String) {
        for (id, clip) in self.art["states"].as_object().unwrap() {
            let body = index(&self.bodies, name(&clip["bodyTile"]));
            let mut base = self.changes(clip, 1.);
            let entry = self.tracks(clip, false);
            let exit = self.tracks(clip, true);
            let rest = clip["basePose"].as_str().unwrap_or("rig");
            let standing = rest == "stand";
            if !standing && !self.bodies.contains(&rest) {
                let state = &self.art["states"][rest];
                assert!(state.is_object(), "undefined base pose {rest}");
                let initial = self.changes(state, 1.);
                if !initial.is_empty() {
                    base = format!("{initial},{base}");
                }
            }
            let state = variant(id);
            writeln!(
                out,
                "Animation {{
                state:State::{state}, body:{body}, standing:{standing},
                base:&[Key {{ms:0.,ease:Ease::StepEnd,changes:&[{base}]}}],
                entry:{entry}, exit:{exit}, beats:&["
            )
            .unwrap();
            if let Some(beats) = clip["subBeats"].as_object() {
                for (beat, data) in beats {
                    writeln!(
                        out,
                        "(Beat::{},{}),",
                        variant(beat),
                        self.tracks(data, false)
                    )
                    .unwrap();
                }
            }
            writeln!(out, "] }},").unwrap();
        }
    }
}
