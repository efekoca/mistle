//! Snowman impact shatter simulation: staggered ball fracture, irregular tumbling snow clumps,
//! fine snow powder, falling accessories, and volume-conserving heightfield deposits.

use bytemuck::{Pod, Zeroable};
use effects_core::objects::{
    GRAVITY, SHATTER_SPEED, ShatterBall, ShatterEvent, ShatterSurface, ball_snow_area,
};
use effects_core::{ObjectLayer, Rect, SnowmanStyle};

use crate::{COL_W, DOCK, FIXED, Owner, Params, SLOTS, Surface};

pub const MAX_SHATTER_DEPOSITS: usize = 24;
pub const MAX_SHATTER_CLUMPS: usize = 32;
pub const MAX_SHATTER_POWDER: usize = 96;
pub const MAX_SHATTER_ACCESSORIES: usize = 24;

const MAX_BURSTS: usize = 3;
const REDUCE_COLLAPSE_SECS: f64 = 0.38;

/// Mirrors `ShatterDeposit` in `shaders/shatter.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct DepositGpu {
    pub x: f32,
    pub radius: f32,
    pub units: u32,
    pub slot: u32,
}

/// Mirrors `ShatterDeposits` in `shaders/shatter.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ShatterDeposits {
    pub count: u32,
    pub _pad: [u32; 3],
    pub items: [DepositGpu; MAX_SHATTER_DEPOSITS],
}

impl Default for ShatterDeposits {
    fn default() -> Self {
        Self::zeroed()
    }
}

/// Mirrors `ShatterClump` in `shaders/shatter.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ClumpGpu {
    /// `(x, y, rx, ry)` in screen points.
    pub pos_axes: [f32; 4],
    /// `(angle, seed, roughness, alpha)`.
    pub shape: [f32; 4],
    /// `(slot, foreground, 0, 0)`.
    pub flags: [u32; 4],
}

/// Mirrors `ShatterClumps` in `shaders/shatter.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ShatterClumps {
    pub count: u32,
    pub _pad: [u32; 3],
    pub items: [ClumpGpu; MAX_SHATTER_CLUMPS],
}

impl Default for ShatterClumps {
    fn default() -> Self {
        Self::zeroed()
    }
}

/// Mirrors `ShatterPowder` in `shaders/shatter.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct PowderGpu {
    /// `(x, y, radius, softness)` in screen points.
    pub pos_size: [f32; 4],
    /// `(alpha, sky_tint, slot as f32, foreground as f32)`.
    pub vis: [f32; 4],
}

/// Mirrors `ShatterPowders` in `shaders/shatter.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ShatterPowders {
    pub count: u32,
    pub _pad: [u32; 3],
    pub items: [PowderGpu; MAX_SHATTER_POWDER],
}

impl Default for ShatterPowders {
    fn default() -> Self {
        Self::zeroed()
    }
}

/// Mirrors `ShatterAccessory` in `shaders/shatter.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AccessoryGpu {
    /// `(world_x, world_y, scale_x, scale_y)`.
    pub world_scale: [f32; 4],
    /// `(tile_x, tile_y, size_x, size_y)` in logical 160x96 atlas space.
    pub atlas: [f32; 4],
    /// `(anchor_x, anchor_y, angle, alpha)`.
    pub pose: [f32; 4],
    /// `(slot, foreground, 0, 0)`.
    pub flags: [u32; 4],
}

/// Mirrors `ShatterAccessories` in `shaders/shatter.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ShatterAccessories {
    pub count: u32,
    pub _pad: [u32; 3],
    pub items: [AccessoryGpu; MAX_SHATTER_ACCESSORIES],
}

impl Default for ShatterAccessories {
    fn default() -> Self {
        Self::zeroed()
    }
}

/// Borrowed per-frame shatter GPU payloads. All fields are `None` when idle.
#[derive(Clone, Copy, Debug, Default)]
pub struct ShatterFrame<'a> {
    pub deposits: Option<&'a ShatterDeposits>,
    pub clumps: Option<&'a ShatterClumps>,
    pub powder: Option<&'a ShatterPowders>,
    pub accessories: Option<&'a ShatterAccessories>,
}

impl ShatterFrame<'_> {
    pub fn is_empty(&self) -> bool {
        self.deposits.is_none()
            && self.clumps.is_none()
            && self.powder.is_none()
            && self.accessories.is_none()
    }
}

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

#[derive(Clone, Debug)]
struct IntactBall {
    index: usize,
    ball: ShatterBall,
    vx: f64,
    vy: f64,
    fracture_at: f64,
    area: f64,
    fractured: bool,
}

#[derive(Clone, Debug)]
struct CrushCore {
    x: f64,
    start_y: f64,
    rx0: f64,
    ry0: f64,
    angle: f64,
    seed: f64,
    age: f64,
    duration: f64,
}

#[derive(Clone, Debug)]
struct SlumpBall {
    x: f64,
    start_y: f64,
    axes: [f64; 2],
    seed: f64,
    spin: f64,
}

#[derive(Clone, Debug)]
struct MoundPour {
    x: f64,
    rel_x: f64,
    y: f64,
    vy: f64,
    radius: f64,
    surface: Option<ShatterSurface>,
    remaining_area: f64,
    rate: f64,
}

#[derive(Clone, Debug)]
struct Clump {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    rx0: f64,
    ry0: f64,
    rx: f64,
    ry: f64,
    angle: f64,
    omega: f64,
    seed: f64,
    roughness: f64,
    initial_area: f64,
    remaining_area: f64,
    crumble_rate: f64,
    grounded: Option<(ShatterSurface, f64)>,
    bounces: u8,
    restitution: f64,
    alpha: f64,
}

#[derive(Clone, Debug)]
struct Powder {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    r0: f64,
    r1: f64,
    softness: f64,
    sky_tint: f64,
    peak_alpha: f64,
    drag: f64,
    gravity_scale: f64,
    age: f64,
    life: f64,
    mist: bool,
    settled: bool,
    area: f64,
    surface: ShatterSurface,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AccessoryKind {
    Button(usize),
    Scarf,
    Eye(usize),
    Nose,
    Hat,
}

#[derive(Clone, Debug)]
struct Accessory {
    shatter_id: u64,
    kind: AccessoryKind,
    carrier_index: Option<usize>,
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    angle: f64,
    omega: f64,
    rest_angle: f64,
    scale: [f64; 2],
    tile: [f64; 2],
    size: [f64; 2],
    anchor: [f64; 2],
    drag: f64,
    restitution: f64,
    /// Vertical lift above `surface_y` when settled so the piece rests atop the snow mound.
    rest_lift: f64,
    /// `Some((surface, rel_x))` while resting on a live surface; `None` while airborne.
    resting: Option<(ShatterSurface, f64)>,
    /// Last known surface (for occlusion while airborne).
    surface: ShatterSurface,
    foreground: bool,
    bounces: u8,
    reduce_motion: bool,
    slump_start_x: f64,
    slump_target_x: f64,
    slump_start_y: f64,
}

struct Burst {
    id: u64,
    age: f64,
    surface: ShatterSurface,
    surface_y: f64,
    impact_x: f64,
    impact_rel_x: f64,
    velocity: [f64; 2],
    speed_scale: f64,
    foreground: bool,
    reduce_motion: bool,
    rng: Rng,
    intact: Vec<IntactBall>,
    crush_cores: Vec<CrushCore>,
    slump: Vec<SlumpBall>,
    slump_area_remaining: f64,
    slump_area_total: f64,
    slump_radius: f64,
    slump_surface: Option<ShatterSurface>,
    slump_y: f64,
    slump_vy: f64,
    mounds: Vec<MoundPour>,
    clumps: Vec<Clump>,
    powder: Vec<Powder>,
    pending_dt: Option<f64>,
    total_area_budget: f64,
    deposited_area: f64,
}

#[derive(Clone, Copy)]
struct PendingDeposit {
    slot: usize,
    x: f64,
    radius: f64,
    area: f64,
}

pub(crate) struct ShatterState {
    bursts: Vec<Burst>,
    accessories: Vec<Accessory>,
    pending_events: Vec<(ShatterEvent, SnowmanStyle, bool)>,
    slot_carry: [f64; SLOTS],
    overflow_deposits: Vec<PendingDeposit>,
    deposits: ShatterDeposits,
    clumps: ShatterClumps,
    powder: ShatterPowders,
    acc_gpu: ShatterAccessories,
    last_deposited_area: f64,
    cumulative_deposited_area: f64,
}

impl Default for ShatterState {
    fn default() -> Self {
        Self {
            bursts: Vec::new(),
            accessories: Vec::new(),
            pending_events: Vec::new(),
            slot_carry: [0.0; SLOTS],
            overflow_deposits: Vec::new(),
            deposits: ShatterDeposits::default(),
            clumps: ShatterClumps::default(),
            powder: ShatterPowders::default(),
            acc_gpu: ShatterAccessories::default(),
            last_deposited_area: 0.0,
            cumulative_deposited_area: 0.0,
        }
    }
}

impl ShatterState {
    pub fn is_idle(&self) -> bool {
        self.bursts.is_empty()
            && self.accessories.is_empty()
            && self.pending_events.is_empty()
            && self.overflow_deposits.is_empty()
    }

    pub fn clear(&mut self) {
        self.bursts.clear();
        self.accessories.clear();
        self.pending_events.clear();
        self.overflow_deposits.clear();
        self.slot_carry = [0.0; SLOTS];
        self.clear_frame_buffers();
    }

    pub fn undo(&mut self, shatter_id: u64) {
        self.bursts.retain(|b| b.id != shatter_id);
        self.accessories.retain(|a| a.shatter_id != shatter_id);
        self.pending_events.retain(|(e, _, _)| e.id != shatter_id);
        if self.bursts.is_empty() {
            self.overflow_deposits.clear();
            self.slot_carry = [0.0; SLOTS];
        }
        if self.is_idle() {
            self.clear_frame_buffers();
        }
    }

    pub fn enqueue(&mut self, event: ShatterEvent, style: SnowmanStyle, layer: ObjectLayer) {
        let foreground = layer != ObjectLayer::Behind;
        self.pending_events.push((event, style, foreground));
    }

