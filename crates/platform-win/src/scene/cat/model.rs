//! Draws one pose into a texture before the screen pass starts.
use std::ops::Range;

use effects_render::cat::model::{Frame, Mesh, Pen, Posed, SHADE, Stroke, pixels};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct3D::{D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP},
        Direct3D11::*,
        Dxgi::Common::{DXGI_FORMAT_R32_UINT, DXGI_FORMAT_UNKNOWN},
    },
};

use super::texture::{Canvas, Picture, Shadow, pigment};
use crate::scene::gpu::{
    BindResources, Shared, create_dynamic_cbuffer, create_dynamic_raw_srv_buffer, raw_srv,
    upload_cbuffer, upload_dynamic_slice,
};
use pipeline::Pipeline;

mod pipeline;

pub(super) fn immutable<T: Copy>(
    device: &ID3D11Device,
    data: &[T],
    bind: D3D11_BIND_FLAG,
) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: size_of_val(data).try_into().map_err(|_| "mesh too large")?,
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: bind.0 as u32,
        MiscFlags: if bind == D3D11_BIND_SHADER_RESOURCE {
            D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS.0 as u32
        } else {
            0
        },
        ..Default::default()
    };
    let initial = D3D11_SUBRESOURCE_DATA {
        pSysMem: data.as_ptr().cast(),
        ..Default::default()
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, Some(&initial), Some(&mut buffer)) }
        .map_err(|e| format!("CreateBuffer(Kiri): {e}"))?;
    buffer.ok_or_else(|| "no mesh buffer".into())
}

fn storage<T: Copy>(device: &ID3D11Device, data: &[T]) -> Result<ID3D11ShaderResourceView, String> {
    let buffer = immutable(device, data, D3D11_BIND_SHADER_RESOURCE)?;
    raw_srv(device, &buffer, size_of_val(data), "cat mesh")
}

fn sampler(device: &ID3D11Device, software: bool) -> Result<ID3D11SamplerState, String> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: if software {
            D3D11_FILTER_MIN_MAG_MIP_LINEAR
        } else {
            D3D11_FILTER_ANISOTROPIC
        },
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        MaxAnisotropy: 4,
        ComparisonFunc: D3D11_COMPARISON_NEVER,
        MaxLOD: D3D11_FLOAT32_MAX,
        ..Default::default()
    };
    let mut sampler = None;
    unsafe { device.CreateSamplerState(&desc, Some(&mut sampler)) }
        .map_err(|e| format!("CreateSamplerState(Kiri): {e}"))?;
    sampler.ok_or_else(|| "no pigment sampler".into())
}

struct Buffer {
    capacity: usize,
    buffer: ID3D11Buffer,
    view: ID3D11ShaderResourceView,
}

#[derive(Default)]
struct Motion {
    buffer: Option<Buffer>,
    empty: bool,
}

impl Motion {
    fn upload<T: Copy>(&mut self, shared: &Shared, data: &[T]) -> Result<(), String> {
        self.empty = data.is_empty();
        if self.empty {
            return Ok(());
        }
        let bytes = size_of_val(data);
        if self.buffer.as_ref().is_none_or(|b| b.capacity < bytes) {
            let capacity = bytes.next_power_of_two();
            let (buffer, view) =
                create_dynamic_raw_srv_buffer(&shared.device, capacity, "cat motion")?;
            self.buffer = Some(Buffer {
                capacity,
                buffer,
                view,
            });
        }
        let buffer = &self.buffer.as_ref().unwrap().buffer;
        if !upload_dynamic_slice(&shared.context, buffer, data, "cat motion") {
            return Err("could not upload cat motion".into());
        }
        Ok(())
    }

    fn view<'a>(&'a self, zero: &'a ID3D11ShaderResourceView) -> &'a ID3D11ShaderResourceView {
        if self.empty {
            zero
        } else {
            &self.buffer.as_ref().unwrap().view
        }
    }
}

pub(super) struct Drawer {
    pens: Vec<Pipeline>,
    indices: ID3D11Buffer,
    frame: ID3D11Buffer,
    parts: ID3D11ShaderResourceView,
    points: ID3D11ShaderResourceView,
    shapes: ID3D11ShaderResourceView,
    zero: ID3D11ShaderResourceView,
    blends: Motion,
    bones: Motion,
    pads: Motion,
    moves: Motion,
    turns: Motion,
    sheet: ID3D11ShaderResourceView,
    face: ID3D11ShaderResourceView,
    sampler: ID3D11SamplerState,
    shadow: Shadow,
    canvas: Option<Canvas>,
    software: bool,
}

impl BindResources<u32> for Drawer {
    fn cbv(&self, _: u32) -> Option<ID3D11Buffer> {
        Some(self.frame.clone())
    }

    fn sampler(&self, _: u32) -> Option<ID3D11SamplerState> {
        Some(self.sampler.clone())
    }

    fn srv(&self, binding: u32) -> Option<ID3D11ShaderResourceView> {
        let view = match binding {
            1 => &self.parts,
            2 => &self.points,
            3 => &self.shapes,
            4 => self.blends.view(&self.zero),
            5 => self.bones.view(&self.zero),
            6 => &self.sheet,
            8 => &self.shadow.view,
            9 => self.pads.view(&self.zero),
            10 => self.moves.view(&self.zero),
            11 => self.turns.view(&self.zero),
            12 => &self.face,
            _ => return None,
        };
        Some(view.clone())
    }
}

