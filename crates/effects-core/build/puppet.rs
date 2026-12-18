use super::*;
use std::collections::BTreeMap;
use std::path::Path;

const PUPPET_FILE: &str = "../../assets/art/cat-puppet.json";
const HEAD_PUPPET_FILE: &str = "../../assets/art/cat-puppet-head.json";

type ShapeKeyEntry = (f32, Vec<[f32; 2]>);
type ShapeTrack = (&'static str, Vec<ShapeKeyEntry>);
type WeightKey = Vec<([u8; 4], [u32; 4])>;

struct ParsedMesh {
    id: String,
    tile: usize,
    facing: Option<&'static str>,
    part: Option<usize>,
    origin: [f32; 2],
    is_head: bool,
    vertices: Vec<[f32; 2]>,
    triangles: Vec<[u16; 3]>,
    weights: Vec<([u8; 4], [f32; 4])>,
    shape_keys: Vec<ShapeTrack>,
}

fn parse_weights(
    raw: &Value,
    parts: &[&str],
    vert_count: usize,
    label: &str,
) -> Vec<([u8; 4], [f32; 4])> {
    let arr = raw
        .as_array()
        .unwrap_or_else(|| panic!("{label}: expected weights array"));
    assert_eq!(arr.len(), vert_count, "{label}: weights length mismatch");
    let mut out = Vec::with_capacity(vert_count);
    for (vi, entry) in arr.iter().enumerate() {
        let pairs = entry
            .as_array()
            .unwrap_or_else(|| panic!("{label}[{vi}]: expected weight list"));
        assert!(
            !pairs.is_empty() && pairs.len() <= 4,
            "{label}[{vi}]: expected 1..=4 weights, got {}",
            pairs.len()
        );
        let mut joints = [0u8; 4];
        let mut weights = [0.0f32; 4];
        let mut sum = 0.0f32;
        for (slot, pair) in pairs.iter().enumerate() {
            let (joint_name, w) = if let Some(tuple) = pair.as_array() {
                assert_eq!(
                    tuple.len(),
                    2,
                    "{label}[{vi}]: weight pair must have 2 items"
                );
                (name(&tuple[0]), number(&tuple[1]))
            } else if let Some(obj) = pair.as_object() {
                (name(&obj["joint"]), number(&obj["weight"]))
            } else {
                panic!("{label}[{vi}]: unsupported weight entry {pair}");
            };
            assert!(
                w >= 0.0 && w.is_finite(),
                "{label}[{vi}]: invalid weight {w}"
            );
            let j_idx = if joint_name == "self" {
                u8::MAX
            } else {
                index(parts, joint_name) as u8
            };
            joints[slot] = j_idx;
            weights[slot] = w;
            sum += w;
        }
        assert!(
            (sum - 1.0).abs() <= 0.025,
            "{label}[{vi}]: weights sum to {sum}, expected 1.0"
        );
        // Normalize exact sum to 1.0 so rounded JSON pairs are exact at runtime.
        for w in &mut weights {
            *w /= sum;
        }
        out.push((joints, weights));
    }
    out
}

fn parse_shape_keys(mesh: &Value, vert_count: usize, label: &str) -> Vec<ShapeTrack> {
    let raw = mesh
        .get("shapeKeys")
        .or_else(|| mesh.get("shape_keys"))
        .or_else(|| mesh.get("shapeKey"));
    let Some(raw) = raw else {
        return Vec::new();
    };
    let tracks: Vec<&Value> = if let Some(arr) = raw.as_array() {
        arr.iter().collect()
    } else if raw.is_object() {
        vec![raw]
    } else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(tracks.len());
    for track in tracks {
        let param = match name(&track["param"]) {
            "yaw" => "Param::Yaw",
            "sit" => "Param::Sit",
            "blink" => "Param::Blink",
            "happy" => "Param::Happy",
            "drowsy" => "Param::Drowsy",
            "startled" => "Param::Startled",
            "yawn" => "Param::Yawn",
            "focus" => "Param::Focus",
            "crouch" => "Param::Crouch",
            "bat" => "Param::Bat",
            "hug" => "Param::Hug",
            "front" => "Param::Front",
            "carry" => "Param::Carry",
            other => panic!("{label}: unsupported shape key param {other}"),
        };
        assert!(
            out.iter().all(|(p, _)| *p != param),
            "{label}: duplicate shape key param {param}"
        );
        let keys_raw = track["keys"]
            .as_array()
            .unwrap_or_else(|| panic!("{label}: expected shape key list"));
        let mut keys = Vec::with_capacity(keys_raw.len());
        let mut last_at = f32::NEG_INFINITY;
        for key in keys_raw {
            let at = number(&key["at"]);
            assert!(
                at > last_at,
                "{label}: shape key `at` values must strictly increase ({last_at} -> {at})"
            );
            last_at = at;
            let offsets_raw = key["offsets"]
                .as_array()
                .unwrap_or_else(|| panic!("{label}: expected offsets array"));
            assert_eq!(
                offsets_raw.len(),
                vert_count,
                "{label}@{at}: offsets length mismatch"
            );
            let offsets: Vec<[f32; 2]> = offsets_raw.iter().map(array::<2>).collect();
            keys.push((at, offsets));
        }
        out.push((param, keys));
    }
    out
}

fn load_file(
    path: &str,
    is_head: bool,
    tiles: &[&str],
    parts: &[&str],
    out: &mut Vec<ParsedMesh>,
) -> Option<usize> {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let doc: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {path}: {e}"));
    let doc_joint = doc
        .get("joint")
        .and_then(Value::as_str)
        .map(|j| index(parts, j));
    let list = if let Some(arr) = doc.as_array() {
        arr.as_slice()
    } else if let Some(arr) = doc.get("meshes").and_then(Value::as_array) {
        arr.as_slice()
    } else if let Some(arr) = doc.get("layers").and_then(Value::as_array) {
        arr.as_slice()
    } else {
        panic!("{path}: expected top-level array or `meshes` array");
    };
    for (idx, m) in list.iter().enumerate() {
        let tile_name = name(&m["tile"]);
        let tile = index(tiles, tile_name);
        let id = m
            .get("name")
            .or_else(|| m.get("id"))
            .and_then(Value::as_str)
            .unwrap_or(tile_name)
            .to_owned();
        let label = format!("{path}#{idx}({id})");
        let facing = match m.get("facing").and_then(Value::as_str) {
            None | Some("both") => None,
            Some("right") => Some("Facing::Right"),
            Some("left") => Some("Facing::Left"),
            Some(other) => panic!("{label}: invalid facing {other}"),
        };
        let part = m
            .get("part")
            .and_then(Value::as_str)
            .map(|p| index(parts, p));
        let origin = m.get("origin").map(array::<2>).unwrap_or([0.0, 0.0]);
        let vertices: Vec<[f32; 2]> = m["vertices"]
            .as_array()
            .unwrap_or_else(|| panic!("{label}: missing vertices"))
            .iter()
            .map(array::<2>)
            .collect();
        assert!(!vertices.is_empty(), "{label}: empty vertices");
        let triangles: Vec<[u16; 3]> = m["triangles"]
            .as_array()
            .unwrap_or_else(|| panic!("{label}: missing triangles"))
            .iter()
            .map(|t| {
                let a = t.as_array().unwrap();
                assert_eq!(a.len(), 3);
                let tri = [
                    a[0].as_u64().unwrap() as u16,
                    a[1].as_u64().unwrap() as u16,
                    a[2].as_u64().unwrap() as u16,
                ];
                for v in tri {
                    assert!(
                        (v as usize) < vertices.len(),
                        "{label}: triangle index {v} OOB"
                    );
                }
                tri
            })
            .collect();
        assert!(!triangles.is_empty(), "{label}: empty triangles");
        let weights = parse_weights(&m["weights"], parts, vertices.len(), &label);
        let shape_keys = parse_shape_keys(m, vertices.len(), &label);
        out.push(ParsedMesh {
            id,
            tile,
            facing,
            part,
            origin,
            is_head,
            vertices,
            triangles,
            weights,
            shape_keys,
        });
    }
    doc_joint
}

struct Tables {
    verts: Vec<[f32; 2]>,
    tris: Vec<[u16; 3]>,
    weights: Vec<([u8; 4], [f32; 4])>,
    offsets: Vec<[f32; 2]>,
    max_zero_verts: usize,
    vert_map: BTreeMap<Vec<[u32; 2]>, (usize, usize)>,
    tri_map: BTreeMap<Vec<[u16; 3]>, (usize, usize)>,
    weight_map: BTreeMap<WeightKey, (usize, usize)>,
    offset_map: BTreeMap<Vec<[u32; 2]>, (usize, usize)>,
}

impl Tables {
    fn new() -> Self {
        Self {
            verts: Vec::new(),
            tris: Vec::new(),
            weights: Vec::new(),
            offsets: Vec::new(),
            max_zero_verts: 0,
            vert_map: BTreeMap::new(),
            tri_map: BTreeMap::new(),
            weight_map: BTreeMap::new(),
            offset_map: BTreeMap::new(),
        }
    }

    fn intern_verts(&mut self, slice: &[[f32; 2]]) -> (usize, usize) {
        let key: Vec<[u32; 2]> = slice
            .iter()
            .map(|p| [p[0].to_bits(), p[1].to_bits()])
            .collect();
        if let Some(&span) = self.vert_map.get(&key) {
            return span;
        }
        let span = (self.verts.len(), slice.len());
        self.verts.extend_from_slice(slice);
        self.vert_map.insert(key, span);
        span
    }

    fn intern_tris(&mut self, slice: &[[u16; 3]]) -> (usize, usize) {
        let key = slice.to_vec();
        if let Some(&span) = self.tri_map.get(&key) {
            return span;
        }
        let span = (self.tris.len(), slice.len());
        self.tris.extend_from_slice(slice);
        self.tri_map.insert(key, span);
        span
    }

    fn intern_weights(&mut self, slice: &[([u8; 4], [f32; 4])]) -> (usize, usize) {
        let key: Vec<([u8; 4], [u32; 4])> = slice
            .iter()
            .map(|(j, w)| (*j, w.map(f32::to_bits)))
            .collect();
        if let Some(&span) = self.weight_map.get(&key) {
            return span;
        }
        let span = (self.weights.len(), slice.len());
        self.weights.extend_from_slice(slice);
        self.weight_map.insert(key, span);
        span
    }

    fn intern_offsets(&mut self, slice: &[[f32; 2]]) -> Option<(usize, usize)> {
        if slice.iter().all(|p| p[0] == 0.0 && p[1] == 0.0) {
            self.max_zero_verts = self.max_zero_verts.max(slice.len());
            return None;
        }
        let key: Vec<[u32; 2]> = slice
            .iter()
            .map(|p| [p[0].to_bits(), p[1].to_bits()])
            .collect();
        if let Some(&span) = self.offset_map.get(&key) {
            return Some(span);
        }
        let span = (self.offsets.len(), slice.len());
        self.offsets.extend_from_slice(slice);
        self.offset_map.insert(key, span);
        Some(span)
    }
}

fn emit_mesh(out: &mut String, tables: &mut Tables, prefix: &str, m: &ParsedMesh) -> String {
    let (vs, vl) = tables.intern_verts(&m.vertices);
    let (ts, tl) = tables.intern_tris(&m.triangles);
    let (ws, wl) = tables.intern_weights(&m.weights);
    let sk_expr = if m.shape_keys.is_empty() {
        "&[]".to_owned()
    } else {
        for (ti, (_, keys)) in m.shape_keys.iter().enumerate() {
            write!(out, "static {prefix}_SK_{ti}: &[ShapeKey] = &[").unwrap();
            for (at, offsets) in keys {
                let off_expr = match tables.intern_offsets(offsets) {
                    None => format!("subslice(ZERO_OFFSETS, 0, {})", offsets.len()),
                    Some((os, ol)) => format!("subslice(OFFSETS, {os}, {ol})"),
                };
                write!(out, "ShapeKey {{ at: {at:?}, offsets: {off_expr} }},").unwrap();
            }
            writeln!(out, "];").unwrap();
        }
        write!(out, "static {prefix}_SK: &[ShapeKeyTrack] = &[").unwrap();
        for (ti, (param, _)) in m.shape_keys.iter().enumerate() {
            write!(
                out,
                "ShapeKeyTrack {{ param: {param}, keys: {prefix}_SK_{ti} }},"
            )
            .unwrap();
        }
        writeln!(out, "];").unwrap();
        format!("{prefix}_SK")
    };
    format!(
        "Mesh {{ tile: {}, vertices: subslice(VERTS, {vs}, {vl}), triangles: subslice(TRIS, {ts}, {tl}), weights: subslice(WEIGHTS, {ws}, {wl}), shape_keys: {sk_expr} }}",
        m.tile
    )
}

pub(super) fn generate(tiles: &[&str], parts: &[&str], dir: &Path) {
    println!("cargo::rerun-if-changed={PUPPET_FILE}");
    println!("cargo::rerun-if-changed=../../assets/art");
    let mut parsed = Vec::new();
    load_file(PUPPET_FILE, false, tiles, parts, &mut parsed);
    let mut head_joint = index(parts, "head");
    if Path::new(HEAD_PUPPET_FILE).exists() {
        println!("cargo::rerun-if-changed={HEAD_PUPPET_FILE}");
        if let Some(j) = load_file(HEAD_PUPPET_FILE, true, tiles, parts, &mut parsed) {
            head_joint = j;
        }
    }

    let mut tables = Tables::new();
    let mut sk_defs = String::new();

    // Separate default per-tile meshes, body bound/puppet meshes, and ordered head puppet layers.
    let mut defaults: Vec<Option<usize>> = vec![None; tiles.len()];
    let mut bound: Vec<usize> = Vec::new();
    let mut head_layers: Vec<usize> = Vec::new();
    for (i, m) in parsed.iter().enumerate() {
        if m.is_head {
            head_layers.push(i);
        } else if m.facing.is_none() && m.part.is_none() && m.id == tiles[m.tile] {
            defaults[m.tile] = Some(i);
        } else {
            bound.push(i);
        }
    }

    let mut default_exprs = Vec::with_capacity(tiles.len());
    for (ti, slot) in defaults.iter().enumerate() {
        let idx = slot
            .or_else(|| head_layers.iter().copied().find(|&i| parsed[i].tile == ti))
            .unwrap_or_else(|| panic!("missing default puppet mesh for tile {}", tiles[ti]));
        let expr = emit_mesh(&mut sk_defs, &mut tables, &format!("DM_{ti}"), &parsed[idx]);
        default_exprs.push(expr);
    }

    let mut bound_exprs = Vec::with_capacity(bound.len());
    for (bi, &idx) in bound.iter().enumerate() {
        let m = &parsed[idx];
        let expr = emit_mesh(&mut sk_defs, &mut tables, &format!("BM_{bi}"), m);
        let facing = m
            .facing
            .map_or_else(|| "None".to_owned(), |f| format!("Some({f})"));
        let part = m
            .part
            .map_or_else(|| "None".to_owned(), |p| format!("Some({p})"));
        bound_exprs.push(format!(
            "BoundMesh {{ id: {:?}, facing: {facing}, part: {part}, mesh: {expr} }}",
            m.id
        ));
    }

    let mut head_exprs = Vec::with_capacity(head_layers.len());
    for (hi, &idx) in head_layers.iter().enumerate() {
        let m = &parsed[idx];
        let expr = emit_mesh(&mut sk_defs, &mut tables, &format!("HM_{hi}"), m);
        head_exprs.push(format!(
            "HeadMesh {{ name: {:?}, origin: {:?}, mesh: {expr} }}",
            m.id, m.origin
        ));
    }

    let mut out = String::new();
    writeln!(out, "pub const CAT_MAX_VERTICES: usize = 6144;").unwrap();
    writeln!(out, "pub const CAT_MAX_INDICES: usize = 18432;").unwrap();
    writeln!(
        out,
        "pub(super) const HEAD_PUPPET_JOINT: usize = {head_joint};"
    )
    .unwrap();
    writeln!(
        out,
        "const fn subslice<T>(s: &'static [T], start: usize, len: usize) -> &'static [T] {{ s.split_at(start).1.split_at(len).0 }}"
    )
    .unwrap();
    writeln!(
        out,
        "#[allow(clippy::approx_constant)] static VERTS: &[[f32; 2]] = &{:?};",
        tables.verts
    )
    .unwrap();
    writeln!(out, "static TRIS: &[[u16; 3]] = &{:?};", tables.tris).unwrap();
    write!(
        out,
        "#[allow(clippy::approx_constant)] static WEIGHTS: &[SkinWeights] = &["
    )
    .unwrap();
    for (j, w) in &tables.weights {
        write!(out, "SkinWeights {{ joints: {j:?}, weights: {w:?} }},").unwrap();
    }
    writeln!(out, "];").unwrap();
    writeln!(
        out,
        "#[allow(dead_code, clippy::approx_constant)] static OFFSETS: &[[f32; 2]] = &{:?};",
        tables.offsets
    )
    .unwrap();
    writeln!(
        out,
        "#[allow(dead_code)] static ZERO_OFFSETS: &[[f32; 2]] = &[[0.0, 0.0]; {}];",
        tables.max_zero_verts.max(1)
    )
    .unwrap();
    out.push_str(&sk_defs);
    writeln!(
        out,
        "pub(super) static TILE_MESHES: [Mesh; {}] = [\n    {}\n];",
        tiles.len(),
        default_exprs.join(",\n    ")
    )
    .unwrap();
    writeln!(
        out,
        "pub(super) static BOUND_MESHES: &[BoundMesh] = &[\n    {}\n];",
        bound_exprs.join(",\n    ")
    )
    .unwrap();
    writeln!(
        out,
        "pub(super) static HEAD_PUPPET_LAYERS: &[HeadMesh] = &[\n    {}\n];",
        head_exprs.join(",\n    ")
    )
    .unwrap();

    fs::write(dir.join("cat_puppet.rs"), out).unwrap();
}
