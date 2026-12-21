//! A single shader-readable BGRA texture for the active capture set.
use effects_core::CatCoat;
use effects_render::cat::FrameSet;
use windows::Win32::Graphics::{
    Direct3D11::{
        D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
        ID3D11Device, ID3D11DeviceContext, ID3D11ShaderResourceView, ID3D11Texture2D,
    },
    Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
};

const WIDTH: usize = FrameSet::SIZE[0];
const HEIGHT: usize = FrameSet::SIZE[1];
const PITCH: usize = WIDTH * 4;
const BASE_ROWS: usize = 2 * HEIGHT / 3;

pub(super) struct CaptureTexture {
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    uploaded: Option<(CatCoat, usize, usize)>,
}

impl CaptureTexture {
    pub(super) fn new(device: &ID3D11Device) -> Result<Self, String> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: WIDTH as u32,
            Height: HEIGHT as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let mut texture = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }
            .map_err(|e| format!("CreateTexture2D(3D cat): {e}"))?;
        let texture = texture.ok_or("CreateTexture2D(3D cat) returned null")?;
        let mut srv = None;
        unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut srv)) }
            .map_err(|e| format!("CreateShaderResourceView(3D cat): {e}"))?;
        let srv = srv.ok_or("CreateShaderResourceView(3D cat) returned null")?;
        Ok(Self {
            texture,
            srv,
            uploaded: None,
        })
    }

    pub(super) fn frame(
        &mut self,
        context: &ID3D11DeviceContext,
        coat: CatCoat,
        index: usize,
        pixels: &[u8],
    ) -> Result<ID3D11ShaderResourceView, String> {
        let key = (coat, index, pixels.len());
        if self.uploaded != Some(key) {
            // The optional foreground occupies the final third. Never read it
            // from a two-layer capture, or rescale the shader's atlas coordinates.
            if pixels.len() != PITCH * BASE_ROWS && pixels.len() != PITCH * HEIGHT {
                return Err(format!("unexpected 3D cat frame size: {}", pixels.len()));
            }
            let region = D3D11_BOX {
                left: 0,
                top: 0,
                front: 0,
                right: WIDTH as u32,
                bottom: (pixels.len() / PITCH) as u32,
                back: 1,
            };
            // SAFETY: The source is exactly the packed BGRA8 rows in this box.
            // UpdateSubresource snapshots them before returning and orders the copy
            // after previous draws on the immediate context without a CPU fence.
            unsafe {
                context.UpdateSubresource(
                    &self.texture,
                    0,
                    Some(&region),
                    pixels.as_ptr().cast(),
                    PITCH as u32,
                    0,
                );
            }
            // Linear filtering at the mask edge can reach into the next band.
            // Clear that margin only on first use or when retiring the paws.
            if pixels.len() == PITCH * BASE_ROWS
                && self
                    .uploaded
                    .is_none_or(|(_, _, bytes)| bytes != pixels.len())
            {
                const BORDER: [u8; PITCH * 2] = [0; PITCH * 2];
                let border = D3D11_BOX {
                    top: region.bottom,
                    bottom: region.bottom + 2,
                    ..region
                };
                // SAFETY: BORDER contains two full rows starting at BASE_ROWS.
                unsafe {
                    context.UpdateSubresource(
                        &self.texture,
                        0,
                        Some(&border),
                        BORDER.as_ptr().cast(),
                        PITCH as u32,
                        0,
                    );
                }
            }
            self.uploaded = Some(key);
        }
        Ok(self.srv.clone())
    }
}
