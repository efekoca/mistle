//! Portable build-time PNG baking for sprite atlases.
//!
//! Decodes source PNGs into premultiplied BGRA8 bytes in Display P3 (default) or sRGB
//! and runs the same sprite presence and gutter checks as the macOS Swift converters.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek};
use std::path::Path;

use png::{BitDepth, ColorType, Info, Transformations};
use serde::Deserialize;

use effects_core::cat::{Facing, art as cat_art};

use crate::atlas::{CAT_COATS, PLOW_SIZE, SNOWMAN_SIZE, TREE_SIZE, VISITOR_SIZE};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub struct Error(String);

impl Error {
    fn msg(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Self(err.to_string())
    }
}

impl From<png::DecodingError> for Error {
    fn from(err: png::DecodingError) -> Self {
        Self(err.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(err: serde_json::Error) -> Self {
        Self(err.to_string())
    }
}

/// Output color space for baked sprite atlases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetColorSpace {
    DisplayP3,
    Srgb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColorSpace {
    Srgb,
    DisplayP3,
}

// Linear sRGB -> linear Display P3 from the standard D65 (0.3127, 0.3290) primaries:
// sRGB (0.64, 0.33), (0.30, 0.60), (0.15, 0.06);
// Display P3 (0.68, 0.32), (0.265, 0.69), (0.15, 0.06).
const SRGB_TO_P3: [[f64; 3]; 3] = [
    [2_442_703.0 / 2_969_989.0, 527_286.0 / 2_969_989.0, 0.0],
    [621_563.0 / 18_725_049.0, 18_103_486.0 / 18_725_049.0, 0.0],
    [
        281_089.0 / 16_454_667.0,
        10_721_482.0 / 148_092_003.0,
        134_840_720.0 / 148_092_003.0,
    ],
];

// Exact inverse of `SRGB_TO_P3` (linear Display P3 -> linear sRGB, D65 primaries).
const P3_TO_SRGB: [[f64; 3]; 3] = [
    [3_685_649.0 / 3_008_840.0, -676_809.0 / 3_008_840.0, 0.0],
    [
        -5_617_931.0 / 133_579_120.0,
        139_197_051.0 / 133_579_120.0,
        0.0,
    ],
    [
        -1_323_971.0 / 67_420_360.0,
        -1_514_763.0 / 19_262_960.0,
        148_092_003.0 / 134_840_720.0,
    ],
];

// Matches CoreGraphics's 8-bit premultiplication (exact nearest integer for c*a / 255).
fn premultiply(c: u8, a: u8) -> u8 {
    ((u16::from(c) * u16::from(a) + 127) / 255) as u8
}

fn srgb_to_linear(u: f64) -> f64 {
    if u <= 0.04045 {
        u / 12.92
    } else {
        ((u + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    if u <= 0.0031308 {
        12.92 * u
    } else {
        1.055 * u.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_to_linear_lut() -> [f64; 256] {
    std::array::from_fn(|i| srgb_to_linear(i as f64 / 255.0))
}

fn srgb_to_p3(r: u8, g: u8, b: u8, to_linear: &[f64; 256]) -> [u8; 3] {
    let lr = to_linear[usize::from(r)];
    let lg = to_linear[usize::from(g)];
    let lb = to_linear[usize::from(b)];
    let pr = SRGB_TO_P3[0][0] * lr + SRGB_TO_P3[0][1] * lg;
    let pg = SRGB_TO_P3[1][0] * lr + SRGB_TO_P3[1][1] * lg;
    let pb = SRGB_TO_P3[2][0] * lr + SRGB_TO_P3[2][1] * lg + SRGB_TO_P3[2][2] * lb;
    [
        (linear_to_srgb(pr) * 255.0).round() as u8,
        (linear_to_srgb(pg) * 255.0).round() as u8,
        (linear_to_srgb(pb) * 255.0).round() as u8,
    ]
}

/// Converts linear Display P3 RGB to clamped linear sRGB.
pub fn p3_linear_to_srgb_linear([r, g, b]: [f64; 3]) -> [f64; 3] {
    [
        (P3_TO_SRGB[0][0] * r + P3_TO_SRGB[0][1] * g).clamp(0.0, 1.0),
        (P3_TO_SRGB[1][0] * r + P3_TO_SRGB[1][1] * g).clamp(0.0, 1.0),
        (P3_TO_SRGB[2][0] * r + P3_TO_SRGB[2][1] * g + P3_TO_SRGB[2][2] * b).clamp(0.0, 1.0),
    ]
}

/// Converts sRGB-transfer-encoded Display P3 RGB to encoded sRGB, clamping out-of-gamut channels.
pub fn p3_encoded_to_srgb_encoded([r, g, b]: [f64; 3]) -> [f64; 3] {
    let linear =
        p3_linear_to_srgb_linear([srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b)]);
    linear.map(linear_to_srgb)
}

fn p3_to_srgb(r: u8, g: u8, b: u8, to_linear: &[f64; 256]) -> [u8; 3] {
    let linear = p3_linear_to_srgb_linear([
        to_linear[usize::from(r)],
        to_linear[usize::from(g)],
        to_linear[usize::from(b)],
    ]);
    [
        (linear_to_srgb(linear[0]) * 255.0).round() as u8,
        (linear_to_srgb(linear[1]) * 255.0).round() as u8,
        (linear_to_srgb(linear[2]) * 255.0).round() as u8,
    ]
}

/// Converts premultiplied Display P3 BGRA8 pixels in place to premultiplied sRGB BGRA8.
pub fn premultiplied_bgra_p3_to_srgb(pixels: &mut [u8]) {
    assert_eq!(
        pixels.len() % 4,
        0,
        "BGRA pixel buffer length must be a multiple of 4"
    );
    for px in pixels.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
            continue;
        }
        let alpha = f64::from(a);
        let straight = [
            (f64::from(px[2]) / alpha).min(1.0),
            (f64::from(px[1]) / alpha).min(1.0),
            (f64::from(px[0]) / alpha).min(1.0),
        ];
        let srgb = p3_encoded_to_srgb_encoded(straight);
        let r = (srgb[0] * 255.0).round() as u8;
        let g = (srgb[1] * 255.0).round() as u8;
        let b = (srgb[2] * 255.0).round() as u8;
        px[0] = premultiply(b, a);
        px[1] = premultiply(g, a);
        px[2] = premultiply(r, a);
    }
}

fn detect_color_space(info: &Info<'_>, label: &str) -> Result<ColorSpace> {
    if let Some(cicp) = info.coding_independent_code_points {
        return match (
            cicp.color_primaries,
            cicp.transfer_function,
            cicp.matrix_coefficients,
            cicp.is_video_full_range_image,
        ) {
            (12, 13, 0, true) => Ok(ColorSpace::DisplayP3),
            (1, 13, 0, true) => Ok(ColorSpace::Srgb),
            other => Err(Error::msg(format!(
                "Unsupported cICP color tag {other:?} in {label}"
            ))),
        };
    }
    if let Some(profile) = info.icc_profile.as_deref() {
        let desc = icc_description(profile)
            .ok_or_else(|| Error::msg(format!("Unreadable ICC profile in {label}")))?;
        if desc.contains("Display P3") {
            return Ok(ColorSpace::DisplayP3);
        }
        if desc.contains("sRGB") {
            return Ok(ColorSpace::Srgb);
        }
        return Err(Error::msg(format!(
            "Unsupported ICC profile {desc:?} in {label}"
        )));
    }
    if info.srgb.is_some() {
        return Ok(ColorSpace::Srgb);
    }
    if info.source_chromaticities.is_none() && info.source_gamma.is_none() {
        // CoreGraphics treats untagged RGB PNGs as sRGB.
        return Ok(ColorSpace::Srgb);
    }
    Err(Error::msg(format!(
        "Unsupported gAMA/cHRM color tag without sRGB/iCCP/cICP in {label}"
    )))
}

fn icc_description(profile: &[u8]) -> Option<String> {
    let count =
        usize::try_from(u32::from_be_bytes(profile.get(128..132)?.try_into().ok()?)).ok()?;
    for i in 0..count {
        let entry = profile.get(132 + i * 12..144 + i * 12)?;
        if &entry[0..4] != b"desc" {
            continue;
        }
        let off = usize::try_from(u32::from_be_bytes(entry[4..8].try_into().ok()?)).ok()?;
        let len = usize::try_from(u32::from_be_bytes(entry[8..12].try_into().ok()?)).ok()?;
        let tag = profile.get(off..off.checked_add(len)?)?;
        if tag.starts_with(b"mluc") {
            let records =
                usize::try_from(u32::from_be_bytes(tag.get(8..12)?.try_into().ok()?)).ok()?;
            let rec_size =
                usize::try_from(u32::from_be_bytes(tag.get(12..16)?.try_into().ok()?)).ok()?;
            if records == 0 || rec_size < 12 {
                return None;
            }
            let rec = tag.get(16..16 + rec_size)?;
            let str_len =
                usize::try_from(u32::from_be_bytes(rec.get(4..8)?.try_into().ok()?)).ok()?;
            let str_off =
                usize::try_from(u32::from_be_bytes(rec.get(8..12)?.try_into().ok()?)).ok()?;
            let bytes = tag.get(str_off..str_off.checked_add(str_len)?)?;
            if bytes.len() % 2 != 0 {
                return None;
            }
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            return String::from_utf16(&units).ok();
        }
        if tag.starts_with(b"desc") {
            let ascii_len =
                usize::try_from(u32::from_be_bytes(tag.get(8..12)?.try_into().ok()?)).ok()?;
            let raw = tag.get(12..12usize.checked_add(ascii_len)?)?;
            let trimmed = raw.strip_suffix(&[0]).unwrap_or(raw);
            return std::str::from_utf8(trimmed).ok().map(str::to_owned);
        }
    }
    None
}

enum Conversion {
    None,
    SrgbToP3([f64; 256]),
    P3ToSrgb([f64; 256]),
}

fn in_any_rect(col: usize, row: usize, rects: &[[usize; 4]]) -> bool {
    rects.iter().any(|&[x, y, w, h]| {
        (x..x.saturating_add(w)).contains(&col) && (y..y.saturating_add(h)).contains(&row)
    })
}

fn decode_bgra_reader<R: BufRead + Seek>(
    reader: R,
    expected: [usize; 2],
    require_p3: bool,
    target: TargetColorSpace,
    skip_conversion_rects: &[[usize; 4]],
    label: &str,
) -> Result<Vec<u8>> {
    let mut decoder = png::Decoder::new(reader);
    decoder.set_transformations(
        Transformations::EXPAND | Transformations::STRIP_16 | Transformations::ALPHA,
    );
    let mut png_reader = decoder.read_info()?;
    let info = png_reader.info();
    let width = info.width as usize;
    let height = info.height as usize;
    if [width, height] != expected {
        return Err(Error::msg(format!(
            "Expected a {} × {} {label} sprite sheet, got {width} × {height}",
            expected[0], expected[1]
        )));
    }
    let space = detect_color_space(info, label)?;
    if require_p3 && space != ColorSpace::DisplayP3 {
        return Err(Error::msg(format!(
            "Expected {} × {} Display P3 sheet for {label}",
            expected[0], expected[1]
        )));
    }

    let buf_size = png_reader
        .output_buffer_size()
        .ok_or_else(|| Error::msg(format!("PNG buffer size overflow in {label}")))?;
    let mut raw = vec![0u8; buf_size];
    let frame = png_reader.next_frame(&mut raw)?;
    let (color_type, bit_depth) = (frame.color_type, frame.bit_depth);
    if bit_depth != BitDepth::Eight {
        return Err(Error::msg(format!(
            "Unexpected bit depth {bit_depth:?} in {label}"
        )));
    }
    let src = &raw[..frame.buffer_size()];
    let mut pixels = vec![0u8; width * height * 4];
    let conversion = match (space, target) {
        (ColorSpace::Srgb, TargetColorSpace::DisplayP3) => {
            Conversion::SrgbToP3(srgb_to_linear_lut())
        }
        (ColorSpace::DisplayP3, TargetColorSpace::Srgb) => {
            Conversion::P3ToSrgb(srgb_to_linear_lut())
        }
        (ColorSpace::Srgb, TargetColorSpace::Srgb)
        | (ColorSpace::DisplayP3, TargetColorSpace::DisplayP3) => Conversion::None,
    };

    let write_pixel = |idx: usize, dst: &mut [u8], r: u8, g: u8, b: u8, a: u8| {
        if a == 0 {
            return;
        }
        let [r, g, b] = if !skip_conversion_rects.is_empty()
            && in_any_rect(idx % width, idx / width, skip_conversion_rects)
        {
            [r, g, b]
        } else {
            match &conversion {
                Conversion::None => [r, g, b],
                Conversion::SrgbToP3(lut) => srgb_to_p3(r, g, b, lut),
                Conversion::P3ToSrgb(lut) => p3_to_srgb(r, g, b, lut),
            }
        };
        dst[0] = premultiply(b, a);
        dst[1] = premultiply(g, a);
        dst[2] = premultiply(r, a);
        dst[3] = a;
    };

    match color_type {
        ColorType::Rgba => {
            for (idx, (s, d)) in src
                .chunks_exact(4)
                .zip(pixels.chunks_exact_mut(4))
                .enumerate()
            {
                write_pixel(idx, d, s[0], s[1], s[2], s[3]);
            }
        }
        ColorType::GrayscaleAlpha => {
            for (idx, (s, d)) in src
                .chunks_exact(2)
                .zip(pixels.chunks_exact_mut(4))
                .enumerate()
            {
                write_pixel(idx, d, s[0], s[0], s[0], s[1]);
            }
        }
        other => {
            return Err(Error::msg(format!(
                "Unexpected PNG color type {other:?} in {label}"
            )));
        }
    }
    Ok(pixels)
}

fn decode_bgra(
    path: &Path,
    expected: [usize; 2],
    require_p3: bool,
    target: TargetColorSpace,
    skip_conversion_rects: &[[usize; 4]],
    label: &str,
) -> Result<Vec<u8>> {
    let file =
        File::open(path).map_err(|e| Error::msg(format!("{label} ({}): {e}", path.display())))?;
    decode_bgra_reader(
        BufReader::new(file),
        expected,
        require_p3,
        target,
        skip_conversion_rects,
        label,
    )
}

/// Bake `Tree.png` into premultiplied Display P3 BGRA bytes.
pub fn tree(path: &Path) -> Result<Vec<u8>> {
    tree_in(path, TargetColorSpace::DisplayP3)
}

/// Bake `Tree.png` into premultiplied BGRA bytes in `target`.
pub fn tree_in(path: &Path, target: TargetColorSpace) -> Result<Vec<u8>> {
    let pixels = decode_bgra(path, TREE_SIZE, false, target, &[], "tree")?;
    validate_tree(&pixels)?;
    Ok(pixels)
}

fn validate_tree(pixels: &[u8]) -> Result<()> {
    let [width, _] = TREE_SIZE;
    let check = |x: usize, y: usize, w: usize, h: usize| -> Result<()> {
        let mut n = 0usize;
        for row in (3 * y)..(3 * (y + h)) {
            for col in (3 * x)..(3 * (x + w)) {
                if pixels[(row * width + col) * 4 + 3] > 32 {
                    n += 1;
                }
            }
        }
        if !(n > w * h / 16 && n < w * h * 9) {
            return Err(Error::msg(format!(
                "Missing or opaque tree sprite at {x}, {y}"
            )));
        }
        Ok(())
    };
    for x in [1, 133] {
        check(x, 1, 130, 200)?;
    }
    check(265, 1, 130, 160)?;
    check(267, 163, 12, 40)?;
    check(295, 173, 24, 30)?;
    check(360, 169, 34, 34)?;
    for i in 0..12 {
        check(1 + i * 16, 204, 14, 17)?;
        check(193 + i * 16, 225, 14, 17)?;
    }
    for i in 0..13 {
        check(230 + 16 * (i % 7), 204 + 10 * (i / 7), 14, 8)?;
    }
    check(200, 204, 22, 22)?;
    for x in [1, 101] {
        for i in 0..5 {
            check(x + i * 18, 225, 16, 16)?;
        }
    }
    Ok(())
}

/// Bake `Plow.png` into premultiplied Display P3 BGRA bytes.
pub fn plow(path: &Path) -> Result<Vec<u8>> {
    plow_in(path, TargetColorSpace::DisplayP3)
}

/// Bake `Plow.png` into premultiplied BGRA bytes in `target`.
pub fn plow_in(path: &Path, target: TargetColorSpace) -> Result<Vec<u8>> {
    let pixels = decode_bgra(path, PLOW_SIZE, false, target, &[], "plow")?;
    validate_plow(&pixels)?;
    Ok(pixels)
}

fn validate_plow(pixels: &[u8]) -> Result<()> {
    let [width, _] = PLOW_SIZE;
    let check = |x: usize, y: usize, w: usize, h: usize| -> Result<()> {
        let rows = (3 * y)..(3 * (y + h));
        let cols = (3 * x)..(3 * (x + w));
        let mut visible = 0usize;
        for row in (rows.start - 1)..=rows.end {
            for col in (cols.start - 1)..=cols.end {
                let alpha = pixels[(row * width + col) * 4 + 3];
                if rows.contains(&row) && cols.contains(&col) {
                    if alpha > 32 {
                        visible += 1;
                    }
                } else if alpha != 0 {
                    return Err(Error::msg(format!(
                        "Plow sprite at {x}, {y} spills into gutter at {col}, {row}"
                    )));
                }
            }
        }
        if !(visible > w * h / 2 && visible < w * h * 9) {
            return Err(Error::msg(format!(
                "Missing or opaque plow sprite at {x}, {y}"
            )));
        }
        Ok(())
    };
    check(1, 1, 120, 59)?;
    check(1, 62, 94, 17)?;
    check(97, 62, 50, 40)?;
    check(149, 62, 34, 34)?;
    check(185, 62, 34, 34)?;
    for x in [123, 153, 183] {
        check(x, 1, 28, 28)?;
        check(x, 31, 28, 26)?;
    }
    Ok(())
}

const VISITOR_TILES: [(&str, usize, usize, usize, usize); 22] = [
    ("scarf-tail", 87, 49, 31, 16),
    ("arm-far", 120, 49, 24, 13),
    ("light-on", 43, 24, 22, 22),
    ("lantern", 91, 24, 16, 22),
    ("hand", 31, 61, 11, 8),
    ("thigh-far", 55, 64, 7, 15),
    ("shin-far", 147, 24, 7, 20),
    ("boot-far", 16, 61, 13, 11),
    ("thigh-near", 64, 64, 7, 15),
    ("shin-near", 146, 49, 7, 20),
    ("boot-near", 1, 61, 13, 11),
    ("torso", 109, 24, 21, 20),
    ("cloak", 1, 24, 40, 23),
    ("arm-near", 132, 24, 13, 20),
    ("head", 1, 1, 32, 21),
    ("hat", 103, 1, 52, 21),
    ("snow", 1, 49, 52, 10),
    ("glint", 44, 61, 5, 5),
    ("scarf", 55, 49, 30, 13),
    ("head-blink", 35, 1, 32, 21),
    ("head-happy", 69, 1, 32, 21),
    ("light-steady", 67, 24, 22, 22),
];

/// Bake `Visitor.png` into premultiplied Display P3 BGRA bytes.
pub fn visitor(path: &Path) -> Result<Vec<u8>> {
    visitor_in(path, TargetColorSpace::DisplayP3)
}

/// Bake `Visitor.png` into premultiplied BGRA bytes in `target`.
pub fn visitor_in(path: &Path, target: TargetColorSpace) -> Result<Vec<u8>> {
    let pixels = decode_bgra(path, VISITOR_SIZE, false, target, &[], "visitor")?;
    validate_visitor(&pixels)?;
    Ok(pixels)
}

fn validate_visitor(pixels: &[u8]) -> Result<()> {
    let [width, _] = VISITOR_SIZE;
    for (name, x, y, w, h) in VISITOR_TILES {
        let rows = (3 * y)..(3 * (y + h));
        let cols = (3 * x)..(3 * (x + w));
        let mut visible = 0usize;
        for row in (rows.start - 3)..(rows.end + 3) {
            for col in (cols.start - 3)..(cols.end + 3) {
                let alpha = pixels[(row * width + col) * 4 + 3];
                if rows.contains(&row) && cols.contains(&col) {
                    if alpha > 32 {
                        visible += 1;
                    }
                } else if alpha != 0 {
                    return Err(Error::msg(format!(
                        "Visitor {name} spills into gutter at {col}, {row}"
                    )));
                }
            }
        }
        if !(visible > w * h / 2 && visible < w * h * 9) {
            return Err(Error::msg(format!("Missing or opaque visitor {name}")));
        }
    }
    Ok(())
}

const SNOWMAN_SCALE: usize = 6;
const SNOWMAN_TILES: [(&str, usize, usize, f64, f64); 13] = [
    ("hat-top", 4, 4, 48.0, 30.0),
    ("hat-beanie", 60, 4, 36.0, 31.5),
    ("hat-beanie-small", 104, 4, 36.0, 31.5),
    ("scarf", 4, 44, 27.5, 29.0),
    ("scarf-small", 40, 44, 27.5, 29.0),
    ("scarf", 76, 44, 27.5, 29.0),
    ("scarf-small", 112, 44, 27.5, 29.0),
    ("coal-1", 4, 84, 5.0, 5.0),
    ("coal-2", 20, 84, 5.0, 5.0),
    ("coal-3", 36, 84, 5.0, 5.0),
    ("coal-small", 52, 84, 5.0, 5.0),
    ("nose-carrot", 68, 84, 12.0, 5.0),
    ("nose-carrot-small", 88, 84, 12.0, 5.0),
];

/// Bake `Snowman.png` into premultiplied Display P3 BGRA bytes.
pub fn snowman(path: &Path) -> Result<Vec<u8>> {
    snowman_in(path, TargetColorSpace::DisplayP3)
}

/// Bake `Snowman.png` into premultiplied BGRA bytes in `target`.
pub fn snowman_in(path: &Path, target: TargetColorSpace) -> Result<Vec<u8>> {
    let pixels = decode_bgra(path, SNOWMAN_SIZE, false, target, &[], "snowman")?;
    validate_snowman(&pixels)?;
    Ok(pixels)
}

fn validate_snowman(pixels: &[u8]) -> Result<()> {
    let [width, _] = SNOWMAN_SIZE;
    let mut alpha: Vec<u8> = pixels.chunks_exact(4).map(|p| p[3]).collect();
    for (name, x, y, w, h) in SNOWMAN_TILES {
        let rows = (SNOWMAN_SCALE * y)..(SNOWMAN_SCALE * y + (h * SNOWMAN_SCALE as f64) as usize);
        let cols = (SNOWMAN_SCALE * x)..(SNOWMAN_SCALE * x + (w * SNOWMAN_SCALE as f64) as usize);
        let mut visible = 0usize;
        for row in rows.clone() {
            for col in cols.clone() {
                let index = row * width + col;
                if alpha[index] > 32 {
                    visible += 1;
                }
                alpha[index] = 0;
            }
        }
        let area = rows.len() * cols.len();
        if !(visible > area / 4 && visible < area) {
            return Err(Error::msg(format!(
                "Missing or opaque snowman {name} at {x}, {y}"
            )));
        }
    }
    if let Some(index) = alpha.iter().position(|&a| a != 0) {
        return Err(Error::msg(format!(
            "Snowman pixels outside sprite bounds at {}, {}",
            index % width,
            index / width
        )));
    }
    Ok(())
}

#[derive(Deserialize)]
struct CatArt {
    atlas: CatAtlasMeta,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatAtlasMeta {
    size_pt: [usize; 2],
    size_px: [usize; 2],
    scale: usize,
    gutter_pt: usize,
    bytes_per_coat: usize,
    tile_count: usize,
    tile_order: Vec<String>,
    boxes: HashMap<String, [usize; 4]>,
}

fn validate_cat_meta(atlas: &CatAtlasMeta) -> Result<([usize; 2], usize)> {
    let [width, height] = atlas.size_px;
    let bytes = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| Error::msg("Cat atlas size overflow"))?;
    if atlas.scale != 3
        || atlas.gutter_pt != 1
        || atlas.size_px != [3 * atlas.size_pt[0], 3 * atlas.size_pt[1]]
    {
        return Err(Error::msg("Invalid cat atlas scale, gutter, or dimensions"));
    }
    if bytes != atlas.bytes_per_coat || bytes > 3_850_000 {
        return Err(Error::msg(format!(
            "Invalid cat atlas byte count {bytes} (metadata {}, limit 3850000)",
            atlas.bytes_per_coat
        )));
    }
    let order_set: HashSet<&str> = atlas.tile_order.iter().map(String::as_str).collect();
    let box_set: HashSet<&str> = atlas.boxes.keys().map(String::as_str).collect();
    if atlas.tile_count != atlas.tile_order.len() || order_set != box_set {
        return Err(Error::msg(
            "Cat atlas tileCount, tileOrder, and boxes disagree",
        ));
    }

    // Reserve each tile's entire 1 pt gutter, even where two neighbours are transparent.
    let mut reserved = HashSet::new();
    for name in &atlas.tile_order {
        let [x, y, w, h] = atlas.boxes[name];
        let in_bounds = x > 0
            && y > 0
            && w > 0
            && h > 0
            && x.checked_add(w).is_some_and(|r| r < width / 3)
            && y.checked_add(h).is_some_and(|b| b < height / 3);
        if !in_bounds {
            return Err(Error::msg(format!("Cat sprite {name} out of sheet bounds")));
        }
        for row in (y - 1)..=(y + h) {
            for col in (x - 1)..=(x + w) {
                if !reserved.insert(row * width + col) {
                    return Err(Error::msg(format!("Overlapping gutter at {name}")));
                }
            }
        }
    }
    Ok(([width, height], bytes))
}

fn validate_cat_coat(atlas: &CatAtlasMeta, coat: &str, pixels: &[u8]) -> Result<()> {
    let [width, height] = atlas.size_px;
    let mut inside = vec![false; width * height];
    for name in &atlas.tile_order {
        let [x, y, w, h] = atlas.boxes[name];
        let mut visible = 0usize;
        for row in (3 * y)..(3 * (y + h)) {
            for col in (3 * x)..(3 * (x + w)) {
                let i = row * width + col;
                inside[i] = true;
                if pixels[4 * i + 3] > 32 {
                    visible += 1;
                }
            }
        }
        let stripe = name.starts_with("cat-puppet-") && name.contains("stripes");
        let thin =
            name.contains("face") || name.contains("snow") || name.starts_with("cat-puppet-");
        let present = if coat == "white" && stripe {
            visible == 0
        } else {
            visible > if thin { 0 } else { w * h / 2 }
        };
        if !(present && visible < 9 * w * h) {
            return Err(Error::msg(format!("Missing or opaque cat-{coat} {name}")));
        }
    }
    for (i, is_inside) in inside.iter().enumerate() {
        let offset = 4 * i;
        let alpha = pixels[offset + 3];
        if !(*is_inside || alpha == 0) {
            return Err(Error::msg(format!(
                "Stray pixel in cat-{coat} at {}, {}",
                i % width,
                i / width
            )));
        }
        if pixels[offset]
            .max(pixels[offset + 1])
            .max(pixels[offset + 2])
            > alpha
        {
            return Err(Error::msg(format!(
                "Non-premultiplied pixel in cat-{coat} at {}, {}",
                i % width,
                i / width
            )));
        }
    }
    Ok(())
}

fn cat_snow_mask_rects() -> [[usize; 4]; 2] {
    let pose = cat_art::stand(Facing::Right, false, 0., 0., 1.).expect("standing cat pose");
    ["snow", "snow-back"].map(|name| {
        let tile = pose
            .part(name)
            .unwrap_or_else(|| panic!("missing cat {name} part"))
            .tile;
        cat_art::TILES[tile].map(|v| v as usize * 3)
    })
}

/// Bake every cat coat's unpacked Display P3 BGRA sheet from `art_dir`, matching `cat-pixels.swift`.
pub fn cat_sheets(art_dir: &Path) -> Result<Vec<(&'static str, Vec<u8>)>> {
    cat_sheets_in(art_dir, TargetColorSpace::DisplayP3)
}

/// Bake every cat coat's unpacked BGRA sheet from `art_dir` in `target`.
///
/// When targeting sRGB, the `"snow"` and `"snow-back"` tiles keep their raw Display P3 pixels
/// because `cat::atlas::pack` turns them into non-color shading masks before the shader blends
/// them with its sRGB-converted shadow color.
pub fn cat_sheets_in(
    art_dir: &Path,
    target: TargetColorSpace,
) -> Result<Vec<(&'static str, Vec<u8>)>> {
    let json_path = art_dir.join("cat-parts.json");
    let json_file = File::open(&json_path)
        .map_err(|e| Error::msg(format!("cat-parts.json ({}): {e}", json_path.display())))?;
    let atlas = serde_json::from_reader::<_, CatArt>(BufReader::new(json_file))?.atlas;
    let (size, _) = validate_cat_meta(&atlas)?;

    let snow_rects;
    let skip_rects: &[[usize; 4]] = match target {
        TargetColorSpace::DisplayP3 => &[],
        TargetColorSpace::Srgb => {
            snow_rects = cat_snow_mask_rects();
            &snow_rects
        }
    };

    let mut sheets = Vec::with_capacity(CAT_COATS.len());
    for coat in CAT_COATS {
        let png_path = art_dir.join(format!("Cat-{coat}.png"));
        let label = format!("cat-{coat}");
        let pixels = decode_bgra(&png_path, size, true, target, skip_rects, &label)?;
        validate_cat_coat(&atlas, coat, &pixels)?;
        sheets.push((coat, pixels));
    }
    Ok(sheets)
}

/// Bake and pack every cat coat's Display P3 texture atlas via `cat::atlas::pack`.
pub fn cats(art_dir: &Path) -> Result<Vec<(&'static str, Vec<u8>)>> {
    cats_in(art_dir, TargetColorSpace::DisplayP3)
}

/// Bake and pack every cat coat's texture atlas in `target` via `cat::atlas::pack`.
pub fn cats_in(art_dir: &Path, target: TargetColorSpace) -> Result<Vec<(&'static str, Vec<u8>)>> {
    Ok(cat_sheets_in(art_dir, target)?
        .into_iter()
        .map(|(coat, sheet)| (coat, crate::cat::atlas::pack(&sheet)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiply_matches_rounding_variants_across_all_inputs() {
        for c in 0u8..=255 {
            for a in 0u8..=255 {
                let p = premultiply(c, a);
                let float_round = ((f64::from(c) * f64::from(a)) / 255.0).round() as u8;
                let t = u32::from(c) * u32::from(a) + 128;
                let bit_shift = ((t + (t >> 8)) >> 8) as u8;
                assert_eq!(p, float_round, "c={c}, a={a}");
                assert_eq!(p, bit_shift, "c={c}, a={a}");
                assert!(p <= a, "c={c}, a={a}, p={p}");
            }
        }
        assert_eq!(premultiply(255, 0), 0);
        assert_eq!(premultiply(173, 255), 173);
    }

    #[test]
    fn srgb_to_p3_preserves_grays_and_insets_saturated_red() {
        let lut = srgb_to_linear_lut();
        for v in 0u8..=255 {
            assert_eq!(srgb_to_p3(v, v, v, &lut), [v, v, v], "gray {v}");
        }
        let [r, g, b] = srgb_to_p3(255, 0, 0, &lut);
        assert!(r < 255 && r > 220, "expected inset P3 red, got {r}");
        assert!(g > 0 && b > 0, "expected positive G/B for sRGB red in P3");
    }

    #[test]
    fn icc_desc_parses_v4_mluc_and_v2_ascii() {
        // Minimal ICC v4 profile with an mluc `desc` tag saying "Display P3".
        let mut mluc = vec![0u8; 144];
        mluc[128..132].copy_from_slice(&1u32.to_be_bytes());
        mluc[132..136].copy_from_slice(b"desc");
        mluc[136..140].copy_from_slice(&144u32.to_be_bytes());
        let text: Vec<u8> = "Display P3"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        let mut tag = Vec::new();
        tag.extend_from_slice(b"mluc");
        tag.extend_from_slice(&0u32.to_be_bytes());
        tag.extend_from_slice(&1u32.to_be_bytes());
        tag.extend_from_slice(&12u32.to_be_bytes());
        tag.extend_from_slice(b"enUS");
        tag.extend_from_slice(&(text.len() as u32).to_be_bytes());
        tag.extend_from_slice(&28u32.to_be_bytes());
        tag.extend_from_slice(&text);
        mluc[140..144].copy_from_slice(&(tag.len() as u32).to_be_bytes());
        mluc.extend_from_slice(&tag);
        assert_eq!(icc_description(&mluc).as_deref(), Some("Display P3"));

        // Minimal ICC v2 profile with an ASCII `desc` tag saying "sRGB IEC61966-2.1".
        let mut v2 = vec![0u8; 144];
        v2[128..132].copy_from_slice(&1u32.to_be_bytes());
        v2[132..136].copy_from_slice(b"desc");
        v2[136..140].copy_from_slice(&144u32.to_be_bytes());
        let ascii = b"sRGB IEC61966-2.1\0";
        let mut tag = Vec::new();
        tag.extend_from_slice(b"desc");
        tag.extend_from_slice(&0u32.to_be_bytes());
        tag.extend_from_slice(&(ascii.len() as u32).to_be_bytes());
        tag.extend_from_slice(ascii);
        v2[140..144].copy_from_slice(&(tag.len() as u32).to_be_bytes());
        v2.extend_from_slice(&tag);
        assert_eq!(icc_description(&v2).as_deref(), Some("sRGB IEC61966-2.1"));
    }

    #[test]
    fn tree_validation_rejects_missing_and_opaque_sprites() {
        let blank = vec![0u8; TREE_SIZE[0] * TREE_SIZE[1] * 4];
        let err = validate_tree(&blank).unwrap_err().to_string();
        assert!(err.contains("tree sprite at 1, 1"), "unexpected err: {err}");

        let solid = vec![255u8; TREE_SIZE[0] * TREE_SIZE[1] * 4];
        let err = validate_tree(&solid).unwrap_err().to_string();
        assert!(err.contains("tree sprite at 1, 1"), "unexpected err: {err}");
    }

    #[test]
    fn plow_validation_rejects_gutter_spill_and_missing_sprite() {
        let mut pixels = vec![0u8; PLOW_SIZE[0] * PLOW_SIZE[1] * 4];
        let err = validate_plow(&pixels).unwrap_err().to_string();
        assert!(err.contains("plow sprite at 1, 1"), "unexpected err: {err}");

        // Spill one pixel into the top gutter of sprite (1, 1).
        let gutter = (2 * PLOW_SIZE[0] + 2) * 4 + 3;
        pixels[gutter] = 1;
        let err = validate_plow(&pixels).unwrap_err().to_string();
        assert!(err.contains("spills into gutter"), "unexpected err: {err}");
    }

    #[test]
    fn visitor_validation_rejects_gutter_spill_and_missing_sprite() {
        let mut pixels = vec![0u8; VISITOR_SIZE[0] * VISITOR_SIZE[1] * 4];
        let err = validate_visitor(&pixels).unwrap_err().to_string();
        assert!(err.contains("scarf-tail"), "unexpected err: {err}");

        let gutter = ((3 * 49 - 1) * VISITOR_SIZE[0] + (3 * 87)) * 4 + 3;
        pixels[gutter] = 1;
        let err = validate_visitor(&pixels).unwrap_err().to_string();
        assert!(
            err.contains("scarf-tail") && err.contains("gutter"),
            "unexpected err: {err}"
        );
    }

    #[test]
    fn snowman_validation_rejects_missing_and_stray_pixels() {
        let pixels = vec![0u8; SNOWMAN_SIZE[0] * SNOWMAN_SIZE[1] * 4];
        let err = validate_snowman(&pixels).unwrap_err().to_string();
        assert!(err.contains("hat-top"), "unexpected err: {err}");

        let mut filled = vec![0u8; SNOWMAN_SIZE[0] * SNOWMAN_SIZE[1] * 4];
        let [width, _] = SNOWMAN_SIZE;
        for (_, x, y, w, h) in SNOWMAN_TILES {
            let rows =
                (SNOWMAN_SCALE * y)..(SNOWMAN_SCALE * y + (h * SNOWMAN_SCALE as f64) as usize);
            let cols =
                (SNOWMAN_SCALE * x)..(SNOWMAN_SCALE * x + (w * SNOWMAN_SCALE as f64) as usize);
            let half = rows.start + rows.len() / 2;
            for row in rows.start..half {
                for col in cols.clone() {
                    filled[(row * width + col) * 4 + 3] = 255;
                }
            }
        }
        assert!(validate_snowman(&filled).is_ok());
        // One stray pixel at (0, 0) outside every tile.
        filled[3] = 1;
        let err = validate_snowman(&filled).unwrap_err().to_string();
        assert!(
            err.contains("outside sprite bounds"),
            "unexpected err: {err}"
        );
    }

    #[test]
    fn cat_validation_rejects_overlap_missing_stray_and_unpremultiplied() {
        let overlapping = CatAtlasMeta {
            size_pt: [20, 20],
            size_px: [60, 60],
            scale: 3,
            gutter_pt: 1,
            bytes_per_coat: 60 * 60 * 4,
            tile_count: 2,
            tile_order: vec!["a".into(), "b".into()],
            boxes: HashMap::from([("a".into(), [2, 2, 4, 4]), ("b".into(), [6, 2, 4, 4])]),
        };
        let err = validate_cat_meta(&overlapping).unwrap_err().to_string();
        assert!(
            err.contains("Overlapping gutter at b"),
            "unexpected err: {err}"
        );

        let meta = CatAtlasMeta {
            size_pt: [20, 20],
            size_px: [60, 60],
            scale: 3,
            gutter_pt: 1,
            bytes_per_coat: 60 * 60 * 4,
            tile_count: 1,
            tile_order: vec!["cat-head".into()],
            boxes: HashMap::from([("cat-head".into(), [2, 2, 4, 4])]),
        };
        assert!(validate_cat_meta(&meta).is_ok());

        let mut pixels = vec![0u8; 60 * 60 * 4];
        let err = validate_cat_coat(&meta, "ginger", &pixels)
            .unwrap_err()
            .to_string();
        assert!(err.contains("cat-head"), "unexpected err: {err}");

        // Fill half of cat-head validly.
        for row in 6..12 {
            for col in 6..18 {
                let off = (row * 60 + col) * 4;
                pixels[off..off + 4].copy_from_slice(&[100, 100, 100, 200]);
            }
        }
        assert!(validate_cat_coat(&meta, "ginger", &pixels).is_ok());

        // Break premultiplication invariant inside tile.
        let bad_off = (6 * 60 + 6) * 4;
        pixels[bad_off] = 201;
        let err = validate_cat_coat(&meta, "ginger", &pixels)
            .unwrap_err()
            .to_string();
        assert!(err.contains("Non-premultiplied"), "unexpected err: {err}");
        pixels[bad_off] = 100;

        // Add stray pixel outside tile.
        pixels[3] = 1;
        let err = validate_cat_coat(&meta, "ginger", &pixels)
            .unwrap_err()
            .to_string();
        assert!(err.contains("Stray pixel"), "unexpected err: {err}");
    }

    #[test]
    fn cat_decode_rejects_non_p3_png() {
        let mut buf = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut buf, 2, 2);
            enc.set_color(ColorType::Rgba);
            enc.set_depth(BitDepth::Eight);
            enc.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&[0u8; 16]).unwrap();
        }
        for target in [TargetColorSpace::DisplayP3, TargetColorSpace::Srgb] {
            let err = decode_bgra_reader(
                io::Cursor::new(&buf),
                [2, 2],
                true,
                target,
                &[],
                "cat-ginger",
            )
            .unwrap_err()
            .to_string();
            assert!(err.contains("Display P3"), "unexpected err: {err}");
        }
    }

    #[test]
    fn p3_to_srgb_matrix_is_exact_inverse_of_srgb_to_p3() {
        const IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        for (name, lhs, rhs) in [
            ("SRGB_TO_P3 * P3_TO_SRGB", SRGB_TO_P3, P3_TO_SRGB),
            ("P3_TO_SRGB * SRGB_TO_P3", P3_TO_SRGB, SRGB_TO_P3),
        ] {
            for (i, (row, id_row)) in lhs.iter().zip(&IDENTITY).enumerate() {
                for (j, &expected) in id_row.iter().enumerate() {
                    let sum: f64 = row.iter().zip(&rhs).map(|(a, b)| a * b[j]).sum();
                    assert!(
                        (sum - expected).abs() < 1e-12,
                        "{name}[{i}][{j}] = {sum}, expected {expected}"
                    );
                }
            }
        }
        for (row_idx, row) in P3_TO_SRGB.iter().enumerate() {
            let sum: f64 = row.iter().sum();
            assert!(
                (sum - 1.0).abs() < 1e-12,
                "P3_TO_SRGB row {row_idx} sum = {sum}, expected 1.0"
            );
        }
    }

    #[test]
    fn p3_to_srgb_known_colors_and_srgb_passthrough() {
        let lut = srgb_to_linear_lut();
        for v in 0u8..=255 {
            assert_eq!(p3_to_srgb(v, v, v, &lut), [v, v, v], "gray {v}");
        }

        // `SKY` linear Display P3 (0.74, 0.82, 0.95) -> encoded sRGB #DDEAFB.
        let sky_srgb_lin = p3_linear_to_srgb_linear([0.74, 0.82, 0.95]);
        let sky_hex = sky_srgb_lin.map(|c| (linear_to_srgb(c) * 255.0).round() as u8);
        assert_eq!(sky_hex, [0xDD, 0xEA, 0xFB], "SKY -> #DDEAFB");

        // `aurora_blue_top` encoded Display P3 (0.38, 0.78, 1.0) -> encoded sRGB #24CAFF.
        let aurora_srgb = p3_encoded_to_srgb_encoded([0.38, 0.78, 1.0]);
        let aurora_hex = aurora_srgb.map(|c| (c * 255.0).round() as u8);
        assert_eq!(aurora_hex, [0x24, 0xCA, 0xFF], "aurora_blue_top -> #24CAFF");

        // `jade` #20C69F in an sRGB PNG is left untouched when targeting sRGB.
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 2, 1);
            enc.set_color(ColorType::Rgba);
            enc.set_depth(BitDepth::Eight);
            enc.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
            let mut writer = enc.write_header().unwrap();
            writer
                .write_image_data(&[0x20, 0xC6, 0x9F, 0xFF, 0x20, 0xC6, 0x9F, 0x80])
                .unwrap();
        }
        let srgb_bgra = decode_bgra_reader(
            io::Cursor::new(&png_bytes),
            [2, 1],
            false,
            TargetColorSpace::Srgb,
            &[],
            "jade-srgb",
        )
        .unwrap();
        assert_eq!(
            srgb_bgra,
            vec![
                0x9F,
                0xC6,
                0x20,
                0xFF,
                premultiply(0x9F, 0x80),
                premultiply(0xC6, 0x80),
                premultiply(0x20, 0x80),
                0x80,
            ]
        );
        let p3_bgra = decode_bgra_reader(
            io::Cursor::new(&png_bytes),
            [2, 1],
            false,
            TargetColorSpace::DisplayP3,
            &[],
            "jade-p3",
        )
        .unwrap();
        assert_ne!(
            &srgb_bgra[0..3],
            &p3_bgra[0..3],
            "jade must differ between sRGB and Display P3 targets"
        );
    }

    #[test]
    fn premultiplied_bgra_p3_to_srgb_holds_invariant_on_out_of_gamut_colors() {
        let swatches: [(&str, [u8; 3], bool); 6] = [
            ("ruby", [0xF4, 0x3D, 0x63], true),
            ("gold", [0xFF, 0xD0, 0x64], true),
            ("sapphire", [0x54, 0x79, 0xFA], true),
            ("p3-red", [0xFF, 0x00, 0x00], false),
            ("p3-green", [0x00, 0xFF, 0x00], false),
            ("p3-blue", [0x00, 0x00, 0xFF], false),
        ];
        for (name, [r, g, b], expect_change) in swatches {
            for a in 0u8..=255 {
                let mut px = [premultiply(b, a), premultiply(g, a), premultiply(r, a), a];
                premultiplied_bgra_p3_to_srgb(&mut px);
                assert_eq!(px[3], a, "{name} alpha changed at a={a}");
                assert!(
                    px[0] <= a && px[1] <= a && px[2] <= a,
                    "{name} broke premultiplied invariant at a={a}: BGRA={px:?}"
                );
            }
            // Spot-check the out-of-gamut P3 swatches at a = 128 specifically.
            let mut half = [
                premultiply(b, 128),
                premultiply(g, 128),
                premultiply(r, 128),
                128,
            ];
            let before = half;
            premultiplied_bgra_p3_to_srgb(&mut half);
            assert!(half[0] <= 128 && half[1] <= 128 && half[2] <= 128);
            if expect_change {
                assert_ne!(half, before, "{name} at a=128 should convert from P3");
            } else {
                // Pure P3 primaries clip back to sRGB primaries with the same premultiplied bytes.
                assert_eq!(half, before, "{name} at a=128 should clamp to sRGB primary");
            }
        }

        // Transparent pixels stay zeroed even if input had stray non-zero color channels.
        let mut transparent = [12, 34, 56, 0];
        premultiplied_bgra_p3_to_srgb(&mut transparent);
        assert_eq!(transparent, [0, 0, 0, 0]);

        // Over-bright malformed premultiplied channels clamp safely to <= a.
        let mut malformed = [255, 255, 255, 128];
        premultiplied_bgra_p3_to_srgb(&mut malformed);
        assert_eq!(malformed, [128, 128, 128, 128]);
    }

    #[test]
    fn repo_assets_bake_to_srgb_with_premultiplied_invariant() {
        let art = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/art");

        let assert_srgb_valid_and_distinct = |name: &str, p3: &[u8], srgb: &[u8]| {
            assert_eq!(p3.len(), srgb.len(), "{name} length mismatch");
            let mut diff_pixels = 0usize;
            for (idx, (p, s)) in p3.chunks_exact(4).zip(srgb.chunks_exact(4)).enumerate() {
                assert_eq!(p[3], s[3], "{name} alpha mismatch at pixel {idx}");
                assert!(
                    s[0] <= s[3] && s[1] <= s[3] && s[2] <= s[3],
                    "{name} sRGB pixel {idx} breaks premultiplied invariant: BGRA={s:?}"
                );
                if p[0..3] != s[0..3] {
                    diff_pixels += 1;
                }
            }
            assert!(
                diff_pixels > 0,
                "{name} sRGB bake should differ from Display P3 on saturated pixels"
            );
        };

        type SheetBaker = fn(&Path, TargetColorSpace) -> Result<Vec<u8>>;
        let sheets: [(&str, &str, SheetBaker); 4] = [
            ("tree", "Tree.png", tree_in),
            ("plow", "Plow.png", plow_in),
            ("visitor", "Visitor.png", visitor_in),
            ("snowman", "Snowman.png", snowman_in),
        ];
        for (name, file, bake_sheet) in sheets {
            let path = art.join(file);
            let p3 = bake_sheet(&path, TargetColorSpace::DisplayP3)
                .unwrap_or_else(|e| panic!("bake {name} P3: {e}"));
            let srgb = bake_sheet(&path, TargetColorSpace::Srgb)
                .unwrap_or_else(|e| panic!("bake {name} sRGB: {e}"));
            assert_srgb_valid_and_distinct(name, &p3, &srgb);
        }

        let cats_p3 = cats_in(&art, TargetColorSpace::DisplayP3).expect("bake cats P3");
        let cats_srgb = cats_in(&art, TargetColorSpace::Srgb).expect("bake cats sRGB");
        assert_eq!(cats_p3.len(), cats_srgb.len());
        for ((coat_p3, p3), (coat_srgb, srgb)) in cats_p3.iter().zip(&cats_srgb) {
            assert_eq!(coat_p3, coat_srgb);
            assert_srgb_valid_and_distinct(&format!("cat-{coat_srgb}"), p3, srgb);
        }
    }

    #[test]
    fn cat_srgb_preserves_snow_masks_and_converts_color_tiles() {
        let art = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/art");
        let cats_p3 = cats_in(&art, TargetColorSpace::DisplayP3).expect("bake cats P3");
        let cats_srgb = cats_in(&art, TargetColorSpace::Srgb).expect("bake cats sRGB");
        assert_eq!(cats_p3.len(), CAT_COATS.len());
        assert_eq!(cats_srgb.len(), CAT_COATS.len());

        let [width, height] = cat_art::TEXTURE_SIZE;
        let pose = cat_art::stand(Facing::Right, false, 0., 0., 1.).expect("standing cat pose");
        let snow_tiles: [(&str, usize); 2] =
            ["snow", "snow-back"].map(|name| (name, pose.part(name).expect("snow part").tile));
        let ginger_check_tiles: [(&str, usize); 2] =
            ["chest", "collar"].map(|name| (name, pose.part(name).expect("color part").tile));

        let mut in_snow_tile = vec![false; width * height];
        for &(_, tile) in &snow_tiles {
            let [u, v, w, h] = cat_art::TEXTURE_TILES[tile].map(|n| n as usize * 3);
            for row in v..(v + h) {
                for col in u..(u + w) {
                    in_snow_tile[row * width + col] = true;
                }
            }
        }

        for ((coat_p3, p3), (coat_srgb, srgb)) in cats_p3.iter().zip(&cats_srgb) {
            assert_eq!(coat_p3, coat_srgb);
            assert_eq!(p3.len(), width * height * 4);
            assert_eq!(srgb.len(), width * height * 4);

            for &(name, tile) in &snow_tiles {
                let [u, v, w, h] = cat_art::TEXTURE_TILES[tile].map(|n| n as usize * 3);
                let mut shaded_pixels = 0usize;
                for row in v..(v + h) {
                    let start = (row * width + u) * 4;
                    let end = start + w * 4;
                    assert_eq!(
                        &srgb[start..end],
                        &p3[start..end],
                        "cat-{coat_srgb} packed {name} mask row {row} must match Display P3 byte for byte"
                    );
                    for px in srgb[start..end].chunks_exact(4) {
                        if px[3] > 0 && px[0] < px[3] {
                            shaded_pixels += 1;
                        }
                    }
                }
                assert!(
                    shaded_pixels > 0,
                    "cat-{coat_srgb} packed {name} mask should contain shaded pixels"
                );
            }

            let mut color_diff_pixels = 0usize;
            for (idx, (p, s)) in p3.chunks_exact(4).zip(srgb.chunks_exact(4)).enumerate() {
                assert_eq!(p[3], s[3], "cat-{coat_srgb} alpha mismatch at pixel {idx}");
                assert!(
                    s[0] <= s[3] && s[1] <= s[3] && s[2] <= s[3],
                    "cat-{coat_srgb} sRGB pixel {idx} breaks premultiplied invariant: BGRA={s:?}"
                );
                if !in_snow_tile[idx] && p[0..3] != s[0..3] {
                    color_diff_pixels += 1;
                }
            }
            assert!(
                color_diff_pixels > 0,
                "cat-{coat_srgb} color tiles must convert from Display P3 to sRGB"
            );

            if *coat_srgb == "ginger" {
                for &(name, tile) in &ginger_check_tiles {
                    let [u, v, w, h] = cat_art::TEXTURE_TILES[tile].map(|n| n as usize * 3);
                    let mut tile_diffs = 0usize;
                    for row in v..(v + h) {
                        let start = (row * width + u) * 4;
                        let end = start + w * 4;
                        for (p, s) in p3[start..end]
                            .chunks_exact(4)
                            .zip(srgb[start..end].chunks_exact(4))
                        {
                            if p[0..3] != s[0..3] {
                                tile_diffs += 1;
                            }
                        }
                    }
                    assert!(
                        tile_diffs > 0,
                        "cat-ginger {name} color tile must convert from Display P3 to sRGB"
                    );
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    const STAR_FIR_ASSET: &str = "assets/art/baked/star-fir.deflate";

    #[cfg(target_os = "macos")]
    const STAR_FIR_REGENERATE_CMD: &str =
        "cargo test -p effects-render --features bake regenerate_star_fir_atlas -- --ignored";

    #[cfg(target_os = "macos")]
    struct TempDir(std::path::PathBuf);

    #[cfg(target_os = "macos")]
    impl TempDir {
        fn new(prefix: &str) -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            use std::time::{SystemTime, UNIX_EPOCH};

            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("{prefix}-{}-{stamp}-{seq}", std::process::id()));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(target_os = "macos")]
    fn run_swift(root: &Path, script: &str, args: &[&Path]) {
        let status = std::process::Command::new("swift")
            .arg(root.join("scripts").join(script))
            .args(args)
            .status()
            .unwrap_or_else(|e| panic!("launch {script}: {e}"));
        assert!(status.success(), "{script} failed");
    }

    #[cfg(target_os = "macos")]
    fn render_star_fir_bgra(root: &Path) -> Vec<u8> {
        let tmp = TempDir::new("mistle-star-fir");
        let out = tmp.0.join("star-fir.bgra");
        run_swift(root, "star-fir.swift", &[&out]);
        std::fs::read(&out).expect("read star-fir.bgra")
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn rust_bake_matches_swift_scripts() {
        use std::fs;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let art = root.join("assets/art");
        let tmp = TempDir::new("mistle-bake-verify");

        // Display P3 sources must match CoreGraphics byte for byte.
        let visitor_swift_path = tmp.0.join("visitor.bgra");
        run_swift(
            &root,
            "visitor-pixels.swift",
            &[&art.join("Visitor.png"), &visitor_swift_path],
        );
        let visitor_rust = visitor(&art.join("Visitor.png")).expect("bake visitor");
        let visitor_swift = fs::read(&visitor_swift_path).expect("read visitor.bgra");
        assert_eq!(visitor_rust, visitor_swift, "Visitor.png byte mismatch");
        eprintln!("visitor: 0/{} differing bytes (exact)", visitor_rust.len());

        run_swift(&root, "cat-pixels.swift", &[&art, &tmp.0]);
        for (coat, rust_sheet) in cat_sheets(&art).expect("bake cat sheets") {
            let swift_sheet =
                fs::read(tmp.0.join(format!("cat-{coat}.bgra"))).expect("read cat sheet");
            assert_eq!(rust_sheet, swift_sheet, "Cat-{coat}.png byte mismatch");
            assert_eq!(
                crate::cat::atlas::pack(&rust_sheet),
                crate::cat::atlas::pack(&swift_sheet),
                "Cat-{coat}.png packed mismatch"
            );
            eprintln!("cat-{coat}: 0/{} differing bytes (exact)", rust_sheet.len());
        }

        // sRGB / untagged sources: compare against CoreGraphics P3 conversion, max diff <= 1.
        type Baker = fn(&Path) -> Result<Vec<u8>>;
        let srgb_cases: [(&str, &str, &str, Baker); 3] = [
            ("tree", "tree-pixels.swift", "Tree.png", tree),
            ("plow", "plow-pixels.swift", "Plow.png", plow),
            ("snowman", "snowman-pixels.swift", "Snowman.png", snowman),
        ];
        for (stem, script, png_name, bake_fn) in srgb_cases {
            let swift_path = tmp.0.join(format!("{stem}.bgra"));
            let png_path = art.join(png_name);
            run_swift(&root, script, &[&png_path, &swift_path]);
            let rust_bytes = bake_fn(&png_path).unwrap_or_else(|e| panic!("bake {stem}: {e}"));
            let swift_bytes = fs::read(&swift_path).expect("read swift bgra");
            assert_eq!(rust_bytes.len(), swift_bytes.len(), "{stem} byte length");

            let mut diff_bytes = 0usize;
            let mut max_diff = 0u8;
            let mut ch_diffs = [0usize; 4];
            let mut ch_max = [0u8; 4];
            for (i, (&r, &s)) in rust_bytes.iter().zip(&swift_bytes).enumerate() {
                let d = r.abs_diff(s);
                if d != 0 {
                    let ch = i % 4;
                    diff_bytes += 1;
                    ch_diffs[ch] += 1;
                    max_diff = max_diff.max(d);
                    ch_max[ch] = ch_max[ch].max(d);
                }
            }
            eprintln!(
                "{stem}: {diff_bytes}/{} differing bytes, max_diff={max_diff}, BGRA diffs={ch_diffs:?}, BGRA max={ch_max:?}",
                rust_bytes.len()
            );
            assert_eq!(ch_max[3], 0, "{stem}: alpha channel must match exactly");
            assert!(
                max_diff <= 1,
                "{stem}: max channel diff {max_diff} exceeds 1 (BGRA max={ch_max:?})"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn star_fir_prebaked_atlas_matches_swift() {
        use std::fs;

        use crate::atlas::{self, STAR_FIR_SIZE};

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let expected = STAR_FIR_SIZE[0] * STAR_FIR_SIZE[1] * 4;
        let swift_bgra = render_star_fir_bgra(&root);
        assert_eq!(
            swift_bgra.len(),
            expected,
            "scripts/star-fir.swift output length changed; update STAR_FIR_SIZE and regenerate with `{STAR_FIR_REGENERATE_CMD}`"
        );
        let fresh_deflated = atlas::compress(&swift_bgra);
        let fresh_pixels = atlas::decompress(&fresh_deflated, expected);

        let asset_path = root.join(STAR_FIR_ASSET);
        let committed_deflated = fs::read(&asset_path).unwrap_or_else(|e| {
            panic!("cannot read {STAR_FIR_ASSET}: {e}; regenerate with `{STAR_FIR_REGENERATE_CMD}`")
        });
        let committed_pixels = miniz_oxide::inflate::decompress_to_vec(&committed_deflated)
            .unwrap_or_else(|e| {
                panic!(
                    "cannot inflate {STAR_FIR_ASSET}: {e:?}; regenerate with `{STAR_FIR_REGENERATE_CMD}`"
                )
            });
        assert!(
            fresh_pixels == committed_pixels,
            "{STAR_FIR_ASSET} drifted from scripts/star-fir.swift (fresh {} bytes, committed {} bytes); regenerate with `{STAR_FIR_REGENERATE_CMD}`",
            fresh_pixels.len(),
            committed_pixels.len()
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "regenerates assets/art/baked/star-fir.deflate from scripts/star-fir.swift"]
    fn regenerate_star_fir_atlas() {
        use std::fs;

        use crate::atlas::{self, STAR_FIR_SIZE};

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let expected = STAR_FIR_SIZE[0] * STAR_FIR_SIZE[1] * 4;
        let pixels = render_star_fir_bgra(&root);
        assert_eq!(
            pixels.len(),
            expected,
            "unexpected star-fir.bgra byte count"
        );
        let deflated = atlas::compress(&pixels);
        let dest = root.join(STAR_FIR_ASSET);
        fs::create_dir_all(dest.parent().expect("asset parent dir"))
            .expect("create baked asset dir");
        fs::write(&dest, deflated).expect("write star-fir.deflate");
    }
}
