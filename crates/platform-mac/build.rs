//! Compresses pixel atlases and compiles WGSL shaders into a Metal library.
//! naga translates WGSL to MSL and renames entry points, so we also emit the name mapping.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use naga::back::msl;
use naga::back::msl::sampler::{Filter, InlineSampler};

fn main() {
    println!("cargo::rerun-if-changed=../../shaders");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let write_atlas = |name: &str, pixels: &[u8]| {
        fs::write(
            out.join(format!("{name}.deflate")),
            effects_render::atlas::compress(pixels),
        )
        .expect("write compressed atlas");
    };
    println!("cargo::rerun-if-changed=../../assets/art/flakes.svg");
    write_atlas("flakes", &effects_render::flake_atlas::bake());
    for name in ["Tree", "Plow", "Visitor", "Snowman"] {
        let stem = name.to_ascii_lowercase();
        let converter = format!("../../scripts/{stem}-pixels.swift");
        let atlas = format!("../../assets/art/{name}.png");
        println!("cargo::rerun-if-changed={converter}");
        println!("cargo::rerun-if-changed={atlas}");
        let pixels = out.join(format!("{stem}.bgra"));
        let status = Command::new("swift")
            .args([converter, atlas])
            .arg(&pixels)
            .status()
            .expect("run atlas pixel converter");
        assert!(status.success(), "{name} pixel conversion failed");
        write_atlas(&stem, &fs::read(pixels).expect("read atlas pixels"));
    }

    let cat = "../../scripts/cat-pixels.swift";
    println!("cargo::rerun-if-changed={cat}");
    println!("cargo::rerun-if-changed=../../assets/art/cat-parts.json");
    let coats = ["ginger", "grey", "black", "white"];
    for coat in coats {
        println!("cargo::rerun-if-changed=../../assets/art/Cat-{coat}.png");
    }
    let status = Command::new("swift")
        .args([cat, "../../assets/art"])
        .arg(&out)
        .status()
        .expect("run cat atlas pixel converter");
    assert!(status.success(), "cat pixel conversion failed");

    for coat in coats {
        let name = format!("cat-{coat}");
        let file = out.join(format!("{name}.bgra"));
        let sheet = fs::read(&file).expect("read cat sheet");
        let packed = effects_render::cat::atlas::pack(&sheet);
        write_atlas(&name, &packed);
        fs::write(file, packed).expect("write reference pixels for tests");
    }

    let fir = "../../scripts/star-fir.swift";
    println!("cargo::rerun-if-changed={fir}");
    let pixels = out.join("star-fir.bgra");
    let status = Command::new("swift")
        .arg(fir)
        .arg(&pixels)
        .status()
        .expect("run fir atlas generator");
    assert!(status.success(), "fir atlas generation failed");
    write_atlas("star-fir", &fs::read(pixels).expect("read fir pixels"));

    let wgsl = [
        effects_render::SNOW_WGSL,
        include_str!("../../shaders/tree.wgsl"),
        include_str!("../../shaders/snowman.wgsl"),
        include_str!("../../shaders/shatter.wgsl"),
        include_str!("../../shaders/star-gate.wgsl"),
        include_str!("../../shaders/star-path.wgsl"),
        include_str!("../../shaders/plow.wgsl"),
        &effects_render::character::shader(),
        include_str!("../../shaders/granular.wgsl"),
        include_str!("../../shaders/plow-snow.wgsl"),
        include_str!("../../shaders/aurora.wgsl"),
        include_str!("../../shaders/cozy.wgsl"),
        include_str!("../../shaders/water-details.wgsl"),
        include_str!("../../shaders/snow-details.wgsl"),
    ]
    .join("\n");
    let (source, names, scratch) = translate(&wgsl);
    let metal = out.join("snow.metal");
    let air = out.join("snow.air");
    fs::write(&metal, source).expect("write MSL");
    xcrun(
        &[
            "metal",
            "-std=macos-metal2.4",
            "-mmacosx-version-min=14.0",
            "-c",
        ],
        &metal,
        &air,
    );
    xcrun(&["metallib"], &air, &out.join("snow.metallib"));

    let entries: String = names
        .iter()
        .map(|(wgsl, msl)| format!("    ({wgsl:?}, {msl:?}),\n"))
        .collect();
    fs::write(
        out.join("entry_points.rs"),
        format!("const PLOW_SCRATCH_BYTES: usize = {scratch};\n/// (WGSL name, MSL name) of each entry point.\nconst ENTRY_POINTS: &[(&str, &str)] = &[\n{entries}];\n"),
    )
    .expect("write entry points");
}

fn xcrun(args: &[&str], input: &Path, output: &Path) {
    let status = Command::new("xcrun")
        .args(["-sdk", "macosx"])
        .args(args)
        .arg(input)
        .arg("-o")
        .arg(output)
        .status()
        .expect("run xcrun");
    assert!(status.success(), "xcrun {args:?} failed");
}

/// Buffer and texture bindings keep their slot numbers. The linear sampler is inlined.
fn translate(wgsl: &str) -> (String, Vec<(String, String)>, u32) {
    let module =
        naga::front::wgsl::parse_str(wgsl).unwrap_or_else(|e| panic!("{}", e.emit_to_string(wgsl)));
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(wgsl)));
    let resources: msl::BindingMap = module
        .global_variables
        .iter()
        .filter_map(|(_, var)| {
            let binding = var.binding?;
            let slot = binding.binding as u8;
            let mut target = msl::BindTarget::default();
            match module.types[var.ty].inner {
                naga::TypeInner::Image { .. } => target.texture = Some(slot),
                naga::TypeInner::Sampler { .. } => {
                    target.sampler = Some(msl::BindSamplerTarget::Inline(0));
                }
                _ => {
                    target.buffer = Some(slot);
                    target.mutable = true;
                }
            }
            Some((binding, target))
        })
        .collect();
    let options = msl::Options {
        lang_version: (2, 4),
        inline_samplers: vec![InlineSampler {
            min_filter: Filter::Linear,
            mag_filter: Filter::Linear,
            mip_filter: Some(Filter::Linear),
            ..Default::default()
        }],
        per_entry_point_map: module
            .entry_points
            .iter()
            .map(|e| {
                let map = msl::EntryPointResources {
                    resources: resources.clone(),
                    ..Default::default()
                };
                (e.name.clone(), map)
            })
            .collect(),
        fake_missing_bindings: false,
        ..Default::default()
    };
    let (source, translated) =
        msl::write_string(&module, &info, &options, &msl::PipelineOptions::default()).expect("MSL");
    let names = module
        .entry_points
        .iter()
        .zip(translated.entry_point_names)
        .map(|(e, name)| (e.name.clone(), name.expect("entry point")))
        .collect();
    // Naga emits a dynamic threadgroup argument. Allocate its exact WGSL layout.
    let scratch = module
        .types
        .iter()
        .find_map(|(_, ty)| match &ty.inner {
            naga::TypeInner::Struct { span, .. } if ty.name.as_deref() == Some("PlowScratch") => {
                Some(*span)
            }
            _ => None,
        })
        .expect("PlowScratch layout");
    (source, names, scratch)
}
