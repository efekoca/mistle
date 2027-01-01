//! Translates every WGSL entry point to a standalone SM 5.0 HLSL shader, precompiles each
//! entry point to DXBC on Windows hosts targeting Windows, and emits a Rust reflection table
//! of entry points and their register bindings.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

use effects_render::bake::{self, TargetColorSpace};
use naga::back::{hlsl, pipeline_constants};
use naga::valid::{Capabilities, ValidationFlags, Validator};
use naga::{AddressSpace, ImageClass, ResourceBinding, ShaderStage, StorageAccess, TypeInner};

#[derive(Clone, Copy, PartialEq, Eq)]
enum RegisterClass {
    Cbv,
    Srv,
    Uav,
    Sampler,
}

impl RegisterClass {
    fn variant(self) -> &'static str {
        match self {
            Self::Cbv => "RegisterClass::Cbv",
            Self::Srv => "RegisterClass::Srv",
            Self::Uav => "RegisterClass::Uav",
            Self::Sampler => "RegisterClass::Sampler",
        }
    }
}

struct BindingRecord {
    group: u32,
    binding: u32,
    class: RegisterClass,
    register: u32,
}

struct EntryRecord {
    wgsl_name: String,
    stage: ShaderStage,
    hlsl_name: String,
    file_name: String,
    dxbc_file: Option<String>,
    bindings: Vec<BindingRecord>,
}