impl Drawer {
    pub(super) fn new(shared: &mut Shared, mesh: &Mesh, software: bool) -> Result<Self, String> {
        let pens = Pen::ALL
            .into_iter()
            .map(|pen| Pipeline::new(shared, pen))
            .collect::<Result<_, _>>()?;
        let device = &shared.device;
        let zero = storage(device, &[0u32; 4])?;
        Ok(Self {
            pens,
            indices: immutable(device, &mesh.indices, D3D11_BIND_INDEX_BUFFER)?,
            frame: create_dynamic_cbuffer(device, size_of::<Frame>())?,
            parts: storage(device, &mesh.parts)?,
            points: storage(device, &mesh.points)?,
            shapes: if mesh.shapes.is_empty() {
                zero.clone()
            } else {
                storage(device, &mesh.shapes)?
            },
            zero,
            blends: Motion::default(),
            bones: Motion::default(),
            pads: Motion::default(),
            moves: Motion::default(),
            turns: Motion::default(),
            sheet: pigment(device, &mesh.sheet)?,
            face: pigment(device, &mesh.face)?,
            sampler: sampler(device, software)?,
            shadow: Shadow::new(device)?,
            canvas: None,
            software,
        })
    }

    pub(super) fn pictures(&self) -> Option<(&Picture, Option<&Picture>)> {
        let canvas = self.canvas.as_ref()?;
        Some((&canvas.picture, canvas.front.as_ref()))
    }

    pub(super) fn draw(
        &mut self,
        shared: &Shared,
        density: f32,
        posed: &Posed,
    ) -> Result<(), String> {
        let frame = posed.view(false).ok_or("no cat pose")?;
        if self
            .canvas
            .as_ref()
            .is_none_or(|canvas| canvas.density != density)
        {
            self.canvas = Some(Canvas::new(&shared.device, density, self.software)?);
        }
        if posed.view(true).is_some() {
            self.canvas.as_mut().unwrap().need_front(&shared.device)?;
        }
        self.moves.upload(shared, &posed.moves)?;
        self.blends.upload(shared, &posed.blends)?;
        self.bones.upload(shared, &posed.bones)?;
        self.turns.upload(shared, &posed.turns)?;
        self.pads.upload(shared, &posed.pads)?;
        let context = &shared.context;
        if !upload_cbuffer(context, &self.frame, frame, "Kiri") {
            return Err("could not upload cat frame".into());
        }
        unsafe {
            context.IASetInputLayout(None::<&ID3D11InputLayout>);
            context.IASetIndexBuffer(&self.indices, DXGI_FORMAT_R32_UINT, 0);
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        }
        self.cast(shared, posed);
        let canvas = self.canvas.as_ref().unwrap();
        self.paint(shared, canvas, &canvas.picture, posed, false);
        let mut ready = true;
        if let Some(front) = posed.view(true) {
            ready = upload_cbuffer(context, &self.frame, front, "Kiri front");
            if ready {
                self.paint(shared, canvas, canvas.front.as_ref().unwrap(), posed, true);
            }
        }
        shared.end_transparent_pass();
        unsafe {
            context.RSSetScissorRects(None);
            context.IASetIndexBuffer(None::<&ID3D11Buffer>, DXGI_FORMAT_UNKNOWN, 0);
        }
        if !ready {
            return Err("could not upload cat front".into());
        }
        Ok(())
    }

    fn run(&self, context: &ID3D11DeviceContext, run: &Range<u32>) {
        unsafe { context.DrawIndexed(run.len() as u32, run.start, 0) };
    }

    fn cast(&self, shared: &Shared, posed: &Posed) {
        let context = &shared.context;
        let side = SHADE as u32;
        shared.set_screen([0, 0], [side; 2]);
        scissor(context, [0, 0, side, side]);
        unsafe {
            context.ClearDepthStencilView(&self.shadow.depth, D3D11_CLEAR_DEPTH.0, 1., 0);
            context.OMSetRenderTargets(None, &self.shadow.depth);
        }
        self.pens[Pen::Shade as usize].bind(shared, self);
        for run in posed.casters() {
            self.run(context, run);
        }
    }

    fn paint(
        &self,
        shared: &Shared,
        canvas: &Canvas,
        picture: &Picture,
        posed: &Posed,
        front: bool,
    ) {
        let context = &shared.context;
        let [w, h] = pixels(canvas.density);
        scissor(
            context,
            if front {
                posed.around_ball(canvas.density)
            } else {
                [0, 0, w, h]
            },
        );
        canvas.paint(shared, picture, || {
            let mut held = None;
            for (pen, stroke) in posed.strokes(front) {
                if held != Some(pen) {
                    self.pens[pen as usize].bind(shared, self);
                    held = Some(pen);
                }
                match stroke {
                    Stroke::Run(run) => self.run(context, &run),
                    Stroke::Quads(count) => unsafe {
                        context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                        context.DrawInstanced(4, count, 0, 0);
                        context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                    },
                }
            }
        });
    }
}

fn scissor(context: &ID3D11DeviceContext, bounds: [u32; 4]) {
    let [left, top, right, bottom] = bounds.map(|n| n as i32);
    unsafe {
        context.RSSetScissorRects(Some(&[RECT {
            left,
            top,
            right,
            bottom,
        }]))
    };
}
