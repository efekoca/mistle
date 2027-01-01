//! Impact simulation shared by Metal and Direct3D. World y increases downwards.
mod accessories;
mod fracture;
mod gpu;
mod powder;
#[cfg(test)]
mod tests;

use accessories::*;
use fracture::*;
pub use gpu::*;
pub(crate) use powder::Loose;
use powder::*;

use effects_core::objects::{
    BITE, GRAVITY, SHATTER_SPEED, ShatterBall, ShatterEvent, ShatterSurface, Splat, ball_snow_area,
};
use effects_core::{ObjectLayer, Rect, SnowmanStyle};

use crate::{DOCK, FIXED, Owner, Params, SLOTS};

pub(crate) fn heap_size(event: &ShatterEvent) -> (f64, f64) {
    let mass = event.balls.iter().map(|b| ball_snow_area(b.r)).sum::<f64>();
    (mass, (mass / 0.32).sqrt())
}

const MAX_BURSTS: usize = 3;
const MAX_PUFFS: usize = 3;
const REDUCE_COLLAPSE_SECS: f64 = 0.38;
/// How thick and how high the snowplow's blade is.
const BLADE: [f64; 2] = [14., 40.];

#[derive(Clone, Copy)]
struct Rng(u32);

impl Rng {
    fn new(seed: u64) -> Self {
        let lo = seed as u32;
        let hi = (seed >> 32) as u32;
        let mut rng = Self(lo ^ hi.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b);
        let _ = rng.next_u32();
        rng
    }

    fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let s = self.0;
        let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277_803_737);
        (w >> 22) ^ w
    }

    fn f64(&mut self) -> f64 {
        f64::from(self.next_u32()) / 4_294_967_295.0
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f64()
    }
}

fn resolve_slot(
    surface: ShatterSurface,
    params: &Params,
    owners: &[Option<Owner>; SLOTS],
    clean: bool,
) -> Option<usize> {
    match surface {
        ShatterSurface::Floor => (params.surface[0].width > 0.0).then_some(0),
        ShatterSurface::Dock => (params.surface[DOCK].width > 0.0).then_some(DOCK),
        ShatterSurface::Window(id) => {
            if clean {
                return None;
            }
            (1..DOCK).find(|&s| {
                owners[s].is_some_and(|o| o.id == id)
                    && params.surface[s].width > 0.0
                    && params.surface[s].shed < crate::SPILL
            })
        }
    }
}

fn land_surface(
    x: f64,
    y_prev: f64,
    y_next: f64,
    screen_h: f64,
    params: &Params,
    owners: &[Option<Owner>; SLOTS],
    clean: bool,
) -> Option<(ShatterSurface, usize, f64)> {
    let mut best: Option<(ShatterSurface, usize, f64)> = None;
    let mut consider = |surface: ShatterSurface, slot: usize, sy: f64| {
        if best.is_none_or(|(_, _, prev_y)| sy < prev_y) {
            best = Some((surface, slot, sy));
        }
    };

    // Check snow-catching windows first.
    if !clean {
        for (slot, owner) in owners.iter().enumerate().take(DOCK).skip(1) {
            let Some(owner) = owner else { continue };
            let surf = &params.surface[slot];
            if surf.width <= 0.0 || surf.shed >= crate::SPILL {
                continue;
            }
            let sy = f64::from(surf.y);
            let lo = f64::from(surf.x0);
            let hi = lo + f64::from(surf.width);
            if x >= lo
                && x <= hi
                && y_prev <= sy + 2.0
                && y_next >= sy
                && !occluded_surface_point(x, sy, surf.order, params)
            {
                consider(ShatterSurface::Window(owner.id), slot, sy);
            }
        }
    }

    // Check horizontal Dock.
    let dock = &params.surface[DOCK];
    if dock.width > 0.0 {
        let sy = f64::from(dock.y);
        let lo = f64::from(dock.x0);
        let hi = lo + f64::from(dock.width);
        if x >= lo && x <= hi && y_prev <= sy + 2.0 && y_next >= sy {
            consider(ShatterSurface::Dock, DOCK, sy);
        }
    }

    // Floor always catches anything reaching the screen bottom.
    if y_next >= screen_h {
        consider(ShatterSurface::Floor, 0, screen_h);
    }
    best
}