fn main() {
    println!("cargo::rerun-if-changed=../../shaders");
    println!("cargo::rerun-if-changed=../../assets/art/flakes.svg");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let art = root.join("assets").join("art");
    decode_tray_icons(&out, &art);
    let write_atlas = |name: &str, pixels: &[u8]| {
        fs::write(
            out.join(format!("{name}.deflate")),
            effects_render::atlas::compress(pixels),
        )
        .unwrap_or_else(|e| panic!("write {name}.deflate: {e}"));
    };
    write_atlas("flakes", &effects_render::flake_atlas::bake());

    type Baker = fn(&Path, TargetColorSpace) -> bake::Result<Vec<u8>>;
    let sheets: [(&str, &str, Baker); 5] = [
        ("CozyBox.png", "cozybox", bake::cozy_box_in),
        ("Tree.png", "tree", bake::tree_in),
        ("Plow.png", "plow", bake::plow_in),
        ("Visitor.png", "visitor", bake::visitor_in),
        ("Snowman.png", "snowman", bake::snowman_in),
    ];
    for (file, stem, bake_sheet) in sheets {
        println!("cargo::rerun-if-changed=../../assets/art/{file}");
        let pixels = bake_sheet(&art.join(file), TargetColorSpace::Srgb)
            .unwrap_or_else(|e| panic!("bake {stem}: {e}"));
        assert_premultiplied(stem, &pixels);
        write_atlas(stem, &pixels);
    }

    let gifts = bake_gifts(&art);
    assert_premultiplied("gifts", &gifts);
    write_atlas("gifts", &gifts);

    println!("cargo::rerun-if-changed=../../assets/art/baked/star-fir.deflate");
    let star_fir_deflated =
        fs::read(art.join("baked").join("star-fir.deflate")).expect("read baked/star-fir.deflate");
    let [star_w, star_h] = effects_render::atlas::STAR_FIR_SIZE;
    let mut star_fir = effects_render::atlas::decompress(&star_fir_deflated, star_w * star_h * 4);
    bake::premultiplied_bgra_p3_to_srgb(&mut star_fir);
    assert_premultiplied("star-fir", &star_fir);
    write_atlas("star-fir", &star_fir);

    let shader_dir = out.join("shaders");
    fs::create_dir_all(&shader_dir).expect("create shader output dir");

    let target_is_windows = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let fxc_compiler = if target_is_windows {
        fxc::Compiler::load()
    } else {
        None
    };
    let dxbc_dir = out.join("dxbc");
    if fxc_compiler.is_some() {
        fs::create_dir_all(&dxbc_dir).expect("create dxbc output dir");
    }

    let (module, info) = parse(&build_srgb_wgsl());
    let plow_scratch = struct_span(&module, "PlowScratch");
    let params_bytes = struct_span(&module, "Params");
    assert_eq!(
        params_bytes as usize,
        size_of::<effects_render::Params>(),
        "WGSL Params layout differs from effects_render::Params"
    );
    // Kiri's own shader binds other things, so it is a module of its own.
    let kiri = parse(&build_srgb_kiri());

    let mut entries = Vec::new();
    let all = [(&module, &info), (&kiri.0, &kiri.1)];
    let all = all
        .into_iter()
        .flat_map(|(module, info)| module.entry_points.iter().map(move |ep| (module, info, ep)));
    for (module, info, ep) in all {
        let (compacted, compacted_info) = pipeline_constants::process_overrides(
            module,
            info,
            Some((ep.stage, &ep.name)),
            &naga::back::PipelineConstants::default(),
        )
        .unwrap_or_else(|e| panic!("compact {}: {e}", ep.name));

        let ep_info = compacted_info.get_entry_point(0);
        let mut used: Vec<(ResourceBinding, RegisterClass)> = compacted
            .global_variables
            .iter()
            .filter_map(|(handle, var)| {
                let binding = var.binding?;
                if ep_info[handle].is_empty() {
                    return None;
                }
                let class = classify_global(&compacted, var);
                Some((binding, class))
            })
            .collect();
        used.sort_by_key(|(b, _)| (b.group, b.binding));

        let mut next = [0u32; 4];
        let mut binding_map = hlsl::BindingMap::new();
        let mut sampler_groups = BTreeSet::new();
        let mut bindings = Vec::with_capacity(used.len());
        for (res, class) in used {
            let slot = match class {
                RegisterClass::Cbv => &mut next[0],
                RegisterClass::Srv => &mut next[1],
                RegisterClass::Uav => &mut next[2],
                RegisterClass::Sampler => {
                    sampler_groups.insert(res.group);
                    &mut next[3]
                }
            };
            let register = *slot;
            *slot += 1;
            binding_map.insert(
                res,
                hlsl::BindTarget {
                    space: 0,
                    register,
                    ..Default::default()
                },
            );
            bindings.push(BindingRecord {
                group: res.group,
                binding: res.binding,
                class,
                register,
            });
        }

        // Naga's HLSL writer always routes samplers through D3D12 sampler index buffers;
        // provide dummy targets so `fake_missing_bindings: false` succeeds, then lower to SM 5.0.
        let sampler_buffer_binding_map = sampler_groups
            .into_iter()
            .enumerate()
            .map(|(idx, group)| {
                (
                    hlsl::SamplerIndexBufferKey { group },
                    hlsl::BindTarget {
                        space: 0,
                        register: idx as u32,
                        ..Default::default()
                    },
                )
            })
            .collect();

        let options = hlsl::Options {
            shader_model: hlsl::ShaderModel::V5_0,
            binding_map,
            fake_missing_bindings: false,
            sampler_buffer_binding_map,
            force_loop_bounding: false,
            ..Default::default()
        };
        let pipeline_options = hlsl::PipelineOptions {
            entry_point: Some((ep.stage, ep.name.clone())),
            multisampled: false,
        };

        let mut raw = String::new();
        let reflection = hlsl::Writer::new(&mut raw, &options, &pipeline_options)
            .write(&compacted, &compacted_info, None)
            .unwrap_or_else(|e| panic!("HLSL translation failed for {}: {e}", ep.name));

        let hlsl_name = reflection
            .entry_point_names
            .into_iter()
            .next()
            .expect("single entry point")
            .unwrap_or_else(|e| panic!("missing binding in {}: {e}", ep.name));

        let expected_samplers = bindings
            .iter()
            .filter(|b| b.class == RegisterClass::Sampler)
            .count();
        let source = lower_sm5_samplers(&raw, expected_samplers, &ep.name);

        let file_name = format!("{}.hlsl", ep.name);
        fs::write(shader_dir.join(&file_name), &source)
            .unwrap_or_else(|e| panic!("write {file_name}: {e}"));

        let dxbc_file = fxc_compiler.as_ref().map(|compiler| {
            let profile = stage_profile(ep.stage, &ep.name);
            let bytecode = compiler
                .compile(&ep.name, &hlsl_name, profile, &source)
                .unwrap_or_else(|e| {
                    panic!(
                        "build-time FXC compilation failed for {} ({profile}): {e}",
                        ep.name
                    )
                });
            let dxbc_name = format!("{}.dxbc", ep.name);
            fs::write(dxbc_dir.join(&dxbc_name), &bytecode)
                .unwrap_or_else(|e| panic!("write {dxbc_name}: {e}"));
            dxbc_name
        });

        entries.push(EntryRecord {
            wgsl_name: ep.name.clone(),
            stage: ep.stage,
            hlsl_name,
            file_name,
            dxbc_file,
            bindings,
        });
    }

    let mut table = String::new();
    writeln!(
        table,
        "pub const PLOW_SCRATCH_BYTES: usize = {plow_scratch};"
    )
    .unwrap();
    writeln!(
        table,
        "pub const PARAMS_WGSL_BYTES: usize = {params_bytes};"
    )
    .unwrap();
    writeln!(table, "pub const ENTRY_POINTS: &[EntryPoint] = &[").unwrap();
    for entry in &entries {
        let stage = match entry.stage {
            ShaderStage::Compute => "Stage::Compute",
            ShaderStage::Vertex => "Stage::Vertex",
            ShaderStage::Fragment => "Stage::Fragment",
            other => panic!("unsupported shader stage {other:?} for {}", entry.wgsl_name),
        };
        writeln!(table, "    EntryPoint {{").unwrap();
        writeln!(table, "        wgsl_name: {:?},", entry.wgsl_name).unwrap();
        writeln!(table, "        stage: {stage},").unwrap();
        writeln!(table, "        hlsl_name: {:?},", entry.hlsl_name).unwrap();
        writeln!(
            table,
            "        source: include_str!(concat!(env!(\"OUT_DIR\"), \"/shaders/{}\")),",
            entry.file_name
        )
        .unwrap();
        if let Some(dxbc_file) = &entry.dxbc_file {
            writeln!(
                table,
                "        precompiled: Some(include_bytes!(concat!(env!(\"OUT_DIR\"), \"/dxbc/{dxbc_file}\"))),",
            )
            .unwrap();
        } else {
            writeln!(table, "        precompiled: None,").unwrap();
        }
        writeln!(table, "        bindings: &[").unwrap();
        for b in &entry.bindings {
            writeln!(
                table,
                "            Binding {{ group: {}, binding: {}, class: {}, register: {} }},",
                b.group,
                b.binding,
                b.class.variant(),
                b.register
            )
            .unwrap();
        }
        writeln!(table, "        ],").unwrap();
        writeln!(table, "    }},").unwrap();
    }
    writeln!(table, "];").unwrap();

    fs::write(out.join("shaders.rs"), table).expect("write shaders.rs");
}