    pub fn frame(&self) -> ShatterFrame<'_> {
        ShatterFrame {
            deposits: (self.deposits.count > 0).then_some(&self.deposits),
            clumps: (self.clumps.count > 0).then_some(&self.clumps),
            powder: (self.powder.count > 0).then_some(&self.powder),
            accessories: (self.acc_gpu.count > 0).then_some(&self.acc_gpu),
        }
    }

    /// Snow area (pt²) deposited into the GPU heightfield since creation or last clear.
    pub fn cumulative_deposited_area(&self) -> f64 {
        self.cumulative_deposited_area
    }

    /// Whether any shatter burst is actively simulating (excluding settled resting accessories).
    pub fn has_active_bursts(&self) -> bool {
        !self.bursts.is_empty() || !self.pending_events.is_empty()
    }

    /// Number of currently tracked accessories (airborne or resting).
    pub fn accessory_count(&self) -> usize {
        self.accessories.len()
    }

    /// Number of accessories currently settled on a snow surface.
    pub fn settled_accessory_count(&self) -> usize {
        self.accessories
            .iter()
            .filter(|a| a.resting.is_some())
            .count()
    }

    pub(crate) fn clear_frame_buffers(&mut self) {
        self.deposits.count = 0;
        self.clumps.count = 0;
        self.powder.count = 0;
        self.acc_gpu.count = 0;
        self.last_deposited_area = 0.0;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        dt: f64,
        params: &Params,
        owners: &[Option<Owner>; SLOTS],
        clean: bool,
        pointer_sweep: Option<([f64; 2], [f64; 2])>,
        floor_scoop: Option<[f64; 2]>,
        dock_scoop: Option<[f64; 2]>,
    ) {
        self.clear_frame_buffers();
        if self.is_idle() {
            return;
        }

        let screen_w = f64::from(params.screen[0]);
        let screen_h = f64::from(params.screen[1]);

        let incoming = std::mem::take(&mut self.pending_events);
        for (event, style, foreground) in incoming {
            self.spawn_burst(event, style, foreground, params, owners, clean);
        }

        let mut frame_deposits: Vec<PendingDeposit> = std::mem::take(&mut self.overflow_deposits);

        // Substep at <= 1/60s so 15/30/60 Hz produce closely matched arcs, crumble curves, and snow totals.
        let dt = dt.clamp(0.0, 0.1);
        let substeps = ((dt * 60.0).ceil() as usize).clamp(1, 8);
        let sub_dt = dt / substeps as f64;

        for burst in &mut self.bursts {
            let burst_dt = if let Some(rem) = burst.pending_dt.take() {
                rem.min(0.1)
            } else {
                dt
            };
            let steps = if burst_dt == dt {
                substeps
            } else {
                ((burst_dt * 60.0).ceil() as usize).clamp(1, 8)
            };
            let step_dt = burst_dt / steps as f64;
            for _ in 0..steps {
                burst.advance(
                    step_dt,
                    screen_w,
                    screen_h,
                    params,
                    owners,
                    clean,
                    &mut self.accessories,
                    &mut frame_deposits,
                );
            }
        }

        // Advance accessories (both airborne and resting on dynamic surfaces).
        for _ in 0..substeps {
            advance_accessories(
                &mut self.accessories,
                &self.bursts,
                sub_dt,
                screen_w,
                screen_h,
                params,
                owners,
                clean,
            );
        }

        // Dismiss resting accessories when swept by pointer, rolled over by a ball, or plowed.
        dismiss_touched_accessories(
            &mut self.accessories,
            params,
            owners,
            clean,
            pointer_sweep,
            floor_scoop,
            dock_scoop,
        );

        // Coalesce deposits into the capped GPU batch, preserving any excess for the next frame.
        self.pack_deposits(frame_deposits, params);

        // Flush remaining fractional carry once all active bursts have finished cleanly.
        let had_bursts = !self.bursts.is_empty();
        self.bursts.retain(|b| !b.is_finished());
        if had_bursts && self.bursts.is_empty() && self.overflow_deposits.is_empty() {
            for (slot, carry) in self.slot_carry.iter_mut().enumerate() {
                let surf = &params.surface[slot];
                if *carry >= 0.5 && surf.width > 0.0 {
                    let units = carry.round() as u32;
                    *carry = 0.0;
                    if units > 0 && (self.deposits.count as usize) < MAX_SHATTER_DEPOSITS {
                        let col_w = f64::from(surf.col_w.max(COL_W));
                        let x = f64::from(surf.x0) + 0.5 * f64::from(surf.width);
                        let idx = self.deposits.count as usize;
                        self.deposits.items[idx] = DepositGpu {
                            x: x as f32,
                            radius: 16.0,
                            units,
                            slot: slot as u32,
                        };
                        self.deposits.count += 1;
                        let actual_area = f64::from(units) * col_w / FIXED;
                        self.last_deposited_area += actual_area;
                        self.cumulative_deposited_area += actual_area;
                    }
                } else {
                    *carry = 0.0;
                }
            }
        }

        self.pack_draw_buffers(params, owners, clean);
    }

    fn spawn_burst(
        &mut self,
        event: ShatterEvent,
        style: SnowmanStyle,
        foreground: bool,
        params: &Params,
        owners: &[Option<Owner>; SLOTS],
        clean: bool,
    ) {
        if event.balls.is_empty() {
            return;
        }
        // Cap concurrent bursts while conserving snow: flush oldest burst's remaining snow immediately.
        while self.bursts.len() >= MAX_BURSTS {
            let oldest = self.bursts.remove(0);
            let rem = (oldest.total_area_budget - oldest.deposited_area).max(0.0);
            if rem > 0.0 {
                let slot = resolve_slot(oldest.surface, params, owners, clean).unwrap_or(0);
                self.overflow_deposits.push(PendingDeposit {
                    slot,
                    x: oldest.impact_x,
                    radius: 28.0,
                    area: rem,
                });
            }
        }

        let seed_bits = event.id.wrapping_mul(0x517c_c1b7_2722_0a95)
            ^ event.impact_x.to_bits()
            ^ event.balls[0].seed.to_bits();
        let mut rng = Rng::new(seed_bits);

        let total_area: f64 = event.balls.iter().map(|b| ball_snow_area(b.r)).sum();
        let bottom_r = event.balls[0].r;
        let speed_scale = ((event.impact_speed - SHATTER_SPEED) / 650.0).clamp(0.0, 1.0);
        let impact_rel_x = resolve_surface(event.surface, params, owners, clean)
            .map_or(event.impact_x, |(_, s)| event.impact_x - f64::from(s.x0));

        let max_h = if matches!(event.surface, ShatterSurface::Floor) {
            22.0
        } else {
            12.0
        };
        let surf_w = resolve_surface(event.surface, params, owners, clean)
            .map_or(f64::from(params.screen[0]), |(_, s)| f64::from(s.width));
        let target_peak = max_h * 0.92;
        let natural_r = total_area / target_peak;
        let slump_radius = natural_r.clamp(2.4 * bottom_r, (0.48 * surf_w).max(60.0));
        let h_peak = (total_area / slump_radius).clamp(3.0, max_h * 0.92);
        let pile_lift = h_peak;

        let mut intact = Vec::new();
        let mut slump = Vec::new();
        if event.reduce_motion {
            for b in &event.balls {
                slump.push(SlumpBall {
                    x: b.x,
                    start_y: b.y,
                    axes: b.axes,
                    seed: b.seed,
                    spin: b.spin,
                });
            }
        } else {
            // Brief 14ms contact crush on the base ball before chunks separate, preventing any pop.
            let mut delay = 0.014;
            for (idx, b) in event.balls.iter().enumerate() {
                if idx > 0 {
                    let prev_r = event.balls[idx - 1].r;
                    delay += (0.022 + 0.00040 * prev_r).clamp(0.022, 0.036);
                }
                intact.push(IntactBall {
                    index: idx,
                    ball: b.clone(),
                    vx: event.velocity[0],
                    vy: event.velocity[1],
                    fracture_at: delay,
                    area: ball_snow_area(b.r),
                    fractured: false,
                });
            }
        }

        // Spawn accessories attached to their carrier balls (or slumping gently in Reduce Motion).
        if style != SnowmanStyle::Plain && event.balls.len() >= 2 {
            let head_idx = event.balls.len() - 1;
            let body_idx = head_idx - 1;
            let head = &event.balls[head_idx];
            let body = &event.balls[body_idx];
            let new_acc = build_accessories(
                event.id,
                head_idx,
                body_idx,
                head,
                body,
                bottom_r,
                style,
                event.surface,
                foreground,
                event.reduce_motion,
                pile_lift,
                &mut rng,
            );
            while self.accessories.len() + new_acc.len() > MAX_SHATTER_ACCESSORIES {
                self.accessories.remove(0);
            }
            self.accessories.extend(new_acc);
        }

        let burst = Burst {
            id: event.id,
            age: 0.0,
            surface: event.surface,
            surface_y: event.surface_y,
            impact_x: event.impact_x,
            impact_rel_x,
            velocity: event.velocity,
            speed_scale,
            foreground,
            reduce_motion: event.reduce_motion,
            rng,
            intact,
            crush_cores: Vec::new(),
            slump,
            slump_area_remaining: if event.reduce_motion { total_area } else { 0.0 },
            slump_area_total: if event.reduce_motion { total_area } else { 0.0 },
            slump_radius,
            slump_surface: Some(event.surface),
            slump_y: event.surface_y,
            slump_vy: 0.0,
            mounds: Vec::new(),
            clumps: Vec::new(),
            powder: Vec::new(),
            pending_dt: Some(event.remaining_dt),
            total_area_budget: total_area,
            deposited_area: 0.0,
        };
        self.bursts.push(burst);
    }

