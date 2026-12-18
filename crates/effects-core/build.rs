#[path = "build/atlas.rs"]
mod atlas;
#[path = "build/clips.rs"]
mod clips;
#[path = "build/contract.rs"]
mod contract;
#[path = "build/puppet.rs"]
mod puppet;

use serde_json::Value;
use std::{env, fmt::Write, fs, path::PathBuf};

fn name(v: &Value) -> &str {
    v.as_str()
        .unwrap_or_else(|| panic!("expected name, got {v}"))
}

fn number(v: &Value) -> f32 {
    v.as_f64()
        .unwrap_or_else(|| panic!("expected number, got {v}")) as f32
}

fn array<const N: usize>(v: &Value) -> [f32; N] {
    assert_eq!(v.as_array().unwrap().len(), N);
    std::array::from_fn(|i| number(&v[i]))
}

fn names(v: &Value) -> Vec<&str> {
    v.as_array().unwrap().iter().map(name).collect()
}

fn index(names: &[&str], key: &str) -> usize {
    names
        .iter()
        .position(|&n| n == key)
        .unwrap_or_else(|| panic!("undefined {key}"))
}

// The catch point is given in the first hug pose. Undo its joint rotations
// before attaching it to the paw so the pounce can pose it exactly once.
fn unpose(parts: &Value, channels: &Value, child: &str, point: [f32; 2]) -> [f32; 2] {
    if child == "root" {
        return point;
    }
    let part = &parts[child];
    let [x, y] = unpose(parts, channels, name(&part["parent"]), point);
    let [u, v] = array(&part["pivot"]);
    let (sin, cos) = (-number(&channels[child])).to_radians().sin_cos();
    [
        u + cos * (x - u) - sin * (y - v),
        v + sin * (x - u) + cos * (y - v),
    ]
}

fn reach(art: &Value) -> f32 {
    let [x, _, width, _] = array::<4>(&art["viewBox"]);
    let anchor = number(&art["anchor"][0]) - x;
    anchor.max(width - anchor)
}

struct Tables<'a> {
    art: &'a Value,
    parts: Vec<&'a str>,
    tiles: Vec<&'a str>,
    bodies: Vec<&'a str>,
    faces: Vec<&'a str>,
}