fn assert_premultiplied(name: &str, pixels: &[u8]) {
    assert_eq!(
        pixels.len() % 4,
        0,
        "{name} byte length is not a multiple of 4"
    );
    for (idx, px) in pixels.chunks_exact(4).enumerate() {
        let a = px[3];
        assert!(
            px[0] <= a && px[1] <= a && px[2] <= a,
            "non-premultiplied pixel {idx} in {name}: BGRA={px:?}"
        );
    }
}

fn format_wgsl_f32(v: f64) -> String {
    let f = v as f32;
    let f = if f == 0.0 { 0.0 } else { f };
    format!("{f:?}")
}

fn format_wgsl_vec3(rgb: [f64; 3]) -> String {
    format!(
        "vec3f({}, {}, {})",
        format_wgsl_f32(rgb[0]),
        format_wgsl_f32(rgb[1]),
        format_wgsl_f32(rgb[2]),
    )
}

fn replace_exact(
    src: &str,
    needle: &str,
    replacement: &str,
    expected_count: usize,
    label: &str,
) -> String {
    let actual = src.matches(needle).count();
    assert_eq!(
        actual, expected_count,
        "expected {expected_count} occurrence(s) of `{needle}` in {label}, found {actual}"
    );
    assert_ne!(
        needle, replacement,
        "replacement left `{needle}` unchanged in {label}"
    );
    src.replace(needle, replacement)
}

fn replace_vec3_exact(
    src: &str,
    needle: &str,
    replacement: [f64; 3],
    expected_count: usize,
    label: &str,
) -> String {
    let actual = src.matches(needle).count();
    assert_eq!(
        actual, expected_count,
        "expected {expected_count} occurrence(s) of `{needle}` in {label}, found {actual}"
    );
    let formatted = format_wgsl_vec3(replacement);
    assert_ne!(
        needle, formatted,
        "Display P3 -> sRGB conversion left `{needle}` unchanged in {label}"
    );
    src.replace(needle, &formatted)
}

fn convert_linear_vec3s(
    mut src: String,
    literals: &[(&str, [f64; 3], usize)],
    label: &str,
) -> (String, usize) {
    let mut count = 0;
    for &(needle, rgb, expected) in literals {
        src = replace_vec3_exact(
            &src,
            needle,
            bake::p3_linear_to_srgb_linear(rgb),
            expected,
            label,
        );
        count += expected;
    }
    (src, count)
}

fn convert_encoded_vec3s(
    mut src: String,
    literals: &[(&str, [f64; 3], usize)],
    label: &str,
) -> (String, usize) {
    let mut count = 0;
    for &(needle, rgb, expected) in literals {
        src = replace_vec3_exact(
            &src,
            needle,
            bake::p3_encoded_to_srgb_encoded(rgb),
            expected,
            label,
        );
        count += expected;
    }
    (src, count)
}

