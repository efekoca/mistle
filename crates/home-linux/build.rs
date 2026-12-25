//! Packs the page into the program, and builds the window around it with the system's Qt.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const MODULES: [&str; 8] = [
    "WebEngineWidgets",
    "WebEngineCore",
    "WebChannel",
    "Widgets",
    "Gui",
    "Network",
    "DBus",
    "Core",
];

fn main() {
    pack(&PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../home-win/ui"));
    for file in ["window.cpp", "bridge.h"] {
        println!("cargo::rerun-if-changed=src/{file}");
    }
    println!("cargo::rerun-if-env-changed=QMAKE");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "linux" {
        return;
    }
    if env::var("HOST") != env::var("TARGET") {
        println!(
            "cargo::warning=the window needs Qt for the target, so this can be checked but not run"
        );
        return;
    }
    window();
}

/// Lists the page's files, by their path on it, as `UI`.
fn pack(ui: &Path) {
    fn walk(dir: &Path, name: &str, list: &mut Vec<(String, PathBuf)>) {
        println!("cargo::rerun-if-changed={}", dir.display());
        for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let path = entry.path();
            let name = format!("{name}{}", entry.file_name().to_str().unwrap());
            if path.is_dir() {
                walk(&path, &format!("{name}/"), list);
            } else {
                println!("cargo::rerun-if-changed={}", path.display());
                list.push((name, path.canonicalize().unwrap()));
            }
        }
    }
    let mut list = Vec::new();
    walk(ui, "", &mut list);
    list.sort();
    let entries: String = list
        .iter()
        .filter(|(name, _)| {
            [".html", ".js", ".css"]
                .iter()
                .any(|kind| name.ends_with(kind))
        })
        .map(|(name, path)| format!("({name:?}, include_str!({path:?})),\n"))
        .collect();
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("ui.rs");
    fs::write(
        out,
        format!("static UI: &[(&str, &str)] = &[\n{entries}];\n"),
    )
    .unwrap();
}

fn window() {
    let qmake = env::var("QMAKE").ok().into_iter();
    let qmake = qmake
        .chain(["qmake6", "qmake-qt6"].map(String::from))
        .find(|qmake| Command::new(qmake).arg("-v").output().is_ok())
        .expect("qmake6 is missing: install the development files of Qt 6 WebEngine");
    let asked = Command::new(&qmake).arg("-query").output().unwrap().stdout;
    let asked = String::from_utf8(asked).unwrap();
    let query = |key: &str| {
        let mut lines = asked.lines();
        let value = lines.find_map(|line| line.strip_prefix(key)?.strip_prefix(':'));
        PathBuf::from(value.unwrap_or_else(|| panic!("{qmake} doesn't know {key}")))
    };
    let moc = PathBuf::from(env::var("OUT_DIR").unwrap()).join("moc_bridge.cpp");
    let made = Command::new(query("QT_HOST_LIBEXECS").join("moc"))
        .args(["src/bridge.h", "-o"])
        .arg(&moc)
        .status();
    assert!(made.is_ok_and(|status| status.success()), "moc failed");

    let headers = query("QT_INSTALL_HEADERS");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .flag("-fPIC")
        .include("src")
        .include(&headers)
        .includes(MODULES.map(|module| headers.join(format!("Qt{module}"))))
        .file("src/window.cpp")
        .file(moc)
        .compile("window");
    println!(
        "cargo::rustc-link-search=native={}",
        query("QT_INSTALL_LIBS").display()
    );
    for module in MODULES {
        println!("cargo::rustc-link-lib=dylib=Qt6{module}");
    }
}
