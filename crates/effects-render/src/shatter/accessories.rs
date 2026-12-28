use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AccessoryKind {
    Button(usize),
    Scarf,
    Eye(usize),
    Nose,
    Hat,
}

fn crossing(a: [f64; 2], b: [f64; 2], low: [f64; 2], high: [f64; 2]) -> Option<[f64; 2]> {
    let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
    for i in 0..2 {
        let delta = b[i] - a[i];
        if delta == 0. {
            if !(low[i]..=high[i]).contains(&a[i]) {
                return None;
            }
            continue;
        }
        let start = (low[i] - a[i]) / delta;
        let end = (high[i] - a[i]) / delta;
        enter = enter.max(start.min(end));
        leave = leave.min(start.max(end));
    }
    let mid = (enter + leave) / 2.;
    (enter <= leave).then(|| std::array::from_fn(|i| a[i] + mid * (b[i] - a[i])))
}

pub(super) fn dismiss_touched_accessories(
    accessories: &mut Vec<Accessory>,
    params: &Params,
    owners: &[Option<Owner>; SLOTS],
    clean: bool,
    pointer_sweep: Option<([f64; 2], [f64; 2])>,
    floor_scoop: Option<[f64; 2]>,
    dock_scoop: Option<[f64; 2]>,
) {
    if accessories.is_empty() {
        return;
    }
    let plow_slot = params.plow_slot as usize;
    let plow_span = (plow_slot < SLOTS && params.plow[0] < params.plow[1]).then_some((
        plow_slot,
        f64::from(params.plow[0]),
        f64::from(params.plow[1]),
    ));

    accessories.retain(|acc| {
        let Some((surface, _)) = acc.resting else {
            return true;
        };
        let Some(slot) = resolve_slot(surface, params, owners, clean) else {
            return true;
        };
        let half_w = 0.5 * acc.size[0] * acc.scale[0] + 4.0;
        let half_h = 0.5 * acc.size[1] * acc.scale[1] + 6.0;
        if let Some((a, b)) = pointer_sweep {
            // The shader lifts the sprite by the local pile. Only its upper bound is on the CPU.
            let lift = crate::max_height(slot) + params.heap[slot / 4][slot % 4];
            let low = [acc.x - half_w, acc.y - half_h - f64::from(lift)];
            let high = [acc.x + half_w, acc.y + half_h];
            if let Some([x, y]) = crossing(a, b, low, high)
                && (acc.foreground
                    || !occluded_surface_point(x, y, params.surface[slot].order, params))
            {
                return false;
            }
        }
        if slot == 0
            && let Some([lo, hi]) = floor_scoop
            && acc.x >= lo - half_w
            && acc.x <= hi + half_w
        {
            return false;
        }
        if slot == DOCK
            && let Some([lo, hi]) = dock_scoop
            && acc.x >= lo - half_w
            && acc.x <= hi + half_w
        {
            return false;
        }
        if let Some((ps, lo, hi)) = plow_span
            && ps == slot
            && acc.x >= lo - half_w
            && acc.x <= hi + half_w
        {
            return false;
        }
        true
    });
}

pub(super) struct Accessory {
    pub(super) id: u64,
    kind: AccessoryKind,
    carrier: Option<usize>,
    offset: [f64; 2],
    start: [f64; 2],
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    angle: f64,
    initial: f64,
    target: f64,
    scale: [f64; 2],
    tile: [f64; 2],
    size: [f64; 2],
    surface: ShatterSurface,
    foreground: bool,
    pub(super) resting: Option<(ShatterSurface, f64)>,
    release_y: f64,
    time: f64,
    bounced: bool,
    contact: f64,
    cover: f64,
    reduced_x: f64,
}

