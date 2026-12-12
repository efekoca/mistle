//! Compiles the WGSL shaders into a Metal library: naga translates them to MSL, the Metal toolchain
//! compiles that. Translation renames entry points, so the name mapping is generated as well.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use naga::back::msl;

fn main() {
    println!("cargo::rerun-if-changed=../../shaders");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let (source, names) = translate(effects_render::SNOW_WGSL);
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
        format!("/// (WGSL name, MSL name) of each entry point.\nconst ENTRY_POINTS: &[(&str, &str)] = &[\n{entries}];\n"),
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

/// WGSL to MSL. Every binding `n` of group 0 becomes buffer slot `n` in each stage.
fn translate(wgsl: &str) -> (String, Vec<(String, String)>) {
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
        .filter_map(|(_, var)| var.binding)
        .map(|binding| {
            let target = msl::BindTarget {
                buffer: Some(binding.binding as u8),
                mutable: true,
                ..Default::default()
            };
            (binding, target)
        })
        .collect();
    let options = msl::Options {
        lang_version: (2, 4),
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
    (source, names)
}