fn occluded_surface_point(x: f64, y: f64, order: u32, params: &Params) -> bool {
    let limit = (order.min(params.rects)) as usize;
    for &rect in &params.rect[..limit] {
        let r_rect = Rect::new(
            f64::from(rect[0]),
            f64::from(rect[1]),
            f64::from(rect[2]),
            f64::from(rect[3]),
        );
        if r_rect.contains([x, y]) {
            return true;
        }
    }
    false
}

const STEP: f64 = 1.0 / 120.0;

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

struct Bed<'a> {
    coat_bed: Option<&'a crate::cat::Bed>,
    params: &'a Params,
    frame: u64,
    owners: &'a [Option<Owner>; SLOTS],
    clean: bool,
}

impl Bed<'_> {
    fn slot(&self, surface: ShatterSurface) -> Option<usize> {
        resolve_slot(surface, self.params, self.owners, self.clean)
    }

    fn support(&self, surface: ShatterSurface, offset: f64) -> Option<(usize, f64, f64)> {
        let slot = self.slot(surface)?;
        let s = &self.params.surface[slot];
        (0.0..=f64::from(s.width)).contains(&offset).then_some((
            slot,
            f64::from(s.x0) + offset,
            f64::from(s.y),
        ))
    }

    fn land(&self, x: f64, from: f64, to: f64) -> Option<(ShatterSurface, usize, f64)> {
        land_surface(
            x,
            from,
            to,
            f64::from(self.params.screen[1]),
            self.params,
            self.owners,
            self.clean,
        )
    }

    fn offset(&self, slot: usize, x: f64) -> f64 {
        x - f64::from(self.params.surface[slot].x0)
    }

    /// Where the snowplow's blade has pushed something at `[x, y]` that reaches `r` around it,
    /// and how fast. It takes along all that breaks in its lane. What comes flying from another
    /// `surface` meets it no higher than it is, and what `lies` on one never does.
    fn blade(
        &self,
        surface: ShatterSurface,
        lies: bool,
        [x, y]: [f64; 2],
        r: f64,
    ) -> Option<[f64; 2]> {
        let p = self.params;
        let slot = p.plow_slot as usize;
        let ground = f64::from(p.surface.get(slot)?.y);
        let [from, tip] = p.plow.map(f64::from);
        let high = match lies {
            _ if self.slot(surface) == Some(slot) => f64::INFINITY,
            true => return None,
            false => BLADE[1],
        };
        let touches =
            (from - BLADE[0]..tip + r).contains(&x) && (ground - high..=ground + 1.).contains(&y);
        touches.then(|| [tip + r, (tip - from) / f64::from(p.dt)])
    }

    fn constrain(&self, x: f64, margin: f64) -> f64 {
        let w = f64::from(self.params.screen[0]);
        let r = margin.min(w * 0.5);
        x.clamp(r, w - r)
    }
}

#[derive(Default)]
pub(crate) struct ShatterState {
    bursts: Vec<Burst>,
    puffs: Vec<Puff>,
    // Throws overlap and must never displace a ball impact.
    coat: Puff,
    coat_bed: Option<Box<crate::cat::Bed>>,
    accessories: Vec<Accessory>,
    pending: Vec<(ShatterEvent, SnowmanStyle, bool)>,
    carry: [f64; SLOTS],
    deposits: ShatterDeposits,
    chunks: ShatterClumps,
    clumps: ShatterClumps,
    powder: ShatterPowders,
    acc_gpu: ShatterAccessories,
    deposited: f64,
    settled: bool,
    airborne_time: f64,
}

impl ShatterState {
    pub fn is_idle(&self) -> bool {
        self.bursts.is_empty()
            && self.puffs.is_empty()
            && self.coat.done()
            && self.accessories.is_empty()
            && self.pending.is_empty()
    }

    pub fn clear(&mut self) {
        self.bursts.clear();
        self.puffs.clear();
        self.coat.grains.clear();
        self.accessories.clear();
        self.pending.clear();
        self.deposited = 0.;
        self.carry.fill(0.);
        self.clear_frame_buffers();
    }

