//! Kiri as a model. Reads what `tools/cat-rig/desktop-pack.mjs` wrote and works out what one pose needs on the GPU,
//! where `shaders/kiri.wgsl` draws it.
use bytemuck::{Pod, Zeroable, cast_slice};
use effects_core::CatCoat;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;
use std::{ops::Range, sync::LazyLock};

mod paint;
mod space;
pub use paint::{Cull, Nib, Pen, Sitting, Stroke, pixels};
use space::*;

pub const WGSL: &str = include_str!("../../../../shaders/kiri.wgsl");
/// The pixels of the shadow that the key light throws, each way.
pub const SHADE: usize = 1536;
/// No table of a pose is larger. Metal takes this many bytes without a buffer.
pub const TABLE_BYTES: usize = 4096;
/// The sheet of pigment and its smaller copies. Its borders keep no more of them clean.
const LEVELS: usize = 5;
/// The picture in points, and where its floor lies.
pub const SIZE: [f32; 2] = [112., 72.];
const FLOOR: f32 = 55.;
/// Points in one unit of the model.
const SCALE: f32 = 18.;

const BONES: usize = 46;
const PIVOTS: usize = 15;
const HIPS: usize = 0;
const LUMBAR: usize = 1;
const RIBS: usize = 2;
const CHEST: usize = 3;
const NECK: usize = 4;
const HEAD: usize = 5;
/// The right and the left leg: forepaw, haunch, hock and hind foot.
const LEGS: [[usize; 4]; 2] = [[12, 13, 15, 16], [20, 21, 23, 24]];
const TAIL: usize = 25;
const TAIL_END: usize = TAIL + 19;
/// What moves on its bone, after the bones themselves.
const EYES: usize = 46;
const WHISKERS: usize = 48;
const HEELS: usize = 52;
const BOOTS: usize = 54;
const THIGHS: usize = 56;
const FLAKE_AT: usize = 58;
const BEAD_AT: usize = 59;

const PARTS: [&str; 47] = [
    "EyeR",
    "EyelidR",
    "EyeL",
    "EyelidL",
    "Smile",
    "Stem",
    "WhiskerR0",
    "WhiskerR1",
    "WhiskerL0",
    "WhiskerL1",
    "Inner",
    "Inner",
    "Outer",
    "Outer",
    "Ginger",
    "Nose",
    "Bail",
    "BellBody",
    "BellRim",
    "Opening",
    "Split",
    "Bib",
    "Mint",
    "CollarLower",
    "CollarUpper",
    "RearBootR",
    "RearBootL",
    "HeelL",
    "ThighR",
    "ThighL",
    "SleeveR",
    "SleeveL",
    "Plume",
    "HeelR",
    "Coat",
    "FoldedHeel",
    "CuffRSock",
    "CuffLSock",
    "CuffRMitten",
    "CuffLMitten",
    "Yawn",
    "Tongue",
    "GroomingTongue",
    "Dendrite0",
    "Dendrite1",
    "Meltwater",
    "Ball",
];
const SMILE: usize = 4;
#[cfg(any(test, feature = "test-support"))]
const STEM: usize = 5;
const FUR: usize = 14;
const THIGH_R: usize = 28;
const SLEEVE_R: usize = 30;
const HEEL_R: usize = 33;
const COAT: usize = 34;
const FOLDED: usize = 35;
const CUFFS: usize = 36;
const THROAT: usize = 40;
const TONGUE: usize = 41;
const LICK: usize = 42;
const FLAKE: usize = 43;
const ICE: usize = 44;
const BEAD: usize = 45;
const BALL: usize = 46;
/// The first of the four whiskers.
const HAIRS: usize = 6;
/// The eyes, the smile and the whiskers throw no shadow.
const SHADOWLESS: usize = 10;
/// How many shapes the throat and the tongue open through.
const OPENING: f32 = 8.;

/// Numbers for each frame, then the ones that only the bath, the scratching and the flake have.
const ROW: usize = 405;
const EXTRAS: [(&str, usize); 3] = [("wash", 16), ("scratch", 18), ("flake", 45)];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct Cuff {
    foot: [f32; 4],
    turn: [f32; 4],
    up: [f32; 4],
}

/// `Frame` in kiri.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Frame {
    clip: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    shadow: [[f32; 4]; 4],
    lights: [[f32; 4]; 4],
    dome: [f32; 4],
    up: [f32; 4],
    wrap: [f32; 4],
    body: [[f32; 4]; 10],
    coat: [f32; 4],
    gaze: [f32; 4],
    fold: [f32; 4],
    flank: [f32; 4],
    thighs: [[[f32; 4]; 4]; 2],
    tail: [[f32; 4]; 5],
    plume: [[f32; 4]; 4],
    fore: [f32; 4],
    tip: [f32; 4],
    toe: [f32; 4],
    trail: [f32; 4],
    damp: [f32; 4],
    bead: [f32; 4],
    ball: [f32; 4],
    cuffs: [Cuff; 2],
    dyes: [[f32; 4]; 4],
    pub(in crate::cat) ice: [f32; 4],
}

