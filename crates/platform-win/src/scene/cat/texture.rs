//! Textures of a coat, the shadow it casts, and the pictures of one size.
use effects_render::cat::{
    FrameSet,
    model::{Pigment, SHADE, pixels},
};
use windows::Win32::Graphics::{
    Direct3D::D3D11_SRV_DIMENSION_TEXTURE2D, Direct3D11::*, Dxgi::Common::*,
};

use crate::scene::{gpu::Shared, plan::LazyPass};

const COLOR: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
const DEPTH: DXGI_FORMAT = DXGI_FORMAT_D32_FLOAT;

fn desc(
    [width, height]: [u32; 2],
    format: DXGI_FORMAT,
    bind: D3D11_BIND_FLAG,
    samples: u32,
) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: samples,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        ..Default::default()
    }
}

fn texture(device: &ID3D11Device, desc: &D3D11_TEXTURE2D_DESC) -> Result<ID3D11Texture2D, String> {
    let mut texture = None;
    unsafe { device.CreateTexture2D(desc, None, Some(&mut texture)) }
        .map_err(|e| format!("CreateTexture2D(Kiri): {e}"))?;
    texture.ok_or_else(|| "no cat texture".into())
}

fn view(
    device: &ID3D11Device,
    texture: &ID3D11Texture2D,
    desc: Option<&D3D11_SHADER_RESOURCE_VIEW_DESC>,
) -> Result<ID3D11ShaderResourceView, String> {
    let mut view = None;
    unsafe {
        device.CreateShaderResourceView(texture, desc.map(std::ptr::from_ref), Some(&mut view))
    }
    .map_err(|e| format!("CreateShaderResourceView(Kiri): {e}"))?;
    view.ok_or_else(|| "no cat texture view".into())
}

pub(super) fn pigment(
    device: &ID3D11Device,
    pigment: &Pigment,
) -> Result<ID3D11ShaderResourceView, String> {
    let size = pigment.size.map(|n| n as u32);
    let mut desc = desc(
        size,
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
        D3D11_BIND_SHADER_RESOURCE,
        1,
    );
    desc.Usage = D3D11_USAGE_IMMUTABLE;
    desc.MipLevels = pigment.levels.len() as u32;
    let levels: Vec<_> = pigment
        .levels
        .iter()
        .enumerate()
        .map(|(i, bytes)| {
            let pitch = 4 * (size[0] >> i).max(1);
            assert_eq!(bytes.len(), (pitch * (size[1] >> i).max(1)) as usize);
            D3D11_SUBRESOURCE_DATA {
                pSysMem: bytes.as_ptr().cast(),
                SysMemPitch: pitch,
                ..Default::default()
            }
        })
        .collect();
    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, Some(levels.as_ptr()), Some(&mut texture)) }
        .map_err(|e| format!("CreateTexture2D(pigment): {e}"))?;
    view(device, &texture.ok_or("no pigment")?, None)
}

pub(super) struct Shadow {
    pub depth: ID3D11DepthStencilView,
    pub view: ID3D11ShaderResourceView,
}

impl Shadow {
    pub fn new(device: &ID3D11Device) -> Result<Self, String> {
        let desc = desc(
            [SHADE as u32; 2],
            DXGI_FORMAT_R32_TYPELESS,
            D3D11_BIND_DEPTH_STENCIL | D3D11_BIND_SHADER_RESOURCE,
            1,
        );
        let map = texture(device, &desc)?;
        let dsv = D3D11_DEPTH_STENCIL_VIEW_DESC {
            Format: DEPTH,
            ViewDimension: D3D11_DSV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        let mut depth = None;
        unsafe { device.CreateDepthStencilView(&map, Some(&dsv), Some(&mut depth)) }
            .map_err(|e| format!("CreateDepthStencilView(shadow): {e}"))?;
        let srv = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_FLOAT,
            ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                },
            },
        };
        Ok(Self {
            depth: depth.ok_or("no shadow depth")?,
            view: view(device, &map, Some(&srv))?,
        })
    }
}

struct Target {
    texture: ID3D11Texture2D,
    color: ID3D11RenderTargetView,
}

impl Target {
    fn new(device: &ID3D11Device, size: [u32; 2], samples: u32) -> Result<Self, String> {
        let mut bind = D3D11_BIND_RENDER_TARGET;
        if samples == 1 {
            bind |= D3D11_BIND_SHADER_RESOURCE;
        }
        let texture = texture(device, &desc(size, COLOR, bind, samples))?;
        let mut color = None;
        unsafe { device.CreateRenderTargetView(&texture, None, Some(&mut color)) }
            .map_err(|e| format!("CreateRenderTargetView(Kiri): {e}"))?;
        Ok(Self {
            texture,
            color: color.ok_or("no cat target")?,
        })
    }
}

pub(super) struct Picture {
    target: Target,
    pub view: ID3D11ShaderResourceView,
}

