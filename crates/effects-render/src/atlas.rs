//! Lossless storage for embedded texture atlases.

pub const COZY_BOX_SIZE: [usize; 2] = [324, 246];
pub const TREE_SIZE: [usize; 2] = [1200, 732];
pub const PLOW_SIZE: [usize; 2] = [660, 309];
pub const VISITOR_SIZE: [usize; 2] = [468, 240];
pub const SNOWMAN_SIZE: [usize; 2] = [960, 576];
pub const STAR_FIR_SIZE: [usize; 2] = [480, 348];

/// Encode the finished pixels at build time as a raw DEFLATE stream.
pub fn compress(pixels: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec(pixels, 10)
}

/// Inflate directly into one upload buffer of the expected texture size.
pub fn decompress(data: &[u8], byte_len: usize) -> Vec<u8> {
    let mut pixels = vec![0; byte_len];
    let written = miniz_oxide::inflate::decompress_slice_iter_to_slice(
        &mut pixels,
        std::iter::once(data),
        false,
        false,
    )
    .expect("invalid embedded atlas");
    assert_eq!(written, byte_len, "unexpected atlas size");
    pixels
}

/// Returns `(tile [u, v, w, h], half_w, top_y)` in 130×200 tree point space for gift `style`.
pub fn gift_sprite_spec(style: u8) -> Option<([f32; 4], f32, f32)> {
    match style {
        1 => Some(([1.0, 8.0, 34.0, 34.0], 17.0, 166.0)),
        2 => Some(([37.0, 2.0, 28.0, 40.0], 14.0, 160.0)),
        3 => Some(([67.0, 12.0, 40.0, 30.0], 20.0, 170.0)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::tree::TreeGift;

    #[test]
    fn boxes_are_as_wide_as_the_desk_takes_them_to_be() {
        for style in 1..=3 {
            let half = TreeGift { style, x: 0.0 }.half_width();
            assert_eq!(gift_sprite_spec(style).unwrap().1, half);
        }
    }
}