/// `Part` in kiri.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Part {
    first: u32,
    count: u32,
    shapes: u32,
    kind: u32,
    surface: [f32; 4],
    color: [f32; 4],
    emissive: [f32; 4],
    socket: [f32; 4],
    map: [f32; 4],
    low: [f32; 4],
    size: [f32; 4],
}

/// `Blend` in kiri.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Blend {
    shape: u32,
    weight: f32,
}

/// What the GPU keeps for as long as a coat is worn.
pub struct Mesh {
    pub points: Vec<u32>,
    pub indices: Vec<u32>,
    pub shapes: Vec<u32>,
    pub parts: Vec<Part>,
    pub face: Pigment,
    /// Everything else.
    pub sheet: Pigment,
}

/// sRGB, four bytes for each pixel, and copies of half the size each.
pub struct Pigment {
    pub size: [usize; 2],
    pub levels: Vec<Vec<u8>>,
}

pub struct Model {
    /// The run of indices that draws each part, then the one of a machine without a graphics card.
    spans: [Vec<Range<u32>>; 2],
    flank: [f32; 4],
    dyes: [[f32; 4]; 4],
    tones: [f32; 2],
    /// How far along each bone its skin was measured, then the bone that carries each pivot and where.
    along: Vec<f32>,
    pivots: Vec<(usize, V3)>,
    damp: usize,
    toe: V3,
    scales: Vec<f32>,
    motion: Vec<i16>,
    /// Where the frames with numbers of their own begin, and where those numbers lie.
    extras: [(Range<usize>, usize); 3],
}

/// Everything that one pose sends to the GPU.
#[derive(Default, PartialEq)]
pub struct Posed {
    lighter: bool,
    pub(in crate::cat) frame: Option<Box<Frame>>,
    /// The same, but it ends before the middle of the ball in the lap.
    pub(in crate::cat) front: Option<Box<Frame>>,
    /// Where that ball is in the picture, in points.
    pub(in crate::cat) lap: [f32; 2],
    pub moves: Vec<[u32; 2]>,
    pub blends: Vec<Blend>,
    /// Three rows for each bone, then what moves on them.
    pub bones: Vec<[f32; 4]>,
    pub turns: Vec<[f32; 4]>,
    /// The shadows on the floor from the farthest on, then the light around the flake.
    pub pads: Vec<[[f32; 4]; 2]>,
    pub(in crate::cat) shadows: usize,
    pub(in crate::cat) bloom: bool,
    /// Runs of indices: what throws the shadow, what is drawn as it is, and what has a shader of its own.
    pub(in crate::cat) casters: Vec<Range<u32>>,
    pub(in crate::cat) solid: Vec<Range<u32>>,
    pub(in crate::cat) face: Range<u32>,
    pub(in crate::cat) coat: Range<u32>,
    pub(in crate::cat) damp: Option<Range<u32>>,
    pub(in crate::cat) bead: Option<Range<u32>>,
    pub(in crate::cat) ball: Range<u32>,
}

pub(super) fn take<'a>(input: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (item, tail) = input.split_at_checked(count)?;
    *input = tail;
    Some(item)
}

pub(super) fn uint(input: &mut &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(take(input, 4)?.try_into().ok()?) as usize)
}

pub(super) fn inflate(input: &mut &[u8], limit: usize) -> Option<Vec<u8>> {
    let packed = uint(input)?;
    let size = uint(input)?;
    if size > limit {
        return None;
    }
    let bytes = decompress_to_vec_zlib_with_limit(take(input, packed)?, size).ok()?;
    (bytes.len() == size).then_some(bytes)
}

/// Sixteen-bit numbers that were stored in columns, each as the difference from the one before.
fn columns(bytes: &[u8], stride: usize, out: &mut Vec<u16>) -> Option<()> {
    let n = bytes.len() / 2;
    if bytes.len() != 2 * n || n % stride != 0 {
        return None;
    }
    let (low, high) = bytes.split_at(n);
    let (rows, start) = (n / stride, out.len());
    out.resize(start + n, 0);
    for c in 0..stride {
        let mut last = 0u16;
        let (low, high) = (&low[c * rows..][..rows], &high[c * rows..][..rows]);
        for ((row, &a), &b) in out[start..].chunks_exact_mut(stride).zip(low).zip(high) {
            let z = u16::from_le_bytes([a, b]);
            last = last.wrapping_add((z >> 1) ^ (z & 1).wrapping_neg());
            row[c] = last;
        }
    }
    Some(())
}

fn words(halves: &[u16]) -> Vec<u32> {
    let word = |p: &[u16]| u32::from(p[0]) | u32::from(p[1]) << 16;
    halves.chunks_exact(2).map(word).collect()
}

