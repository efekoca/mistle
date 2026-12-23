//! Lazy Direct3D 11 compute and draw passes for snowman impact shatter.

use effects_render::shatter::{
    ShatterAccessories, ShatterClumps, ShatterDeposits, ShatterFrame, ShatterPowders,
};

use super::plan::{ResourceId, StageBindings, core_resource, stage_bindings};
use crate::shaders::{RegisterClass, Stage};

pub const DEPOSITS_BUFFER_BYTES: usize = size_of::<ShatterDeposits>();
pub const CLUMPS_BUFFER_BYTES: usize = size_of::<ShatterClumps>();
pub const POWDER_BUFFER_BYTES: usize = size_of::<ShatterPowders>();
pub const ACCESSORIES_BUFFER_BYTES: usize = size_of::<ShatterAccessories>();

/// Compile-time check that every shatter constant buffer satisfies D3D11 SM 5.0 rules.
pub const fn assert_shatter_layout() {
    const {
        assert!(DEPOSITS_BUFFER_BYTES % 16 == 0 && DEPOSITS_BUFFER_BYTES <= 65_536);
        assert!(CLUMPS_BUFFER_BYTES % 16 == 0 && CLUMPS_BUFFER_BYTES <= 65_536);
        assert!(POWDER_BUFFER_BYTES % 16 == 0 && POWDER_BUFFER_BYTES <= 65_536);
        assert!(ACCESSORIES_BUFFER_BYTES % 16 == 0 && ACCESSORIES_BUFFER_BYTES <= 65_536);
    }
}

/// Owned per-frame shatter payloads staged for Direct3D 11 submission.
#[derive(Clone, Debug, Default)]
pub struct FrameData {
    pub deposits: Option<ShatterDeposits>,
    pub chunks: Option<ShatterClumps>,
    pub clumps: Option<ShatterClumps>,
    pub powder: Option<ShatterPowders>,
    pub accessories: Option<ShatterAccessories>,
}

impl FrameData {
    pub fn from_frame(frame: ShatterFrame<'_>) -> Self {
        Self {
            deposits: frame.deposits.copied(),
            chunks: frame.chunks.copied(),
            clumps: frame.clumps.copied(),
            powder: frame.powder.copied(),
            accessories: frame.accessories.copied(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.deposits.is_none()
            && self.chunks.is_none()
            && self.clumps.is_none()
            && self.powder.is_none()
            && self.accessories.is_none()
    }

    pub fn has_draws(&self) -> bool {
        self.chunks.is_some()
            || self.clumps.is_some()
            || self.powder.is_some()
            || self.accessories.is_some()
    }
}

/// Logical GPU resources bound by `shaders/shatter.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ShatterResource {
    Core(ResourceId),
    Deposits,
    Clumps,
    Powder,
    Accessories,
    Atlas,
    LinearSampler,
}

impl ShatterResource {
    pub const fn supports(self, class: RegisterClass) -> bool {
        match self {
            Self::Core(core) => core.supports(class),
            Self::Deposits | Self::Clumps | Self::Powder | Self::Accessories => {
                matches!(class, RegisterClass::Cbv)
            }
            Self::Atlas => matches!(class, RegisterClass::Srv),
            Self::LinearSampler => matches!(class, RegisterClass::Sampler),
        }
    }
}

/// Maps a WGSL `(group, binding)` pair used by `shaders/shatter.wgsl` to its resource.
pub const fn shatter_resource(group: u32, binding: u32) -> Option<ShatterResource> {
    match (group, binding) {
        (0, 21) => Some(ShatterResource::Deposits),
        (0, 22) => Some(ShatterResource::Clumps),
        (0, 23) => Some(ShatterResource::Powder),
        (0, 24) => Some(ShatterResource::Accessories),
        (1, 0) => Some(ShatterResource::Atlas),
        (1, 1) => Some(ShatterResource::LinearSampler),
        _ => match core_resource(group, binding) {
            Some(core) => Some(ShatterResource::Core(core)),
            None => None,
        },
    }
}

/// Table-driven register bindings for all snowman-shatter compute and draw entry points.
#[derive(Clone, Debug)]
pub struct BindPlan {
    pub deposit_shatter: StageBindings<ShatterResource>,
    pub clump_vs: StageBindings<ShatterResource>,
    pub clump_fs: StageBindings<ShatterResource>,
    pub powder_vs: StageBindings<ShatterResource>,
    pub powder_fs: StageBindings<ShatterResource>,
    pub acc_vs: StageBindings<ShatterResource>,
    pub acc_fs: StageBindings<ShatterResource>,
    pub compute_uav_slots: usize,
    pub vs_srv_slots: usize,
    pub ps_srv_slots: usize,
}

impl BindPlan {
    pub fn build() -> Result<Self, String> {
        let resolve = |g, b, class| shatter_resource(g, b).filter(|res| res.supports(class));
        let deposit_shatter = stage_bindings("deposit_shatter", Stage::Compute, resolve)?;
        let clump_vs = stage_bindings("shatter_clump_vs", Stage::Vertex, resolve)?;
        let clump_fs = stage_bindings("shatter_clump_fs", Stage::Fragment, resolve)?;
        let powder_vs = stage_bindings("shatter_powder_vs", Stage::Vertex, resolve)?;
        let powder_fs = stage_bindings("shatter_powder_fs", Stage::Fragment, resolve)?;
        let acc_vs = stage_bindings("shatter_acc_vs", Stage::Vertex, resolve)?;
        let acc_fs = stage_bindings("shatter_acc_fs", Stage::Fragment, resolve)?;
        let compute_uav_slots = deposit_shatter.uav_slots();
        let vs_srv_slots = clump_vs
            .srv_slots()
            .max(powder_vs.srv_slots())
            .max(acc_vs.srv_slots());
        let ps_srv_slots = clump_fs
            .srv_slots()
            .max(powder_fs.srv_slots())
            .max(acc_fs.srv_slots());
        Ok(Self {
            deposit_shatter,
            clump_vs,
            clump_fs,
            powder_vs,
            powder_fs,
            acc_vs,
            acc_fs,
            compute_uav_slots,
            vs_srv_slots,
            ps_srv_slots,
        })
    }
}

#[cfg(windows)]
mod sys {
    use effects_render::shatter::{
        ShatterAccessories, ShatterClumps, ShatterDeposits, ShatterPowders,
    };
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Buffer, ID3D11ComputeShader, ID3D11Device, ID3D11SamplerState,
        ID3D11ShaderResourceView, ID3D11UnorderedAccessView,
    };

