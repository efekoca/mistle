//! The SPIR-V module of every WGSL entry point, made by the build script, and what it binds.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Vertex,
    Fragment,
    Compute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Uniform,
    Storage,
    ReadOnlyStorage,
    SampledImage,
    StorageImage,
    Sampler,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub group: u32,
    pub binding: u32,
    pub kind: Kind,
}

pub struct Entry {
    pub name: &'static str,
    pub stage: Stage,
    /// Little-endian words.
    pub spirv: &'static [u8],
    pub bindings: &'static [Binding],
}

include!(concat!(env!("OUT_DIR"), "/spirv.rs"));

pub fn entry(name: &str) -> Option<&'static Entry> {
    ENTRY_POINTS.iter().find(|e| e.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_point_is_a_spirv_module() {
        let mut names: Vec<_> = ENTRY_POINTS.iter().map(|e| e.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ENTRY_POINTS.len());
        for e in ENTRY_POINTS {
            assert_eq!(e.spirv.len() % 4, 0, "{}", e.name);
            assert_eq!(e.spirv[..4], 0x0723_0203u32.to_le_bytes(), "{}", e.name);
        }
    }

    #[test]
    fn every_stage_appears_and_compute_writes_something() {
        for stage in [Stage::Vertex, Stage::Fragment, Stage::Compute] {
            assert!(ENTRY_POINTS.iter().any(|e| e.stage == stage), "{stage:?}");
        }
        for e in ENTRY_POINTS.iter().filter(|e| e.stage == Stage::Compute) {
            assert!(
                e.bindings
                    .iter()
                    .any(|b| matches!(b.kind, Kind::Storage | Kind::StorageImage)),
                "{} writes nothing",
                e.name
            );
        }
    }

    #[test]
    fn bindings_are_unique_within_an_entry_point() {
        for e in ENTRY_POINTS {
            let mut seen: Vec<_> = e.bindings.iter().map(|b| (b.group, b.binding)).collect();
            seen.dedup();
            assert_eq!(seen.len(), e.bindings.len(), "{}", e.name);
        }
    }
}
