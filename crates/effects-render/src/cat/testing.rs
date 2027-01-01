use super::{Cat, FrameSet, assets, frames, model};
use effects_core::{CatCoat, objects::CatTarget};
use miniz_oxide::{deflate::compress_to_vec_zlib, inflate::decompress_to_vec_zlib};
use std::path::{Path, PathBuf};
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

/// A picture of the cat that every system has to draw alike.
#[derive(Clone, Copy, Debug)]
pub struct Likeness {
    pub coat: CatCoat,
    pub pose: (&'static str, f64),
    pub density: f32,
    /// Only what lies before the ball in her lap.
    pub before_ball: bool,
}

/// Each coat and pen at the densities of small, sharp and enlarged screens, sorted by coat.
pub fn likenesses() -> Vec<Likeness> {
    let all = |coat, pose, density| Likeness {
        coat,
        pose,
        density,
        before_ball: false,
    };
    let ginger = |pose, density| all(CatCoat::Ginger, pose, density);
    vec![
        ginger(("rest", 0.), 1.6),
        ginger(("rest", 0.), 4.),
        ginger(("rest", 0.), 8.),
        ginger(("walk", 0.3), 2.),
        ginger(("walk", 0.3), 4.),
        ginger(("walk", 0.8), 5.),
        ginger(("sleep", 0.5), 4.),
        ginger(("yawn", 0.5), 4.),
        ginger(("wash", 0.5), 4.),
        ginger(("scratch", 0.5), 4.),
        ginger(("hang", 0.), 4.),
        ginger(("alight", 0.5), 4.),
        ginger(("climb", 0.5), 4.),
        ginger(("flake", 0.35), 4.),
        ginger(("flake", 0.5), 6.),
        ginger(("flake", 0.7), 4.),
        ginger(("cradle", 0.5), 4.),
        Likeness {
            before_ball: true,
            ..ginger(("cradle", 0.5), 4.)
        },
        all(CatCoat::Grey, ("rest", 0.), 4.),
        all(CatCoat::Grey, ("curl", 0.5), 3.),
        all(CatCoat::Black, ("rest", 0.), 4.),
        all(CatCoat::Black, ("walk", 0.3), 3.),
        all(CatCoat::White, ("rest", 0.), 4.),
        all(CatCoat::White, ("loaf", 0.), 3.),
    ]
}

impl Likeness {
    fn file(&self) -> String {
        let (track, at) = self.pose;
        let part = if self.before_ball { "-front" } else { "" };
        format!("{:?}-{track}-{at}-{}{part}", self.coat, self.density).to_lowercase()
    }

    /// Keeps what `system` drew, premultiplied BGRA, in `target/stills/kiri` and holds it against
    /// the Mac's picture, if `MISTLE_KIRI_LIKENESS` names the folder that has those. What a machine without a
    /// graphics card draws, `software`, is coarser. It is judged as the screen shows it.
    pub fn check(&self, system: &str, pixels: &[u8], size: [usize; 2], srgb: bool, software: bool) {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/stills/kiri");
        let folder = root.join(system);
        std::fs::create_dir_all(&folder).unwrap();
        let heading = size.map(|n| n as u32);
        let packed = compress_to_vec_zlib(pixels, 6);
        let kept = [bytemuck::bytes_of(&heading), &packed].concat();
        std::fs::write(folder.join(self.file()), kept).unwrap();

        let Some(model) = std::env::var_os("MISTLE_KIRI_LIKENESS") else {
            return;
        };
        let model = std::fs::read(Path::new(&model).join(self.file())).unwrap();
        assert_eq!(&model[..8], bytemuck::bytes_of(&heading), "{self:?}");
        let mut model = decompress_to_vec_zlib(&model[8..]).unwrap();
        if srgb {
            model.chunks_exact_mut(4).for_each(to_srgb);
        }
        let halves = software.then(|| [pixels, &model].map(|p| half(p, size[0])));
        let (pixels, model) = match &halves {
            Some([pixels, model]) => (pixels.as_slice(), model.as_slice()),
            None => (pixels, model.as_slice()),
        };
        let [mut sum, mut shown, mut far] = [0u32; 3];
        for (a, b) in pixels.chunks_exact(4).zip(model.chunks_exact(4)) {
            let off = (0..4).map(|i| u32::from(a[i].abs_diff(b[i])));
            let most = off.clone().max().unwrap();
            sum += off.sum::<u32>();
            shown += u32::from(a[3].max(b[3]) > 0);
            far += u32::from(most > 32);
        }
        let mean = f64::from(sum) / f64::from(4 * shown.max(1));
        let far = f64::from(far) / f64::from(shown.max(1));
        println!(
            "{system} {}: mean {mean:.2}, {:.2}% far off",
            self.file(),
            100. * far
        );
        let most = if software { (6., 0.05) } else { (1.5, 0.01) };
        assert!(
            mean < most.0 && far < most.1,
            "{self:?}: {mean:.2}, {far:.4}"
        );
    }
}

/// The mean of each two by two pixels.
fn half(pixels: &[u8], width: usize) -> Vec<u8> {
    let rows: Vec<_> = pixels.chunks_exact(4 * width).collect();
    let mut out = Vec::with_capacity(pixels.len() / 4);
    for pair in rows.chunks_exact(2) {
        for (a, b) in pair[0].chunks_exact(8).zip(pair[1].chunks_exact(8)) {
            out.extend((0..4).map(|i| {
                let sum = [a[i], a[i + 4], b[i], b[i + 4]].map(u32::from);
                (sum.iter().sum::<u32>() / 4) as u8
            }));
        }
    }
    out
}

/// A premultiplied Display P3 pixel, B, G, R, A, in sRGB.
fn to_srgb(pixel: &mut [u8]) {
    let alpha = f32::from(pixel[3]).max(1.);
    let [r, g, b] = [2, 1, 0].map(|i| {
        let c = f32::from(pixel[i]) / alpha;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    let light = [
        -0.0196376 * r - 0.0786361 * g + 1.0982735 * b,
        -0.0420569 * r + 1.0420571 * g,
        1.2249401 * r - 0.2249404 * g,
    ];
    for (out, c) in pixel.iter_mut().zip(light) {
        let c = c.clamp(0., 1.);
        let code = if c <= 0.003_130_8 {
            12.92 * c
        } else {
            1.055 * c.powf(1. / 2.4) - 0.055
        };
        *out = (code * alpha).round() as u8;
    }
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