pub(super) fn floats<const N: usize>(input: &mut &[u8]) -> Option<[f32; N]> {
    let mut out = [0.; N];
    for v in &mut out {
        *v = f32::from_le_bytes(take(input, 4)?.try_into().ok()?);
        if !v.is_finite() {
            return None;
        }
    }
    Some(out)
}

/// Each byte holds what a colour adds to the mean of the pixels to its left and above it. Red and blue are
/// measured from green.
fn pigment(bytes: &[u8], size @ [width, height]: [usize; 2], most: usize) -> Option<Pigment> {
    let n = width * height;
    if bytes.len() != 3 * n || n == 0 {
        return None;
    }
    let mut pixels = vec![255; 4 * n];
    let mut above = vec![0i16; width];
    for c in [1, 0, 2] {
        above.fill(0);
        for (y, row) in bytes[c * n..][..n].chunks_exact(width).enumerate() {
            let mut left = 0;
            for (x, &z) in row.iter().enumerate() {
                let pixel = &mut pixels[4 * (y * width + x)..][..4];
                let green = if c == 1 { 0 } else { i16::from(pixel[1]) };
                let residual = i16::from((z >> 1) ^ (z & 1).wrapping_neg());
                let value = (((left + above[x]) >> 1) + residual + green) & 255;
                pixel[c] = value as u8;
                left = value - green;
                above[x] = left;
            }
        }
    }
    let mut levels = vec![pixels];
    let (mut w, mut h) = (width, height);
    while levels.len() < most && w % 2 == 0 && h % 2 == 0 {
        levels.push(halved(levels.last()?, w));
        (w, h) = (w / 2, h / 2);
    }
    Some(Pigment { size, levels })
}