    fn pack_deposits(&mut self, deposits: Vec<PendingDeposit>, params: &Params) {
        // Merge deposits that hit the same slot near the same x to stay well below MAX_SHATTER_DEPOSITS.
        let mut merged: Vec<PendingDeposit> = Vec::with_capacity(deposits.len().min(32));
        for dep in deposits {
            if dep.area <= 0.0 || dep.slot >= SLOTS || params.surface[dep.slot].width <= 0.0 {
                continue;
            }
            if let Some(existing) = merged
                .iter_mut()
                .find(|m| m.slot == dep.slot && (m.x - dep.x).abs() <= 8.0)
            {
                let total = existing.area + dep.area;
                existing.x = (existing.x * existing.area + dep.x * dep.area) / total;
                existing.radius = existing.radius.max(dep.radius);
                existing.area = total;
            } else {
                merged.push(dep);
            }
        }

        for dep in merged {
            let surf = &params.surface[dep.slot];
            let col_w = f64::from(surf.col_w.max(COL_W));
            if (self.deposits.count as usize) >= MAX_SHATTER_DEPOSITS {
                self.overflow_deposits.push(dep);
                continue;
            }
            let exact_units = dep.area * FIXED / col_w + self.slot_carry[dep.slot];
            let units = exact_units.floor() as u32;
            self.slot_carry[dep.slot] = exact_units - f64::from(units);
            if units == 0 {
                continue;
            }
            let idx = self.deposits.count as usize;
            self.deposits.items[idx] = DepositGpu {
                x: dep.x as f32,
                radius: dep.radius as f32,
                units,
                slot: dep.slot as u32,
            };
            self.deposits.count += 1;
            let actual_area = f64::from(units) * col_w / FIXED;
            self.last_deposited_area += actual_area;
            self.cumulative_deposited_area += actual_area;
        }
    }

    fn pack_draw_buffers(&mut self, params: &Params, owners: &[Option<Owner>; SLOTS], clean: bool) {
        // 1. Clumps (including intact pre-fracture upper balls and Reduce Motion slumping balls).
        for burst in &self.bursts {
            let fg = u32::from(burst.foreground);
            let burst_slot = resolve_slot(burst.surface, params, owners, clean).unwrap_or(0) as u32;
            for intact in &burst.intact {
                if intact.fractured || (self.clumps.count as usize) >= MAX_SHATTER_CLUMPS {
                    continue;
                }
                let time_left = (intact.fracture_at - burst.age).max(0.0);
                // Smooth pre-fracture squash as the ball compresses into the impact bed.
                let squash = (1.0 - time_left / 0.020).clamp(0.0, 1.0);
                let rx = intact.ball.axes[0] * (1.0 + 0.16 * squash);
                let ry = intact.ball.axes[1] * (1.0 - 0.22 * squash);
                let y = intact.ball.y + (intact.ball.axes[1] - ry) * 0.85;
                let idx = self.clumps.count as usize;
                self.clumps.items[idx] = ClumpGpu {
                    pos_axes: [intact.ball.x as f32, y as f32, rx as f32, ry as f32],
                    shape: [
                        intact.ball.spin as f32,
                        intact.ball.seed as f32,
                        (0.12 * squash) as f32,
                        1.0,
                    ],
                    flags: [burst_slot, fg, 0, 0],
                };
                self.clumps.count += 1;
            }
            for core in &burst.crush_cores {
                if (self.clumps.count as usize) >= MAX_SHATTER_CLUMPS {
                    break;
                }
                let u = (core.age / core.duration).clamp(0.0, 1.0);
                let ease = u * (2.0 - u);
                let rx = core.rx0 * (1.0 + 0.22 * ease);
                let ry = (core.ry0 * (1.0 - 0.78 * ease)).max(2.0);
                let target_y = burst.surface_y + ry * 0.25;
                let y = core.start_y + (target_y - core.start_y) * ease;
                let fade = ((u - 0.45) / 0.55).clamp(0.0, 1.0);
                let alpha = (1.0 - fade * fade) as f32;
                if alpha <= 0.02 {
                    continue;
                }
                let idx = self.clumps.count as usize;
                self.clumps.items[idx] = ClumpGpu {
                    pos_axes: [core.x as f32, y as f32, rx as f32, ry as f32],
                    shape: [
                        core.angle as f32,
                        core.seed as f32,
                        (0.22 + 0.55 * ease) as f32,
                        alpha,
                    ],
                    flags: [burst_slot, fg, 0, 0],
                };
                self.clumps.count += 1;
            }
            if burst.reduce_motion {
                let u = (burst.age / REDUCE_COLLAPSE_SECS).clamp(0.0, 1.0);
                let ease = u * u * (3.0 - 2.0 * u);
                let alpha = (1.0 - ((u - 0.72) / 0.28).clamp(0.0, 1.0)) as f32;
                let slump_slot = burst
                    .slump_surface
                    .and_then(|s| resolve_slot(s, params, owners, clean))
                    .unwrap_or(0) as u32;
                for s in &burst.slump {
                    if alpha <= 0.01 || (self.clumps.count as usize) >= MAX_SHATTER_CLUMPS {
                        continue;
                    }
                    let rx = s.axes[0] * (1.0 + 0.34 * ease);
                    let ry = (s.axes[1] * (1.0 - 0.88 * ease)).max(1.5);
                    let target_y = burst.slump_y - ry * 0.65;
                    let y = s.start_y + (target_y - s.start_y) * ease;
                    let idx = self.clumps.count as usize;
                    self.clumps.items[idx] = ClumpGpu {
                        pos_axes: [s.x as f32, y as f32, rx as f32, ry as f32],
                        shape: [
                            s.spin as f32,
                            s.seed as f32,
                            (0.10 + 0.20 * ease) as f32,
                            alpha,
                        ],
                        flags: [slump_slot, fg, 0, 0],
                    };
                    self.clumps.count += 1;
                }
            }
            for c in &burst.clumps {
                if c.alpha <= 0.01 || (self.clumps.count as usize) >= MAX_SHATTER_CLUMPS {
                    continue;
                }
                let slot = c
                    .grounded
                    .and_then(|(s, _)| resolve_slot(s, params, owners, clean))
                    .unwrap_or(burst_slot as usize) as u32;
                let idx = self.clumps.count as usize;
                self.clumps.items[idx] = ClumpGpu {
                    pos_axes: [c.x as f32, c.y as f32, c.rx as f32, c.ry as f32],
                    shape: [
                        c.angle as f32,
                        c.seed as f32,
                        c.roughness as f32,
                        c.alpha as f32,
                    ],
                    flags: [slot, fg, 0, 0],
                };
                self.clumps.count += 1;
            }
            // Show any falling mound snow if its window closed mid-pour.
            for m in &burst.mounds {
                if m.surface.is_some()
                    || m.remaining_area <= 1e-3
                    || (self.clumps.count as usize) >= MAX_SHATTER_CLUMPS
                {
                    continue;
                }
                let r = (m.remaining_area * effects_core::objects::PACK / std::f64::consts::PI)
                    .sqrt()
                    .clamp(4.0, 22.0) as f32;
                let idx = self.clumps.count as usize;
                self.clumps.items[idx] = ClumpGpu {
                    pos_axes: [m.x as f32, m.y as f32 - r * 0.5, r * 1.15, r * 0.85],
                    shape: [0.0, 0.37, 0.36, 1.0],
                    flags: [0, fg, 0, 0],
                };
                self.clumps.count += 1;
            }
            // 2. Powder grains & mist wisps.
            for p in &burst.powder {
                if (self.powder.count as usize) >= MAX_SHATTER_POWDER {
                    break;
                }
                let u = (p.age / p.life).clamp(0.0, 1.0);
                let fade_in = (p.age / if p.mist { 0.04 } else { 0.015 }).clamp(0.0, 1.0);
                let fade_out = (1.0 - u).powi(if p.mist { 2 } else { 1 });
                let alpha = p.peak_alpha * fade_in * fade_out;
                if alpha <= 0.005 {
                    continue;
                }
                let r = p.r0 + (p.r1 - p.r0) * u;
                let slot = resolve_slot(p.surface, params, owners, clean).unwrap_or(0) as f32;
                let idx = self.powder.count as usize;
                self.powder.items[idx] = PowderGpu {
                    pos_size: [p.x as f32, p.y as f32, r as f32, p.softness as f32],
                    vis: [alpha as f32, p.sky_tint as f32, slot, fg as f32],
                };
                self.powder.count += 1;
            }
        }

        // 3. Accessories (tumbling + settled on snow).
        for acc in &self.accessories {
            if (self.acc_gpu.count as usize) >= MAX_SHATTER_ACCESSORIES {
                break;
            }
            let surf = acc.resting.map_or(acc.surface, |(s, _)| s);
            let slot = resolve_slot(surf, params, owners, clean).unwrap_or(0) as u32;
            let idx = self.acc_gpu.count as usize;
            self.acc_gpu.items[idx] = AccessoryGpu {
                world_scale: [
                    acc.x as f32,
                    acc.y as f32,
                    acc.scale[0] as f32,
                    acc.scale[1] as f32,
                ],
                atlas: [
                    acc.tile[0] as f32,
                    acc.tile[1] as f32,
                    acc.size[0] as f32,
                    acc.size[1] as f32,
                ],
                pose: [
                    acc.anchor[0] as f32,
                    acc.anchor[1] as f32,
                    acc.angle as f32,
                    1.0,
                ],
                flags: [slot, u32::from(acc.foreground), 0, 0],
            };
            self.acc_gpu.count += 1;
        }
    }
}

impl Burst {
    fn is_finished(&self) -> bool {
        self.intact.iter().all(|b| b.fractured)
            && self.crush_cores.is_empty()
            && self.slump_area_remaining <= 0.0
            && (!self.reduce_motion || self.age >= REDUCE_COLLAPSE_SECS)
            && self.mounds.is_empty()
            && self.clumps.is_empty()
            && self.powder.is_empty()
    }