// Re-centre each atlas sprite without moving a pixel. Rotation in flight
// must be about its own centre, not the neck seam or the brim.
pub(super) fn outfit(
    out: &mut Vec<Accessory>,
    e: &ShatterEvent,
    foreground: bool,
    style: SnowmanStyle,
    carry: f64,
    rng: &mut Rng,
) {
    use AccessoryKind::*;
    use std::f64::consts::PI;
    if out.len() + 8 > MAX_SHATTER_ACCESSORIES {
        out.drain(..out.len() + 8 - MAX_SHATTER_ACCESSORIES);
    }
    let i = e.balls.len() - 1;
    let h = &e.balls[i];
    let b = &e.balls[i - 1];
    let blue = style == SnowmanStyle::Beanie;
    let push = if e.plowed { e.velocity[0] } else { 0. };
    let small = h.r < 14.;
    let scale = h.r / 20.;
    let spread = (e.balls[0].r / 26.).sqrt();
    let mut add = |kind: AccessoryKind,
                   tile: [f64; 2],
                   size: [f64; 2],
                   anchor: [f64; 2],
                   scale: [f64; 2],
                   offset: [f64; 2],
                   initial: f64,
                   vx: f64,
                   vy: f64,
                   target: f64,
                   reduced_x: f64| {
        let carrier = if matches!(kind, Button(_)) { i - 1 } else { i };
        let ball = &e.balls[carrier];
        let dx = (size[0] * 0.5 - anchor[0]) * scale[0];
        let dy = (size[1] * 0.5 - anchor[1]) * scale[1];
        let (sin, cos) = initial.sin_cos();
        let offset = [
            offset[0] + cos * dx - sin * dy,
            offset[1] + sin * dx + cos * dy,
        ];
        let x = ball.x + offset[0];
        let y = ball.y + offset[1];
        // The snowplow throws it all ahead.
        let [vx, target, reduced_x] = if e.plowed {
            [0.5 * vx, target, reduced_x].map(f64::abs)
        } else {
            [vx, target, reduced_x]
        };
        out.push(Accessory {
            id: e.id,
            kind,
            carrier: Some(carrier),
            offset,
            start: [x, y],
            x,
            y,
            vx: vx * spread * rng.range(0.89, 1.11) + carry * 0.65 + push,
            vy: vy * rng.range(0.85, 1.15),
            angle: initial,
            initial,
            target,
            scale,
            tile,
            size,
            surface: e.surface,
            foreground,
            resting: None,
            release_y: y,
            time: 0.,
            bounced: false,
            contact: 0.,
            cover: 0.,
            reduced_x: reduced_x * spread,
        });
    };
    for (k, (tx, vx, vy, rest)) in [
        (36., -230., -93., -30.),
        (4., -52., -48., -5.),
        (20., 173., -60., 28.),
    ]
    .into_iter()
    .enumerate()
    {
        add(
            Button(k),
            [if b.r < 14. { 52. } else { tx }, 84.],
            [5.; 2],
            [2.5; 2],
            [b.r / 20.; 2],
            [0., (-0.35 + 0.4 * k as f64) * b.axes[1]],
            0.,
            vx,
            vy,
            vx / 65.,
            rest,
        );
    }
    let [dy, w] = h.seam_below.unwrap_or([0.75 * h.axes[1], 0.55 * h.axes[0]]);
    let tx = 4. + if small { 36. } else { 0. } + if blue { 72. } else { 0. };
    add(
        Scarf,
        [tx, 44.],
        [27.5, 29.],
        [10., 5.],
        [w / 8., scale],
        [0., dy],
        0.,
        -247.,
        -79.,
        -1.32,
        -17.,
    );
    for (j, (dx, tx, vx, vy, rest)) in [(-0.3, 4., -190., -111., -38.), (0.4, 20., 33., -92., 5.)]
        .into_iter()
        .enumerate()
    {
        add(
            Eye(j),
            [if small { 52. } else { tx }, 84.],
            [5.; 2],
            [2.5; 2],
            [scale; 2],
            [dx * h.axes[0], -0.1 * h.axes[1]],
            0.,
            vx,
            vy,
            vx / 44.,
            rest,
        );
    }
    add(
        Nose,
        [if small { 88. } else { 68. }, 84.],
        [12., 5.],
        [1., 2.5],
        [scale; 2],
        [0., 0.2 * h.axes[1]],
        16_f64.to_radians(),
        59.,
        -73.,
        PI,
        18.,
    );
    let (tile, size, anchor, angle) = if blue {
        (
            [if small { 104. } else { 60. }, 4.],
            [36., 31.5],
            [18., 28.],
            3_f64.to_radians(),
        )
    } else {
        ([4., 4.], [48., 30.], [24., 27.], -7_f64.to_radians())
    };
    add(
        Hat,
        tile,
        size,
        anchor,
        [scale; 2],
        [0., -0.6 * h.axes[1]],
        angle,
        197.,
        -137.,
        1.88,
        42.,
    );
}