fn convert_hex_colors(src: &str, expected_count: usize, label: &str) -> (String, usize) {
    assert!(
        !src.contains("0X"),
        "unexpected uppercase 0X hex prefix in {label}"
    );
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut cursor = 0usize;
    let mut count = 0usize;
    let mut originals = Vec::with_capacity(expected_count);

    while let Some(rel) = src[cursor..].find("0x") {
        let start = cursor + rel;
        if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
            out.push_str(&src[cursor..start + 2]);
            cursor = start + 2;
            continue;
        }
        out.push_str(&src[cursor..start]);
        let digits_start = start + 2;
        let digits_end = digits_start
            + bytes[digits_start..]
                .iter()
                .take_while(|b| b.is_ascii_hexdigit())
                .count();
        let digits = &src[digits_start..digits_end];
        assert_eq!(
            digits.len(),
            6,
            "expected 6-digit RGB hex color literal in {label}, found `0x{digits}`"
        );
        let has_u = bytes.get(digits_end) == Some(&b'u');
        let literal_end = digits_end + usize::from(has_u);
        if let Some(&next) = bytes.get(literal_end) {
            assert!(
                !(next.is_ascii_alphanumeric() || next == b'_'),
                "unexpected trailing character {:?} after `{}` in {label}",
                next as char,
                &src[start..literal_end]
            );
        }

        let hex = u32::from_str_radix(digits, 16)
            .unwrap_or_else(|e| panic!("invalid hex color `0x{digits}` in {label}: {e}"));
        let rgb = [
            f64::from((hex >> 16) & 0xff) / 255.0,
            f64::from((hex >> 8) & 0xff) / 255.0,
            f64::from(hex & 0xff) / 255.0,
        ];
        let [sr, sg, sb] = bake::p3_encoded_to_srgb_encoded(rgb);
        let converted = (((sr * 255.0).round() as u32) << 16)
            | (((sg * 255.0).round() as u32) << 8)
            | ((sb * 255.0).round() as u32);
        assert_ne!(
            converted, hex,
            "hex color `0x{digits}` in {label} was unchanged by P3 -> sRGB conversion"
        );
        originals.push(src[start..literal_end].to_owned());
        if has_u {
            let _ = write!(out, "0x{converted:06x}u");
        } else {
            let _ = write!(out, "0x{converted:06x}");
        }
        count += 1;
        cursor = literal_end;
    }
    out.push_str(&src[cursor..]);

    assert_eq!(
        count, expected_count,
        "expected {expected_count} hex color literals in {label}, converted {count}"
    );
    assert_eq!(
        out.matches("0x").count(),
        expected_count,
        "unconverted hex literal count mismatch in {label}"
    );
    for orig in &originals {
        assert!(
            !out.contains(orig.as_str()),
            "original Display P3 hex literal `{orig}` still present after converting {label}"
        );
    }
    (out, count)
}

fn parse(wgsl: &str) -> (naga::Module, naga::valid::ModuleInfo) {
    let module =
        naga::front::wgsl::parse_str(wgsl).unwrap_or_else(|e| panic!("{}", e.emit_to_string(wgsl)));
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(wgsl)));
    (module, info)
}

/// Kiri's light is worked out in sRGB, so her colours only have to stay there.
fn build_srgb_kiri() -> String {
    let wgsl = replace_exact(
        effects_render::cat::model::WGSL,
        "let c = vec3f(
        0.82246197 * s.r + 0.17753803 * s.g,
        0.0331942 * s.r + 0.9668058 * s.g,
        0.01708263 * s.r + 0.07239744 * s.g + 0.91051993 * s.b,
    );",
        "let c = s;",
        1,
        "kiri.wgsl",
    );
    // The light around the flake, and the shade on the ball in her lap.
    convert_encoded_vec3s(
        wgsl,
        &[
            (
                "vec3f(0.08627451, 0.54901961, 0.93333333)",
                [0.08627451, 0.54901961, 0.93333333],
                1,
            ),
            (
                "vec3f(0.11372549, 0.18823529, 0.31372549)",
                [0.11372549, 0.18823529, 0.31372549],
                1,
            ),
        ],
        "kiri.wgsl",
    )
    .0
}