    #[allow(clippy::too_many_arguments)]
    fn advance(
        &mut self,
        dt: f64,
        screen_w: f64,
        screen_h: f64,
        params: &Params,
        owners: &[Option<Owner>; SLOTS],
        clean: bool,
        accessories: &mut [Accessory],
        deposits: &mut Vec<PendingDeposit>,
    ) {
        self.age += dt;

        // Track surface movement if the impact surface is still alive.
        if let Some((_, surf)) = resolve_surface(self.surface, params, owners, clean) {
            let new_x = (f64::from(surf.x0) + self.impact_rel_x)
                .clamp(f64::from(surf.x0), f64::from(surf.x0 + surf.width))
                .clamp(0.0, screen_w);
            self.impact_x = new_x;
            self.surface_y = f64::from(surf.y);
        }

        if self.reduce_motion {
            self.advance_reduce_motion(dt, screen_w, screen_h, params, owners, clean, deposits);
            return;
        }

        // 1. Advance still-intact upper balls until their staggered fracture time.
        let mut newly_fractured = Vec::new();
        for intact in &mut self.intact {
            if intact.fractured {
                continue;
            }
            if dt > 0.0 {
                // Gently cushion into the collapsing snow below while still falling visibly.
                let dy = intact.vy * dt + 0.5 * GRAVITY * dt * dt;
                intact.vy += GRAVITY * dt;
                intact.ball.x = (intact.ball.x + intact.vx * 0.45 * dt)
                    .clamp(intact.ball.r, (screen_w - intact.ball.r).max(intact.ball.r));
                intact.ball.y = (intact.ball.y + dy * 0.65).min(self.surface_y - intact.ball.r);
                // Keep accessories attached to this intact ball synced.
                for acc in accessories.iter_mut() {
                    if acc.shatter_id == self.id && acc.carrier_index == Some(intact.index) {
                        acc.x += intact.vx * 0.45 * dt;
                        acc.y += dy * 0.65;
                    }
                }
            }
            if self.age >= intact.fracture_at {
                intact.fractured = true;
                newly_fractured.push(intact.clone());
            }
        }
        for intact in newly_fractured {
            self.fracture_ball(&intact, screen_w, params, owners, clean, accessories);
        }
        for core in &mut self.crush_cores {
            core.age += dt;
        }
        self.crush_cores.retain(|c| c.age < c.duration);

        // 2. Pour core mounds into the surface (or fall if the surface closed mid-pour).
        for mound in &mut self.mounds {
            if let Some(surface) = mound.surface {
                if let Some((slot, surf)) = support_for(surface, mound.x, params, owners, clean) {
                    mound.x = (f64::from(surf.x0) + mound.rel_x)
                        .clamp(f64::from(surf.x0), f64::from(surf.x0 + surf.width))
                        .clamp(0.0, screen_w);
                    mound.y = f64::from(surf.y);
                    let take = (mound.rate * dt).min(mound.remaining_area);
                    mound.remaining_area -= take;
                    self.deposited_area += take;
                    deposits.push(PendingDeposit {
                        slot,
                        x: mound.x,
                        radius: mound.radius,
                        area: take,
                    });
                } else {
                    // Surface closed or shrank under the pouring mound: let the remaining snow fall!
                    mound.surface = None;
                    mound.vy = 40.0;
                }
            } else {
                let y_prev = mound.y;
                mound.vy += GRAVITY * dt;
                mound.y += mound.vy * dt;
                if let Some((new_surf, slot, sy)) =
                    land_surface(mound.x, y_prev, mound.y, screen_h, params, owners, clean)
                {
                    mound.surface = Some(new_surf);
                    mound.y = sy;
                    mound.vy = 0.0;
                    if let Some((_, s)) = resolve_surface(new_surf, params, owners, clean) {
                        mound.rel_x = mound.x - f64::from(s.x0);
                    }
                    let take = (mound.rate * dt).min(mound.remaining_area);
                    mound.remaining_area -= take;
                    self.deposited_area += take;
                    deposits.push(PendingDeposit {
                        slot,
                        x: mound.x,
                        radius: mound.radius,
                        area: take,
                    });
                }
            }
        }
        self.mounds.retain(|m| m.remaining_area > 1e-4);

        // 3. Advance tumbling / rolling / crumbling snow clumps.
        let mut extra_powder = Vec::new();
        for c in &mut self.clumps {
            if let Some((surface, rel_x)) = c.grounded {
                if let Some((slot, surf)) = support_for(surface, c.x, params, owners, clean) {
                    let s_x0 = f64::from(surf.x0);
                    let s_w = f64::from(surf.width);
                    let s_y = f64::from(surf.y);
                    // Follow moving window/Dock while rolling horizontally across it.
                    let base_x = s_x0 + rel_x;
                    let drag = (-4.8 * dt).exp();
                    c.vx *= drag;
                    let coulomb = 135.0 * dt;
                    if c.vx.abs() <= coulomb {
                        c.vx = 0.0;
                    } else {
                        c.vx -= c.vx.signum() * coulomb;
                    }
                    let mut next_x = base_x + c.vx * dt;
                    // Bounce softly off display edges so no snow leaves the screen.
                    if next_x < c.rx {
                        next_x = c.rx;
                        c.vx = c.vx.abs() * 0.25;
                    } else if next_x > screen_w - c.rx {
                        next_x = (screen_w - c.rx).max(0.0);
                        c.vx = -c.vx.abs() * 0.25;
                    }
                    // Roll off the left/right edge of a window or Dock!
                    if !matches!(surface, ShatterSurface::Floor)
                        && (next_x < s_x0 + 1.0 || next_x > s_x0 + s_w - 1.0)
                    {
                        c.x = next_x.clamp(c.rx, (screen_w - c.rx).max(c.rx));
                        c.grounded = None;
                        c.vy = 25.0;
                    } else {
                        c.x = next_x;
                        c.grounded = Some((surface, next_x - s_x0));
                        let r_eff = c.rx.max(3.0);
                        c.angle += (c.vx * dt) / r_eff;

                        // Crumble snow smoothly into the heightfield right underneath the clump.
                        let speed_boost = 1.0 + (c.vx.abs() / 160.0).min(1.2);
                        let drop = (c.crumble_rate * speed_boost * dt).min(c.remaining_area);
                        c.remaining_area -= drop;
                        self.deposited_area += drop;
                        deposits.push(PendingDeposit {
                            slot,
                            x: c.x,
                            radius: (3.2 * c.rx).clamp(24.0, 62.0),
                            area: drop,
                        });

                        let frac = (c.remaining_area / c.initial_area).clamp(0.0, 1.0);
                        let scale = frac.sqrt();
                        c.rx = (c.rx0 * (0.28 + 0.72 * scale)).max(2.0);
                        // Flatten vertically as the chunk melts into the snow pile.
                        c.ry = (c.ry0 * (0.18 + 0.82 * scale) * (0.68 + 0.32 * frac)).max(1.2);
                        c.y = s_y - c.ry * 0.68;
                        c.alpha = (frac / 0.18).clamp(0.0, 1.0);
                    }
                } else {
                    // Window closed or Dock disappeared under this rolling clump!
                    c.grounded = None;
                    c.vy = 30.0;
                }
            } else {
                let y_prev = c.y + c.ry;
                c.vx *= (-0.35 * dt).exp();
                c.vy += GRAVITY * dt;
                c.x += c.vx * dt;
                c.y += c.vy * dt;
                c.angle += c.omega * dt;
                if c.x < c.rx {
                    c.x = c.rx;
                    c.vx = c.vx.abs() * 0.25;
                } else if c.x > screen_w - c.rx {
                    c.x = (screen_w - c.rx).max(0.0);
                    c.vx = -c.vx.abs() * 0.25;
                }
                let y_next = c.y + c.ry;
                if c.vy > 0.0
                    && let Some((hit_surface, slot, sy)) =
                        land_surface(c.x, y_prev, y_next, screen_h, params, owners, clean)
                {
                    if c.bounces == 0 && c.vy > 135.0 {
                        // One soft wet-snow thud, shedding an immediate crumb into the bed.
                        c.bounces = 1;
                        c.y = sy - c.ry;
                        c.vy = -c.vy * c.restitution;
                        c.vx *= 0.68;
                        c.omega = c.vx / c.rx.max(3.0);
                        let shed = (c.remaining_area * 0.20).min(c.remaining_area);
                        c.remaining_area -= shed;
                        self.deposited_area += shed;
                        deposits.push(PendingDeposit {
                            slot,
                            x: c.x,
                            radius: (2.4 * c.rx).clamp(16.0, 42.0),
                            area: shed,
                        });
                        let frac = (c.remaining_area / c.initial_area).clamp(0.0, 1.0);
                        let scale = frac.sqrt();
                        c.rx = (c.rx0 * (0.28 + 0.72 * scale)).max(2.0);
                        c.ry = (c.ry0 * (0.28 + 0.72 * scale)).max(1.8);
                        if !self.reduce_motion {
                            for side in [-1.0_f64, 1.0] {
                                extra_powder.push(Powder {
                                    x: c.x + side * c.rx * 0.3,
                                    y: sy - 2.0,
                                    vx: c.vx * 0.35 + side * self.rng.range(25.0, 75.0),
                                    vy: -self.rng.range(25.0, 65.0),
                                    r0: self.rng.range(1.2, 2.3),
                                    r1: self.rng.range(1.0, 1.8),
                                    softness: 0.4,
                                    sky_tint: 0.2,
                                    peak_alpha: 0.55,
                                    drag: 4.2,
                                    gravity_scale: 0.5,
                                    age: 0.0,
                                    life: self.rng.range(0.22, 0.38),
                                    mist: false,
                                    settled: false,
                                    area: 0.0,
                                    surface: hit_surface,
                                });
                            }
                        }
                    } else {
                        c.y = sy - c.ry * 0.72;
                        c.vy = 0.0;
                        c.vx *= 0.78;
                        let rel_x = resolve_surface(hit_surface, params, owners, clean)
                            .map_or(c.x, |(_, s)| c.x - f64::from(s.x0));
                        c.grounded = Some((hit_surface, rel_x));
                    }
                }
            }
        }
        self.clumps.retain(|c| c.remaining_area > 1e-4);
        if self.powder.len() + extra_powder.len() <= MAX_SHATTER_POWDER {
            self.powder.extend(extra_powder);
        }

        // 4. Advance powder mist & fine snow grains (analytic exponential drag).
        for p in &mut self.powder {
            p.age += dt;
            if p.settled {
                continue;
            }
            let decay = (-p.drag * dt).exp();
            let eff_g = GRAVITY * p.gravity_scale;
            // Exact integral under linear drag + constant gravity keeps trajectories rate-invariant.
            let inv_drag = if p.drag > 1e-4 { 1.0 / p.drag } else { dt };
            let y_prev = p.y;
            let dx = p.vx * (1.0 - decay) * inv_drag;
            let vt = eff_g * inv_drag;
            let dy = vt * dt + (p.vy - vt) * (1.0 - decay) * inv_drag;
            p.vx *= decay;
            p.vy = vt + (p.vy - vt) * decay;
            p.x = (p.x + dx).clamp(1.0, (screen_w - 1.0).max(1.0));
            p.y += dy;

            if !p.mist
                && p.vy > 0.0
                && let Some((hit_surface, slot, sy)) =
                    land_surface(p.x, y_prev, p.y, screen_h, params, owners, clean)
            {
                p.y = sy - 0.5;
                p.vx = 0.0;
                p.vy = 0.0;
                p.settled = true;
                p.surface = hit_surface;
                p.age = p.age.max(p.life - 0.09);
                if p.area > 0.0 {
                    let a = std::mem::take(&mut p.area);
                    self.deposited_area += a;
                    deposits.push(PendingDeposit {
                        slot,
                        x: p.x,
                        radius: 12.0,
                        area: a,
                    });
                }
            }
            if p.age >= p.life && p.area > 0.0 {
                // Ensure powder snow volume is conserved even if a grain fades just above the bed.
                let slot = resolve_slot(p.surface, params, owners, clean).unwrap_or(0);
                let a = std::mem::take(&mut p.area);
                self.deposited_area += a;
                deposits.push(PendingDeposit {
                    slot,
                    x: p.x,
                    radius: 14.0,
                    area: a,
                });
            }
        }
        self.powder.retain(|p| p.age < p.life);
    }