impl Accessory {
    pub(super) fn carrier(&self) -> Option<usize> {
        self.carrier
    }
    pub(super) fn attach(&mut self, x: f64, y: f64, squash: f64) {
        self.x = x + self.offset[0] * (1. + 0.13 * squash);
        self.y = y + self.offset[1] * (1. - 0.24 * squash);
    }
    pub(super) fn detach(&mut self) {
        self.carrier = None;
        self.release_y = self.y;
    }
    fn lift(&self) -> f64 {
        let s = self.scale[1];
        match self.kind {
            AccessoryKind::Hat => self.size[0] * s * 0.32,
            AccessoryKind::Scarf => 1.6 * s,
            AccessoryKind::Nose => 1.8 * s,
            _ => 1.15 * s,
        }
    }
    pub(super) fn slump(&mut self, bed: &Bed, s: ShatterSurface, x: f64, y: f64, t: f64) {
        let slot = bed.slot(s).unwrap_or(0);
        let surf = bed.params.surface[slot];
        let lo = f64::from(surf.x0);
        let goal = bed.constrain(
            (x + self.reduced_x).clamp(lo, lo + f64::from(surf.width)),
            4.,
        );
        self.x = self.start[0] + (goal - self.start[0]) * t;
        self.y = self.start[1] + (y - self.lift() - self.start[1]) * t;
        self.contact = t;
        self.angle = self.initial + (self.target - self.initial) * t;
        self.surface = s;
        if t >= 1. {
            self.carrier = None;
            self.resting = Some((s, bed.offset(slot, self.x)));
        }
    }
    pub(super) fn follow(&mut self, bed: &Bed) -> bool {
        let Some((s, offset)) = self.resting else {
            return false;
        };
        if let Some((_, x, y)) = bed.support(s, offset) {
            self.x = x;
            self.y = y - self.lift();
            true
        } else {
            self.resting = None;
            self.surface = ShatterSurface::Floor;
            self.contact = 0.;
            self.vy = 0.;
            self.vx = 0.;
            self.bounced = true;
            false
        }
    }

    pub(super) fn fly(&mut self, bed: &Bed) {
        use AccessoryKind::*;
        let (drag, bounce) = match self.kind {
            Hat => (1.25, 0.21),
            Scarf => (2.1, 0.12),
            Nose => (0.45, 0.24),
            Eye(_) | Button(_) => (0.38, 0.29),
        };
        let prev = self.y + self.lift();
        self.time += STEP;
        self.vx *= 1. - drag * STEP;
        self.vy += (GRAVITY - self.vy * drag) * STEP;
        if let Some([x, speed]) = bed.blade(self.surface, false, [self.x, self.y], 0.) {
            self.x = x;
            self.vx = self.vx.max(speed);
        }
        self.x = bed.constrain(self.x + self.vx * STEP, 0.42 * self.size[0] * self.scale[0]);
        self.y += self.vy * STEP;
        let base = bed
            .slot(self.surface)
            .map_or(f64::from(bed.params.screen[1]), |i| {
                f64::from(bed.params.surface[i].y)
            });
        let distance = (base - self.release_y - self.lift()).max(1.);
        let flight = ((self.vy - GRAVITY * self.time).powi(2) + 2. * GRAVITY * distance).sqrt();
        if !self.bounced {
            let u = (self.time * GRAVITY / (flight + 65.)).min(1.);
            self.angle = self.initial + (self.target - self.initial) * u;
            self.contact = smooth((self.y - self.release_y) / distance);
        } else {
            self.angle += (self.target - self.angle) * 0.32;
        }
        if self.vy > 0.
            && let Some((surface, slot, y)) = bed.land(self.x, prev, self.y + self.lift())
        {
            self.surface = surface;
            self.y = y - self.lift();
            self.contact = 1.;
            if !self.bounced && self.vy > 90. {
                self.bounced = true;
                self.vy *= -bounce;
                self.vx *= 0.43;
                self.angle += 0.12 * self.vx.signum();
            } else {
                self.resting = Some((surface, bed.offset(slot, self.x)));
                self.angle = self.target;
            }
        }
    }

    pub(super) fn cover(&mut self, snow: f64) {
        // Integrate flake exposure even where the pile is already above the
        // ambient snow cap. Stopping the snowfall freezes this exact level.
        let seconds = match self.kind {
            AccessoryKind::Hat => 84.,
            AccessoryKind::Scarf => 57.,
            AccessoryKind::Nose => 43.,
            AccessoryKind::Button(i) => 32. + i as f64 * 3.,
            AccessoryKind::Eye(i) => 24. + i as f64 * 3.,
        };
        self.cover += snow / (1500. * 0.12 * seconds);
    }
    pub(super) fn buried(&self) -> bool {
        self.cover >= 1.
    }

    pub(super) fn draw(&self, bed: &Bed) -> AccessoryGpu {
        let slot = bed.slot(self.surface).unwrap_or(0);
        let mut scale = self.scale;
        if self.kind == AccessoryKind::Scarf {
            scale[0] *= 1. - 0.61 * self.contact;
            scale[1] *= 1. + 0.32 * self.contact;
        }
        let depth = smooth(self.cover);
        let y = self.y + depth * (self.lift() + 0.5 * self.size[1] * scale[1]);
        AccessoryGpu {
            world_scale: [self.x, y, scale[0], scale[1]].map(|v| v as f32),
            atlas: [self.tile[0], self.tile[1], self.size[0], self.size[1]].map(|v| v as f32),
            pose: [
                0.5 * self.size[0] as f32,
                0.5 * self.size[1] as f32,
                self.angle as f32,
                (1. - depth) as f32,
            ],
            flags: [
                slot as u32,
                u32::from(self.foreground),
                (self.contact as f32).to_bits(),
                u32::from(self.kind == AccessoryKind::Scarf),
            ],
        }
    }
}
