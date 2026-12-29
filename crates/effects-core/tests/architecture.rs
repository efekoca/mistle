//! Keeps the arrows in ARCHITECTURE.md pointing one way, using the graph cargo resolves for every
//! target.

use std::collections::BTreeMap;
use std::process::Command;

use serde_json::Value;

/// The only crates that may contain unsafe code. A crate added later is held to the rule.
const SYSTEM_LAYERS: [&str; 5] = [
    "platform-mac",
    "platform-win",
    "platform-linux",
    "home-win",
    "home-linux",
];

struct Graph {
    metadata: Value,
    names: BTreeMap<String, String>,
}

impl Graph {
    fn read() -> Self {
        let output = Command::new(env!("CARGO"))
            .args(["metadata", "--format-version", "1", "--locked"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("run cargo metadata");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
        let names = list(&metadata["packages"])
            .map(|p| (text(&p["id"]), text(&p["name"])))
            .collect();
        Self { metadata, names }
    }

    fn members(&self) -> Vec<&Value> {
        let members = &self.metadata["workspace_members"];
        list(&self.metadata["packages"])
            .filter(|p| list(members).any(|id| *id == p["id"]))
            .collect()
    }

    /// Everything `name` links in, with the path that leads there. Build and test dependencies
    /// don't ship, so they don't count.
    fn reach<'a>(&'a self, name: &'a str) -> BTreeMap<&'a str, String> {
        let mut found = BTreeMap::from([(name, name.to_owned())]);
        let mut queue = vec![name];
        while let Some(from) = queue.pop() {
            for node in list(&self.metadata["resolve"]["nodes"])
                .filter(|n| self.names[n["id"].as_str().unwrap()] == from)
            {
                for dep in list(&node["deps"])
                    .filter(|d| list(&d["dep_kinds"]).any(|kind| kind["kind"].is_null()))
                {
                    let to = self.names[dep["pkg"].as_str().unwrap()].as_str();
                    if !found.contains_key(to) {
                        found.insert(to, format!("{} -> {to}", found[from]));
                        queue.push(to);
                    }
                }
            }
        }
        found.remove(name);
        found
    }
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().expect("a list in cargo metadata").iter()
}

fn text(value: &Value) -> String {
    value.as_str().expect("text in cargo metadata").to_owned()
}

fn is_system(name: &str) -> bool {
    let exact = [
        "libc",
        "nix",
        "rustix",
        "winapi",
        "windows",
        "metal",
        "wgpu",
        "block2",
        "dispatch2",
    ];
    let families = [
        "windows-",
        "windows_",
        "objc2",
        "core-foundation",
        "core-graphics",
    ];
    exact.contains(&name) || families.iter().any(|f| name.starts_with(f))
}

#[test]
fn crates_depend_only_downwards() {
    let graph = Graph::read();
    let members: Vec<String> = graph.members().iter().map(|p| text(&p["name"])).collect();
    for (name, allowed) in [
        ("effects-core", &[][..]),
        ("effects-render", &["effects-core"][..]),
        ("home-win", &["effects-core"][..]),
        // The same page, and what stands behind it on any system.
        ("home-linux", &["effects-core", "home-win"][..]),
        ("platform-mac", &["effects-core", "effects-render"][..]),
        ("platform-win", &["effects-core", "effects-render"][..]),
        ("platform-linux", &["effects-core", "effects-render"][..]),
        (
            "agent",
            &[
                "effects-core",
                "effects-render",
                "platform-mac",
                "platform-win",
                "platform-linux",
            ][..],
        ),
    ] {
        for (dep, path) in graph.reach(name) {
            assert!(
                allowed.contains(&dep) || !members.iter().any(|m| m == dep),
                "{name} may not use {dep}: {path}"
            );
        }
    }
}

#[test]
fn shared_crates_link_no_system_library() {
    let graph = Graph::read();
    for name in ["effects-core", "effects-render"] {
        for (dep, path) in graph.reach(name) {
            assert!(!is_system(dep), "{name} must build anywhere: {path}");
        }
    }
}

#[test]
fn only_the_system_layers_may_contain_unsafe_code() {
    for package in Graph::read().members() {
        let name = text(&package["name"]);
        if SYSTEM_LAYERS.contains(&name.as_str()) {
            continue;
        }
        for target in list(&package["targets"])
            .filter(|t| list(&t["kind"]).any(|kind| kind == "lib" || kind == "bin"))
        {
            let path = text(&target["src_path"]);
            let source = std::fs::read_to_string(&path).unwrap();
            assert!(
                source.lines().any(|line| line == "#![forbid(unsafe_code)]"),
                "{path} must start with #![forbid(unsafe_code)]"
            );
        }
    }
}
