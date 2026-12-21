//! Loose grains and mist, from a shattering snowman or a snowball that hit the cat.
use super::*;
use effects_core::objects::Splat;

pub(super) struct Grain {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub radius: f64,
    pub age: f64,
    pub life: f64,
    pub mist: bool,
}

impl Grain {
    /// Moves one tick; returns whether it is still above `floor` and visible.
    pub fn fly(&mut self, floor: f64) -> bool {
        self.age += STEP;
        let drag = if self.mist { 0.966 } else { 0.979 };
        self.vx *= drag;
        self.vy = self.vy * drag + GRAVITY * STEP * if self.mist { 0.09 } else { 0.76 };
        self.x += self.vx * STEP;
        self.y += self.vy * STEP;
        self.age < self.life && self.y < floor
    }

    pub fn draw(&self, slot: u32, foreground: bool, out: &mut ShatterPowders) {
        let Some(item) = out.items.get_mut(out.count as usize) else {
            return;
        };
        let u = self.age / self.life;
        let (r, soft, alpha) = if self.mist {
            (self.radius * (0.5 + u), 0.92, 0.34)
        } else {
            (self.radius, 0.38, 0.9)
        };
        let opacity = alpha * smooth(self.age / 0.047) * (1. - u).powi(2);
        *item = PowderGpu {
            pos_size: [self.x as f32, self.y as f32, r as f32, soft],
            vis: [
                opacity as f32,
                0.1,
                slot as f32,
                f32::from(u8::from(foreground)),
            ],
        };
        out.count += 1;
    }
}

/// The snow a ball sheds as it breaks its flight on the cat.
pub(super) struct Puff {
    grains: Vec<Grain>,
    foreground: bool,
    debt: f64,
}

impl Puff {
    pub fn new(s: Splat, foreground: bool) -> Self {
        let mut rng = Rng::new(s.at[0].to_bits() ^ s.at[1].to_bits().rotate_left(17));
        let force = 0.55 + 0.45 * (s.speed / 900.).min(1.);
        let [nx, ny] = s.normal;
        let grains = (0..24)
            .map(|n| {
                let mist = n < 6;
                // Pressed between the ball and the fur, the snow escapes along the contact.
                let side = if n % 2 == 0 { 1. } else { -1. };
                let along = side * rng.range(20., if mist { 70. } else { 165. }) * force;
                let back = rng.range(8., if mist { 40. } else { 85. }) * force;
                let offset = side * s.radius * rng.range(0., 0.7);
                Grain {
                    x: s.at[0] - ny * offset,
                    y: s.at[1] + nx * offset,
                    vx: nx * back - ny * along,
                    vy: ny * back + nx * along - rng.range(5., 45.) * force,
                    radius: if mist {
                        s.radius * rng.range(0.55, 0.85)
                    } else {
                        0.5 + 1.7 * rng.f64().powi(2)
                    },
                    age: 0.,
                    life: rng.range(0.35, 0.7),
                    mist,
                }
            })
            .collect();
        Self {
            grains,
            foreground,
            debt: 0.,
        }
    }

    pub fn done(&self) -> bool {
        self.grains.is_empty()
    }

    pub fn advance(&mut self, dt: f64, params: &Params, out: &mut ShatterPowders) {
        self.debt += dt;
        let steps = (self.debt / STEP + 1e-6).floor();
        self.debt -= steps * STEP;
        let dock = &params.surface[DOCK];
        let place = |g: &Grain| {
            let on_dock = (dock.x0..dock.x0 + dock.width).contains(&(g.x as f32));
            if on_dock { DOCK } else { 0 }
        };
        self.grains.retain_mut(|g| {
            let floor = f64::from(params.surface[place(g)].y);
            (0..steps as usize).all(|_| g.fly(floor))
        });
        for g in &self.grains {
            g.draw(place(g) as u32, self.foreground, out);
        }
    }
}
