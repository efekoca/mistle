//! Lossless storage for embedded texture atlases.

pub const TREE_SIZE: [usize; 2] = [1200, 732];
pub const PLOW_SIZE: [usize; 2] = [660, 309];
pub const VISITOR_SIZE: [usize; 2] = [468, 240];
pub const SNOWMAN_SIZE: [usize; 2] = [960, 576];
pub const STAR_FIR_SIZE: [usize; 2] = [480, 348];
pub const CAT_COATS: [&str; 4] = ["ginger", "grey", "black", "white"];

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