impl Tables<'_> {
    fn part(&self, key: &str) -> usize {
        index(&self.parts, key)
    }

    fn rig(&self, parts: &Value, paint: &[&str], walk: &Value, body: &Value) -> String {
        let mut order = Vec::new();
        let mut joints = Vec::new();
        for key in &self.parts {
            let part = &parts[key];
            let parent = match name(&part["parent"]) {
                "root" => self.parts.len(),
                parent => self.part(parent),
            };
            let pivot = array::<2>(&part["pivot"]);
            let symbol = name(&part["symbol"]);
            let view = self.art["atlas"]["cropPt"]
                .get(symbol)
                .unwrap_or(&part["viewBox"]);
            let [x, y, _, _] = array::<4>(view);
            let [u, v] = if part["registration"].is_null() {
                [0.; 2]
            } else {
                array(&part["registration"])
            };
            let origin = [x + u, y + v];
            let stand = number(&self.art["stand"]["rotationDeg"][key]);
            let angles = array::<8>(&walk["rotationDeg"][key]);
            joints.push(format!("Joint {{parent:{parent}, pivot:{pivot:?}, origin:{origin:?}, stand:{stand:?}, walk:{angles:?}}}"));
        }
        for key in names(
            body.get("solveOrder")
                .unwrap_or(&self.art["assembly"]["solveOrder"]),
        ) {
            if paint.contains(&key) {
                let parent = name(&parts[key]["parent"]);
                assert!(
                    parent == "root" || order.contains(&self.part(parent)),
                    "{parent} must precede {key}"
                );
                order.push(self.part(key));
            }
        }
        assert_eq!(order.len(), paint.len());
        order.resize(self.parts.len(), 0);
        let anchor = array::<2>(&self.art["anchor"]);
        let root = ["dx", "dy"].map(|axis| array::<8>(&walk["root"][axis]));
        format!(
            "Rig {{ joints:[{}], order:{order:?}, anchor:{anchor:?}, scale:1., cycle_distance:CYCLE as f32, walk_root:{root:?} }}",
            joints.join(",")
        )
    }

    fn body(&self, key: &str) -> String {
        let body = &self.art["bodyTiles"][key];
        let parts = contract::parts(self.art, body);
        let paint = names(&body["paintOrder"]);
        let rig = self.rig(&parts, &paint, &self.art["walk"], body);
        let mut draws = Vec::new();
        for key in &paint {
            let part = &parts[key];
            draws.push((self.part(key), index(&self.tiles, name(&part["symbol"]))));
        }
        let mut faces = Vec::new();
        if let Some(states) = parts["face"]["states"].as_object() {
            for (id, symbol) in states {
                let crop = |symbol: &Value| {
                    let face = &parts["face"];
                    let [x, y, _, _] = array::<4>(
                        self.art["atlas"]["cropPt"]
                            .get(name(symbol))
                            .unwrap_or(&face["viewBox"]),
                    );
                    [x, y]
                };
                let [x, y] = crop(symbol);
                let [u, v] = crop(&parts["face"]["symbol"]);
                faces.push((
                    index(&self.faces, id),
                    index(&self.tiles, name(symbol)),
                    [x - u, y - v],
                ));
            }
        }
        let mut sockets = Vec::new();
        for (socket, children) in body["sockets"].as_object().unwrap() {
            for child in names(children) {
                let point = &body["socketPoints"][socket];
                let rest = if point.is_object() {
                    assert_eq!(point["parent"], child);
                    let point = array::<2>(&point["point"]);
                    if key == "coil" && socket == "chest-grasp" {
                        let hug = &self.art["states"]["hug"];
                        assert_eq!(point, array(&hug["ballSocket"]["path"][0]["point"]));
                        unpose(&parts, &hug["keyframes"][0]["channels"], child, point)
                    } else {
                        point
                    }
                } else {
                    array(&parts[child]["pivot"])
                };
                sockets.push((socket.as_str(), index(&paint, child), rest));
            }
        }
        for socket in ["bat", "carry", "chest-grasp"] {
            if !sockets.iter().any(|&(id, _, _)| id == socket) {
                let child = name(&self.art["sockets"][socket][0]);
                // Strike paints its torso as one seat. Keep the chest point on that spine.
                let parent = if paint.contains(&child) {
                    child
                } else {
                    name(&body["sockets"]["spine"][0])
                };
                sockets.push((socket, index(&paint, parent), array(&parts[child]["pivot"])));
            }
        }
        let insert = body["insertBallBefore"]
            .as_str()
            .or_else(|| (key == "coil").then_some("fore-near-upper"))
            .map(|k| index(&paint, k));
        let contacts: Vec<_> = paint
            .iter()
            .enumerate()
            .filter_map(|(i, key)| {
                let point = &parts[key]["contactPoint"];
                point.is_array().then(|| (i, array::<2>(point)))
            })
            .collect();
        assert!(contacts.len() <= 4);
        format!(
            "Body {{ rig:{rig}, paint:&{draws:?}, faces:&{faces:?}, sockets:&{sockets:?}, insert:{insert:?}, contacts:&{contacts:?} }}"
        )
    }

    fn generate(&self, out: &mut String, facing: &str) {
        let reduced = self.rig(
            &self.art["parts"],
            &self.parts,
            &self.art["walk"]["reduceMotion"],
            &Value::Null,
        );
        writeln!(
            out,
            "(Facing::{facing}, Art {{ reduced:{reduced}, bodies:&["
        )
        .unwrap();
        for body in &self.bodies {
            writeln!(out, "{},", self.body(body)).unwrap();
        }
        writeln!(out, "], animations:&[").unwrap();
        self.animations(out);
        let reach = reach(self.art);
        let puff = &self.art["snow"]["puff"];
        let flakes: Vec<_> = puff["instances"]
            .as_array()
            .unwrap()
            .iter()
            .map(|flake| {
                (
                    index(&self.tiles, name(&flake["symbol"])),
                    array::<2>(&flake["origin"]),
                    array::<2>(&flake["velocity"]),
                )
            })
            .collect();
        writeln!(out, "], reach:{reach:?}, flakes:{flakes:?},").unwrap();
        writeln!(out, "grip:&[").unwrap();
        for key in self.art["states"]["hug"]["ballSocket"]["path"]
            .as_array()
            .unwrap()
        {
            writeln!(
                out,
                "({:?},{:?},{}),",
                number(&key["ms"]),
                array::<2>(&key["point"]),
                self.ease(&key["easing"])
            )
            .unwrap();
        }
        writeln!(out, "] }}),").unwrap();
    }
}

