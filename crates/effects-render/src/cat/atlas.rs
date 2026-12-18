use super::Facing;
use super::art::{self, ATLAS_SIZE, TEXTURE_SIZE, TEXTURE_TILES, TILES};

// Grain centres in each painted patch's point space and their staggered starts.
const CROWN: &[[f32; 3]] = &[
    [5.5, 2.5, 0.],
    [12.5, 1.83, 0.06],
    [8.5, 3.5, 0.23],
    [2.5, 3.5, 0.29],
    [10., 1.66, 0.43],
    [14.83, 2.83, 0.49],
    [6.83, 2.16, 0.54],
];
const BACK: &[[f32; 3]] = &[[3.16, 2.16, 0.03], [6.17, 1.16, 0.31], [1.5, 3.83, 0.5]];

fn arrival(seeds: &[[f32; 3]], x: f32, y: f32) -> f32 {
    seeds.iter().fold(1., |first, &[u, v, start]| {
        let dx = (x - u).abs();
        let dy = (y - v).abs();
        let hex = (0.87 * dx + 0.5 * dy).max(dy + 0.14 * dx);
        first.min(start + 0.35 * hex)
    })
}

/// Repack at build time. Only the two snow tiles store masks instead of color.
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
    let pose = art::stand(Facing::Right, false, 0., 0., 1.).unwrap();
    for (name, seeds) in [("snow", CROWN), ("snow-back", BACK)] {
        let tile = pose.part(name).unwrap().tile;
        let [u, v, w, h] = TEXTURE_TILES[tile].map(|n| n as usize * 3);
        for j in 0..h {
            for i in 0..w {
                let offset = 4 * ((v + j) * width + u + i);
                let p = &mut texture[offset..offset + 4];
                let x = (i as f32 + 0.5) / 3.;
                let y = (j as f32 + 0.5) / 3.;
                let a = f32::from(p[3]);
                // Premultiply both thresholds for linear filtering at the silhouette.
                // B retains the painted red plane, G samples half a point below.
                p[0] = p[2];
                p[1] = (a * arrival(seeds, x, y + 0.5)).round() as u8;
                p[2] = (a * arrival(seeds, x, y)).round() as u8;
            }
        }
    }
    texture
}

#[test]
fn packed_tiles_preserve_paint_alpha_and_a_clear_filter_gutter() {
    let [stride, rows] = ATLAS_SIZE;
    let [width, height] = TEXTURE_SIZE;
    let sheet: Vec<_> = (0..(stride * rows) as u32)
        .flat_map(|i| (i + 1).to_ne_bytes())
        .collect();
    let texture = pack(&sheet);
    assert_eq!(texture.len(), width * height * 4);
    assert!(texture.len() <= 2_420_000);
    assert_eq!(TILES.len(), TEXTURE_TILES.len());
    let pose = art::stand(Facing::Right, false, 0., 0., 1.).unwrap();
    let snow = ["snow", "snow-back"].map(|name| pose.part(name).unwrap().tile);
    for (tile, (src, dst)) in TILES.iter().zip(TEXTURE_TILES).enumerate() {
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
                if snow.contains(&tile) && expected != 0 {
                    assert_eq!(texture[offset + 3], expected.to_ne_bytes()[3]);
                    assert_eq!(texture[offset], expected.to_ne_bytes()[2]);
                } else {
                    assert_eq!(texture[offset..offset + 4], expected.to_ne_bytes());
                }
            }
        }
    }
}
