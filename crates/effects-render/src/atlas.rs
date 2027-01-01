//! Lossless storage for embedded texture atlases.

pub const COZY_BOX_SIZE: [usize; 2] = [648, 492];
pub const TREE_SIZE: [usize; 2] = [1200, 732];
pub const GIFTS_SIZE: [usize; 2] = [324, 132];
pub const PLOW_SIZE: [usize; 2] = [660, 309];
pub const VISITOR_SIZE: [usize; 2] = [468, 240];
pub const SNOWMAN_SIZE: [usize; 2] = [960, 576];
pub const STAR_FIR_SIZE: [usize; 2] = [480, 348];

/// Mirrors `TreeSprite` in `shaders/tree.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TreeSprite {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    pub tile: [f32; 2],
    pub glow: f32,
    pub scale: f32,
}

#[derive(Clone, Copy)]
pub struct CozyBox {
    pub inside: bool,
    sprites: [TreeSprite; 2],
}

impl CozyBox {
    pub fn new([x, y]: [f64; 2], scale: f64, inside: bool, foreground: bool) -> Self {
        let [width, height] = COZY_BOX_SIZE.map(|n| n as f32 / 6.);
        Self {
            inside,
            sprites: [0., height / 2.].map(|v| TreeSprite {
                origin: [x - 52. * scale, y - 38. * scale].map(|n| n as f32),
                size: [width, height / 2.],
                tile: [0., v],
                glow: f32::from(foreground),
                scale: scale as f32,
            }),
        }
    }

    /// An empty box is one batch. Only a resident between the layers splits it.
    pub fn layers(&self, after_cat: bool) -> &[TreeSprite] {
        let split = if self.inside { 1 } else { 2 };
        if after_cat {
            &self.sprites[split..]
        } else {
            &self.sprites[..split]
        }
    }
}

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
