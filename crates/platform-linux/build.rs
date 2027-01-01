//! Translates each WGSL entry point into its own SPIR-V module for Vulkan, and lists the bindings
//! each one uses so pipeline layouts can be built without reflection at run time.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

use effects_render::bake::TargetColorSpace;
use naga::back::{pipeline_constants, spv};
use naga::valid::{Capabilities, ValidationFlags, Validator};
use naga::{AddressSpace, ImageClass, ShaderStage, StorageAccess, TypeInner};

fn main() {
    println!("cargo::rerun-if-changed=../../shaders");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let spirv = out.join("spirv");
    fs::create_dir_all(&spirv).expect("create the SPIR-V folder");

    type Bake = fn(&Path) -> effects_render::bake::Result<Vec<u8>>;
    const GIFTS: &str = "../../assets/art/Gifts.png";
    println!("cargo::rerun-if-changed={GIFTS}");
    let bakers: [(&str, Bake); 5] = [
        ("CozyBox", |cozy_box| {
            effects_render::bake::cozy_box_in(cozy_box, TargetColorSpace::DisplayP3)
        }),
        ("Plow", effects_render::bake::plow),
        ("Snowman", effects_render::bake::snowman),
        ("Tree", |tree| {
            effects_render::bake::tree_over_gifts(tree, GIFTS.as_ref())
        }),
        ("Visitor", effects_render::bake::visitor),
    ];
    for (name, bake) in bakers {
        let art = format!("../../assets/art/{name}.png");
        println!("cargo::rerun-if-changed={art}");
        let pixels = bake(art.as_ref()).unwrap_or_else(|e| panic!("bake {art}: {e}"));
        let packed = effects_render::atlas::compress(&pixels);
        let file = format!("{}.deflate", name.to_ascii_lowercase());
        fs::write(out.join(file), packed).expect("write the art");
    }

    let plow = plow();
    // The same module the Mac and Windows builds translate.
    let wgsl = [
        effects_render::SNOW_WGSL,
        include_str!("../../shaders/tree.wgsl"),
        include_str!("../../shaders/snowman.wgsl"),
        include_str!("../../shaders/shatter.wgsl"),
        include_str!("../../shaders/star-gate.wgsl"),
        include_str!("../../shaders/star-path.wgsl"),
        &plow,
        &effects_render::character::shader(),
        include_str!("../../shaders/granular.wgsl"),
        include_str!("../../shaders/plow-snow.wgsl"),
        include_str!("../../shaders/aurora.wgsl"),
        include_str!("../../shaders/cozy.wgsl"),
        include_str!("../../shaders/water-details.wgsl"),
        include_str!("../../shaders/snow-details.wgsl"),
        include_str!("../../shaders/air.wgsl"),
        include_str!("../../shaders/skein.wgsl"),
    ]
    .join("\n");
    // Kiri's own shader binds other things, so it is a module of its own.
    let modules = [parse(&wgsl), parse(effects_render::cat::model::WGSL)];

    let options = spv::Options {
        lang_version: (1, 3),
        flags: spv::WriterFlags::ADJUST_COORDINATE_SPACE
            | spv::WriterFlags::LABEL_VARYINGS
            | spv::WriterFlags::CLAMP_FRAG_DEPTH,
        ..Default::default()
    };
    let mut table = String::from("pub const ENTRY_POINTS: &[Entry] = &[\n");
    let (mut buffers, mut group) = (0, 0);
    let all = modules
        .iter()
        .flat_map(|(module, info)| module.entry_points.iter().map(move |ep| (module, info, ep)));
    for (module, info, ep) in all {
        let (compact, compact_info) = pipeline_constants::process_overrides(
            module,
            info,
            Some((ep.stage, &ep.name)),
            &naga::back::PipelineConstants::default(),
        )
        .unwrap_or_else(|e| panic!("compact {}: {e}", ep.name));
        let used = compact_info.get_entry_point(0);
        let mut bindings: Vec<(u32, u32, &str)> = compact
            .global_variables
            .iter()
            .filter(|(handle, _)| !used[*handle].is_empty())
            .filter_map(|(_, var)| {
                let b = var.binding?;
                Some((b.group, b.binding, kind(&compact, var)))
            })
            .collect();
        bindings.sort();
        let stored = bindings.iter().filter(|b| b.2.ends_with("Storage"));
        buffers = buffers.max(stored.count());
        group = group.max(ep.workgroup_size.iter().product::<u32>());

        let pipeline = spv::PipelineOptions {
            shader_stage: ep.stage,
            entry_point: ep.name.clone(),
        };
        let mut words = spv::write_vec(&compact, &compact_info, &options, Some(&pipeline))
            .unwrap_or_else(|e| panic!("SPIR-V for {}: {e}", ep.name));
        strip_workgroup_layout(&mut words, &ep.name);
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let file = format!("{}.spv", ep.name);
        fs::write(spirv.join(&file), bytes).unwrap_or_else(|e| panic!("write {file}: {e}"));

        let stage = match ep.stage {
            ShaderStage::Vertex => "Vertex",
            ShaderStage::Fragment => "Fragment",
            ShaderStage::Compute => "Compute",
            other => panic!("{}: no {other:?} stage on Vulkan here", ep.name),
        };
        let listed: String = bindings
            .iter()
            .map(|(group, binding, kind)| {
                format!("Binding {{ group: {group}, binding: {binding}, kind: Kind::{kind} }}, ")
            })
            .collect();
        writeln!(
            table,
            "    Entry {{ name: {:?}, stage: Stage::{stage}, spirv: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/spirv/{file}\")), bindings: &[{listed}] }},",
            ep.name
        )
        .unwrap();
    }
    writeln!(
        table,
        "];
pub const PLOW_SCALE: f32 = {PLOW_SCALE};
/// The most storage buffers one stage uses.
pub const STORAGE_BUFFERS: u32 = {buffers};
/// The most invocations in a workgroup, all of them along X.
pub const WORKGROUP: u32 = {group};"
    )
    .unwrap();
    fs::write(out.join("spirv.rs"), table).expect("write the entry point table");
}

