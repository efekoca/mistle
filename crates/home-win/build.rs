use std::env;
use std::fs;
use std::path::PathBuf;

#[path = "../agent/windows/res.rs"]
mod res;

const ICON_SIZES: [u16; 5] = [16, 24, 32, 48, 256];

fn main() {
    println!("cargo::rerun-if-changed=windows/home.manifest");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }

    println!("cargo::rerun-if-changed=../agent/windows/res.rs");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let manifest = manifest_dir.join("windows").join("home.manifest");
    assert!(
        manifest.is_file(),
        "missing Windows application manifest at {}",
        manifest.display()
    );

    println!("cargo::rustc-link-arg-bins=/MANIFEST:EMBED");
    // `home.manifest` already declares `<trustInfo>`; disable linker-generated UAC fragments so
    // `mt.exe` merges a single `<trustInfo>` block.
    println!("cargo::rustc-link-arg-bins=/MANIFESTUAC:NO");
    println!(
        "cargo::rustc-link-arg-bins=/MANIFESTINPUT:{}",
        manifest.display()
    );

    // The N editions of Windows come without Media Foundation. Only the video export needs it, so
    // the window has to open without these.
    for dll in ["mfplat.dll", "mfreadwrite.dll"] {
        println!("cargo::rustc-link-arg-bins=/DELAYLOAD:{dll}");
    }
    println!("cargo::rustc-link-arg-bins=delayimp.lib");
    // The program's own test build calls neither of them.
    println!("cargo::rustc-link-arg-bins=/IGNORE:4199");

    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("repo root two directories above CARGO_MANIFEST_DIR");
    let assets_dir = repo_root.join("packaging").join("windows").join("Assets");

    let mut png_blobs = Vec::with_capacity(ICON_SIZES.len());
    for size in ICON_SIZES {
        let path = assets_dir.join(format!("Square44x44Logo.targetsize-{size}.png"));
        println!("cargo::rerun-if-changed={}", path.display());
        let data = fs::read(&path)
            .unwrap_or_else(|e| panic!("missing Windows icon asset at {}: {e}", path.display()));
        let dims = res::png_dimensions(&data)
            .unwrap_or_else(|e| panic!("invalid Windows icon PNG at {}: {e}", path.display()));
        assert_eq!(
            dims,
            (u32::from(size), u32::from(size)),
            "Windows icon PNG at {} has dimensions {:?}, expected {size}x{size}",
            path.display(),
            dims
        );
        png_blobs.push((size, data));
    }

    let icons: Vec<res::IconImage<'_>> = png_blobs
        .iter()
        .map(|(size, data)| res::IconImage {
            width: *size,
            height: *size,
            png: data.as_slice(),
        })
        .collect();

    let pkg_version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let version = res::parse_version(&pkg_version)
        .unwrap_or_else(|e| panic!("failed to parse CARGO_PKG_VERSION: {e}"));
    let info = res::VersionInfo {
        version,
        product_name: "Mistle",
        file_description: "Mistle Settings",
        original_filename: "Home.exe",
        internal_name: "Home",
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_path = out_dir.join("home.res");
    fs::write(&res_path, res::build(&icons, &info))
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", res_path.display()));
    println!("cargo::rustc-link-arg-bins={}", res_path.display());
}
