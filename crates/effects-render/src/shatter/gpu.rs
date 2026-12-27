use bytemuck::{Pod, Zeroable};
pub const MAX_SHATTER_DEPOSITS: usize = 24;
/// Enough for three snowmen of three balls, each with its six pieces and what is left of it.
pub const MAX_SHATTER_CLUMPS: usize = 64;
pub const MAX_SHATTER_POWDER: usize = 96;
pub const MAX_SHATTER_ACCESSORIES: usize = 24;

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
    /// Surface, layer and contact data (float bits).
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
    /// Surface, layer and contact data (float bits).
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
    /// The pieces of a broken snowman, which lie behind the cat.
    pub chunks: Option<&'a ShatterClumps>,
    /// Snow knocked off a ball or shaken from the cat's coat, which flies in front of her.
    pub clumps: Option<&'a ShatterClumps>,
    pub powder: Option<&'a ShatterPowders>,
    pub accessories: Option<&'a ShatterAccessories>,
}

impl ShatterFrame<'_> {
    pub fn is_empty(&self) -> bool {
        self.deposits.is_none()
            && self.chunks.is_none()
            && self.clumps.is_none()
            && self.powder.is_none()
            && self.accessories.is_none()
    }
}
