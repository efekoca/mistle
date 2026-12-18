use super::*;

// Source tiles have independent gutters. The texture can share one clear point
// between neighbours, keeping the 3x filter isolated even at 1x display scale.
pub(super) fn layout(out: &mut String, boxes: &[[f32; 4]]) {
    // Fit the 640 × 768 allocation after GPU alignment.
    const WIDTH: usize = 640 / 3;
    let mut order: Vec<_> = (0..boxes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse((boxes[i][3] as usize, boxes[i][2] as usize)));
    let mut tiles = boxes.to_vec();
    let mut rows: Vec<(usize, usize)> = Vec::new();
    let mut height = 1;
    for i in order {
        let [_, _, w, h] = boxes[i].map(|v| v as usize);
        assert!(w + 2 <= WIDTH);
        let row = rows
            .iter()
            .position(|&(x, _)| x + w < WIDTH)
            .unwrap_or_else(|| {
                rows.push((1, height));
                height += h + 1;
                rows.len() - 1
            });
        let (x, y) = &mut rows[row];
        tiles[i][0] = *x as f32;
        tiles[i][1] = *y as f32;
        *x += w + 1;
    }
    let size = [3 * WIDTH, 3 * height];
    assert!(size[0] * size[1] * 4 <= 2_420_000);
    writeln!(out, "pub const TEXTURE_SIZE:[usize;2]={size:?};").unwrap();
    writeln!(out, "pub const TEXTURE_TILES:&[[f32;4]]=&{tiles:?};").unwrap();
}
