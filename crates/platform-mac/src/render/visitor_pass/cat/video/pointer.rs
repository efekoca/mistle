use super::*;

#[derive(Default)]
pub(super) struct Pointer {
    head: [f64; 2],
    at: [f64; 2],
}

fn ease(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Pointer {
    pub(super) fn move_to(
        &mut self,
        stage: &mut Stage,
        desk: &mut Desk,
        shot: &str,
        i: usize,
        fps: usize,
    ) {
        let now = i as f64 / fps as f64;
        if i == 0 {
            self.at = [168., 292.];
        }
        if i == fps
            || shot == "pet"
                && [1.3, 1.6, 4.2]
                    .iter()
                    .any(|t| i == (t * fps as f64).round() as usize)
        {
            let target = stage.cat_target();
            self.head = target.parts()[0].center;
            self.at = self.head;
            desk.set_cat(Some(target));
            assert!(desk.grab(self.head, now));
            if shot == "pet" {
                desk.release(now);
            }
        }
        if i > fps && shot != "pet" && i <= 5 * fps {
            let lift = ease((now - 1.) / 0.8);
            let phase = ((now - 1.8) / 2.8).clamp(0., 1.);
            let dx = 72. * lift - 72. * (phase * 4. * std::f64::consts::PI).sin();
            let height = match shot {
                "drop-high" => 254.,
                "drop-low" => 86. - 98. * ease((now - 3.4) / 1.1),
                _ => 86.,
            };
            self.at = [self.head[0] + dx, self.head[1] - height * lift];
            desk.drag(self.at, now);
            if i == 5 * fps {
                assert_eq!(desk.holding_cat(), shot != "drop-low");
                desk.release(now);
            }
        }
        stage.snow.set_pointer(now, self.at);
    }

    pub(super) fn draw(&self, pixels: &mut [u8], width: usize) {
        // A Retina arrow with its tip exactly on the pointer sample.
        const ARROW: [&str; 18] = [
            "#",
            "##",
            "#.#",
            "#..#",
            "#...#",
            "#....#",
            "#.....#",
            "#......#",
            "#.......#",
            "#........#",
            "#.........#",
            "#......#####",
            "#...#..#",
            "#..##...#",
            "#.#  #..#",
            "##   #...#",
            "      #..#",
            "      ###",
        ];
        let [x, y] = self.at.map(|n| (n * 2.).round() as usize);
        for (j, row) in ARROW.iter().enumerate() {
            for (i, b) in row.bytes().enumerate().filter(|(_, b)| *b != b' ') {
                let v = if b == b'#' { 255 } else { 12 };
                for dy in 0..2 {
                    for dx in 0..2 {
                        let pos = 4 * ((y + j * 2 + dy) * width + x + i * 2 + dx);
                        if let Some(p) = pixels.get_mut(pos..pos + 4) {
                            p.copy_from_slice(&[v, v, v, 255]);
                        }
                    }
                }
            }
        }
    }
}
