use super::art::{ATLAS_SIZE, TEXTURE_SIZE, TEXTURE_TILES, TILES};

/// Repack the validated BGRA8 sheet at build time without resampling.
pub fn pack(sheet: &[u8]) -> Vec<u8> {
    let [width, height] = TEXTURE_SIZE;
    let [stride, rows] = ATLAS_SIZE;
    assert_eq!(sheet.len(), stride * rows * 4);
    let mut texture = vec![0; width * height * 4];
    for (src, dst) in TILES.iter().zip(TEXTURE_TILES) {
        let [x, y, w, h] = src.map(|v| v as usize * 3);
        let [u, v, _, _] = dst.map(|v| v as usize * 3);
        for row in 0..h {
            let start = 4 * ((y + row) * stride + x);
            let target = 4 * ((v + row) * width + u);
            texture[target..target + 4 * w].copy_from_slice(&sheet[start..start + 4 * w]);
        }
    }
    texture
}

#[test]
fn packed_tiles_preserve_every_texel_and_a_clear_filter_gutter() {
    let [stride, rows] = ATLAS_SIZE;
    let [width, height] = TEXTURE_SIZE;
    let sheet: Vec<_> = (0..(stride * rows) as u32)
        .flat_map(|i| (i + 1).to_ne_bytes())
        .collect();
    let texture = pack(&sheet);
    assert_eq!(texture.len(), width * height * 4);
    assert!(texture.len() <= 2_000_000);
    assert_eq!(TILES.len(), TEXTURE_TILES.len());
    for (src, dst) in TILES.iter().zip(TEXTURE_TILES) {
        assert_eq!(src[2..], dst[2..]);
        let [x, y, w, h] = src.map(|n| n as usize * 3);
        let [u, v, _, _] = dst.map(|n| n as usize * 3);
        assert!(u >= 3 && v >= 3 && u + w + 3 <= width && v + h + 3 <= height);
        for j in v - 3..v + h + 3 {
            for i in u - 3..u + w + 3 {
                let expected = if (u..u + w).contains(&i) && (v..v + h).contains(&j) {
                    ((y + j - v) * stride + x + i - u + 1) as u32
                } else {
                    0
                };
                let offset = (j * width + i) * 4;
                assert_eq!(texture[offset..offset + 4], expected.to_ne_bytes());
            }
        }
    }
}
