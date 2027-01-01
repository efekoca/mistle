//! Loose snow from impacts and the cat's coat.
use super::*;
use effects_core::objects::Splat;

const SPLAT_GRAINS: usize = 24;
const COAT_LIMIT: usize = MAX_SHATTER_POWDER - SPLAT_GRAINS;

pub(super) struct Grain {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub radius: f64,
    pub area: f64,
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
        let opacity = if self.area > 0. {
            0.9
        } else {
            alpha * smooth(self.age / 0.047) * (1. - u).powi(2)
        };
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

#[derive(Default)]
pub(super) struct Puff {
    pub(super) grains: Vec<Grain>,
    foreground: bool,
    debt: f64,
}

impl Puff {
    pub fn new(s: Splat, foreground: bool) -> Self {
        let mut rng = Rng::new(s.at[0].to_bits() ^ s.at[1].to_bits().rotate_left(17));
        let force = 0.55 + 0.45 * (s.speed / 900.).min(1.);
        let [nx, ny] = s.normal;
        let grains = (0..SPLAT_GRAINS)
            .map(|n| {
                let mist = n < 6;
                // Pressed between the ball and the fur, the snow escapes along the contact.
                let side = if n % 2 == 0 { 1. } else { -1. };
                let along = side * rng.range(20., if mist { 70. } else { 165. }) * force;
                let back = rng.range(8., if mist { 40. } else { 85. }) * force;
                let offset = side * s.radius * rng.range(0., 0.7);
                Grain {
                    area: 0.,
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

    pub fn advance(
        &mut self,
        dt: f64,
        bed: &Bed,
        batch: &mut Batch,
        powder: &mut ShatterPowders,
        clumps: &mut ShatterClumps,
    ) {
        self.debt += dt;
        let steps = (self.debt / STEP + 1e-6).floor();
        self.debt -= steps * STEP;
        self.grains.retain_mut(|g| {
            for _ in 0..steps as usize {
                if g.age < -STEP * 0.5 {
                    g.age += STEP;
                    continue;
                }
                let from = g.y;
                if !g.fly(f64::INFINITY) {
                    return false;
                }
                g.x = bed.constrain(g.x, g.radius);
                if g.vy < 0. {
                    continue;
                }
                let bottom = g.y + g.radius * 0.5;
                if let Some((slot, top)) = bed.catch(g.x, from, bottom) {
                    if g.area > 0. {
                        batch.pour(bed, slot, g.x, 2.5 * g.radius.max(1.), g.area);
                        // A fast flake can travel several diameters in one frame.
                        // Show the last sample at contact before it joins the pile.
                        g.y = top;
                        g.draw(slot as u32, self.foreground, powder);
                    }
                    return false;
                }
            }
            true
        });
        for g in &self.grains {
            let slot = bed
                .land(g.x, g.y, f64::INFINITY)
                .map_or(0, |(_, slot, _)| slot as u32);
            if g.area > 0.
                && g.radius >= 1.2
                && let Some(item) = clumps.items.get_mut(clumps.count as usize)
            {
                let r = g.radius as f32;
                *item = ClumpGpu {
                    pos_axes: [g.x as f32, g.y as f32, r, r * 0.74],
                    shape: [(g.vx * g.age * 0.12) as f32, r.fract(), 0.3, 1.],
                    flags: [slot, u32::from(self.foreground), 0, 0],
                };
                clumps.count += 1;
            } else {
                g.draw(slot, self.foreground, powder);
            }
        }
    }
}

impl Bed<'_> {
    fn catch(&self, x: f64, from: f64, bottom: f64) -> Option<(usize, f64)> {
        let (_, slot, y) = self.land(x, from, f64::INFINITY)?;
        let extra = self.params.heap[slot / 4][slot % 4];
        if bottom + f64::from(crate::max_height(slot) + extra) < y {
            return None;
        }
        let top = self.coat_bed.map_or(y, |s| {
            let owner = self.owners[slot].map(|o| o.id);
            f64::from(s.catch_height(self.params, self.frame, slot, x as f32, owner))
        });
        (bottom >= top).then_some((slot, top))
    }
}

/// A bit of snow that comes off the cat. Its speed and area are as at her usual size.
pub(crate) struct Loose {
    pub at: [f64; 2],
    /// How fast she herself moves, in screen points.
    pub carried: [f64; 2],
    pub speed: f64,
    pub delay: f64,
    pub area: f64,
    pub size: f64,
}

impl ShatterState {
    pub(crate) fn follow_coat(&mut self, bed: &crate::cat::Bed, layer: ObjectLayer) -> bool {
        if self.coat.done() {
            return false;
        }
        self.coat.foreground = layer == ObjectLayer::Front;
        self.coat_bed
            .get_or_insert_with(Box::default)
            .as_mut()
            .clone_from(bed);
        true
    }

    pub(crate) fn shed(
        &mut self,
        Loose {
            at: [x, y],
            carried: [vx, vy],
            speed,
            delay,
            area,
            size,
        }: Loose,
        serial: u64,
    ) {
        let clump = area > 1.;
        let area = area * size.powi(2);
        let grains = &mut self.coat.grains;
        if grains.is_empty() {
            grains.reserve_exact(COAT_LIMIT);
        }
        // Several long falls can overlap on a tall display. Keep a splat's
        // worth of space and carry any excess on an existing grain.
        if grains.len() >= COAT_LIMIT
            && let Some(g) = grains.iter_mut().rev().find(|g| !g.mist)
        {
            g.area += area;
            return;
        }
        let mut rng = Rng::new(serial);
        let age = -delay;
        let radius = if clump {
            rng.range(1.2, 1.95)
        } else {
            rng.range(0.48, 0.92)
        } * size;
        let (out, up) = if speed == 0. {
            (rng.range(-49., 49.), rng.range(-36., 6.))
        } else {
            (
                speed * rng.range(0.54, 1.36),
                rng.range(44., 160.) * (speed.abs() / 155.).min(1.),
            )
        };
        // A throw as wide as she is large.
        let [out, up] = [out, up].map(|v| v * size.sqrt());
        grains.push(Grain {
            x,
            y,
            vx: vx + out,
            vy: vy - up,
            radius,
            age,
            life: f64::INFINITY,
            mist: false,
            area,
        });
        if clump && grains.len() < COAT_LIMIT {
            grains.push(Grain {
                x,
                y,
                vx: vx + out * 0.38,
                vy: vy - up * 0.3,
                radius: rng.range(5., 9.) * size,
                age,
                life: rng.range(0.22, 0.38),
                mist: true,
                area: 0.,
            });
        }
    }
}