    #[allow(clippy::too_many_arguments)]
    fn advance_reduce_motion(
        &mut self,
        dt: f64,
        screen_w: f64,
        screen_h: f64,
        params: &Params,
        owners: &[Option<Owner>; SLOTS],
        clean: bool,
        deposits: &mut Vec<PendingDeposit>,
    ) {
        if self.slump_area_remaining <= 0.0 {
            return;
        }
        if let Some(surface) = self.slump_surface {
            if let Some((slot, surf)) = support_for(surface, self.impact_x, params, owners, clean) {
                self.slump_y = f64::from(surf.y);
                let u_prev = ((self.age - dt) / REDUCE_COLLAPSE_SECS).clamp(0.0, 1.0);
                let u_now = (self.age / REDUCE_COLLAPSE_SECS).clamp(0.0, 1.0);
                let ease = |u: f64| u * u * (3.0 - 2.0 * u);
                let du = (ease(u_now) - ease(u_prev)).max(0.0);
                let take = if u_now >= 1.0 {
                    self.slump_area_remaining
                } else {
                    (self.slump_area_total * du).min(self.slump_area_remaining)
                };
                if take > 0.0 {
                    self.slump_area_remaining -= take;
                    self.deposited_area += take;
                    deposits.push(PendingDeposit {
                        slot,
                        x: self.impact_x.clamp(0.0, screen_w),
                        radius: self.slump_radius,
                        area: take,
                    });
                }
            } else {
                // Window closed mid-collapse: let remaining snow fall to the surface below.
                self.slump_surface = None;
                self.slump_vy = 40.0;
            }
        } else {
            let y_prev = self.slump_y;
            self.slump_vy += GRAVITY * dt;
            self.slump_y += self.slump_vy * dt;
            if let Some((new_surf, slot, sy)) = land_surface(
                self.impact_x,
                y_prev,
                self.slump_y,
                screen_h,
                params,
                owners,
                clean,
            ) {
                self.slump_surface = Some(new_surf);
                self.surface = new_surf;
                self.slump_y = sy;
                self.surface_y = sy;
                self.slump_vy = 0.0;
                let take = self.slump_area_remaining;
                self.slump_area_remaining = 0.0;
                self.deposited_area += take;
                deposits.push(PendingDeposit {
                    slot,
                    x: self.impact_x.clamp(0.0, screen_w),
                    radius: self.slump_radius,
                    area: take,
                });
            }
        }
    }