/// Concatenates the shared WGSL sources after converting every non-white Display P3 color
/// constant to sRGB so Windows's sRGB DirectComposition swap chains match macOS Display P3.
fn build_srgb_wgsl() -> String {
    let mut converted_total = 0usize;

    let (snow, n) = convert_linear_vec3s(
        effects_render::SNOW_WGSL.to_owned(),
        &[
            ("vec3f(0.74, 0.82, 0.95)", [0.74, 0.82, 0.95], 1), // SKY
            ("vec3f(0.02, 0.03, 0.06)", [0.02, 0.03, 0.06], 1), // SHADE
            ("vec3f(0.38, 0.54, 0.76)", [0.38, 0.54, 0.76], 1), // track imprint tint
            ("vec3f(0.55, 0.67, 0.84)", [0.55, 0.67, 0.84], 1), // ball waist shadow
        ],
        "snow.wgsl",
    );
    converted_total += n;
    let (snow, n) = convert_encoded_vec3s(
        snow,
        &[("vec3f(0.941, 0.973, 1.0)", [0.941, 0.973, 1.0], 1)], // crystal_flake_tint
        "snow.wgsl",
    );
    converted_total += n;

    let (shatter, n) = convert_linear_vec3s(
        include_str!("../../shaders/shatter.wgsl").to_owned(),
        &[("vec3f(0.31, 0.43, 0.57)", [0.31, 0.43, 0.57], 1)], // cracks
        "shatter.wgsl",
    );
    converted_total += n;

    let (star_gate, n) = convert_hex_colors(
        include_str!("../../shaders/star-gate.wgsl"),
        37,
        "star-gate.wgsl",
    );
    converted_total += n;

    let (star_path, n) = convert_hex_colors(
        include_str!("../../shaders/star-path.wgsl"),
        6,
        "star-path.wgsl",
    );
    converted_total += n;

    // `cat_snow` subtracts `vec3f(0.40, 0.22, 0.04)` from white (encoded P3 shadow = 1 - delta).
    let cat_shadow_srgb = bake::p3_encoded_to_srgb_encoded([1.0 - 0.40, 1.0 - 0.22, 1.0 - 0.04]);
    let cat_shadow_delta = [
        1.0 - cat_shadow_srgb[0],
        1.0 - cat_shadow_srgb[1],
        1.0 - cat_shadow_srgb[2],
    ];
    let character = replace_vec3_exact(
        &effects_render::character::shader(),
        "vec3f(0.40, 0.22, 0.04)",
        cat_shadow_delta,
        1,
        "visitor.wgsl",
    );
    converted_total += 1;

    let (plow_snow, n) = convert_linear_vec3s(
        include_str!("../../shaders/plow-snow.wgsl").to_owned(),
        &[("vec3f(0.60, 0.75, 0.93)", [0.60, 0.75, 0.93], 1)],
        "plow-snow.wgsl",
    );
    converted_total += n;

    let (aurora, n) = convert_encoded_vec3s(
        include_str!("../../shaders/aurora.wgsl").to_owned(),
        &[
            ("vec3f(1.0, 0.82, 0.50)", [1.0, 0.82, 0.50], 1),
            ("vec3f(1.0, 0.95, 0.73)", [1.0, 0.95, 0.73], 1),
            ("vec3f(1.0, 0.99, 0.90)", [1.0, 0.99, 0.90], 1),
            ("vec3f(0.64, 1.0, 0.84)", [0.64, 1.0, 0.84], 1),
            ("vec3f(0.40, 1.0, 0.68)", [0.40, 1.0, 0.68], 1),
            ("vec3f(0.38, 0.78, 1.0)", [0.38, 0.78, 1.0], 1),
        ],
        "aurora.wgsl",
    );
    converted_total += n;

    let (cozy, n) = convert_encoded_vec3s(
        include_str!("../../shaders/cozy.wgsl").to_owned(),
        &[
            ("vec3f(0.88, 0.94, 1.0)", [0.88, 0.94, 1.0], 1),
            ("vec3f(1.0, 0.67, 0.31)", [1.0, 0.67, 0.31], 1),
            ("vec3f(1.0, 0.92, 0.64)", [1.0, 0.92, 0.64], 1),
            ("vec3f(1.0, 0.74, 0.36)", [1.0, 0.74, 0.36], 1),
            ("vec3f(1.0, 0.95, 0.73)", [1.0, 0.95, 0.73], 1),
        ],
        "cozy.wgsl",
    );
    converted_total += n;

    let (air, n) = convert_encoded_vec3s(
        include_str!("../../shaders/air.wgsl").to_owned(),
        &[
            ("vec3f(0.66, 0.84, 1.0)", [0.66, 0.84, 1.0], 1),
            ("vec3f(0.96, 0.985, 1.0)", [0.96, 0.985, 1.0], 1),
            ("vec3f(0.74, 0.82, 1.0)", [0.74, 0.82, 1.0], 2),
            ("vec3f(0.84, 0.92, 1.0)", [0.84, 0.92, 1.0], 1),
            ("vec3f(1.0, 0.97, 0.90)", [1.0, 0.97, 0.90], 1),
        ],
        "air.wgsl",
    );
    converted_total += n;

    let (skein, n) = convert_encoded_vec3s(
        include_str!("../../shaders/skein.wgsl").to_owned(),
        &[
            ("vec3f(0.06, 0.09, 0.16)", [0.06, 0.09, 0.16], 1),
            ("vec3f(0.86, 0.91, 0.97)", [0.86, 0.91, 0.97], 1),
        ],
        "skein.wgsl",
    );
    converted_total += n;

    let (water_details, n) = convert_encoded_vec3s(
        include_str!("../../shaders/water-details.wgsl").to_owned(),
        &[
            ("vec3f(1.0, 0.88, 0.54)", [1.0, 0.88, 0.54], 1),
            ("vec3f(0.70, 0.89, 1.0)", [0.70, 0.89, 1.0], 1),
        ],
        "water-details.wgsl",
    );
    converted_total += n;

    let (snow_details, n) = convert_encoded_vec3s(
        include_str!("../../shaders/snow-details.wgsl").to_owned(),
        &[
            ("vec3f(0.62, 0.82, 1.0)", [0.62, 0.82, 1.0], 1),
            ("vec3f(0.89, 0.96, 1.0)", [0.89, 0.96, 1.0], 1),
            ("vec3f(1.0, 0.81, 0.20)", [1.0, 0.81, 0.20], 1),
            ("vec3f(1.0, 0.97, 0.55)", [1.0, 0.97, 0.55], 1),
            ("vec3f(0.90, 0.97, 1.0)", [0.90, 0.97, 1.0], 1),
        ],
        "snow-details.wgsl",
    );
    converted_total += n;

    // Windows 11's 48 pt taskbar is shorter than macOS's Dock; scale the snowplow to 0.58×
    // (matching `scene::plow::SCALE`: ~93×46 pt nominal, ~95×51 pt swept w/ beacon, ~1.06×
    // taskbar height) while keeping atlas coordinates unscaled and AA filter width exact.
    const WIN_PLOW_SCALE: &str = "0.58";
    let plow = replace_exact(
        include_str!("../../shaders/plow.wgsl"),
        "let world = sprite.origin + sprite.pivot + turn * (local - sprite.pivot);",
        &format!(
            "let world = sprite.origin + (sprite.pivot + turn * (local - sprite.pivot)) * {WIN_PLOW_SCALE};"
        ),
        1,
        "plow.wgsl",
    );
    let plow = replace_exact(
        &plow,
        "let pixel = fwidth(in.world.y) * 3.0;",
        &format!("let pixel = fwidth(in.world.y) * (3.0 / {WIN_PLOW_SCALE});"),
        1,
        "plow.wgsl",
    );

    assert_eq!(
        converted_total, 77,
        "expected 77 converted Display P3 WGSL color constants, got {converted_total}"
    );

    [
        snow.as_str(),
        include_str!("../../shaders/tree.wgsl"),
        include_str!("../../shaders/snowman.wgsl"),
        shatter.as_str(),
        star_gate.as_str(),
        star_path.as_str(),
        plow.as_str(),
        character.as_str(),
        include_str!("../../shaders/granular.wgsl"),
        plow_snow.as_str(),
        aurora.as_str(),
        cozy.as_str(),
        air.as_str(),
        water_details.as_str(),
        snow_details.as_str(),
        skein.as_str(),
    ]
    .join("\n")
}

