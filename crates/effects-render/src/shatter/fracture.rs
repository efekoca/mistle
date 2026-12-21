use super::*;

struct Layer {
    ball: ShatterBall,
    split: f64,
    x: f64,
    y: f64,
    squash: f64,
    broken: bool,
}

struct Chunk {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    radii: [f64; 2],
    angle: f64,
    seed: f64,
    mass: f64,
    duration: f64,
    contact: Option<(ShatterSurface, f64)>,
    time: f64,
    fraction: f64,
}

struct Grain {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    radius: f64,
    age: f64,
    life: f64,
    mist: bool,
}

pub(super) struct Burst {
    pub(super) id: u64,
    surface: ShatterSurface,
    x: f64,
    y: f64,
    offset: f64,
    remaining: f64,
    mass: f64,
    radius: f64,
    age: f64,
    debt: f64,
    carry: f64,
    force: f64,
    foreground: bool,
    reduced: bool,
    rng: Rng,
    layers: Vec<Layer>,
    chunks: Vec<Chunk>,
    powder: Vec<Grain>,
    fall_speed: f64,
}

impl Burst {
    pub(super) fn new(
        e: ShatterEvent,
        style: SnowmanStyle,
        foreground: bool,
        bed: &Bed,
        accessories: &mut Vec<Accessory>,
    ) -> Self {
        let mut rng = Rng::new(
            e.id.wrapping_mul(0x517c_c1b7_2722_0a95)
                ^ (e.impact_x * 16.).round() as u64
                ^ e.balls[0].seed.to_bits(),
        );
        let mass = e.balls.iter().map(|b| ball_snow_area(b.r)).sum::<f64>();
        let radius = (mass / 0.32).sqrt();
        let force = ((e.impact_speed - SHATTER_SPEED) / 650.).clamp(0., 1.);
        let carry = e.velocity[0].clamp(-650., 650.) * 0.23;
        let offset = bed.offset(bed.slot(e.surface).unwrap_or(0), e.impact_x);
        if style != SnowmanStyle::Plain && e.balls.len() >= 2 {
            outfit(accessories, &e, foreground, style, carry, &mut rng);
        }
        let mut split = 0.058 - force * 0.012;
        let layers = e
            .balls
            .into_iter()
            .map(|ball| {
                let layer = Layer {
                    x: ball.x,
                    y: ball.y,
                    ball,
                    split,
                    squash: 0.,
                    broken: false,
                };
                split += (0.043 + 0.0015 * layer.ball.r).min(0.105);
                layer
            })
            .collect();
        Self {
            id: e.id,
            surface: e.surface,
            x: e.impact_x,
            y: e.surface_y,
            offset,
            remaining: mass,
            mass,
            radius,
            age: 0.,
            debt: e.remaining_dt - f64::from(bed.params.dt),
            force,
            carry,
            foreground,
            reduced: e.reduce_motion,
            rng,
            layers,
            chunks: Vec::with_capacity(16),
            powder: Vec::with_capacity(48),
            fall_speed: 0.,
        }
    }

    pub(super) fn done(&self) -> bool {
        self.remaining < 1e-6 && self.powder.is_empty() && self.chunks.is_empty()
    }

    pub(super) fn finish(&self, bed: &Bed, batch: &mut Batch<'_>) {
        batch.pour(
            bed,
            bed.slot(self.surface).unwrap_or(0),
            self.x,
            self.radius,
            self.remaining,
        );
    }

