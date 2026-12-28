use super::{Cat, FrameSet, assets, frames};
use effects_core::{CatCoat, objects::CatTarget};
use std::iter::{once, repeat_n};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const COATS: [CatCoat; 4] = [
    CatCoat::Ginger,
    CatCoat::Grey,
    CatCoat::Black,
    CatCoat::White,
];

/// Synthetic MCAT3D19 frame set with all 130 tracks for tests that do not inspect real renders.
pub fn fixture() -> Vec<u8> {
    static FIXTURE: LazyLock<Vec<u8>> = LazyLock::new(synthetic);
    FIXTURE.clone()
}

fn synthetic() -> Vec<u8> {
    let mut data = FrameSet::SIGNATURE.to_vec();
    for &track in frames::TRACKS {
        let mut id = [0; 12];
        id[..track.len()].copy_from_slice(track.as_bytes());
        data.extend(id);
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
        data.extend(count.to_le_bytes());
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
            for n in [
                front_near, foot_y, -4., foot_y, front_far, foot_y, -5., foot_y, weight, 0.,
                weight, 0., head, -26., chest, -18., hips, -11., 0.75, 1., 1., 0., travel, 21.,
                -8.,
            ] {
                data.extend(n.to_le_bytes());
            }
            let mut raw = vec![0; FrameSet::decoded_size(track) / (frames::WIDTH * 2)];
            raw[1] = 1;
            let reference = if track == "rest" { 1 } else { i };
            if i == reference {
                // One grey pixel, a body around the head, chest and hips, a black contact shadow,
                // and four crown snow-mask texels with staggered arrival thresholds so dusting and
                // shedding run without real coats.
                const BODY: usize = 60;
                let rows = 46..94;
                for row in rows.clone() {
                    raw[2 * row] = 84;
                    raw[2 * row + 1] = BODY as u8;
                }
                raw[2 * (frames::BASE as usize * 2) + 1] = 1;
                let snow_row = 2 * (frames::HEIGHT + 40);
                raw[snow_row] = 120;
                raw[snow_row + 1] = 4;
                for (grey, body, rest) in [
                    (0, 0, [0; 5]),
                    (93, 120, [0; 5]),
                    (0, 0, [0, 0, 50, 50, 50]),
                    (93, 255, [80, 255, 0, 0, 0]),
                ] {
                    let fur = rows
                        .clone()
                        .flat_map(|_| once(body).chain(repeat_n(0, BODY - 1)));
                    raw.extend(once(grey).chain(fur).chain(rest));
                }
            } else {
                let delta = if i == 0 { 0 } else { 255 };
                raw.extend([0, delta, 0, delta]);
            }
            let image = frames::codec::fixture_stream(reference as u8, &raw);
            data.extend((image.len() as u32).to_le_bytes());
            data.extend(image);
        }
    }
    data
}

/// Where the head, the chest and the hips are on the screen.
pub fn parts(cat: &Cat, target: &CatTarget) -> [[f64; 2]; 3] {
    cat.drawing.parts.map(|part| {
        let [x, y] = part.expect("a drawn cat").center;
        [target.anchor[0] + x, target.anchor[1] + y]
    })
}

pub fn fixture_frames() -> FrameSet {
    FrameSet::parse(fixture()).expect("valid synthetic cat fixture")
}

/// The rendered ginger coat when it's there, so the same test covers the real poses too.
pub fn ginger_or_fixture() -> FrameSet {
    let path = captures_path().join(assets::file(CatCoat::Ginger));
    std::fs::read(path).map_or_else(
        |_| fixture_frames(),
        |bytes| FrameSet::parse(bytes).expect("valid ginger.mcat"),
    )
}

pub fn captures_path() -> PathBuf {
    std::env::var_os("MISTLE_CAT_CAPTURES")
        .filter(|v| !v.is_empty())
        .map_or_else(
            || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/art/cat-3d"),
            PathBuf::from,
        )
}

pub fn require_captures(test: &str, force: bool) -> Option<PathBuf> {
    let dir = captures_path();
    let missing: Vec<_> = COATS
        .into_iter()
        .map(assets::file)
        .filter(|name| !dir.join(name).is_file())
        .collect();
    if missing.is_empty() {
        return Some(dir);
    }
    let required = force || std::env::var_os("MISTLE_REQUIRE_CAT").is_some_and(|v| v == "1");
    assert!(
        !required,
        "Kiri's frames are not rendered in {} (missing: {})",
        dir.display(),
        missing.join(", "),
    );
    println!("SKIP {test}: Kiri's frames are not rendered");
    None
}

pub fn read_coat(dir: &Path, coat: CatCoat) -> Vec<u8> {
    let path = dir.join(assets::file(coat));
    std::fs::read(&path).unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()))
}

pub fn load_coat(dir: &Path, coat: CatCoat) -> FrameSet {
    let bytes = read_coat(dir, coat);
    FrameSet::parse(bytes).unwrap_or_else(|| panic!("invalid frames for {coat:?}"))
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
        let Some(dir) = $crate::cat::testing::require_captures(name, $force) else {
            return;
        };
        dir
    }};
}

pub use crate::require_cat_frames;