fn struct_span(module: &naga::Module, name: &str) -> u32 {
    module
        .types
        .iter()
        .find_map(|(_, ty)| match &ty.inner {
            TypeInner::Struct { span, .. } if ty.name.as_deref() == Some(name) => Some(*span),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{name} struct layout missing"))
}

fn classify_global(module: &naga::Module, var: &naga::GlobalVariable) -> RegisterClass {
    match var.space {
        AddressSpace::Uniform => RegisterClass::Cbv,
        AddressSpace::Storage { access } => {
            if access.contains(StorageAccess::STORE) {
                RegisterClass::Uav
            } else {
                RegisterClass::Srv
            }
        }
        AddressSpace::Handle => match module.types[var.ty].inner {
            TypeInner::Sampler { .. } => RegisterClass::Sampler,
            TypeInner::Image {
                class: ImageClass::Storage { .. },
                ..
            } => RegisterClass::Uav,
            TypeInner::Image { .. } => RegisterClass::Srv,
            ref other => panic!("unexpected handle global type {other:?}"),
        },
        other => panic!("unexpected bound global address space {other:?}"),
    }
}

/// Naga 31 emits D3D12 sampler heaps and register spaces for every sampler, which FXC rejects
/// under SM 5.0. Rewrite static sampler declarations into direct SM 5.0 `register(sN)` bindings.
fn lower_sm5_samplers(hlsl: &str, expected_samplers: usize, ep_name: &str) -> String {
    let mut out = String::with_capacity(hlsl.len());
    let mut rewritten = 0usize;

    for line in hlsl.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with("SamplerState nagaSamplerHeap[")
            || trimmed.starts_with("SamplerComparisonState nagaComparisonSamplerHeap[")
            || (trimmed.starts_with("StructuredBuffer<uint> nagaGroup")
                && trimmed.contains("SamplerIndexArray"))
        {
            continue;
        }
        if let Some(direct) = rewrite_static_sampler(trimmed) {
            out.push_str(&direct);
            out.push('\n');
            rewritten += 1;
            continue;
        }
        out.push_str(line);
    }

    assert_eq!(
        rewritten, expected_samplers,
        "sampler lowering mismatch in {ep_name}: expected {expected_samplers}, rewrote {rewritten}"
    );
    assert!(
        !out.contains("nagaSamplerHeap")
            && !out.contains("nagaComparisonSamplerHeap")
            && !out.contains("SamplerIndexArray"),
        "residual D3D12 sampler heap syntax in {ep_name}"
    );
    assert!(
        !out.contains(", space"),
        "SM 5.1 register space syntax leaked into {ep_name}"
    );
    out
}

fn rewrite_static_sampler(trimmed: &str) -> Option<String> {
    let (ty, heap, rest) = if let Some(r) = trimmed.strip_prefix("static const SamplerState ") {
        ("SamplerState", "nagaSamplerHeap[", r)
    } else {
        let r = trimmed.strip_prefix("static const SamplerComparisonState ")?;
        ("SamplerComparisonState", "nagaComparisonSamplerHeap[", r)
    };
    let (name, rhs) = rest.split_once(" = ")?;
    let inner = rhs.strip_prefix(heap)?.strip_suffix("]];")?;
    let (_, idx) = inner.split_once('[')?;
    let register: u32 = idx.parse().ok()?;
    Some(format!("{ty} {name} : register(s{register});"))
}

fn bake_gifts(art: &Path) -> Vec<u8> {
    println!("cargo::rerun-if-changed=../../assets/art/Gifts.png");
    let path = art.join("Gifts.png");
    let file = fs::File::open(&path).unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .unwrap_or_else(|e| panic!("decode {}: {e}", path.display()));
    let buf_len = reader
        .output_buffer_size()
        .unwrap_or_else(|| panic!("buffer size for {}", path.display()));
    let mut buf = vec![0u8; buf_len];
    let info = reader
        .next_frame(&mut buf)
        .unwrap_or_else(|e| panic!("frame {}: {e}", path.display()));
    assert_eq!(info.color_type, png::ColorType::Rgba, "Gifts.png");
    assert_eq!(info.bit_depth, png::BitDepth::Eight, "Gifts.png");
    assert_eq!((info.width, info.height), (324, 132), "Gifts.png");
    buf.truncate(info.buffer_size());
    assert_eq!(buf.len(), 324 * 132 * 4, "Gifts.png byte length");
    for px in buf.chunks_exact_mut(4) {
        let [r, g, b, a] = [px[0], px[1], px[2], px[3]];
        let premul = |c: u8| ((u32::from(c) * u32::from(a) + 127) / 255) as u8;
        px[0] = premul(b);
        px[1] = premul(g);
        px[2] = premul(r);
        px[3] = a;
    }
    buf
}

fn decode_tray_icons(out: &Path, art: &Path) {
    println!("cargo::rerun-if-changed=../../assets/art/brand/menubar");
    let src_dir = art.join("brand").join("menubar");
    let dst_dir = out.join("tray");
    fs::create_dir_all(&dst_dir).expect("create tray output dir");

    for (src_name, dst_name, expected) in [
        ("glyph@1x.png", "glyph-1x.bgra", 18u32),
        ("glyph@2x.png", "glyph-2x.bgra", 36),
        ("glyph@3x.png", "glyph-3x.bgra", 54),
        ("glyph-paused-dim@1x.png", "glyph-paused-1x.bgra", 18),
        ("glyph-paused-dim@2x.png", "glyph-paused-2x.bgra", 36),
        ("glyph-paused-dim@3x.png", "glyph-paused-3x.bgra", 54),
    ] {
        let path = src_dir.join(src_name);
        let file = fs::File::open(&path).unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
        let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .unwrap_or_else(|e| panic!("decode {}: {e}", path.display()));
        let buf_len = reader
            .output_buffer_size()
            .unwrap_or_else(|| panic!("buffer size for {}", path.display()));
        let mut buf = vec![0u8; buf_len];
        let info = reader
            .next_frame(&mut buf)
            .unwrap_or_else(|e| panic!("frame {}: {e}", path.display()));
        assert_eq!(info.color_type, png::ColorType::Rgba, "{src_name}");
        assert_eq!(info.bit_depth, png::BitDepth::Eight, "{src_name}");
        assert_eq!(
            (info.width, info.height),
            (expected, expected),
            "{src_name}"
        );
        let pixels = &mut buf[..info.buffer_size()];
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        fs::write(dst_dir.join(dst_name), pixels)
            .unwrap_or_else(|e| panic!("write {dst_name}: {e}"));
    }
}

fn stage_profile(stage: ShaderStage, wgsl_name: &str) -> &'static str {
    match stage {
        ShaderStage::Compute => "cs_5_0",
        ShaderStage::Vertex => "vs_5_0",
        ShaderStage::Fragment => "ps_5_0",
        other => panic!("unsupported shader stage {other:?} for {wgsl_name}"),
    }
}