fn parse(wgsl: &str) -> (naga::Module, naga::valid::ModuleInfo) {
    let module =
        naga::front::wgsl::parse_str(wgsl).unwrap_or_else(|e| panic!("{}", e.emit_to_string(wgsl)));
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(wgsl)));
    (module, info)
}

/// Plasma's panel is about as high as the Windows taskbar, and lower than the Mac's Dock, so the
/// snowplow has the size it has on Windows.
const PLOW_SCALE: &str = "0.58";

/// `plow.wgsl` with every part drawn at `PLOW_SCALE`.
fn plow() -> String {
    let mut wgsl = include_str!("../../shaders/plow.wgsl").to_owned();
    let changes = [
        (
            "sprite.pivot + turn * (local - sprite.pivot);",
            format!("(sprite.pivot + turn * (local - sprite.pivot)) * {PLOW_SCALE};"),
        ),
        (
            "fwidth(in.world.y) * 3.0;",
            format!("fwidth(in.world.y) * (3.0 / {PLOW_SCALE});"),
        ),
    ];
    for (from, to) in changes {
        assert_eq!(wgsl.matches(from).count(), 1, "plow.wgsl: {from}");
        wgsl = wgsl.replace(from, &to);
    }
    wgsl
}

fn kind(module: &naga::Module, var: &naga::GlobalVariable) -> &'static str {
    match (&module.types[var.ty].inner, var.space) {
        (TypeInner::Sampler { .. }, _) => "Sampler",
        (
            TypeInner::Image {
                class: ImageClass::Storage { .. },
                ..
            },
            _,
        ) => "StorageImage",
        (TypeInner::Image { .. }, _) => "SampledImage",
        (_, AddressSpace::Uniform) => "Uniform",
        (_, AddressSpace::Storage { access }) if access.contains(StorageAccess::STORE) => "Storage",
        (_, AddressSpace::Storage { .. }) => "ReadOnlyStorage",
        (ty, space) => panic!("{:?}: no binding kind for {ty:?} in {space:?}", var.name),
    }
}

/// Vulkan forbids explicit layout on types in workgroup memory, which naga emits anyway. Drops
/// `Offset` and `ArrayStride` from types only workgroup variables reach; a type buffers share
/// would need its own copy, so that stops the build instead.
fn strip_workgroup_layout(words: &mut Vec<u32>, name: &str) {
    const ARRAY: u32 = 28;
    const RUNTIME_ARRAY: u32 = 29;
    const STRUCT: u32 = 30;
    const POINTER: u32 = 32;
    const DECORATE: u32 = 71;
    const MEMBER_DECORATE: u32 = 72;
    const ARRAY_STRIDE: u32 = 6;
    const OFFSET: u32 = 35;
    const WORKGROUP: u32 = 4;

    let mut at = 5;
    let mut instructions = Vec::new();
    while at < words.len() {
        let count = (words[at] >> 16) as usize;
        assert!(count > 0, "{name}: malformed SPIR-V");
        instructions.push(at..at + count);
        at += count;
    }
    let op = |i: &std::ops::Range<usize>| words[i.start] & 0xffff;
    let mut children: std::collections::HashMap<u32, Vec<u32>> = Default::default();
    let (mut shared, mut private) = (Vec::new(), Vec::new());
    for i in &instructions {
        let w = &words[i.clone()];
        match op(i) {
            ARRAY | RUNTIME_ARRAY => {
                children.insert(w[1], vec![w[2]]);
            }
            STRUCT => {
                children.insert(w[1], w[2..].to_vec());
            }
            POINTER if w[2] == WORKGROUP => private.push(w[3]),
            POINTER => shared.push(w[3]),
            _ => {}
        }
    }
    let reach = |mut todo: Vec<u32>| {
        let mut seen = BTreeSet::new();
        while let Some(id) = todo.pop() {
            if seen.insert(id) {
                todo.extend(children.get(&id).into_iter().flatten());
            }
        }
        seen
    };
    let (shared, private) = (reach(shared), reach(private));
    let strip: BTreeSet<u32> = private.difference(&shared).copied().collect();
    let laid_out = |i: &std::ops::Range<usize>| {
        let w = &words[i.clone()];
        match op(i) {
            DECORATE => w[2] == ARRAY_STRIDE && private.contains(&w[1]),
            MEMBER_DECORATE => w[3] == OFFSET && private.contains(&w[1]),
            _ => false,
        }
    };
    for i in instructions.iter().filter(|i| laid_out(i)) {
        assert!(
            strip.contains(&words[i.start + 1]),
            "{name}: a laid-out type is in workgroup memory and in a buffer"
        );
    }
    let kept: Vec<u32> = words[..5]
        .iter()
        .copied()
        .chain(
            instructions
                .iter()
                .filter(|i| !laid_out(i))
                .flat_map(|i| words[i.clone()].to_vec()),
        )
        .collect();
    *words = kept;
}