    pub(super) fn advance(
        &mut self,
        dt: f64,
        bed: &Bed,
        batch: &mut Batch<'_>,
        acc: &mut [Accessory],
    ) {
        // Count ticks from exact contact. A ball and its outfit always take the
        // same partial first frame, even if several layers break in one frame.
        self.debt += dt;
        while self.debt + 1e-8 >= STEP {
            batch.first = batch.deposits.count as usize;
            self.debt -= STEP;
            self.age += STEP;
            let support = bed.support(self.surface, self.offset);
            if let Some((_, x, y)) = support {
                self.x = x;
                self.y = y;
            }
            if self.reduced {
                if let Some((slot, _, _)) = support {
                    let remaining = self.mass * (1. - smooth(self.age / REDUCE_COLLAPSE_SECS));
                    batch.pour(bed, slot, self.x, self.radius, self.remaining - remaining);
                    self.remaining = remaining;
                } else {
                    self.fall_speed += GRAVITY * STEP;
                    let prev = self.y;
                    self.y += self.fall_speed * STEP;
                    if let Some((s, slot, y)) = bed.land(self.x, prev, self.y) {
                        self.surface = s;
                        self.offset = bed.offset(slot, self.x);
                        self.y = y;
                    }
                }
            } else {
                self.collapse(bed);
                for chunk in &mut self.chunks {
                    if let Some((slot, area)) = chunk.advance(bed) {
                        let (x, r) = if support.is_some_and(|(s, _, _)| s == slot) {
                            (self.x + self.carry * 0.11, self.radius)
                        } else {
                            (chunk.x, (chunk.mass / 0.36).sqrt())
                        };
                        batch.pour(bed, slot, x, r, area);
                        self.remaining -= area;
                    }
                }
                self.chunks.retain(|c| c.fraction < 1.);
                self.powder.retain_mut(|p| {
                    p.age += STEP;
                    let drag = if p.mist { 0.966 } else { 0.979 };
                    p.vx *= drag;
                    p.vy = p.vy * drag + GRAVITY * STEP * if p.mist { 0.09 } else { 0.76 };
                    p.x += p.vx * STEP;
                    p.y += p.vy * STEP;
                    p.age < p.life && p.y < self.y
                });
            }
            for a in acc.iter_mut().filter(|a| a.id == self.id) {
                if a.resting.is_some() {
                    a.cover(f64::from(bed.params.count) * f64::from(bed.params.deposit) * STEP);
                }
                if self.reduced && support.is_some() {
                    a.slump(
                        bed,
                        self.surface,
                        self.x,
                        self.y,
                        smooth(self.age / REDUCE_COLLAPSE_SECS),
                    );
                } else if let Some(i) = a.carrier() {
                    let l = &self.layers[i];
                    a.attach(l.x, l.y, l.squash);
                    if l.broken || self.reduced {
                        a.detach();
                    }
                } else if a.resting.is_none() || !a.follow(bed) {
                    a.fly(bed);
                }
            }
        }
    }

    fn collapse(&mut self, bed: &Bed) {
        let base = &self.layers[0];
        let compression = 0.64 * base.ball.axes[1] * smooth(self.age / base.split);
        let under = 0.61 * base.ball.r;
        for i in 0..self.layers.len() {
            let l = &mut self.layers[i];
            if l.broken {
                continue;
            }
            let b = &l.ball;
            // The upper stack rides the first compression, then falls into
            // the space vacated by the layers below it.
            let t = self.age;
            l.squash = smooth((t - l.split + 0.054) / 0.054);
            let height = if i == 0 {
                0.
            } else {
                (self.mass - self.remaining) / self.radius + under
            };
            let fall = compression + 93. * t + 0.5 * GRAVITY * t * t;
            l.x = bed.constrain(self.x + self.carry * t * (0.55 + i as f64 * 0.37), b.r);
            l.y = (b.y + fall).min(self.y - b.axes[1] * (1. - 0.32 * l.squash) - height);
            if t >= l.split {
                l.broken = true;
                self.break_layer(i, bed);
            }
        }
    }

    fn break_layer(&mut self, i: usize, bed: &Bed) {
        let l = &self.layers[i];
        let b = &l.ball;
        let r = b.r;
        let mass = ball_snow_area(r);
        // Positions and areas partition the compressed ball. The small outer
        // pieces have less inertia and slide farther than the three lobes.
        let pieces = [
            (-0.42, 0.16, 0.32),
            (0.48, 0.19, 0.28),
            (0.06, -0.29, 0.24),
            (-0.88, 0.12, 0.065),
            (0.86, -0.10, 0.055),
            (-0.55, -0.35, 0.04),
        ];
        let flip = if self.rng.f64() < 0.5 { -1. } else { 1. };
        for (dx, dy, share) in pieces {
            let size = r * f64::sqrt(share);
            let side = dx * flip;
            let vx =
                side * (110. + self.force * 40.) * self.rng.range(0.8, 1.35) + self.carry * 0.54;
            let ry = size * self.rng.range(0.73, 0.91);
            let bottom = self.y - ry;
            let y = if i == 0 && dy > 0. && share > 0.2 {
                bottom
            } else {
                (l.y + dy * r).min(bottom)
            };
            self.chunks.push(Chunk {
                x: bed.constrain(l.x + side * r, size),
                y,
                vx,
                vy: if share < 0.1 {
                    self.rng.range(-46., 26.)
                } else {
                    self.rng.range(36., 105.)
                },
                radii: [size * 1.16, ry],
                angle: self.rng.range(-0.44, 0.44),
                seed: self.rng.f64(),
                mass: mass * share,
                duration: self.rng.range(0.36, 0.56) + 0.011 * size,
                contact: None,
                time: 0.,
                fraction: 0.,
            });
        }
        for n in 0..16 {
            let mist = n < 4;
            let side = if n % 2 == 0 { 1. } else { -1. };
            self.powder.push(Grain {
                x: l.x + side * r * self.rng.range(0.2, 0.93),
                y: l.y + self.rng.range(-0.25, 0.55) * r,
                vx: side * self.rng.range(75., 210.) + self.carry * 0.46,
                vy: -self.rng.range(16., if mist { 48. } else { 125. }),
                radius: if mist {
                    r * 0.83
                } else {
                    self.rng.range(0.55, 1.7)
                },
                age: 0.,
                life: self.rng.range(0.25, 0.45),
                mist,
            });
        }
    }

