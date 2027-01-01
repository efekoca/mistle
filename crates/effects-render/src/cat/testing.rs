use super::{Cat, FrameSet, assets, frames, model};
use effects_core::{CatCoat, objects::CatTarget};
use miniz_oxide::deflate::compress_to_vec_zlib;
use std::path::PathBuf;
use std::sync::LazyLock;

/// A synthetic cat with all 130 tracks, for tests that do not inspect the real one: a grey block.
pub fn fixture() -> Vec<u8> {
    static FIXTURE: LazyLock<Vec<u8>> = LazyLock::new(synthetic);
    FIXTURE.clone()
}

/// The block in points: its left and right, its top and bottom.
const BLOCK: [[u8; 2]; 2] = [[42, 72], [23, 47]];

pub(super) fn section(data: &[u8]) -> Vec<u8> {
    let packed = compress_to_vec_zlib(data, 1);
    let sizes = [packed.len() as u32, data.len() as u32];
    [bytemuck::bytes_of(&sizes), &packed].concat()
}

fn synthetic() -> Vec<u8> {
    let (mut list, mut metadata, mut solid, mut edges) = (vec![], vec![], vec![], vec![]);
    let (mut sizes, mut streams) = (vec![], vec![]);
    let mut lengths = Vec::new();
    for &track in frames::TRACKS {
        let mut id = [0; 12];
        id[..track.len()].copy_from_slice(track.as_bytes());
        list.extend(id);
        // Reach tracks divide by `range.len() - 1`; gait, pounce and climb interpolate root progress,
        // and tests look for a cat that stands still on the wall.
        let count = match track {
            "rest" => 3,
            "spring" => 2,
            "climb" | "clingIn" | "clingOut" | "passIn" | "passOut" | "alight" | "alightOut" => 16,
            "start" | "stop" => 41,
            "walk" => 81,
            _ => frames::fall::steps(track).unwrap_or(1) as u32,
        };
        list.extend(count.to_le_bytes());
        lengths.push((track, count as usize));
        let [front_near, front_far] = if matches!(track, "loaf" | "curl" | "sleep") {
            [4., 4.]
        } else {
            [11., 13.]
        };
        let foot_y = if matches!(track, "hang" | "hangHalf" | "hangShut") {
            10.
        } else {
            -2.
        };
        for i in 0..count {
            let weight = if frames::fall::airborne(track) {
                0.
            } else {
                0.5
            };
            let phase = i as f32 / (count - 1).max(1) as f32;
            let travel = match track {
                "spring" | "climb" => phase,
                "passIn" | "passOut" => 0.5 * phase,
                "miss" => 1.,
                _ => 0.,
            };
            // The jump turns through the front view.
            let side = match track {
                "alight" => 1. - phase,
                "alightOut" => phase,
                _ => 1.,
            };
            let [head, chest, hips] = [10., 5., -7.].map(|x| x * side);
            let body = [
                front_near, foot_y, -4., foot_y, front_far, foot_y, -5., foot_y, weight, 0.,
                weight, 0., head, -26., chest, -18., hips, -11., 0.75, 1., 1., 0., travel, 21.,
                -8.,
            ];
            metadata.extend(body.into_iter().chain([0.; 12]).flat_map(f32::to_le_bytes));
            let [[left, right], [top, bottom]] = BLOCK;
            for y in 0..frames::HEIGHT as u8 {
                let inside = (top..bottom).contains(&(y / 2));
                let ends = if inside { [left, right] } else { [0; 2] };
                edges.extend(ends.map(|x| 2 * x));
                if y % 2 == 0 {
                    solid.push(if inside { 2 } else { 0 });
                    solid.extend(ends.into_iter().filter(|_| inside));
                }
            }
            // One grey texel, and four on the crown with staggered arrivals, so that dusting and
            // shedding run without real coats.
            let mut raw = vec![0; 2 * frames::HEIGHT];
            raw[1] = 1;
            let reference = if track == "rest" { 1 } else { i };
            if i == reference {
                raw[2 * 40] = 120;
                raw[2 * 40 + 1] = 4;
                raw.extend([0; 5]);
                raw.extend([93, 0, 0, 0, 0]);
                raw.extend([0, 0, 50, 50, 50]);
                raw.extend([93, 255, 0, 0, 0]);
            } else {
                let delta = if i == 0 { 0 } else { 255 };
                raw.extend([0, delta, 0, delta]);
            }
            let stream = frames::codec::fixture_stream(reference as u8, &raw);
            sizes.extend((stream.len() as u32).to_le_bytes());
            streams.extend(stream);
        }
    }
    let heading = [&list, &metadata, &solid, &edges].map(|data: &Vec<u8>| section(data));
    [
        FrameSet::SIGNATURE.to_vec(),
        heading.concat(),
        model::testing::block(&lengths, BLOCK.map(|ends| ends.map(f32::from))),
        section(&sizes),
        streams,
    ]
    .concat()
}

/// Where the head, the chest and the hips are on the screen.
pub fn parts(cat: &Cat, target: &CatTarget) -> [[f64; 2]; 3] {
    cat.drawing.parts.map(|part| {
        let at = part.expect("a drawn cat").center;
        [0, 1].map(|i| target.anchor[i] + at[i] * cat.size())
    })
}

pub fn fixture_frames() -> FrameSet {
    FrameSet::parse(fixture(), CatCoat::Ginger).expect("valid synthetic cat fixture")
}

/// The real ginger cat when it's there, so the same test covers the real poses too.
pub fn ginger_or_fixture() -> FrameSet {
    std::fs::read(captures_path()).map_or_else(
        |_| fixture_frames(),
        |bytes| FrameSet::parse(bytes, CatCoat::Ginger).expect("a valid cat"),
    )
}

/// Where the file of the real cat belongs.
pub fn captures_path() -> PathBuf {
    std::env::var_os("MISTLE_CAT_CAPTURES")
        .filter(|v| !v.is_empty())
        .map_or_else(
            || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/art/cat-3d"),
            PathBuf::from,
        )
        .join(assets::FILE)
}

pub fn require_captures(test: &str, force: bool) -> bool {
    let path = captures_path();
    if path.is_file() {
        return true;
    }
    let required = force || std::env::var_os("MISTLE_REQUIRE_CAT").is_some_and(|v| v == "1");
    assert!(
        !required,
        "Kiri is not built: {} is missing",
        path.display()
    );
    println!("SKIP {test}: Kiri is not built");
    false
}

pub fn captured() -> Vec<u8> {
    let path = captures_path();
    std::fs::read(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

pub fn load_coat(coat: CatCoat) -> FrameSet {
    FrameSet::parse(captured(), coat).unwrap_or_else(|| panic!("no valid cat for {coat:?}"))
}

#[macro_export]
macro_rules! require_cat_frames {
    () => {
        $crate::require_cat_frames!(false)
    };
    ($force:expr) => {{
        fn __mistle_test_name() {}
        let name = ::std::any::type_name_of_val(&__mistle_test_name)
            .strip_suffix("::__mistle_test_name")
            .unwrap_or("<unknown>");
        if !$crate::cat::testing::require_captures(name, $force) {
            return;
        }
    }};
}

pub use crate::require_cat_frames;
