//! Draws `effects_render`'s snow scene with Direct3D 11.

pub mod aurora;
pub mod cat;
pub mod granular;
pub mod plan;
pub mod plow;
pub mod shatter;
pub mod snowman;
pub mod star_path;
pub mod timer;
pub mod tree;
pub mod visitor;

#[cfg(windows)]
mod gpu;

#[cfg(windows)]
pub use gpu::{PileCopy, Scene};
#[cfg(windows)]
pub use timer::GpuTimer;

#[cfg(any(windows, test))]
pub(crate) static FLAKE_ATLAS_DEFLATE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/flakes.deflate"));

#[cfg(test)]
mod tests {
    use effects_core::cat::art::TEXTURE_SIZE as CAT_TEXTURE_SIZE;
    use effects_render::atlas::{
        self, PLOW_SIZE, SNOWMAN_SIZE, STAR_FIR_SIZE, TREE_SIZE, VISITOR_SIZE,
    };
    use effects_render::flake_atlas::{COUNT, SIDE};

    use super::FLAKE_ATLAS_DEFLATE;

    #[test]
    fn build_time_flake_atlas_decompresses_to_expected_rgba8_layers() {
        let expected = COUNT * SIDE * SIDE * 4;
        let pixels = atlas::decompress(FLAKE_ATLAS_DEFLATE, expected);
        assert_eq!(pixels.len(), expected);
        assert!(pixels.iter().any(|&b| b != 0));
    }

    #[test]
    fn build_time_sprite_atlases_decompress_to_mac_dimensions() {
        assert_eq!(TREE_SIZE, [1200, 732]);
        assert_eq!(PLOW_SIZE, [660, 309]);
        assert_eq!(VISITOR_SIZE, [468, 240]);
        assert_eq!(SNOWMAN_SIZE, [960, 576]);
        assert_eq!(STAR_FIR_SIZE, [480, 348]);

        let cases: [(&str, &[u8], [usize; 2]); 9] = [
            (
                "tree",
                include_bytes!(concat!(env!("OUT_DIR"), "/tree.deflate")),
                TREE_SIZE,
            ),
            (
                "plow",
                include_bytes!(concat!(env!("OUT_DIR"), "/plow.deflate")),
                PLOW_SIZE,
            ),
            (
                "visitor",
                include_bytes!(concat!(env!("OUT_DIR"), "/visitor.deflate")),
                VISITOR_SIZE,
            ),
            (
                "snowman",
                include_bytes!(concat!(env!("OUT_DIR"), "/snowman.deflate")),
                SNOWMAN_SIZE,
            ),
            (
                "cat-ginger",
                include_bytes!(concat!(env!("OUT_DIR"), "/cat-ginger.deflate")),
                CAT_TEXTURE_SIZE,
            ),
            (
                "cat-grey",
                include_bytes!(concat!(env!("OUT_DIR"), "/cat-grey.deflate")),
                CAT_TEXTURE_SIZE,
            ),
            (
                "cat-black",
                include_bytes!(concat!(env!("OUT_DIR"), "/cat-black.deflate")),
                CAT_TEXTURE_SIZE,
            ),
            (
                "cat-white",
                include_bytes!(concat!(env!("OUT_DIR"), "/cat-white.deflate")),
                CAT_TEXTURE_SIZE,
            ),
            (
                "star-fir",
                include_bytes!(concat!(env!("OUT_DIR"), "/star-fir.deflate")),
                STAR_FIR_SIZE,
            ),
        ];
        for (name, deflated, [width, height]) in cases {
            let expected = width * height * 4;
            let pixels = atlas::decompress(deflated, expected);
            assert_eq!(pixels.len(), expected, "{name} inflated byte count");
            assert!(pixels.iter().any(|&b| b != 0), "{name} atlas is empty");
        }
    }
}