    pub fn undo(&mut self, id: u64) {
        self.bursts.retain(|b| b.id != id);
        self.accessories.retain(|a| a.id != id);
        self.pending.retain(|(e, _, _)| e.id != id);
        self.settled = false;
        self.clear_frame_buffers();
    }

    pub fn enqueue(&mut self, event: ShatterEvent, style: SnowmanStyle, layer: ObjectLayer) {
        self.pending
            .push((event, style, layer != ObjectLayer::Behind));
    }

    /// Knocks loose snow off a ball. Under Reduce Motion the ball just drops.
    pub fn splat(&mut self, splat: Splat, layer: ObjectLayer, reduced: bool) {
        if reduced {
            return;
        }
        if self.puffs.len() == MAX_PUFFS {
            self.puffs.remove(0);
        }
        self.puffs
            .push(Puff::new(splat, layer != ObjectLayer::Behind));
    }

    pub fn frame(&self) -> ShatterFrame<'_> {
        ShatterFrame {
            deposits: (self.deposits.count > 0).then_some(&self.deposits),
            chunks: (self.chunks.count > 0).then_some(&self.chunks),
            clumps: (self.clumps.count > 0).then_some(&self.clumps),
            powder: (self.powder.count > 0).then_some(&self.powder),
            accessories: (self.acc_gpu.count > 0).then_some(&self.acc_gpu),
        }
    }

    pub fn cumulative_deposited_area(&self) -> f64 {
        self.deposited
    }
    pub fn has_active_bursts(&self) -> bool {
        !self.bursts.is_empty()
            || !self.puffs.is_empty()
            || !self.coat.done()
            || !self.pending.is_empty()
            || (!self.settled && !self.accessories.is_empty())
    }
    pub fn accessory_count(&self) -> usize {
        self.accessories.len()
    }
    pub fn settled_accessory_count(&self) -> usize {
        self.accessories
            .iter()
            .filter(|a| a.resting.is_some())
            .count()
    }

    pub(crate) fn clear_frame_buffers(&mut self) {
        self.deposits.count = 0;
        self.chunks.count = 0;
        self.clumps.count = 0;
        self.powder.count = 0;
        self.acc_gpu.count = 0;
    }

    pub fn step(
        &mut self,
        params: &Params,
        frame: u64,
        owners: &[Option<Owner>; SLOTS],
        clean: bool,
        mut pointer_sweep: Option<([f64; 2], [f64; 2])>,
        surfaces_changed: bool,
    ) {
        let dt = f64::from(params.dt).min(0.1);
        let snow = f64::from(params.supply[0]) * f64::from(params.deposit) * dt;
        let floor_scoop =
            (params.scoop[0] < params.scoop[1]).then_some(params.scoop.map(f64::from));
        let dock_scoop = (params.dock_scoop[0] < params.dock_scoop[1])
            .then_some(params.dock_scoop.map(f64::from));
        if self.settled
            && self.puffs.is_empty()
            && self.coat.done()
            && self.pending.is_empty()
            && !surfaces_changed
            && snow == 0.
            && floor_scoop.is_none()
            && dock_scoop.is_none()
            && params.plow_slot >= SLOTS as u32
        {
            let before = self.accessories.len();
            if pointer_sweep.is_some() {
                dismiss_touched_accessories(
                    &mut self.accessories,
                    params,
                    owners,
                    clean,
                    pointer_sweep,
                    None,
                    None,
                );
            }
            if self.accessories.len() == before {
                self.deposits.count = 0;
                self.powder.count = 0;
                return;
            }
            // Only a removal needs a fresh accessory buffer.
            pointer_sweep = None;
        }
        self.clear_frame_buffers();
        let bed = Bed {
            coat_bed: self.coat_bed.as_deref(),
            params,
            frame,
            owners,
            clean,
        };
        let mut batch = Batch {
            first: 0,
            deposits: &mut self.deposits,
            carry: &mut self.carry,
            deposited: &mut self.deposited,
        };
        for (e, style, foreground) in self.pending.drain(..) {
            if e.balls.is_empty() {
                continue;
            }
            if self.bursts.len() == MAX_BURSTS {
                let old = self.bursts.remove(0);
                old.finish(&bed, &mut batch);
                for a in &mut self.accessories {
                    if a.id == old.id {
                        a.detach();
                    }
                }
            }
            let b = Burst::new(e, style, foreground, &bed, &mut self.accessories);
            self.bursts.push(b);
        }
        self.airborne_time += dt;
        let steps = (self.airborne_time / STEP).floor();
        self.airborne_time -= steps * STEP;
        for acc in &mut self.accessories {
            if self.bursts.iter().any(|b| b.id == acc.id) {
                continue;
            }
            if acc.resting.is_some() && (!surfaces_changed || acc.follow(&bed)) {
                acc.cover(snow);
            } else {
                for _ in 0..steps as usize {
                    acc.fly(&bed);
                    if acc.resting.is_some() {
                        break;
                    }
                }
            }
        }
        for burst in &mut self.bursts {
            burst.advance(dt, &bed, &mut batch, &mut self.accessories);
        }
        // Keep the material that has to reach the bed visible. Short-lived
        // decorative powder can use the remaining instances.
        for puff in std::iter::once(&mut self.coat).chain(&mut self.puffs) {
            puff.advance(dt, &bed, &mut batch, &mut self.powder, &mut self.clumps);
        }
        for burst in &self.bursts {
            burst.draw(&bed, &mut self.chunks, &mut self.powder);
        }
        self.puffs.retain(|p| !p.done());
        self.bursts.retain(|b| !b.done());
        self.accessories.retain(|a| !a.buried());
        if pointer_sweep.is_some()
            || floor_scoop.is_some()
            || dock_scoop.is_some()
            || params.plow_slot < SLOTS as u32
        {
            dismiss_touched_accessories(
                &mut self.accessories,
                params,
                owners,
                clean,
                pointer_sweep,
                floor_scoop,
                dock_scoop,
            );
        }
        self.settled = self.bursts.is_empty() && self.coat.done() && self.puffs.is_empty();
        for acc in &self.accessories {
            self.settled &= acc.resting.is_some();
            self.acc_gpu.items[self.acc_gpu.count as usize] = acc.draw(&bed);
            self.acc_gpu.count += 1;
        }
    }
}

