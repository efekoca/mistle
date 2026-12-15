//! Build-time crystal atlas. Distances and coverage are both linear.

pub const SIDE: usize = 128;
pub const COUNT: usize = 10;
const RANGE: f64 = 4.0;
const ART: &str = include_str!("../../../assets/art/flakes.svg");

/// Top-left, row-major RGBA8 layers in flake-01 through flake-10 order, base level only.
/// Decode in texels with `8 * (median(rgb) - 0.5)`, positive inside. Alpha is area coverage.
pub fn bake() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(COUNT * SIDE * SIDE * 4);
    for path in paths() {
        bytes.extend(rasterize(path).iter().flat_map(Pixel::rgba));
    }
    bytes
}

fn paths() -> [&'static str; COUNT] {
    let mut lines = ART.lines().map(str::trim);
    assert_eq!(
        lines.next(),
        Some(r#"<svg xmlns="http://www.w3.org/2000/svg">"#),
        "flakes.svg: unexpected header"
    );
    let paths = std::array::from_fn(|i| {
        let id = i + 1;
        let prefix = format!(
            r#"<symbol id="flake-{id:02}" viewBox="0 0 {SIDE} {SIDE}"><path fill="currentColor" d=""#
        );
        lines
            .next()
            .and_then(|s| s.strip_prefix(&prefix))
            .and_then(|s| s.strip_suffix(r#""/></symbol>"#))
            .unwrap_or_else(|| panic!("flakes.svg: expected flake-{id:02} with a single path"))
    });
    assert_eq!(
        lines.next(),
        Some("</svg>"),
        "flakes.svg: unexpected symbol"
    );
    assert_eq!(lines.next(), None, "flakes.svg: trailing data");
    paths
}

fn rasterize(path: &str) -> Vec<Pixel> {
    let mut pixels = vec![Pixel::default(); SIDE * SIDE];
    for ring in contours(path) {
        for (i, (a, b)) in segments(&ring).enumerate() {
            // Cyan, magenta, yellow. The closing edge must also differ from the first.
            let omit = if i + 1 == ring.len() && i % 3 == 0 {
                1
            } else {
                i % 3
            };
            cover(&mut pixels, a, b);
            update_distances(&mut pixels, a, b, omit);
        }
    }
    pixels
}

#[derive(Clone, Copy, PartialEq)]
struct Point {
    x: f64,
    y: f64,
}

fn segments(ring: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    ring.iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
}

fn coord(s: &str) -> f64 {
    s.parse()
        .ok()
        .filter(|x| (0.0..=SIDE as f64).contains(x))
        .unwrap_or_else(|| panic!("flakes.svg: invalid coordinate {s:?}"))
}

fn contours(path: &str) -> Vec<Vec<Point>> {
    let mut rings: Vec<Vec<_>> = path
        .strip_suffix('Z')
        .expect("flakes.svg: unclosed path")
        .split('Z')
        .map(|s| {
            let points: Vec<_> = s
                .strip_prefix('M')
                .expect("flakes.svg: expected M")
                .split('L')
                .map(|pair| {
                    let (x, y) = pair.split_once(' ').expect("flakes.svg: expected x y");
                    Point {
                        x: coord(x),
                        y: coord(y),
                    }
                })
                .collect();
            assert!(
                points.len() >= 3 && segments(&points).all(|(a, b)| a != b),
                "flakes.svg: degenerate contour"
            );
            points
        })
        .collect();
    // Normalize non-intersecting rings by even-odd nesting, independently of source winding.
    for i in 0..rings.len() {
        let Point { x, y } = rings[i][0];
        let crossings = rings
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .flat_map(|(_, r)| segments(r))
            .filter(|&(a, b)| {
                (a.y > y) != (b.y > y) && x < a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y)
            })
            .count();
        let hole = crossings % 2 == 1;
        let area = segments(&rings[i])
            .map(|(a, b)| a.x * b.y - a.y * b.x)
            .sum::<f64>();
        assert!(area != 0.0, "flakes.svg: zero-area contour");
        if (area > 0.0) == hole {
            rings[i].reverse();
        }
    }
    rings
}

#[derive(Clone, Copy, Default)]
struct Pixel {
    rgb: [Hit; 3],
    area: f64,
    inside: bool,
}

#[derive(Clone, Copy)]
struct Hit {
    squared: f64,
    line: f64,
}

impl Default for Hit {
    fn default() -> Self {
        Self {
            squared: RANGE * RANGE,
            line: 0.0,
        }
    }
}

// Integral of clamp(x, 0, 1). Its divided difference gives the exact area to the
// left of a linear edge in a unit-height strip, even across pixel boundaries.
fn integral(x: f64) -> f64 {
    let t = x.clamp(0.0, 1.0);
    t * (x - 0.5 * t)
}

fn cover(pixels: &mut [Pixel], a: Point, b: Point) {
    if a.y == b.y {
        return;
    }
    let (lo, hi, sign) = if a.y < b.y { (a, b, 1.0) } else { (b, a, -1.0) };
    let at = |y| lo.x + (hi.x - lo.x) * ((y - lo.y) / (hi.y - lo.y));
    for y in lo.y as usize..hi.y.ceil() as usize {
        let row = &mut pixels[y * SIDE..][..SIDE];
        let center = y as f64 + 0.5;
        let top = lo.y.max(y as f64);
        let bottom = hi.y.min(y as f64 + 1.0);
        let (x0, x1) = (at(top), at(bottom));
        for (x, pixel) in row[..x0.max(x1).ceil() as usize].iter_mut().enumerate() {
            let u = x0 - x as f64;
            let v = x1 - x as f64;
            let width = if x0 == x1 {
                u.clamp(0.0, 1.0)
            } else {
                (integral(v) - integral(u)) / (x1 - x0)
            };
            pixel.area += sign * (bottom - top) * width;
            pixel.inside ^= lo.y <= center && center < hi.y && (x as f64 + 0.5) < at(center);
        }
    }
}

fn update_distances(pixels: &mut [Pixel], a: Point, b: Point, omit: usize) {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = (dx * dx + dy * dy).sqrt();
    let bounds = |u: f64, v: f64| {
        (u.min(v) - RANGE) as usize..((u.max(v) + RANGE).ceil() as usize).min(SIDE)
    };
    for y in bounds(a.y, b.y) {
        let py = y as f64 + 0.5;
        for x in bounds(a.x, b.x) {
            let px = x as f64 + 0.5;
            let line = (dx * (py - a.y) - dy * (px - a.x)) / length;
            let along = (dx * (px - a.x) + dy * (py - a.y)) / length;
            let squared = if along < 0.0 || along > length {
                let p = if along < 0.0 { a } else { b };
                (px - p.x).powi(2) + (py - p.y).powi(2)
            } else {
                line * line
            };
            if squared >= RANGE * RANGE {
                continue;
            }
            for (i, hit) in pixels[y * SIDE + x].rgb.iter_mut().enumerate() {
                // At a shared endpoint favor the more perpendicular edge for the common channel.
                if i != omit
                    && (squared < hit.squared
                        || squared == hit.squared && line.abs() > hit.line.abs())
                {
                    *hit = Hit { squared, line };
                }
            }
        }
    }
}

impl Pixel {
    fn rgba(&self) -> [u8; 4] {
        let sign = if self.inside { 1.0 } else { -1.0 };
        // A bilinear footprint reaches one texel diagonal. Beyond that, line
        // extensions from opposite sides of a branch can create false zeroes.
        let near = self.rgb.iter().any(|h| h.squared <= 2.0);
        let [r, g, b] = self.rgb.map(|h| {
            let d = if near && h.squared < RANGE * RANGE {
                h.line
            } else {
                sign * h.squared.sqrt()
            };
            ((0.5 + d / (2.0 * RANGE)) * 255.0).round() as u8
        });
        [r, g, b, (self.area * 255.0).round() as u8]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Match the sampler: bilinear filtering precedes the median.
    fn sample(layer: &[u8], x: f64, y: f64) -> f64 {
        let (x, y) = (x - 0.5, y - 0.5);
        let base = 4 * (y as usize * SIDE + x as usize);
        let lerp = |a, b, t| a + (b - a) * t;
        let mut rgb = [0.0; 3];
        for (i, channel) in rgb.iter_mut().enumerate() {
            let row = |j: usize| {
                let p = base + i + j * 4 * SIDE;
                lerp(layer[p] as f64, layer[p + 4] as f64, x.fract())
            };
            *channel = lerp(row(0), row(1), y.fract());
        }
        rgb.sort_by(f64::total_cmp);
        (rgb[1] / 255.0 - 0.5) * 8.0
    }

    #[test]
    fn approved_layers_preserve_area_and_sharp_edges() {
        // Polygon areas in square pixels, subtracting the windows in 04 and 05.
        let areas = [
            4106.637, 2794.625, 2683.545, 5119.742, 3659.379, 2439.586, 3456.080, 3686.486,
            3605.166, 4506.458,
        ];
        let atlas = bake();
        let paths = paths();
        assert_eq!(atlas.len(), 655_360);
        for (i, layer) in atlas.chunks(SIDE * SIDE * 4).enumerate() {
            let area = layer.chunks(4).map(|p| p[3] as f64 / 255.0).sum::<f64>();
            assert!((area - areas[i]).abs() < 0.5, "layer {i}: area {area}");
            assert!(sample(layer, 64.0, 64.0) > 3.9);
            assert_eq!(sample(layer, 64.0, 34.0) < 0.0, matches!(i, 3 | 4));
            for ring in contours(paths[i]) {
                for (a, b) in segments(&ring) {
                    for t in 0..16 {
                        let x = a.x + (b.x - a.x) * t as f64 / 16.0;
                        let y = a.y + (b.y - a.y) * t as f64 / 16.0;
                        let d = sample(layer, x, y);
                        assert!(d.abs() <= 4.0 / 255.0, "layer {i}: ({x}, {y}) = {d}");
                    }
                }
            }
        }
        // Two extensions meet across the narrow stem of flake-06.
        assert!(sample(&atlas[5 * SIDE * SIDE * 4..], 64.0, 56.5) > 2.0);
    }

    #[test]
    fn same_winding_hole_and_fractional_coverage() {
        let pixels = rasterize("M8.25 8L48 8L48 48L8.25 48ZM20 20L36 20L36 36L20 36Z");
        let layer: Vec<_> = pixels.iter().flat_map(Pixel::rgba).collect();
        assert_eq!(layer[4 * (12 * SIDE + 8) + 3], 191);
        for (x, expected) in [
            (3.5, -4.0),
            (8.5, 0.25),
            (14.0, 4.0),
            (22.0, -2.0),
            (28.0, -4.0),
        ] {
            assert!((sample(&layer, x, 28.0) - expected).abs() <= 4.0 / 255.0);
        }
    }

    #[test]
    #[should_panic(expected = "flakes.svg: invalid coordinate")]
    fn rejects_curves() {
        contours("M8 8L10 20Q12 12 18 20L30 15Z");
    }
}