#[cfg(windows)]
mod fxc {
    use std::ffi::{CString, c_char, c_void};
    use std::ptr;

    /// Matches `D3DCOMPILE_OPTIMIZATION_LEVEL3` (`1 << 15`) in `d3dcompiler.h` and `shaders.rs`.
    const D3DCOMPILE_OPTIMIZATION_LEVEL3: u32 = 1 << 15;

    type FarProc = unsafe extern "system" fn() -> isize;
    type D3dCompileFn = unsafe extern "system" fn(
        p_src_data: *const c_void,
        src_data_size: usize,
        p_source_name: *const c_char,
        p_defines: *const c_void,
        p_include: *mut c_void,
        p_entrypoint: *const c_char,
        p_target: *const c_char,
        flags1: u32,
        flags2: u32,
        pp_code: *mut *mut RawBlob,
        pp_error_msgs: *mut *mut RawBlob,
    ) -> i32;

    /// Raw COM layout of Win32 `ID3DBlob` / `ID3D10Blob`.
    #[repr(C)]
    struct RawBlob {
        vtbl: *const RawBlobVtbl,
    }

    #[repr(C)]
    struct RawBlobVtbl {
        _query_interface:
            unsafe extern "system" fn(*mut RawBlob, *const c_void, *mut *mut c_void) -> i32,
        _add_ref: unsafe extern "system" fn(*mut RawBlob) -> u32,
        release: unsafe extern "system" fn(*mut RawBlob) -> u32,
        get_buffer_pointer: unsafe extern "system" fn(*mut RawBlob) -> *mut c_void,
        get_buffer_size: unsafe extern "system" fn(*mut RawBlob) -> usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const c_char) -> *mut c_void;
        fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> Option<FarProc>;
    }

    struct Blob(*mut RawBlob);

    impl Blob {
        fn as_bytes(&self) -> &[u8] {
            if self.0.is_null() {
                return &[];
            }
            // SAFETY: `self.0` is an owned non-null `ID3DBlob` COM object returned by
            // `D3DCompile`; its vtable and buffer stay valid until `Release` in `Drop`.
            unsafe {
                let vtbl = (*self.0).vtbl;
                let len = ((*vtbl).get_buffer_size)(self.0);
                if len == 0 {
                    return &[];
                }
                let ptr = ((*vtbl).get_buffer_pointer)(self.0);
                if ptr.is_null() {
                    return &[];
                }
                std::slice::from_raw_parts(ptr.cast::<u8>(), len)
            }
        }

        fn as_text(&self) -> String {
            let bytes = self.as_bytes();
            let trimmed = bytes.strip_suffix(&[0]).unwrap_or(bytes);
            String::from_utf8_lossy(trimmed).trim().to_owned()
        }
    }

    impl Drop for Blob {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an owned non-null `ID3DBlob` COM pointer returned by
                // `D3DCompile` and released exactly once here.
                unsafe {
                    let vtbl = (*self.0).vtbl;
                    ((*vtbl).release)(self.0);
                }
            }
        }
    }

    pub(super) struct Compiler {
        module: *mut c_void,
        compile: D3dCompileFn,
    }

    impl Compiler {
        pub(super) fn load() -> Option<Self> {
            // SAFETY: NUL-terminated static DLL name passed to Win32 `LoadLibraryA`.
            let module = unsafe { LoadLibraryA(c"d3dcompiler_47.dll".as_ptr()) };
            if module.is_null() {
                return None;
            }
            // SAFETY: `module` is a valid loaded HMODULE and `"D3DCompile"` is NUL-terminated.
            let proc = unsafe { GetProcAddress(module, c"D3DCompile".as_ptr()) };
            let Some(proc) = proc else {
                // SAFETY: `module` was returned by `LoadLibraryA` above and is not stored.
                unsafe {
                    FreeLibrary(module);
                }
                return None;
            };
            // SAFETY: `D3DCompile` exported by `d3dcompiler_47.dll` matches `D3dCompileFn`'s ABI.
            let compile = unsafe { std::mem::transmute::<FarProc, D3dCompileFn>(proc) };
            Some(Self { module, compile })
        }

        pub(super) fn compile(
            &self,
            wgsl_name: &str,
            hlsl_name: &str,
            profile: &str,
            source: &str,
        ) -> Result<Vec<u8>, String> {
            let source_name = CString::new(wgsl_name)
                .map_err(|e| format!("invalid source name {wgsl_name}: {e}"))?;
            let ep_name = CString::new(hlsl_name)
                .map_err(|e| format!("invalid entry point {hlsl_name}: {e}"))?;
            let target =
                CString::new(profile).map_err(|e| format!("invalid target {profile}: {e}"))?;

            let mut code_ptr: *mut RawBlob = ptr::null_mut();
            let mut errors_ptr: *mut RawBlob = ptr::null_mut();

            // SAFETY: `source` is valid for `source.len()` bytes, all C strings are
            // NUL-terminated, and both out-pointers are valid and wrapped in `Blob` below.
            let hr = unsafe {
                (self.compile)(
                    source.as_ptr().cast(),
                    source.len(),
                    source_name.as_ptr(),
                    ptr::null(),
                    ptr::null_mut(),
                    ep_name.as_ptr(),
                    target.as_ptr(),
                    D3DCOMPILE_OPTIMIZATION_LEVEL3,
                    0,
                    &mut code_ptr,
                    &mut errors_ptr,
                )
            };
            let code = Blob(code_ptr);
            let errors = Blob(errors_ptr);

            if hr < 0 {
                let text = errors.as_text();
                if text.is_empty() {
                    return Err(format!("HRESULT {:#010x}", hr as u32));
                }
                return Err(text);
            }

            let bytes = code.as_bytes();
            if !bytes.starts_with(b"DXBC") {
                return Err(format!(
                    "D3DCompile returned invalid DXBC bytecode ({} bytes)",
                    bytes.len()
                ));
            }
            Ok(bytes.to_vec())
        }
    }

    impl Drop for Compiler {
        fn drop(&mut self) {
            // SAFETY: `self.module` was returned by `LoadLibraryA` and is freed once on drop.
            unsafe {
                FreeLibrary(self.module);
            }
        }
    }
}

#[cfg(not(windows))]
mod fxc {
    pub(super) struct Compiler;

    impl Compiler {
        pub(super) fn load() -> Option<Self> {
            None
        }

        pub(super) fn compile(
            &self,
            _wgsl_name: &str,
            _hlsl_name: &str,
            _profile: &str,
            _source: &str,
        ) -> Result<Vec<u8>, String> {
            unreachable!("FXC precompiler is unavailable on non-Windows hosts")
        }
    }
}
