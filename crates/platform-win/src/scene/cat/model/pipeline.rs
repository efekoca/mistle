use effects_render::cat::model::{Cull, Pen};
use windows::Win32::Graphics::Direct3D11::*;

use crate::scene::{
    gpu::{BindResources, Shared, compile_pixel, compile_vertex, create_blend},
    plan::{StageBindings, stage_bindings},
};
use crate::shaders::{RegisterClass, Stage};

pub(super) struct Pipeline {
    vertex: ID3D11VertexShader,
    vs: StageBindings<u32>,
    pixel: Option<(ID3D11PixelShader, StageBindings<u32>)>,
    depth: ID3D11DepthStencilState,
    raster: ID3D11RasterizerState,
    blend: Option<ID3D11BlendState>,
}

fn bindings(name: &str, stage: Stage) -> Result<StageBindings<u32>, String> {
    stage_bindings(name, stage, |group, binding, class| {
        let expected = match binding {
            0 => RegisterClass::Cbv,
            7 => RegisterClass::Sampler,
            1..=12 => RegisterClass::Srv,
            _ => return None,
        };
        (group == 0 && class == expected).then_some(binding)
    })
}

impl Pipeline {
    pub(super) fn new(shared: &mut Shared, pen: Pen) -> Result<Self, String> {
        let nib = pen.nib();
        let vs = bindings(nib.vertex, Stage::Vertex)?;
        let device = &shared.device;
        let vertex = compile_vertex(device, nib.vertex)?;
        let pixel = if let Some(name) = nib.fragment {
            Some((
                compile_pixel(device, name)?,
                bindings(name, Stage::Fragment)?,
            ))
        } else {
            None
        };
        let desc = D3D11_DEPTH_STENCIL_DESC {
            DepthEnable: true.into(),
            DepthWriteMask: if nib.solid {
                D3D11_DEPTH_WRITE_MASK_ALL
            } else {
                D3D11_DEPTH_WRITE_MASK_ZERO
            },
            DepthFunc: D3D11_COMPARISON_LESS_EQUAL,
            ..Default::default()
        };
        let mut depth = None;
        unsafe { device.CreateDepthStencilState(&desc, Some(&mut depth)) }
            .map_err(|e| format!("CreateDepthStencilState({pen:?}): {e}"))?;
        let bias = -i32::from(nib.nearer);
        let desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: match nib.cull {
                Cull::Front => D3D11_CULL_FRONT,
                Cull::Back => D3D11_CULL_BACK,
                Cull::Neither => D3D11_CULL_NONE,
            },
            FrontCounterClockwise: true.into(),
            DepthBias: bias,
            SlopeScaledDepthBias: bias as f32,
            DepthClipEnable: true.into(),
            ScissorEnable: true.into(),
            MultisampleEnable: pixel.is_some().into(),
            ..Default::default()
        };
        let mut raster = None;
        unsafe { device.CreateRasterizerState(&desc, Some(&mut raster)) }
            .map_err(|e| format!("CreateRasterizerState({pen:?}): {e}"))?;
        let blend = if !nib.seen {
            let mut state = None;
            let desc = D3D11_BLEND_DESC::default();
            unsafe { device.CreateBlendState(&desc, Some(&mut state)) }
                .map_err(|e| format!("CreateBlendState({pen:?}): {e}"))?;
            Some(state.ok_or("no depth-only blend")?)
        } else if nib.blended {
            Some(create_blend(device, D3D11_BLEND_ONE)?)
        } else {
            None
        };
        shared.widen_unbind_slots(
            0,
            vs.srv_slots(),
            pixel.as_ref().map_or(0, |(_, ps)| ps.srv_slots()),
        );
        Ok(Self {
            vertex,
            vs,
            pixel,
            blend,
            raster: raster.ok_or("no cat rasterizer")?,
            depth: depth.ok_or("no cat depth state")?,
        })
    }

    pub(super) fn bind(&self, shared: &Shared, resources: &impl BindResources<u32>) {
        let context = &shared.context;
        shared.bind_vertex(&self.vertex, &self.vs, resources);
        if let Some((shader, ps)) = &self.pixel {
            shared.bind_pixel(shader, ps, resources);
        } else {
            unsafe { context.PSSetShader(None::<&ID3D11PixelShader>, None) };
        }
        unsafe {
            context.RSSetState(&self.raster);
            context.OMSetDepthStencilState(&self.depth, 0);
            context.OMSetBlendState(self.blend.as_ref(), None, u32::MAX);
        }
    }
}