struct Batch<'a> {
    first: usize,
    deposits: &'a mut ShatterDeposits,
    carry: &'a mut [f64; SLOTS],
    deposited: &'a mut f64,
}

impl Batch<'_> {
    fn pour(&mut self, bed: &Bed, slot: usize, x: f64, radius: f64, area: f64) {
        if area <= 0. || radius <= 0. {
            return;
        }
        let width = f64::from(bed.params.surface[slot].col_w);
        let exact = area * FIXED / width + self.carry[slot];
        let units = exact.round() as u32;
        self.carry[slot] = exact - f64::from(units);
        if units == 0 {
            return;
        }
        *self.deposited += f64::from(units) * width / FIXED;
        let n = self.deposits.count as usize;
        let items = &mut self.deposits.items;
        // Round each physics tick independently in the shader, even when a
        // display frame contains several ticks.
        if let Some(prev) = items[self.first..n]
            .iter_mut()
            .find(|d| d.slot == slot as u32 && d.x == x as f32 && d.radius == radius as f32)
        {
            prev.units += units;
            return;
        }
        if n == items.len() {
            if let Some(prev) = items.iter_mut().find(|d| d.slot == slot as u32) {
                prev.units += units;
                return;
            }
            let (i, j) = (1..n)
                .find_map(|i| {
                    items[..i]
                        .iter()
                        .position(|d| d.slot == items[i].slot)
                        .map(|j| (i, j))
                })
                .unwrap();
            items[j].units += items[i].units;
            items[i] = items[n - 1];
            self.deposits.count -= 1;
        }
        items[self.deposits.count as usize] = DepositGpu {
            x: x as f32,
            radius: radius as f32,
            units,
            slot: slot as u32,
        };
        self.deposits.count += 1;
    }
}