    pub(super) fn draw(&self, bed: &Bed, clumps: &mut ShatterClumps, powder: &mut ShatterPowders) {
        let slot = bed.slot(self.surface).unwrap_or(0) as u32;
        let fg = u32::from(self.foreground);
        let mut draw = |pos: [f64; 4], shape: [f64; 4], slot: u32, contact: f64, crack: f64| {
            if let Some(item) = clumps.items.get_mut(clumps.count as usize) {
                *item = ClumpGpu {
                    pos_axes: pos.map(|v| v as f32),
                    shape: shape.map(|v| v as f32),
                    flags: [
                        slot,
                        fg,
                        (contact as f32).to_bits(),
                        (crack as f32).to_bits(),
                    ],
                };
                clumps.count += 1;
            }
        };
        for l in &self.layers {
            let b = &l.ball;
            if self.reduced {
                let u = smooth(self.age / REDUCE_COLLAPSE_SECS);
                let ry = b.axes[1] * (1. - 0.58 * u);
                draw(
                    [
                        self.x,
                        b.y + (self.y - ry - b.y) * u,
                        b.axes[0] * (1. + 0.18 * u),
                        ry,
                    ],
                    [0., b.seed, 0., 1. - smooth((u - 0.45) / 0.55)],
                    slot,
                    0.,
                    0.,
                );
            } else {
                let fade = smooth((self.age - l.split) / 0.072);
                if fade < 1. {
                    draw(
                        [
                            l.x,
                            l.y + fade * b.r * 0.16,
                            b.axes[0] * (1. + 0.19 * l.squash),
                            b.axes[1] * (1. - 0.32 * l.squash),
                        ],
                        [0., b.seed, 0., 1. - fade],
                        slot,
                        0.,
                        l.squash,
                    );
                }
            }
        }
        for c in &self.chunks {
            let s = c
                .contact
                .and_then(|(s, _)| bed.slot(s))
                .map_or(slot, |i| i as u32);
            let f = c.fraction;
            let rx = c.radii[0] * (1. - 0.35 * f);
            let ry = c.radii[1] * (1. - 0.66 * f);
            let y = if c.contact.is_some() {
                c.y - ry * (0.85 - 2.2 * f * f)
            } else {
                c.y
            };
            let lift = if c.contact.is_some() {
                1.
            } else {
                smooth(1. - (self.y - c.y - ry) / 20.)
            };
            draw(
                [c.x, y, rx, ry],
                [c.angle, c.seed, 0.42, 1. - smooth((f - 0.75) / 0.25)],
                s,
                lift,
                0.,
            );
        }
        for p in &self.powder {
            let Some(out) = powder.items.get_mut(powder.count as usize) else {
                break;
            };
            let u = p.age / p.life;
            let (r, soft, alpha) = if p.mist {
                (p.radius * (0.5 + u), 0.92, 0.34)
            } else {
                (p.radius, 0.38, 0.9)
            };
            let opacity = alpha * smooth(p.age / 0.047) * (1. - u).powi(2);
            *out = PowderGpu {
                pos_size: [p.x as f32, p.y as f32, r as f32, soft],
                vis: [opacity as f32, 0.1, slot as f32, fg as f32],
            };
            powder.count += 1;
        }
    }
}

impl Chunk {
    fn advance(&mut self, bed: &Bed) -> Option<(usize, f64)> {
        if let Some((s, offset)) = self.contact {
            self.vx *= 0.952;
            let dx = self.vx * STEP;
            if let Some((slot, x, y)) = bed.support(s, offset + dx) {
                self.x = bed.constrain(x, self.radii[0]);
                self.y = y;
                self.angle += dx / self.radii[0];
                self.contact = Some((s, bed.offset(slot, self.x)));
                self.time += STEP;
                // Loose snow gives way quickly. The packed centre holds its
                // silhouette until it has finished rolling.
                let prev = self.fraction;
                self.fraction =
                    0.55 * smooth(self.time / 0.205) + 0.45 * smooth(self.time / self.duration);
                return Some((slot, self.mass * (self.fraction - prev)));
            }
            self.contact = None;
            self.y -= self.radii[1];
            self.vy = 0.;
        }
        let prev = self.y + self.radii[1];
        self.x = bed.constrain(self.x + self.vx * STEP, self.radii[0]);
        self.vy += GRAVITY * STEP;
        self.y += self.vy * STEP;
        self.angle += 0.64 * self.vx * STEP / self.radii[0];
        if self.vy > 0.
            && let Some((s, slot, y)) = bed.land(self.x, prev, self.y + self.radii[1])
        {
            self.contact = Some((s, bed.offset(slot, self.x)));
            self.vx *= 0.86;
            self.y = y;
        }
        None
    }
}
