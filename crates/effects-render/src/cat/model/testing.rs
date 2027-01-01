use super::*;
use crate::cat::testing::section;

fn columns(rows: &[u16], stride: usize) -> Vec<u8> {
    let (mut low, mut high) = (Vec::new(), Vec::new());
    for c in 0..stride {
        let mut last = 0u16;
        for row in rows.chunks_exact(stride) {
            let d = row[c].wrapping_sub(last) as i16;
            let [a, b] = ((d << 1) ^ (d >> 15)).to_le_bytes();
            low.push(a);
            high.push(b);
            last = row[c];
        }
    }
    [low, high].concat()
}

/// The sections of a model that never moves: a grey block in the place of the stem of her nose.
pub(in crate::cat) fn block(tracks: &[(&str, usize)], [across, down]: [[f32; 2]; 2]) -> Vec<u8> {
    let x = across.map(|x| (x - SIZE[0] / 2.) / SCALE);
    let y = [down[1], down[0]].map(|y| (FLOOR - y) / SCALE);
    let widths = [ROW, EXTRAS[0].1, EXTRAS[1].1, EXTRAS[2].1];
    let count = |id: &str| {
        tracks
            .iter()
            .find(|(name, _)| *name == id)
            .map_or(0, |t| t.1)
    };
    let frames: usize = tracks.iter().map(|(_, n)| n).sum();
    let numbers = frames * ROW + EXTRAS.iter().map(|(id, n)| count(id) * n).sum::<usize>();

    let mut scaling = widths.map(|n| n as u32).map(u32::to_le_bytes).concat();
    scaling.extend(vec![0; 4 * widths.iter().sum::<usize>()]);
    let skeleton = vec![0; 4 + 4 * (3 + BONES + 4 * PIVOTS)];
    let mut table = Vec::new();
    for (i, name) in PARTS.iter().enumerate() {
        let mut label = [0; 16];
        label[..name.len()].copy_from_slice(name.as_bytes());
        table.extend(label);
        let drawn = i == STEM;
        let [points, run] = if drawn { [4, 6] } else { [0, 0] };
        let [first, start] = if i > STEM { [4, 6] } else { [0, 0] };
        let numbers = [first, points, start, run, 6 + start, run, 0, 0, 0u32];
        table.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        let low = [x[0], y[0], 0.];
        let size = [x[1] - x[0], y[1] - y[0], 1.];
        let sizes = [0.; 9].into_iter().chain(low).chain(size).chain([0.; 4]);
        table.extend(sizes.flat_map(f32::to_le_bytes));
    }
    let corners = [[0, 0], [65535, 0], [0, 65535], [65535; 2]];
    let points = corners.map(|[x, y]| [x, y, 0, STEM as u16, 0, 0, 0, 0, 0, 0, 1023, 0, 0, 0]);
    let mut paints = Vec::new();
    for _ in 0..4 {
        paints.extend([16u32; 4].map(u32::to_le_bytes).concat());
        paints.extend(
            [0.1f32; 3 * (PARTS.len() + 4)]
                .map(f32::to_le_bytes)
                .concat(),
        );
    }
    let pigment = section(&[0; 3 * 16 * 16]);
    let mut all = [
        scaling,
        vec![0; 2 * numbers],
        skeleton,
        table,
        columns(&points.concat(), 14),
        columns(&[0, 1, 2, 2, 1, 3].repeat(2), 3),
        Vec::new(),
        paints,
    ]
    .map(|data| section(&data))
    .concat();
    all.extend(pigment.repeat(8));
    all
}