    fn fracture_ball(
        &mut self,
        intact: &IntactBall,
        screen_w: f64,
        params: &Params,
        owners: &[Option<Owner>; SLOTS],
        clean: bool,
        accessories: &mut [Accessory],
    ) {
        let b = &intact.ball;
        let vx_carry = self.velocity[0].clamp(-900.0, 900.0);

        // Split the ball's loose snow area into core mound (52%), clumps (40%), and powder (8%).
        let mound_area = intact.area * 0.52;
        let clumps_area = intact.area * 0.40;
        let powder_area = intact.area * 0.08;

        // Short flattening core bridges the intact sphere into the rising mound with zero pop.
        self.crush_cores.push(CrushCore {
            x: b.x.clamp(0.0, screen_w),
            start_y: b.y + b.axes[1] * 0.16,
            rx0: b.axes[0] * 1.12,
            ry0: b.axes[1] * 0.76,
            angle: b.spin,
            seed: b.seed,
            age: 0.0,
            duration: 0.052,
        });

        let max_h = if matches!(self.surface, ShatterSurface::Floor) {
            22.0
        } else {
            12.0
        };
        let surf_w = resolve_surface(self.surface, params, owners, clean)
            .map_or(screen_w, |(_, s)| f64::from(s.width));
        let mound_rel_x = resolve_surface(self.surface, params, owners, clean)
            .map_or(b.x, |(_, s)| b.x - f64::from(s.x0));
        let natural_r = self.total_area_budget / (max_h * 0.92);
        let mound_radius = (0.85 * natural_r).clamp(2.4 * b.r, (0.46 * surf_w).max(65.0));
        self.mounds.push(MoundPour {
            x: b.x.clamp(0.0, screen_w),
            rel_x: mound_rel_x,
            y: self.surface_y,
            vy: 0.0,
            radius: mound_radius,
            surface: Some(self.surface),
            remaining_area: mound_area,
            rate: mound_area / 0.18,
        });

        // Varied irregular broken snow chunks (smaller, craggy, non-spherical clods).
        let chunk_count = match intact.index {
            0 if b.r >= 22.0 => 6,
            0 => 5,
            1 if b.r >= 16.0 => 4,
            _ => 3,
        };
        let mut weights = Vec::with_capacity(chunk_count);
        let mut w_sum = 0.0;
        for k in 0..chunk_count {
            let base_w = match k {
                0 => 1.35,
                1 => 1.12,
                2 => 0.88,
                3 => 0.72,
                4 => 0.56,
                _ => 0.44,
            };
            let w = base_w * self.rng.range(0.84, 1.16);
            weights.push(w);
            w_sum += w;
        }
        for (k, w) in weights.into_iter().enumerate() {
            let share = w / w_sum;
            let area = clumps_area * share;
            let side = if k % 2 == 0 { -1.0 } else { 1.0 };
            let r_chunk = (b.r * (0.16 + 0.24 * share.sqrt())).clamp(3.0, 11.2);
            let aspect = self.rng.range(0.56, 0.86);
            let rx = r_chunk / aspect.sqrt();
            let ry = r_chunk * aspect.sqrt();
            let cx =
                (b.x + side * b.r * self.rng.range(0.18, 0.74)).clamp(rx, (screen_w - rx).max(rx));
            let cy = (b.y + b.r * self.rng.range(-0.22, 0.36)).min(self.surface_y - ry);
            let speed_h = self.rng.range(58.0, 205.0) + 55.0 * self.speed_scale;
            let vx = side * speed_h * (0.62 + 0.48 * (1.0 - share)) + 0.36 * vx_carry;
            let vy = -(self.rng.range(24.0, 118.0) + 38.0 * self.speed_scale);
            let crumble_secs = self.rng.range(0.32, 0.58);
            self.clumps.push(Clump {
                x: cx,
                y: cy,
                vx,
                vy,
                rx0: rx,
                ry0: ry,
                rx,
                ry,
                angle: b.spin + self.rng.range(-1.4, 1.4),
                omega: (vx / rx.max(3.5)) * self.rng.range(0.7, 1.45),
                seed: b.seed + 0.213 * (k as f64 + 1.0),
                roughness: self.rng.range(0.55, 0.85),
                initial_area: area,
                remaining_area: area,
                crumble_rate: area / crumble_secs,
                grounded: None,
                bounces: 0,
                restitution: self.rng.range(0.08, 0.14),
                alpha: 1.0,
            });
        }

        // Soft Gaussian snow-mist puffs expanding low along the impact surface.
        for m in 0..7 {
            let side = if m % 2 == 0 { -1.0 } else { 1.0 };
            let mx = (b.x + side * b.r * self.rng.range(0.08, 0.72)).clamp(2.0, screen_w - 2.0);
            let my = (self.surface_y - self.rng.range(4.0, 18.0)).max(b.y - b.r * 0.15);
            self.powder.push(Powder {
                x: mx,
                y: my,
                vx: side * (self.rng.range(95.0, 245.0) + 50.0 * self.speed_scale)
                    + 0.24 * vx_carry,
                vy: -self.rng.range(12.0, 56.0),
                r0: (b.r * self.rng.range(0.28, 0.48)).clamp(6.0, 12.0),
                r1: (b.r * self.rng.range(0.95, 1.50)).clamp(20.0, 36.0),
                softness: 0.92,
                sky_tint: self.rng.range(0.06, 0.18),
                peak_alpha: self.rng.range(0.40, 0.56),
                drag: self.rng.range(5.0, 6.5),
                gravity_scale: 0.06,
                age: 0.0,
                life: self.rng.range(0.34, 0.54),
                mist: true,
                settled: false,
                area: 0.0,
                surface: self.surface,
            });
        }

        // Crisp fine snow spray grains carrying the powder snow share gently down onto the drift.
        let grain_count = 16usize;
        let per_grain_area = powder_area / grain_count as f64;
        for g in 0..grain_count {
            let side = if g % 2 == 0 { -1.0 } else { 1.0 };
            let gx = (b.x + side * b.r * self.rng.range(0.05, 0.72)).clamp(1.0, screen_w - 1.0);
            let gy = (b.y + b.r * self.rng.range(-0.35, 0.45)).min(self.surface_y - 2.0);
            let r0 = self.rng.range(0.85, 1.95);
            self.powder.push(Powder {
                x: gx,
                y: gy,
                vx: side * (self.rng.range(72.0, 280.0) + 65.0 * self.speed_scale)
                    + 0.32 * vx_carry,
                vy: -(self.rng.range(42.0, 190.0) + 48.0 * self.speed_scale),
                r0,
                r1: r0 * self.rng.range(0.85, 1.05),
                softness: self.rng.range(0.42, 0.56),
                sky_tint: self.rng.range(0.0, 0.08),
                peak_alpha: self.rng.range(0.84, 1.0),
                drag: self.rng.range(3.8, 5.8),
                gravity_scale: self.rng.range(0.48, 0.68),
                age: 0.0,
                life: self.rng.range(0.38, 0.72),
                mist: false,
                settled: false,
                area: per_grain_area,
                surface: self.surface,
            });
        }

        // Release accessories attached to this ball with natural per-item inertia.
        for acc in accessories.iter_mut() {
            if acc.shatter_id != self.id || acc.carrier_index != Some(intact.index) {
                continue;
            }
            acc.carrier_index = None;
            let side = if self.rng.f64() < 0.5 { -1.0 } else { 1.0 };
            match acc.kind {
                AccessoryKind::Hat => {
                    acc.vx = side * self.rng.range(18.0, 68.0) + 0.24 * vx_carry;
                    acc.vy = -(self.rng.range(105.0, 165.0) + 35.0 * self.speed_scale);
                    acc.omega = side * self.rng.range(2.2, 4.6);
                }
                AccessoryKind::Scarf => {
                    acc.vx = side * self.rng.range(22.0, 72.0) + 0.24 * vx_carry;
                    acc.vy = -(self.rng.range(40.0, 88.0) + 20.0 * self.speed_scale);
                    acc.omega = side * self.rng.range(1.2, 2.8);
                }
                AccessoryKind::Nose => {
                    acc.vx = self.rng.range(45.0, 125.0) + 0.30 * vx_carry;
                    acc.vy = -(self.rng.range(80.0, 150.0) + 30.0 * self.speed_scale);
                    acc.omega = self.rng.range(5.0, 9.5);
                }
                AccessoryKind::Eye(i) => {
                    let dir = if i == 0 { -1.0 } else { 1.0 };
                    acc.vx = dir * self.rng.range(40.0, 115.0) + 0.28 * vx_carry;
                    acc.vy = -(self.rng.range(60.0, 135.0) + 25.0 * self.speed_scale);
                    acc.omega = dir * self.rng.range(4.0, 8.5);
                }
                AccessoryKind::Button(k) => {
                    let dir = match k {
                        0 => -1.0,
                        1 => side,
                        _ => 1.0,
                    };
                    acc.vx = dir * self.rng.range(35.0, 108.0) + 0.28 * vx_carry;
                    acc.vy = -(self.rng.range(50.0, 125.0) + 20.0 * self.speed_scale);
                    acc.omega = dir * self.rng.range(4.0, 8.0);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_accessories(
    shatter_id: u64,
    head_idx: usize,
    body_idx: usize,
    head: &ShatterBall,
    body: &ShatterBall,
    bottom_r: f64,
    style: SnowmanStyle,
    surface: ShatterSurface,
    foreground: bool,
    reduce_motion: bool,
    pile_lift: f64,
    rng: &mut Rng,
) -> Vec<Accessory> {
    let blue = style == SnowmanStyle::Beanie;
    let body_small = body.r < 14.0;
    let head_small = head.r < 14.0;
    let body_scale = body.r / 20.0;
    let head_scale = head.r / 20.0;
    let spread = (bottom_r / 26.0).clamp(0.55, 1.35);
    let mut out = Vec::with_capacity(8);

    // 3 coal buttons on body (mirrors shaders/snowman.wgsl).
    let coal = [36.0, 4.0, 20.0];
    let btn_offsets = [-26.0, 14.0, 30.0];
    for (k, &cx) in coal.iter().enumerate() {
        let tile_x = if body_small { 52.0 } else { cx };
        let y = body.y + (-0.35 + 0.40 * k as f64) * body.axes[1];
        out.push(Accessory {
            shatter_id,
            kind: AccessoryKind::Button(k),
            carrier_index: (!reduce_motion).then_some(body_idx),
            x: body.x,
            y,
            vx: 0.0,
            vy: 0.0,
            angle: 0.0,
            omega: 0.0,
            rest_angle: rng.range(-0.6, 0.6),
            scale: [body_scale, body_scale],
            tile: [tile_x, 84.0],
            size: [5.0, 5.0],
            anchor: [2.5, 2.5],
            drag: 0.45,
            restitution: 0.18,
            rest_lift: pile_lift * rng.range(0.55, 0.78) + 1.5 * body_scale,
            resting: None,
            surface,
            foreground,
            bounces: 0,
            reduce_motion,
            slump_start_x: body.x,
            slump_target_x: body.x + btn_offsets[k] * spread,
            slump_start_y: y,
        });
    }

    // Scarf at neck seam.
    let [chord_y, chord_w] = head
        .seam_below
        .unwrap_or([0.75 * head.axes[1], 0.55 * head.axes[0]]);
    let scarf_y = head.y + chord_y;
    let scarf_tile_x = 4.0 + if head_small { 36.0 } else { 0.0 } + if blue { 72.0 } else { 0.0 };
    out.push(Accessory {
        shatter_id,
        kind: AccessoryKind::Scarf,
        carrier_index: (!reduce_motion).then_some(head_idx),
        x: head.x,
        y: scarf_y,
        vx: 0.0,
        vy: 0.0,
        angle: 0.0,
        omega: 0.0,
        rest_angle: if reduce_motion {
            rng.range(-0.08, 0.08)
        } else {
            rng.range(-0.35, 0.35)
        },
        scale: [chord_w / 8.0, head_scale],
        tile: [scarf_tile_x, 44.0],
        size: [27.5, 29.0],
        anchor: [10.0, 5.0],
        drag: 3.0,
        restitution: 0.06,
        rest_lift: pile_lift * 0.72 + 4.0 * head_scale,
        resting: None,
        surface,
        foreground,
        bounces: 0,
        reduce_motion,
        slump_start_x: head.x,
        slump_target_x: head.x - 16.0 * spread,
        slump_start_y: scarf_y,
    });

    // 2 coal eyes on head.
    let eye_offsets = [-34.0, -5.0];
    for (i, (ox, tx)) in [(-0.30, 4.0), (0.40, 20.0)].into_iter().enumerate() {
        let tile_x = if head_small { 52.0 } else { tx };
        let x = head.x + ox * head.axes[0];
        let y = head.y - 0.10 * head.axes[1];
        out.push(Accessory {
            shatter_id,
            kind: AccessoryKind::Eye(i),
            carrier_index: (!reduce_motion).then_some(head_idx),
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            angle: 0.0,
            omega: 0.0,
            rest_angle: rng.range(-0.5, 0.5),
            scale: [head_scale, head_scale],
            tile: [tile_x, 84.0],
            size: [5.0, 5.0],
            anchor: [2.5, 2.5],
            drag: 0.45,
            restitution: 0.18,
            rest_lift: pile_lift * rng.range(0.60, 0.82) + 1.5 * head_scale,
            resting: None,
            surface,
            foreground,
            bounces: 0,
            reduce_motion,
            slump_start_x: x,
            slump_target_x: head.x + eye_offsets[i] * spread,
            slump_start_y: y,
        });
    }

    // Carrot nose.
    let nose_y = head.y + 0.20 * head.axes[1];
    out.push(Accessory {
        shatter_id,
        kind: AccessoryKind::Nose,
        carrier_index: (!reduce_motion).then_some(head_idx),
        x: head.x,
        y: nose_y,
        vx: 0.0,
        vy: 0.0,
        angle: 16.0_f64.to_radians(),
        omega: 0.0,
        rest_angle: if reduce_motion {
            0.12
        } else {
            rng.range(-0.45, 0.45)
        },
        scale: [head_scale, head_scale],
        tile: [if head_small { 88.0 } else { 68.0 }, 84.0],
        size: [12.0, 5.0],
        anchor: [1.0, 2.5],
        drag: 0.55,
        restitution: 0.20,
        rest_lift: pile_lift * 0.72 + 2.0 * head_scale,
        resting: None,
        surface,
        foreground,
        bounces: 0,
        reduce_motion,
        slump_start_x: head.x,
        slump_target_x: head.x + 22.0 * spread,
        slump_start_y: nose_y,
    });

    // Hat (TopHat or Beanie).
    let hat_y = head.y - 0.60 * head.axes[1];
    let (tile, size, anchor, angle) = if blue {
        (
            [if head_small { 104.0 } else { 60.0 }, 4.0],
            [36.0, 31.5],
            [18.0, 28.0],
            3.0_f64.to_radians(),
        )
    } else {
        (
            [4.0, 4.0],
            [48.0, 30.0],
            [24.0, 27.0],
            -7.0_f64.to_radians(),
        )
    };
    out.push(Accessory {
        shatter_id,
        kind: AccessoryKind::Hat,
        carrier_index: (!reduce_motion).then_some(head_idx),
        x: head.x,
        y: hat_y,
        vx: 0.0,
        vy: 0.0,
        angle,
        omega: 0.0,
        rest_angle: if reduce_motion {
            angle + 0.14
        } else {
            rng.range(-0.42, 0.42)
        },
        scale: [head_scale, head_scale],
        tile,
        size,
        anchor,
        drag: 2.0,
        restitution: 0.12,
        rest_lift: pile_lift * 0.85 + 2.5 * head_scale,
        resting: None,
        surface,
        foreground,
        bounces: 0,
        reduce_motion,
        slump_start_x: head.x,
        slump_target_x: head.x + 8.0 * spread,
        slump_start_y: hat_y,
    });

    out
}

#[allow(clippy::too_many_arguments)]
fn advance_accessories(
    accessories: &mut [Accessory],
    bursts: &[Burst],
    dt: f64,
    screen_w: f64,
    screen_h: f64,
    params: &Params,
    owners: &[Option<Owner>; SLOTS],
    clean: bool,
) {
    for acc in accessories.iter_mut() {
        // Attached to a still-intact upper ball: Burst::advance moves it.
        if acc.carrier_index.is_some() {
            continue;
        }
        // Reduce Motion: settle straight down softly in lockstep with the collapsing mound.
        if acc.reduce_motion
            && acc.resting.is_none()
            && let Some(burst) = bursts.iter().find(|b| b.id == acc.shatter_id)
        {
            if let Some(surface) = burst.slump_surface
                && let Some((_, surf)) = support_for(surface, acc.x, params, owners, clean)
            {
                let u = (burst.age / REDUCE_COLLAPSE_SECS).clamp(0.0, 1.0);
                let ease = u * u * (3.0 - 2.0 * u);
                let s_lo = f64::from(surf.x0) + 6.0;
                let s_hi = (f64::from(surf.x0 + surf.width) - 6.0).max(s_lo);
                let target_x = acc
                    .slump_target_x
                    .clamp(s_lo, s_hi)
                    .clamp(6.0, (screen_w - 6.0).max(6.0));
                let target_y = f64::from(surf.y) - acc.rest_lift;
                acc.x = acc.slump_start_x + (target_x - acc.slump_start_x) * ease;
                acc.y = acc.slump_start_y + (target_y - acc.slump_start_y) * ease;
                acc.angle += (acc.rest_angle - acc.angle) * (6.0 * dt).min(1.0);
                acc.surface = surface;
                if u >= 1.0 {
                    acc.x = target_x;
                    acc.y = target_y;
                    acc.resting = Some((surface, acc.x - f64::from(surf.x0)));
                }
                continue;
            }
            // Surface closed mid-collapse: switch to normal gravity fall.
            acc.reduce_motion = false;
        }

        if let Some((surface, rel_x)) = acc.resting {
            if let Some((_, surf)) = support_for(surface, acc.x, params, owners, clean) {
                let s_x0 = f64::from(surf.x0);
                let s_w = f64::from(surf.width);
                let x = s_x0 + rel_x;
                if !matches!(surface, ShatterSurface::Floor) && (x < s_x0 || x > s_x0 + s_w) {
                    acc.resting = None;
                    acc.vy = 20.0;
                } else {
                    acc.x = x.clamp(4.0, (screen_w - 4.0).max(4.0));
                    acc.y = f64::from(surf.y) - acc.rest_lift;
                    acc.surface = surface;
                }
            } else {
                // Window closed or Dock hid underneath resting accessory: drop to surface below!
                acc.resting = None;
                acc.vy = 25.0;
                acc.rest_lift = (acc.rest_lift * 0.4).max(2.0);
            }
            continue;
        }

        // Airborne accessory under gravity + air drag.
        let y_prev = acc.y;
        let decay = (-acc.drag * dt).exp();
        let inv_drag = if acc.drag > 1e-4 { 1.0 / acc.drag } else { dt };
        let vt = GRAVITY * inv_drag;
        let dx = acc.vx * (1.0 - decay) * inv_drag;
        let dy = vt * dt + (acc.vy - vt) * (1.0 - decay) * inv_drag;
        acc.vx *= decay;
        acc.vy = vt + (acc.vy - vt) * decay;
        acc.x += dx;
        acc.y += dy;
        acc.angle += acc.omega * dt;
        if acc.x < 8.0 {
            acc.x = 8.0;
            acc.vx = acc.vx.abs() * 0.3;
        } else if acc.x > screen_w - 8.0 {
            acc.x = (screen_w - 8.0).max(8.0);
            acc.vx = -acc.vx.abs() * 0.3;
        }

        let target_offset = acc.rest_lift;
        if acc.vy > 0.0
            && let Some((hit_surface, _, sy)) = land_surface(
                acc.x,
                y_prev + target_offset,
                acc.y + target_offset,
                screen_h,
                params,
                owners,
                clean,
            )
        {
            if acc.bounces == 0 && acc.vy > 140.0 && acc.restitution > 0.08 {
                acc.bounces = 1;
                acc.y = sy - target_offset;
                acc.vy = -acc.vy * acc.restitution;
                acc.vx *= 0.55;
                acc.omega *= 0.45;
                acc.surface = hit_surface;
            } else {
                acc.y = sy - target_offset;
                acc.vx = 0.0;
                acc.vy = 0.0;
                acc.omega = 0.0;
                acc.angle = acc.rest_angle;
                acc.surface = hit_surface;
                let rel_x = resolve_surface(hit_surface, params, owners, clean)
                    .map_or(acc.x, |(_, s)| acc.x - f64::from(s.x0));
                acc.resting = Some((hit_surface, rel_x));
            }
        }
    }
}

fn dismiss_touched_accessories(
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
            let min_x = a[0].min(b[0]) - half_w;
            let max_x = a[0].max(b[0]) + half_w;
            let min_y = a[1].min(b[1]) - half_h;
            let max_y = a[1].max(b[1]) + half_h;
            if acc.x >= min_x && acc.x <= max_x && acc.y >= min_y && acc.y <= max_y {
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

fn resolve_surface<'a>(
    surface: ShatterSurface,
    params: &'a Params,
    owners: &[Option<Owner>; SLOTS],
    clean: bool,
) -> Option<(usize, &'a Surface)> {
    let slot = resolve_slot(surface, params, owners, clean)?;
    Some((slot, &params.surface[slot]))
}

fn support_for<'a>(
    surface: ShatterSurface,
    x: f64,
    params: &'a Params,
    owners: &[Option<Owner>; SLOTS],
    clean: bool,
) -> Option<(usize, &'a Surface)> {
    let (slot, surf) = resolve_surface(surface, params, owners, clean)?;
    if matches!(surface, ShatterSurface::Floor) {
        return Some((slot, surf));
    }
    let lo = f64::from(surf.x0);
    let hi = lo + f64::from(surf.width);
    (x >= lo && x <= hi).then_some((slot, surf))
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
    for r in 0..limit {
        let rect = params.rect[r];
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Snow;
    use crate::piles::Ledger;
    use effects_core::objects::{Desk, Desks, Saved};
    use effects_core::{DENSITIES, Window};

    #[allow(clippy::too_many_arguments)]
    fn run_shatter(
        width: f32,
        height: f32,
        x: f64,
        radii: &[f64],
        lift: f64,
        dock: Option<Rect>,
        windows: &[Window],
        style: SnowmanStyle,
        reduce_motion: bool,
        fps: u32,
    ) -> (Snow, Desk, usize, usize, Vec<(u32, f64)>) {
        let mut snow = Snow::new(width, height, DENSITIES[0].1, fps as f32);
        snow.set_power_scale(0.0);
        snow.set_dock(dock);
        snow.set_reduce_motion(reduce_motion);
        snow.set_snowman_style(style);
        let mut desk = Desk::new(
            f64::from(width),
            f64::from(height),
            &[Saved {
                x,
                radii: radii.to_vec(),
            }],
        );
        let dt = 1.0 / f64::from(fps);
        snow.step_objects(&mut desk, ObjectLayer::Moving, windows, 0.0, None);
        snow.step(windows, &[]);
        let base = desk.balls().next().unwrap();
        assert!(desk.grab([base.x, base.y], 0.0));
        desk.drag([x, base.y - lift], 0.1);
        desk.release(0.5);

        let mut max_clumps = 0usize;
        let mut max_powder = 0usize;
        let mut per_slot: Vec<(u32, f64)> = Vec::new();
        for frame in 1..=(3 * fps) {
            let now = 0.5 + f64::from(frame) * dt;
            snow.step_objects(&mut desk, ObjectLayer::Moving, windows, now, None);
            snow.step(windows, &[]);
            let f = snow.shatter_frame();
            if let Some(c) = f.clumps {
                max_clumps = max_clumps.max(c.count as usize);
            }
            if let Some(p) = f.powder {
                max_powder = max_powder.max(p.count as usize);
            }
            if let Some(d) = f.deposits {
                for item in &d.items[..d.count as usize] {
                    let col_w =
                        f64::from(snow.params().surface[item.slot as usize].col_w.max(COL_W));
                    let area = f64::from(item.units) * col_w / FIXED;
                    if let Some(entry) = per_slot.iter_mut().find(|(s, _)| *s == item.slot) {
                        entry.1 += area;
                    } else {
                        per_slot.push((item.slot, area));
                    }
                }
            }
            if desk.saved().is_empty()
                && !snow.has_active_shatter()
                && snow.shatter_settled_accessory_count() == snow.shatter_accessory_count()
            {
                break;
            }
        }
        (snow, desk, max_clumps, max_powder, per_slot)
    }

    #[test]
    fn normal_and_reduce_motion_shatter_conserve_snow_volume() {
        let radii = [28.0, 20.0, 13.0];
        let expected: f64 = radii.iter().map(|&r| ball_snow_area(r)).sum();

        let (normal, desk, clumps, powder, slots) = run_shatter(
            800.0,
            500.0,
            400.0,
            &radii,
            240.0,
            None,
            &[],
            SnowmanStyle::TopHat,
            false,
            60,
        );
        assert!(desk.saved().is_empty());
        assert!(!normal.has_active_shatter());
        assert!(clumps >= 8, "expected irregular clumps, got {clumps}");
        assert!(powder >= 20, "expected fine powder burst, got {powder}");
        let ratio = normal.shatter_deposited_area() / expected;
        assert!(
            (0.98..=1.02).contains(&ratio),
            "normal snow volume drift: deposited={} expected={} ratio={ratio}",
            normal.shatter_deposited_area(),
            expected
        );
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].0, 0);
        assert_eq!(normal.shatter_accessory_count(), 8);
        assert_eq!(normal.shatter_settled_accessory_count(), 8);

        let (reduced, r_desk, r_clumps, r_powder, _) = run_shatter(
            800.0,
            500.0,
            400.0,
            &radii,
            240.0,
            None,
            &[],
            SnowmanStyle::Beanie,
            true,
            60,
        );
        assert!(r_desk.saved().is_empty());
        assert!(!reduced.has_active_shatter());
        assert!(r_clumps >= 3);
        assert_eq!(r_powder, 0, "Reduce Motion must emit zero powder");
        let r_ratio = reduced.shatter_deposited_area() / expected;
        assert!(
            (0.98..=1.02).contains(&r_ratio),
            "Reduce Motion snow volume drift: ratio={r_ratio}"
        );
        assert_eq!(reduced.shatter_accessory_count(), 8);
        assert_eq!(reduced.shatter_settled_accessory_count(), 8);
    }

    #[test]
    fn dock_window_top_and_window_closing_mid_burst_preserve_snow_and_accessories() {
        let radii = [22.0, 15.0, 10.0];
        let expected: f64 = radii.iter().map(|&r| ball_snow_area(r)).sum();

        // Horizontal Dock landing.
        let dock = Some(Rect::new(150.0, 440.0, 500.0, 60.0));
        let (dock_snow, _, _, _, dock_slots) = run_shatter(
            800.0,
            500.0,
            400.0,
            &radii,
            235.0,
            dock,
            &[],
            SnowmanStyle::TopHat,
            false,
            60,
        );
        assert!(
            dock_slots.iter().any(|&(s, a)| s == DOCK as u32 && a > 0.0),
            "expected snow on Dock slot {DOCK}: {dock_slots:?}"
        );
        assert!((0.98..=1.02).contains(&(dock_snow.shatter_deposited_area() / expected)));

        // Window top landing, then window closes mid-burst!
        let window = Window {
            id: 77,
            frame: Rect::new(220.0, 300.0, 360.0, 140.0),
            seen: 0.0,
        };
        let mut snow = Snow::new(800.0, 500.0, DENSITIES[0].1, 60.0);
        snow.set_power_scale(0.0);
        snow.set_snowman_style(SnowmanStyle::TopHat);
        let mut desk = Desk::new(
            800.0,
            500.0,
            &[Saved {
                x: 400.0,
                radii: radii.to_vec(),
            }],
        );
        snow.step_objects(&mut desk, ObjectLayer::Moving, &[window], 0.0, None);
        snow.step(&[window], &[]);
        let base = desk.balls().next().unwrap();
        assert!(desk.grab([base.x, base.y], 0.0));
        desk.drag([400.0, 40.0], 0.1);
        desk.release(0.5);

        let mut shattered_frame = None;
        let mut on_window = 0.0;
        let mut on_floor = 0.0;
        for frame in 1..=240 {
            let now = 0.5 + f64::from(frame) / 60.0;
            let closed = shattered_frame.is_some_and(|at| frame >= at + 5);
            let live: &[Window] = if closed { &[] } else { &[window] };
            snow.step_objects(&mut desk, ObjectLayer::Moving, live, now, None);
            snow.step(live, &[]);
            if shattered_frame.is_none() && desk.saved().is_empty() {
                shattered_frame = Some(frame);
            }
            if let Some(d) = snow.shatter_frame().deposits {
                for item in &d.items[..d.count as usize] {
                    let col_w =
                        f64::from(snow.params().surface[item.slot as usize].col_w.max(COL_W));
                    let area = f64::from(item.units) * col_w / FIXED;
                    if item.slot == 0 {
                        on_floor += area;
                    } else if item.slot == 1 {
                        on_window += area;
                    }
                }
            }
        }
        assert!(shattered_frame.is_some());
        assert!(on_window > 0.0, "initial shatter should hit window slot 1");
        assert!(
            on_floor > 0.0,
            "closing window mid-burst must drop remaining snow to floor"
        );
        assert!(
            (0.98..=1.02).contains(&(snow.shatter_deposited_area() / expected)),
            "mid-burst window close must still conserve snow: ratio={}",
            snow.shatter_deposited_area() / expected
        );
        assert_eq!(snow.shatter_accessory_count(), 8);
        assert_eq!(snow.shatter_settled_accessory_count(), 8);
    }

    #[test]
    fn display_edges_and_cross_display_window_pile_transfer() {
        let radii = [22.0, 15.0, 10.0];
        let expected: f64 = radii.iter().map(|&r| ball_snow_area(r)).sum();

        for x in [24.0, 776.0] {
            let (snow, _, _, _, _) = run_shatter(
                800.0,
                500.0,
                x,
                &radii,
                235.0,
                None,
                &[],
                SnowmanStyle::TopHat,
                false,
                60,
            );
            let ratio = snow.shatter_deposited_area() / expected;
            assert!(
                (0.98..=1.02).contains(&ratio),
                "display edge x={x} lost snow: ratio={ratio}"
            );
        }

        // Shatter onto a window on Display A, then move that window to Display B via Ledger.
        let window = Window {
            id: 55,
            frame: Rect::new(200.0, 300.0, 360.0, 140.0),
            seen: 0.0,
        };
        let (left, _, _, _, left_slots) = run_shatter(
            800.0,
            500.0,
            380.0,
            &radii,
            420.0,
            None,
            &[window],
            SnowmanStyle::Plain,
            false,
            60,
        );
        assert!(left_slots.iter().any(|&(s, a)| s == 1 && a > 0.0));
        let mut right = Snow::new(800.0, 500.0, DENSITIES[0].1, 60.0);
        let mut ledger = Ledger::default();
        ledger.after(0, &left, "display-a-heights", 1.0);
        let incoming = ledger.before(1, &mut right, &[55]);
        right.step(&[window], &[]);
        assert_eq!(
            Ledger::copies(&incoming, &right),
            vec![("display-a-heights", 1, 1)]
        );
    }

    #[test]
    fn accessories_plain_style_sweep_dismiss_undo_and_idle_zero_work() {
        let radii = [22.0, 15.0, 10.0];
        // Fresh Snow is completely idle.
        let idle = Snow::new(800.0, 500.0, DENSITIES[0].1, 60.0);
        assert!(idle.shatter_frame().is_empty());
        assert!(!idle.has_active_shatter());

        // Plain style spawns zero accessories.
        let (mut plain, _, _, _, _) = run_shatter(
            800.0,
            500.0,
            400.0,
            &radii,
            235.0,
            None,
            &[],
            SnowmanStyle::Plain,
            false,
            60,
        );
        assert_eq!(plain.shatter_accessory_count(), 0);
        // One idle frame after the final closing deposit must emit zero GPU work.
        plain.step(&[], &[]);
        assert!(plain.shatter_frame().is_empty());

        // TopHat settles 8 accessories; sweeping across them dismisses them cleanly.
        let (mut dressed, mut desk, _, _, _) = run_shatter(
            800.0,
            500.0,
            400.0,
            &radii,
            235.0,
            None,
            &[],
            SnowmanStyle::TopHat,
            false,
            60,
        );
        assert_eq!(dressed.shatter_settled_accessory_count(), 8);
        dressed.set_pointer(10.0, [100.0, 490.0]);
        dressed.step(&[], &[]);
        dressed.set_pointer(10.05, [700.0, 490.0]);
        dressed.step(&[], &[]);
        assert!(
            dressed.shatter_accessory_count() < 8,
            "sweeping over resting accessories should clear them"
        );
        desk.clear();
        dressed.step_objects(&mut desk, ObjectLayer::Moving, &[], 10.1, None);
        dressed.step(&[], &[]);
        assert_eq!(dressed.shatter_accessory_count(), 0);
        assert!(dressed.shatter_frame().is_empty());

        // Undo clears active burst & accessories immediately.
        let mut desks = Desks::default();
        let mut snow = Snow::new(800.0, 500.0, DENSITIES[0].1, 60.0);
        snow.set_power_scale(0.0);
        snow.set_snowman_style(SnowmanStyle::TopHat);
        desks.desk("A", [800.0, 500.0], |d| {
            *d = Desk::new(
                800.0,
                500.0,
                &[Saved {
                    x: 400.0,
                    radii: radii.to_vec(),
                }],
            );
            let b = d.balls().next().unwrap();
            assert!(d.grab([b.x, b.y], 0.0));
            d.drag([400.0, b.y - 240.0], 0.1);
            d.release(0.5);
        });
        for frame in 1..=60 {
            let now = 0.5 + f64::from(frame) / 60.0;
            desks.desk("A", [800.0, 500.0], |d| {
                snow.step_objects(d, ObjectLayer::Moving, &[], now, None);
            });
            snow.step(&[], &[]);
            if snow.has_active_shatter() {
                break;
            }
        }
        assert!(snow.has_active_shatter());
        assert_eq!(snow.shatter_accessory_count(), 8);
        // Set a dummy path via load/temp so undo_removal can commit via closure.
        let mut saved_desks =
            Desks::load(Some(std::env::temp_dir().join("mistle-shatter-undo.json")));
        saved_desks.desk("A", [800.0, 500.0], |d| {
            *d = Desk::new(
                800.0,
                500.0,
                &[Saved {
                    x: 400.0,
                    radii: radii.to_vec(),
                }],
            );
            let b = d.balls().next().unwrap();
            assert!(d.grab([b.x, b.y], 0.0));
            d.drag([400.0, b.y - 240.0], 0.1);
            d.release(0.5);
        });
        let mut snow2 = Snow::new(800.0, 500.0, DENSITIES[0].1, 60.0);
        snow2.set_power_scale(0.0);
        snow2.set_snowman_style(SnowmanStyle::TopHat);
        for frame in 1..=60 {
            let now = 0.5 + f64::from(frame) / 60.0;
            saved_desks.desk("A", [800.0, 500.0], |d| {
                snow2.step_objects(d, ObjectLayer::Moving, &[], now, None);
            });
            snow2.step(&[], &[]);
            if snow2.has_active_shatter() {
                break;
            }
        }
        saved_desks
            .undo_removal(&[("A".into(), [800.0, 500.0])], |_| Ok(()))
            .unwrap();
        saved_desks.desk("A", [800.0, 500.0], |d| {
            snow2.step_objects(d, ObjectLayer::Moving, &[], 2.0, None);
            assert_eq!(d.snowballs().snowmen, 1);
        });
        snow2.step(&[], &[]);
        assert!(!snow2.has_active_shatter());
        assert_eq!(snow2.shatter_accessory_count(), 0);
        assert!(snow2.shatter_frame().is_empty());
    }

    #[test]
    fn shatter_stability_and_volume_conservation_at_15_30_60_hz() {
        let radii = [26.0, 18.0, 12.0];
        let expected: f64 = radii.iter().map(|&r| ball_snow_area(r)).sum();
        for fps in [15, 30, 60] {
            let (snow, desk, clumps, powder, _) = run_shatter(
                800.0,
                500.0,
                400.0,
                &radii,
                240.0,
                None,
                &[],
                SnowmanStyle::TopHat,
                false,
                fps,
            );
            assert!(desk.saved().is_empty(), "{fps} Hz");
            assert!(!snow.has_active_shatter(), "{fps} Hz did not settle");
            assert!(clumps >= 6, "{fps} Hz clumps={clumps}");
            assert!(powder >= 16, "{fps} Hz powder={powder}");
            assert_eq!(snow.shatter_settled_accessory_count(), 8, "{fps} Hz");
            let ratio = snow.shatter_deposited_area() / expected;
            assert!(
                (0.98..=1.02).contains(&ratio),
                "{fps} Hz volume drift: ratio={ratio}"
            );
        }
    }
}