fn main() {
    const FILE: &str = "../../assets/art/cat-parts.json";
    println!("cargo::rerun-if-changed={FILE}");
    let art: Value = serde_json::from_str(&fs::read_to_string(FILE).unwrap()).unwrap();
    let left = contract::left(&art);
    let mut out = String::new();
    let atlas = &art["atlas"];
    let tiles = names(&atlas["tileOrder"]);
    let boxes: Vec<_> = tiles
        .iter()
        .map(|id| array::<4>(&atlas["boxes"][id]))
        .collect();
    // An edge turn needs the nominal frame on both sides of the swap.
    let reach = reach(&art).max(reach(&left));
    writeln!(out, "pub const REACH:f64={reach:?};").unwrap();
    let size = &atlas["sizePx"];
    let parts = names(&art["paintOrder"]);
    let bodies: Vec<_> = art["bodyTiles"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut faces: Vec<_> = art["faceStates"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|set| set.as_object().unwrap().keys().map(String::as_str))
        .collect();
    faces.sort_unstable();
    faces.dedup();
    writeln!(out, "pub const ATLAS_SIZE:[usize;2]={size};").unwrap();
    writeln!(out, "pub const TILES:&[[f32;4]]=&{boxes:?};").unwrap();
    atlas::layout(&mut out, &boxes);
    writeln!(out, "pub const PARTS:usize={};", parts.len()).unwrap();
    writeln!(out, "const NAMES:[&str;PARTS]={parts:?};").unwrap();
    writeln!(out, "const FACES:&[&str]=&{faces:?};").unwrap();
    writeln!(
        out,
        "const RIG:usize={}; const OPEN:usize={};",
        index(&bodies, "rig"),
        index(&faces, "open")
    )
    .unwrap();
    for (id, key) in [("BELL", "bell"), ("FACE", "face")] {
        writeln!(out, "const {id}:usize={};", index(&parts, key)).unwrap();
    }
    let snow: Vec<_> = names(&art["snow"]["parts"])
        .iter()
        .map(|p| index(&parts, p))
        .collect();
    writeln!(out, "const SNOW:&[usize]=&{snow:?};").unwrap();
    let breath = &art["stand"]["breath"];
    let chest = index(&parts, name(&breath["channel"]));
    let counters: Vec<_> = names(&breath["counterChannels"])
        .iter()
        .map(|p| index(&parts, p))
        .collect();
    writeln!(
        out,
        "const BREATH:usize={chest}; const COUNTERS:&[usize]=&{counters:?};"
    )
    .unwrap();
    let cycle = [breath, &breath["reduceMotion"]]
        .map(|b| (number(&b["periodMs"]), number(&b["amplitudeDeg"])));
    writeln!(out, "const BREATH_CYCLE:[(f32,f32);2]={cycle:?};").unwrap();
    let puff = &art["snow"]["puff"];
    let fade = array::<2>(&puff["fadeMs"]);
    let gravity = number(&puff["gravityY"]);
    writeln!(
        out,
        "const FLAKE_COUNT:usize={}; const FADE:[f32;2]={fade:?}; const GRAVITY:f32={gravity:?};",
        puff["instances"].as_array().unwrap().len()
    )
    .unwrap();
    clips::timing(&art, &mut out);
    let sets = Tables {
        art: &art,
        parts,
        tiles,
        bodies,
        faces,
    };
    writeln!(
        out,
        "const START_EASE:Ease={};",
        sets.ease(&art["start"]["progressEasing"])
    )
    .unwrap();
    assert_eq!(art["stop"]["progressEasing"], "ease-out-cubic");
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    puppet::generate(&sets.tiles, &sets.parts, &dir);
    writeln!(out, "static SETS:&[(Facing,Art);2]=&[").unwrap();
    sets.generate(&mut out, "Right");
    Tables { art: &left, ..sets }.generate(&mut out, "Left");
    writeln!(out, "];").unwrap();
    fs::write(dir.join("cat.rs"), out).unwrap();
}