impl Picture {
    fn new(device: &ID3D11Device, density: f32) -> Result<Self, String> {
        let target = Target::new(device, pixels(density), 1)?;
        let view = view(device, &target.texture, None)?;
        Ok(Self { target, view })
    }

    #[cfg(test)]
    pub fn read(&self, shared: &Shared) -> (Vec<u8>, [usize; 2]) {
        use crate::scene::gpu::test_support::readback_bgra;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { self.target.texture.GetDesc(&mut desc) };
        let [w, h] = [desc.Width as usize, desc.Height as usize];
        desc.BindFlags = 0;
        desc.Usage = D3D11_USAGE_STAGING;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let staging = texture(&shared.device, &desc).unwrap();
        let bytes = readback_bgra(&shared.context, &self.target.texture, &staging, w, h);
        (bytes, [w, h])
    }

    #[cfg(test)]
    pub fn mark(&self, shared: &Shared) {
        unsafe {
            shared
                .context
                .ClearRenderTargetView(&self.target.color, &[1.; 4])
        };
    }
}

pub(super) struct Canvas {
    pub density: f32,
    samples: Option<Target>,
    depth: ID3D11DepthStencilView,
    pub picture: Picture,
    pub front: Option<Picture>,
}

impl Canvas {
    /// Without a graphics card each sample costs as much as a pixel, and a picture has four pixels for each one of
    /// the screen already.
    pub fn new(device: &ID3D11Device, density: f32, software: bool) -> Result<Self, String> {
        let size = pixels(density);
        let four = !software
            && [COLOR, DEPTH].into_iter().all(|format| {
                unsafe { device.CheckMultisampleQualityLevels(format, 4) }.is_ok_and(|n| n > 0)
            });
        let count = if four { 4 } else { 1 };
        let depth_texture = texture(device, &desc(size, DEPTH, D3D11_BIND_DEPTH_STENCIL, count))?;
        let mut depth = None;
        unsafe { device.CreateDepthStencilView(&depth_texture, None, Some(&mut depth)) }
            .map_err(|e| format!("CreateDepthStencilView(Kiri): {e}"))?;
        Ok(Self {
            density,
            samples: four.then(|| Target::new(device, size, count)).transpose()?,
            depth: depth.ok_or("no cat depth")?,
            picture: Picture::new(device, density)?,
            front: None,
        })
    }

    pub fn need_front(&mut self, device: &ID3D11Device) -> Result<(), String> {
        if self.front.is_none() {
            self.front = Some(Picture::new(device, self.density)?);
        }
        Ok(())
    }

    pub fn paint(&self, shared: &Shared, picture: &Picture, draw: impl FnOnce()) {
        let context = &shared.context;
        let target = self.samples.as_ref().unwrap_or(&picture.target);
        shared.set_screen([0, 0], pixels(self.density));
        unsafe {
            context.ClearRenderTargetView(&target.color, &[0.; 4]);
            context.ClearDepthStencilView(&self.depth, D3D11_CLEAR_DEPTH.0, 1., 0);
            context.OMSetRenderTargets(Some(&[Some(target.color.clone())]), &self.depth);
        }
        draw();
        unsafe {
            context.OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
            if let Some(samples) = &self.samples {
                context.ResolveSubresource(&picture.target.texture, 0, &samples.texture, 0, COLOR);
            }
        }
    }
}

struct Cover {
    index: usize,
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
}

/// The cover stores weighted arrival times and facets in all four channels.
#[derive(Default)]
pub(super) struct Covers {
    ring: [LazyPass<Cover>; 3],
    current: Option<usize>,
    next: usize,
}

impl Covers {
    pub fn current(&self) -> Option<&ID3D11ShaderResourceView> {
        Some(&self.ring[self.current?].as_ref()?.view)
    }

    pub fn select(&mut self, shared: &Shared, index: usize, bytes: &[u8]) {
        self.current = self
            .ring
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|s| s.index == index));
        if self.current.is_some() {
            return;
        }
        let size = FrameSet::SIZE.map(|n| n as u32);
        let Some(cover) = self.ring[self.next].get_or_init("cat snow", || {
            let texture = texture(
                &shared.device,
                &desc(size, COLOR, D3D11_BIND_SHADER_RESOURCE, 1),
            )?;
            let view = view(&shared.device, &texture, None)?;
            Ok(Cover {
                index,
                texture,
                view,
            })
        }) else {
            return;
        };
        let pitch = size[0] * 4;
        assert_eq!(bytes.len(), (pitch * size[1]) as usize);
        unsafe {
            shared.context.UpdateSubresource(
                &cover.texture,
                0,
                None,
                bytes.as_ptr().cast(),
                pitch,
                0,
            )
        };
        cover.index = index;
        self.current = Some(self.next);
        self.next = (self.next + 1) % self.ring.len();
    }
}