/// Each pixel takes the light of four.
fn halved(pixels: &[u8], width: usize) -> Vec<u8> {
    const STEPS: f32 = 4095.;
    static LIGHT: LazyLock<[f32; 256]> = LazyLock::new(|| {
        std::array::from_fn(|i| {
            let c = i as f32 / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    static CODE: LazyLock<Vec<u8>> = LazyLock::new(|| {
        let code = |i: usize| {
            let l = i as f32 / STEPS;
            let c = if l <= 0.003_130_8 {
                12.92 * l
            } else {
                1.055 * l.powf(1. / 2.4) - 0.055
            };
            (c * 255.).round() as u8
        };
        (0..=STEPS as usize).map(code).collect()
    });
    let (light, code) = (&*LIGHT, &*CODE);
    let mut out = Vec::with_capacity(pixels.len() / 4);
    for rows in pixels.chunks_exact(8 * width) {
        let (upper, lower) = rows.split_at(4 * width);
        for (a, b) in upper.chunks_exact(8).zip(lower.chunks_exact(8)) {
            out.extend((0..3).map(|c| {
                let sum: f32 = [a[c], a[c + 4], b[c], b[c + 4]]
                    .iter()
                    .map(|&v| light[usize::from(v)])
                    .sum();
                code[(sum * 0.25 * STEPS).round() as usize]
            }));
            out.push(255);
        }
    }
    out
}

/// Reads one frame's numbers in the order in which the rig wrote them.
struct Numbers<'a>(std::iter::Zip<std::slice::Iter<'a, i16>, std::slice::Iter<'a, f32>>);

impl Numbers<'_> {
    fn take<const N: usize>(&mut self) -> [f32; N] {
        std::array::from_fn(|_| self.0.next().map_or(0., |(&n, scale)| f32::from(n) * scale))
    }

    fn one(&mut self) -> f32 {
        let [n] = self.take();
        n
    }

    fn on(&mut self) -> bool {
        self.one() > 0.5
    }
}

impl Model {
    /// `input` begins at the metadata of the model. `tracks` holds the frames of each movement.
    pub(super) fn read(
        input: &mut &[u8],
        coat: CatCoat,
        frames: usize,
        tracks: impl Fn(&str) -> Range<usize>,
        lengths: impl Iterator<Item = usize>,
    ) -> Option<(Self, Mesh)> {
        const LIMIT: usize = 16 << 20;
        let scaling = inflate(input, LIMIT)?;
        let mut scaling = scaling.as_slice();
        let widths = [
            uint(&mut scaling)?,
            uint(&mut scaling)?,
            uint(&mut scaling)?,
            uint(&mut scaling)?,
        ];
        let wanted = EXTRAS.map(|(_, width)| width);
        if widths[0] != ROW || widths[1..] != wanted {
            return None;
        }
        let mut scales = Vec::new();
        for _ in 0..widths.iter().sum() {
            scales.extend(floats::<1>(&mut scaling)?);
        }
        let held = inflate(input, LIMIT)?;
        let mut held = held.as_slice();
        let mut motion = Vec::with_capacity(held.len() / 2);
        for count in lengths {
            columns(take(&mut held, 2 * count * ROW)?, ROW, &mut motion)?;
        }
        if motion.len() != frames * ROW {
            return None;
        }
        let mut extras = [const { (0..0, 0) }; 3];
        for (extra, (track, width)) in extras.iter_mut().zip(EXTRAS) {
            let range = tracks(track);
            *extra = (range.clone(), motion.len());
            columns(
                take(&mut held, 2 * range.len() * width)?,
                width,
                &mut motion,
            )?;
        }
        if !held.is_empty() {
            return None;
        }

        let skeleton = inflate(input, LIMIT)?;
        let mut skeleton = skeleton.as_slice();
        let damp = uint(&mut skeleton)?;
        let toe = floats(&mut skeleton)?;
        let along = floats::<BONES>(&mut skeleton)?.to_vec();
        let mut pivots = Vec::with_capacity(PIVOTS);
        for _ in 0..PIVOTS {
            let [bone, at @ ..] = floats::<4>(&mut skeleton)?;
            pivots.push((bone as usize, at));
        }
        if damp >= BONES || pivots.iter().any(|&(bone, _)| bone >= BONES) || !skeleton.is_empty() {
            return None;
        }

        let table = inflate(input, LIMIT)?;
        let mut table = table.as_slice();
        let mut parts = Vec::with_capacity(PARTS.len());
        let mut spans = [Vec::new(), Vec::new()];
        let mut shaped = 0;
        for name in PARTS {
            let label = take(&mut table, 16)?;
            if !label.starts_with(name.as_bytes()) || label[name.len()..].iter().any(|&b| b != 0) {
                return None;
            }
            let mut number = || uint(&mut table).and_then(|n| u32::try_from(n).ok());
            let [first, count] = [number()?, number()?];
            for spans in &mut spans {
                let start = number()?;
                spans.push(start..start.checked_add(number()?)?);
            }
            let [shapes, ways, kind] = [number()?, number()?, number()?];
            shaped = shaped.max(shapes.checked_add(ways.checked_mul(count)?)?);
            let [roughness, metalness] = floats(&mut table)?;
            let emissive = floats(&mut table)?;
            parts.push(Part {
                first,
                count,
                shapes,
                kind,
                surface: [roughness, metalness, 0., 0.],
                color: [0.; 4],
                emissive: wide(emissive, 0.),
                socket: floats(&mut table)?,
                low: wide(floats(&mut table)?, 0.),
                size: wide(floats(&mut table)?, 0.),
                map: floats(&mut table)?,
            });
        }
        if !table.is_empty() {
            return None;
        }

        let mut halves = Vec::new();
        let mut unpacked = |stride| {
            halves.clear();
            columns(&inflate(input, LIMIT)?, stride, &mut halves)?;
            Some(halves.clone())
        };
        let points = words(&unpacked(14)?);
        let mut indices: Vec<u32> = unpacked(3)?.into_iter().map(u32::from).collect();
        let shapes = words(&unpacked(10)?);
        if shapes.len() / 5 < shaped as usize {
            return None;
        }
        let count = (points.len() / 7) as u32;
        for (part, span) in spans.iter().flat_map(|spans| parts.iter().zip(spans)) {
            let run = indices.get_mut(span.start as usize..span.end as usize)?;
            if part.first.checked_add(part.count)? > count || run.iter().any(|&i| i >= part.count) {
                return None;
            }
            run.iter_mut().for_each(|i| *i += part.first);
        }
        // A point names its part and its bones.
        let moving = (BONES + PIVOTS) as u8;
        for (part, name) in parts.iter().zip(0..) {
            let own = part.first as usize * 7..(part.first + part.count) as usize * 7;
            let fits =
                |p: &[u32]| p[1] >> 16 == name && p[4].to_le_bytes().iter().all(|&b| b < moving);
            if !points[own].chunks_exact(7).all(fits) {
                return None;
            }
        }

        let paints = inflate(input, LIMIT)?;
        let mut paints = paints.as_slice();
        let worn = match coat {
            CatCoat::Ginger => 0,
            CatCoat::Grey => 1,
            CatCoat::Black => 2,
            CatCoat::White => 3,
        };
        take(&mut paints, worn * (16 + 4 * 3 * (PARTS.len() + 4)))?;
        let mut size = || Some([uint(&mut paints)?, uint(&mut paints)?]);
        let (face, sheet) = (size()?, size()?);
        for part in &mut parts {
            part.color = wide(floats(&mut paints)?, 1.);
            let [x, y, w, h] = part.map;
            let [across, down] = sheet.map(|n| n as f32);
            part.map = [x / across, y / down, w / across, h / down];
        }
        let mut dyes = [[0.; 4]; 4];
        for dye in &mut dyes {
            *dye = wide(floats(&mut paints)?, 1.);
        }
        let skip = |input: &mut &[u8], coats: usize| {
            for _ in 0..2 * coats {
                let packed = uint(input)?;
                take(input, 4 + packed)?;
            }
            Some(())
        };
        skip(input, worn)?;
        let face = pigment(&inflate(input, LIMIT)?, face, usize::MAX)?;
        let sheet = pigment(&inflate(input, LIMIT)?, sheet, LEVELS)?;
        skip(input, 3 - worn)?;

        let model = Self {
            spans,
            flank: parts[THIGH_R].map,
            dyes,
            tones: match coat {
                CatCoat::Ginger => [0., 0.],
                CatCoat::Grey => [0.2, 0.],
                CatCoat::Black => [1., 0.],
                CatCoat::White => [0., 1.],
            },
            along,
            pivots,
            damp,
            toe,
            scales,
            motion: cast_slice(&motion).to_vec(),
            extras,
        };
        let mesh = Mesh {
            points,
            indices,
            shapes,
            parts,
            face,
            sheet,
        };
        Some((model, mesh))
    }

    fn numbers(&self, index: usize) -> Numbers<'_> {
        Numbers(self.motion[index * ROW..][..ROW].iter().zip(&self.scales))
    }

    /// The numbers that only this movement has.
    fn extra(&self, which: usize, index: usize) -> Option<Numbers<'_>> {
        let (range, at) = &self.extras[which];
        let width = EXTRAS[which].1;
        let skip = ROW + EXTRAS[..which].iter().map(|(_, n)| n).sum::<usize>();
        range.contains(&index).then(|| {
            let row = &self.motion[at + (index - range.start) * width..][..width];
            Numbers(row.iter().zip(&self.scales[skip..]))
        })
    }

    /// `density` is the picture's pixels per point. `raised` leaves out the shadows on the floor. `cut` adds the
    /// picture of what lies before the ball in the lap.
    pub fn pose(&self, index: usize, density: f32, raised: bool, cut: bool, out: &mut Posed) {
        let mut row = self.numbers(index);
        let mut nodes: Vec<Place> = (0..BONES)
            .map(|_| Place {
                at: row.take(),
                turn: row.take(),
                size: [1.; 3],
            })
            .collect();
        for bone in [HIPS, LUMBAR, RIBS, CHEST] {
            nodes[bone].size = [row.one(); 3];
        }
        let eyes: [[f32; 5]; 2] = [row.take(), row.take()];
        let whiskers: [Quat; 4] = std::array::from_fn(|_| row.take());
        let heels: [[f32; 3]; 2] = [row.take(), row.take()];
        let thighs: [[V3; 2]; 2] = std::array::from_fn(|_| [row.take(), row.take()]);
        let jaw = row.one();
        let smile: [f32; 2] = row.take();
        let curl: [f32; 4] = row.take();
        let [fold, fore, tip] = row.take();
        let gaze = row.take();
        let [az, side, roll, ground, offset] = row.take();
        let [floor, cheek, end] = row.take();
        let cuffs: [[f32; 3]; 2] = [row.take(), row.take()];
        let [soles, lick] = row.take();
        let held = row.on();
        let ball: V3 = row.take();
        let shade = row.one();

        const STILL: Quat = [0., 0., 0., 1.];
        const WHOLE: V3 = [1.; 3];
        let on = |pivot: usize, shift: V3, turned: Quat, size: V3| {
            let (bone, at) = self.pivots[pivot - BONES];
            nodes[bone].on(add(at, shift), turned, size)
        };
        let mut moving = Vec::with_capacity(PIVOTS);
        for (i, [x, y, ..]) in eyes.iter().enumerate() {
            let (_, [rest_x, rest_y, _]) = self.pivots[EYES + i - BONES];
            moving.push(on(EYES + i, [x - rest_x, y - rest_y, 0.], STILL, WHOLE));
        }
        moving.extend((0..4).map(|i| on(WHISKERS + i, [0.; 3], whiskers[i], WHOLE)));
        moving.extend((0..2).map(|i| {
            on(
                HEELS + i,
                [0.; 3],
                STILL,
                [heels[i][0], heels[i][0], heels[i][1]],
            )
        }));
        moving.extend((0..2).map(|i| on(BOOTS + i, [0.; 3], STILL, [heels[i][2]; 3])));
        moving.extend((0..2).map(|i| {
            let (_, rest) = self.pivots[THIGHS + i - BONES];
            on(THIGHS + i, sub(thighs[i][0], rest), STILL, thighs[i][1])
        }));
        // The flake, its bead and the ball are on no bone.
        moving.extend(
            [Place {
                at: ball,
                turn: STILL,
                size: [0.99; 3],
            }; 3],
        );
        nodes.extend(moving);
        debug_assert_eq!(nodes.len(), BONES + PIVOTS);

        out.blends.clear();
        out.moves.clear();
        out.moves.resize(PARTS.len(), [0; 2]);
        let lighter = out.lighter;
        let Posed { blends, moves, .. } = &mut *out;
        let mut bend = |part: usize, weights: &[f32]| {
            let first = blends.len() as u32;
            let some = weights.iter().zip(0..).filter(|(w, _)| **w != 0.);
            blends.extend(some.map(|(&weight, shape)| Blend { shape, weight }));
            moves[part] = [first, blends.len() as u32 - first];
        };
        for (i, [.., a, b, c]) in eyes.into_iter().enumerate() {
            bend(2 * i, &[a, b, c]);
            bend(2 * i + 1, &[a, b, c]);
        }
        bend(SMILE, &smile);
        bend(FUR, &[jaw]);
        bend(COAT, &curl);
        let opened = |amount: f32| -> [f32; OPENING as usize] {
            std::array::from_fn(|k| (1. - (amount * OPENING - (k as f32 + 1.)).abs()).max(0.))
        };
        bend(THROAT, &opened(jaw));
        bend(TONGUE, &opened(jaw));
        bend(LICK, &opened(lick));

        let mut shown = [true; PARTS.len()];
        shown[FOLDED..].fill(false);
        // At fewer pixels a point, one sample a pixel leaves only dots of something so thin.
        shown[HAIRS..SHADOWLESS].fill(!lighter || density >= 8.);
        for (i, [set, ..]) in cuffs.iter().enumerate() {
            if *set > 0.5 {
                shown[CUFFS + i + 2 * (set.round() as usize - 1).min(1)] = true;
            }
        }
        shown[THROAT] = jaw > 0.;
        shown[TONGUE] = jaw > 1. / OPENING;
        shown[LICK] = lick > 0.;
        if let Some(mut row) = self.extra(0, index) {
            bend(SLEEVE_R, &row.take::<16>());
        }
        if let Some(mut row) = self.extra(1, index)
            && row.on()
        {
            shown[HEEL_R] = false;
            shown[FOLDED] = true;
            bend(FOLDED, &row.take::<16>());
            bend(THIGH_R, &row.take::<1>());
        }
        let mut wet = Wet::default();
        if let Some(mut row) = self.extra(2, index) {
            let icy = row.on();
            let ice = Place {
                at: row.take(),
                turn: row.take(),
                size: [row.one(); 3],
            };
            let melting = row.take::<13>();
            let white = row.take();
            let bloom = row.one();
            wet = Wet {
                white,
                bloom: if icy { bloom } else { 0. },
                damp: row.on(),
                trail: wide(row.take(), row.one()),
                patch: [row.one(), row.one(), 0., 0.],
                ..wet
            };
            let bead = row.on();
            let (at, turn, radii) = (row.take(), row.take(), row.take());
            wet.bead = wide(radii, row.one());
            nodes[FLAKE_AT] = ice;
            nodes[BEAD_AT] = Place {
                at,
                turn,
                size: radii,
            };
            shown[FLAKE] = icy;
            shown[ICE] = icy;
            shown[BEAD] = bead;
            bend(FLAKE, &melting);
            bend(ICE, &melting);
        }

        // The camera looks at the floor in the middle of the picture, from two degrees above it.
        let (sin, cos) = 2f32.to_radians().sin_cos();
        let (az_sin, az_cos) = az.to_radians().sin_cos();
        let toward = [az_sin * cos, sin, az_cos * cos];
        let focus = (FLOOR - SIZE[1] / 2.) / (SCALE * cos);
        let target = [-offset * az_cos, focus, offset * az_sin];
        let eye = Eye::new(add(target, times(toward, 12.)), target);
        let half = SIZE.map(|n| n / SCALE / 2.);
        let clip = |far| eye.frame([-half[0], half[0], -half[1], half[1], 0.05, far], -1.);

        // The agent turns this picture by the roll. Turn the lights back, so they stay above on screen.
        let (sin, cos) = (-roll.to_radians() / 2.).sin_cos();
        let level = wide(times(toward, sin), cos);
        let lit = |v: V3| turn(level, v);
        let key = lit([-3.37 * side, 4.8, 0.34 + 1.95 * (1. - side)]);
        let [x, _, z] = times(add(nodes[HIPS].at, nodes[CHEST].at), 0.5);
        let sun = Eye::new(add(key, [x, 0., z]), [x, 0., z]);
        let up = lit([0., 1., 0.]);
        let seen = |v: V3| wide(eye.sees(unit(v)), 0.);

        let tail = |i: usize| wide(nodes[TAIL + i].at, 0.);
        let body = {
            let trunk = [
                (HIPS, 0.48),
                (LUMBAR, 0.43),
                (RIBS, 0.43),
                (CHEST, 0.37),
                (NECK, 0.36),
                (HEAD, 0.547),
            ];
            let limbs = LEGS.map(|[paw, haunch, ..]| [(haunch, 0.388), (paw, 0.16)]);
            let mut all = trunk.into_iter().chain(limbs.into_iter().flatten());
            std::array::from_fn(|_| {
                all.next()
                    .map_or([0.; 4], |(bone, r)| wide(nodes[bone].at, r))
            })
        };
        let cuff = |i: usize| {
            let [_, weight, grounded] = cuffs[i];
            let [_, _, hock, foot] = LEGS[i].map(|bone| nodes[bone]);
            let hocked = back(hock.turn);
            let floor = (foot.at[1] - 0.1173).max(0.) * 0.46 - hock.at[1];
            Cuff {
                foot: wide(turn(hocked, sub(foot.at, hock.at)), weight),
                turn: both(hocked, foot.turn),
                up: wide(
                    turn(hocked, [0., 1., 0.]),
                    if grounded > 0.5 { floor } else { -1000. },
                ),
            }
        };
        let mut frame = Frame {
            clip: clip(40.),
            view: eye.view(),
            shadow: sun.frame([-2.6, 2.6, -2.6, 3.4, 0.5, 13.], 0.),
            lights: [
                seen(key),
                seen(lit([2.4 * side, 3., -3.5])),
                seen(lit([-3. * side, 1., -2.])),
                seen(lit([-0.95 * side, -1.6, 3.55])),
            ],
            dome: seen(up),
            up: wide(up, 0.),
            wrap: wide(lit([-0.705, 0.523, 0.473]), 0.),
            body,
            coat: [self.tones[0], self.tones[1], soles, density],
            gaze,
            fold: [fold, 0., 0., 0.],
            flank: self.flank,
            thighs: [nodes[THIGHS].inverse(), nodes[THIGHS + 1].inverse()],
            tail: [3, 6, 9, 12, 15].map(tail),
            plume: [11, 14, 17, 19].map(tail),
            fore: wide(nodes[LEGS[0][0]].at, fore),
            tip: wide(nodes[TAIL_END].at, tip),
            toe: wide(self.toe, self.damp as f32),
            trail: wet.trail,
            damp: wet.patch,
            bead: wet.bead,
            ball: wide(unit(key), shade),
            cuffs: [cuff(0), cuff(1)],
            dyes: self.dyes,
            // The light around the flake comes after the shadows.
            ice: wide(wet.white, 0.),
        };

        out.pads.clear();
        if floor > 0.5 && !raised {
            let mut pad = |bone: usize, [width, depth, opacity, height]: [f32; 4], weight: f32| {
                let [x, y, z] = nodes[bone].at;
                let a = opacity * weight * ground * (-2.65 * (y - height)).exp().min(1.);
                // Fainter than one step of a colour, it only costs.
                if a > 0.002 {
                    out.pads
                        .push([[x, 0.001, z, 0.], [width / 2., depth / 2., a, 0.]]);
                }
            };
            pad(HIPS, [3.55, 3.86, 0.42, 0.74], 1.);
            pad(CHEST, [2.79, 3.23, 0.46, 0.63], 1.);
            for [paw, haunch, _, foot] in LEGS {
                pad(paw, [0.87, 1.19, 0.47, 0.131], 1.);
                pad(foot, [1., 1.1, 0.54, 0.14], 1.);
                pad(haunch, [1.5, 1.95, 0.41, 0.55], 1.);
            }
            for i in (0..=20).step_by(2) {
                pad(TAIL + i, [0.97, 0.94, 0.27, 0.19], 1.);
            }
            pad(HEAD, [2.14, 1.84, 0.54, 0.6], cheek);
            pad(TAIL_END, [0.62, 0.57, 0.38, 0.155], end);
            let depth = |p: &[[f32; 4]; 2]| dot([p[0][0], p[0][1], p[0][2]], toward);
            out.pads.sort_by(|a, b| depth(a).total_cmp(&depth(b)));
        }
        out.shadows = out.pads.len();
        out.bloom = wet.bloom > 0.;
        if out.bloom {
            let size = 2.32 * nodes[FLAKE_AT].size[0];
            out.pads
                .push([wide(nodes[FLAKE_AT].at, 0.), [size, size, wet.bloom, 0.]]);
        }

        out.bones.clear();
        out.turns.clear();
        for (i, node) in nodes.iter().enumerate() {
            let rows = node.rows(self.along.get(i).copied().unwrap_or(0.));
            out.bones.extend(rows);
            // The skin's normals turn with the bones as they are.
            out.turns
                .extend(if i < BONES { rows } else { node.turns() });
        }

        let spans = &self.spans[usize::from(lighter)];
        let runs = |list: &mut Vec<Range<u32>>, parts: &mut dyn Iterator<Item = usize>| {
            list.clear();
            for part in parts {
                let span = spans[part].clone();
                match list.last_mut() {
                    Some(last) if last.end == span.start => last.end = span.end,
                    _ => list.push(span),
                }
            }
        };
        runs(
            &mut out.casters,
            &mut (SHADOWLESS..PARTS.len()).filter(|&p| match p {
                THROAT | TONGUE | LICK | BEAD => false,
                BALL => held,
                _ => shown[p],
            }),
        );
        runs(
            &mut out.solid,
            &mut (0..BEAD).filter(|&p| shown[p] && !matches!(p, FUR | COAT)),
        );
        out.face = spans[FUR].clone();
        out.coat = spans[COAT].clone();
        out.damp = wet.damp.then(|| spans[SLEEVE_R].clone());
        out.bead = shown[BEAD].then(|| spans[BEAD].clone());
        out.ball = spans[BALL].clone();
        let [x, y, z] = eye.sees(sub(ball, eye.at()));
        out.lap = [SIZE[0] / 2. + SCALE * x, SIZE[1] / 2. - SCALE * y];
        frame.ice[3] = out.shadows as f32;
        out.front = cut.then(|| {
            Box::new(Frame {
                clip: clip(-z - 0.01),
                ..frame
            })
        });
        out.frame = Some(Box::new(frame));
    }
}

#[cfg(feature = "test-support")]
impl Posed {
    /// The picture upside down, as WebGL keeps it, so that the samples of each pixel lie where the rig had them.
    pub fn turn_over(&mut self) {
        for frame in [&mut self.frame, &mut self.front].into_iter().flatten() {
            for column in &mut frame.clip {
                column[1] *= -1.;
            }
        }
        self.lap[1] = SIZE[1] - self.lap[1];
    }
}

/// What the flake leaves on her paw.
#[derive(Default)]
struct Wet {
    white: V3,
    bloom: f32,
    damp: bool,
    /// The way the water runs, and how wet it is.
    trail: [f32; 4],
    /// Its size and its shade.
    patch: [f32; 4],
    /// The half axes of the bead, and its shine.
    bead: [f32; 4],
}

#[cfg(any(test, feature = "test-support"))]
pub(super) mod testing;

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    fn layout(name: &str) -> (Vec<(String, usize)>, usize) {
        let module = naga::front::wgsl::parse_str(WGSL)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(WGSL)));
        let ty = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some(name));
        let naga::TypeInner::Struct { members, span } = &ty.expect(name).1.inner else {
            panic!("{name} is not a struct");
        };
        let member = |m: &naga::StructMember| (m.name.clone().unwrap(), m.offset as usize);
        (members.iter().map(member).collect(), *span as usize)
    }

    #[test]
    fn the_shader_is_valid() {
        let module = naga::front::wgsl::parse_str(WGSL).unwrap();
        let all = naga::valid::ValidationFlags::all();
        naga::valid::Validator::new(all, naga::valid::Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(WGSL)));
    }

    macro_rules! same_layout {
        ($ty:ident, $($field:ident),+) => {
            let (fields, size) = layout(stringify!($ty));
            let own = [$((stringify!($field).to_owned(), offset_of!($ty, $field))),+];
            assert_eq!((fields.as_slice(), size), (own.as_slice(), size_of::<$ty>()));
        };
    }

    #[test]
    fn what_the_gpu_reads_lies_where_the_shader_looks() {
        same_layout!(
            Frame, clip, view, shadow, lights, dome, up, wrap, body, coat, gaze, fold, flank,
            thighs, tail, plume, fore, tip, toe, trail, damp, bead, ball, cuffs, dyes, ice
        );
        same_layout!(Cuff, foot, turn, up);
        same_layout!(Blend, shape, weight);
        same_layout!(
            Part, first, count, shapes, kind, surface, color, emissive, socket, map, low, size
        );
    }

    #[test]
    fn each_part_has_its_own_place() {
        let places = [
            SMILE, FUR, THIGH_R, SLEEVE_R, HEEL_R, COAT, FOLDED, CUFFS, THROAT, TONGUE, LICK,
            FLAKE, ICE, BEAD, BALL,
        ];
        let names = places.map(|p| PARTS[p]);
        assert_eq!(
            names,
            [
                "Smile",
                "Ginger",
                "ThighR",
                "SleeveR",
                "HeelR",
                "Coat",
                "FoldedHeel",
                "CuffRSock",
                "Yawn",
                "Tongue",
                "GroomingTongue",
                "Dendrite0",
                "Dendrite1",
                "Meltwater",
                "Ball",
            ]
        );
    }

    #[test]
    fn the_bones_of_a_point_share_it_and_no_more() {
        let set = crate::cat::testing::ginger_or_fixture();
        for point in set.mesh.as_ref().unwrap().points.chunks_exact(7) {
            let shares = [0, 10, 20].map(|at| point[5] >> at & 1023);
            assert!(shares.iter().sum::<u32>() <= 1023, "{shares:?}");
        }
    }

    #[test]
    fn whiskers_come_before_what_casts_a_shadow() {
        assert_eq!(PARTS[HAIRS], "WhiskerR0");
        assert_eq!(PARTS[SHADOWLESS], "Inner");
    }
}