    use super::{
        ACCESSORIES_BUFFER_BYTES, BindPlan, CLUMPS_BUFFER_BYTES, DEPOSITS_BUFFER_BYTES,
        POWDER_BUFFER_BYTES, ShatterResource, assert_shatter_layout,
    };
    use crate::scene::gpu::{
        BindResources, GraphicsPipeline, Shared, compile_compute, compile_graphics,
        create_dynamic_cbuffer, upload_cbuffer,
    };

    pub(crate) struct Pass {
        plan: BindPlan,
        deposit_cs: ID3D11ComputeShader,
        clumps_pipeline: GraphicsPipeline,
        powder_pipeline: GraphicsPipeline,
        acc_pipeline: GraphicsPipeline,
        deposits_cb: ID3D11Buffer,
        clumps_cb: ID3D11Buffer,
        powder_cb: ID3D11Buffer,
        acc_cb: ID3D11Buffer,
    }

    struct ShatterBindings<'a> {
        shared: &'a Shared,
        pass: &'a Pass,
        next: usize,
        atlas_srv: Option<&'a ID3D11ShaderResourceView>,
    }

    impl BindResources<ShatterResource> for ShatterBindings<'_> {
        fn cbv(&self, resource: ShatterResource) -> Option<ID3D11Buffer> {
            match resource {
                ShatterResource::Core(core) => self.shared.core_cbv(core),
                ShatterResource::Deposits => Some(self.pass.deposits_cb.clone()),
                ShatterResource::Clumps => Some(self.pass.clumps_cb.clone()),
                ShatterResource::Powder => Some(self.pass.powder_cb.clone()),
                ShatterResource::Accessories => Some(self.pass.acc_cb.clone()),
                ShatterResource::Atlas | ShatterResource::LinearSampler => None,
            }
        }

        fn srv(&self, resource: ShatterResource) -> Option<ID3D11ShaderResourceView> {
            match resource {
                ShatterResource::Core(core) => self.shared.core_srv(core, self.next),
                ShatterResource::Atlas => self.atlas_srv.cloned(),
                _ => None,
            }
        }

        fn uav(&self, resource: ShatterResource) -> Option<ID3D11UnorderedAccessView> {
            match resource {
                ShatterResource::Core(core) => self.shared.core_uav(core, self.next),
                _ => None,
            }
        }

        fn sampler(&self, resource: ShatterResource) -> Option<ID3D11SamplerState> {
            match resource {
                ShatterResource::LinearSampler => Some(self.shared.linear_sampler()),
                _ => None,
            }
        }
    }

    impl Pass {
        pub(crate) fn new(device: &ID3D11Device) -> Result<Self, String> {
            const { assert_shatter_layout() };
            let plan = BindPlan::build()?;
            let deposit_cs = compile_compute(device, "deposit_shatter")?;
            let clumps_pipeline = compile_graphics(device, "shatter_clump_vs", "shatter_clump_fs")?;
            let powder_pipeline =
                compile_graphics(device, "shatter_powder_vs", "shatter_powder_fs")?;
            let acc_pipeline = compile_graphics(device, "shatter_acc_vs", "shatter_acc_fs")?;
            let deposits_cb = create_dynamic_cbuffer(device, DEPOSITS_BUFFER_BYTES)?;
            let clumps_cb = create_dynamic_cbuffer(device, CLUMPS_BUFFER_BYTES)?;
            let powder_cb = create_dynamic_cbuffer(device, POWDER_BUFFER_BYTES)?;
            let acc_cb = create_dynamic_cbuffer(device, ACCESSORIES_BUFFER_BYTES)?;
            Ok(Self {
                plan,
                deposit_cs,
                clumps_pipeline,
                powder_pipeline,
                acc_pipeline,
                deposits_cb,
                clumps_cb,
                powder_cb,
                acc_cb,
            })
        }

        pub(crate) fn slot_counts(&self) -> (usize, usize, usize) {
            (
                self.plan.compute_uav_slots,
                self.plan.vs_srv_slots,
                self.plan.ps_srv_slots,
            )
        }

        pub(in crate::scene) fn deposit(
            &self,
            shared: &Shared,
            next: usize,
            deposits: &ShatterDeposits,
        ) {
            if deposits.count == 0 {
                return;
            }
            if !upload_cbuffer(
                &shared.context,
                &self.deposits_cb,
                deposits,
                "ShatterDeposits",
            ) {
                return;
            }
            let bindings = ShatterBindings {
                shared,
                pass: self,
                next,
                atlas_srv: None,
            };
            shared.dispatch_compute(&self.deposit_cs, &self.plan.deposit_shatter, &bindings, 1);
        }

        pub(in crate::scene) fn draw_clumps(
            &self,
            shared: &Shared,
            next: usize,
            clumps: &ShatterClumps,
        ) {
            if clumps.count == 0 {
                return;
            }
            if !upload_cbuffer(&shared.context, &self.clumps_cb, clumps, "ShatterClumps") {
                return;
            }
            let bindings = ShatterBindings {
                shared,
                pass: self,
                next,
                atlas_srv: None,
            };
            shared.draw_strips(
                &self.clumps_pipeline,
                &self.plan.clump_vs,
                &self.plan.clump_fs,
                &bindings,
                4,
                clumps.count,
            );
        }

        pub(in crate::scene) fn draw_accessories(
            &self,
            shared: &Shared,
            next: usize,
            accessories: &ShatterAccessories,
            atlas_srv: &ID3D11ShaderResourceView,
        ) {
            if accessories.count == 0 {
                return;
            }
            if !upload_cbuffer(
                &shared.context,
                &self.acc_cb,
                accessories,
                "ShatterAccessories",
            ) {
                return;
            }
            let bindings = ShatterBindings {
                shared,
                pass: self,
                next,
                atlas_srv: Some(atlas_srv),
            };
            shared.draw_strips(
                &self.acc_pipeline,
                &self.plan.acc_vs,
                &self.plan.acc_fs,
                &bindings,
                4,
                accessories.count,
            );
        }

        pub(in crate::scene) fn draw_powder(
            &self,
            shared: &Shared,
            next: usize,
            powder: &ShatterPowders,
        ) {
            if powder.count == 0 {
                return;
            }
            if !upload_cbuffer(&shared.context, &self.powder_cb, powder, "ShatterPowders") {
                return;
            }
            let bindings = ShatterBindings {
                shared,
                pass: self,
                next,
                atlas_srv: None,
            };
            shared.draw_strips(
                &self.powder_pipeline,
                &self.plan.powder_vs,
                &self.plan.powder_fs,
                &bindings,
                4,
                powder.count,
            );
        }
    }
}

#[cfg(windows)]
pub(crate) use sys::Pass;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shatter_bind_plan_resolves_every_entry_point_and_layout() {
        const { assert_shatter_layout() };
        let plan = BindPlan::build().expect("shatter bind plan");
        assert!(plan.compute_uav_slots >= 1);
        assert!(plan.ps_srv_slots >= 1);
        assert!(!plan.deposit_shatter.cbvs.is_empty());
        assert!(!plan.clump_vs.cbvs.is_empty());
        assert!(!plan.powder_vs.cbvs.is_empty());
        assert!(!plan.acc_vs.cbvs.is_empty());
        assert!(!plan.acc_fs.srvs.is_empty());
    }
}
