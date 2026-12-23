use effects_core::wallpaper::skein::{Sky, Watch};

use super::Canvas;

#[test]
fn a_flight_enters_and_leaves_beyond_the_edges_and_stays_on_its_strip() {
    for [w, h] in [[3840., 2160.], [3840., 2400.], [5120., 2160.]] {
        let (artwork, screen) = ([0., 0., w, h, w, h], [w / 4., h / 4.]);
        let row = 4 * screen[0] as usize;
        for number in 0..4 {
            let flight = format!("flight {number} over {w}x{h}");
            let mut watch = Watch::default();
            let frames: Vec<_> = (0..)
                .map(|n| f64::from(number) * 240. + f64::from(n) / 30.)
                .map_while(|now| match watch.look(now, artwork, screen, 1., false) {
                    Sky::Frame(strip, uniforms) => Some((strip, uniforms)),
                    _ => None,
                })
                .collect();
            assert!((300..720).contains(&frames.len()), "{flight}");

            let canvas = Canvas::new(screen[0] as usize, frames[0].0.height as usize);
            let birds = |n: usize| {
                assert!(canvas.target.present_if(|tex| canvas.scene.draw_skein(
                    &canvas.queue,
                    tex,
                    frames[n].1,
                    || true
                )));
                let pixels = canvas.pixels();
                let lit = |part: &[u8]| part.chunks_exact(4).filter(|px| px[3] > 0).count();
                let edges = lit(&pixels[..row]) + lit(&pixels[pixels.len() - row..]);
                assert_eq!(edges, 0, "{flight} is cut off at frame {n}");
                assert_eq!(effects_render::premultiplied_check(&pixels).1, 0);
                lit(&pixels)
            };
            assert_eq!(birds(0), 0, "{flight} pops in");
            assert_eq!(birds(frames.len() - 1), 0, "{flight} pops out");
            let busiest = (0..frames.len()).step_by(20).map(birds).max().unwrap();
            assert!(busiest > 200, "{flight}: {busiest}");
        }
    }
}
