//! Non-blocking premultiplied-alpha check of a presented swap-chain back buffer.
//!
//! When `stats::CHECK_SURFACE` is raised during measurement, copies the swap-chain back buffer
//! into a CPU-readable staging texture just before `Present` and maps it on a subsequent frame
//! with `D3D11_MAP_FLAG_DO_NOT_WAIT` (retrying on `DXGI_ERROR_WAS_STILL_DRAWING`), then publishes
//! `effects_render::premultiplied_check`'s `(translucent, over)` totals into `stats::SURFACE_CHECK`
//! and releases the staging texture.

use crate::gpu::{DeviceLoss, device_loss_from_reason, row_bytes};
use crate::overlay::{
    HRESULT_WAS_STILL_DRAWING, classify_overlay_device_loss, resolve_overlay_device_loss,
};

/// Runs `effects_render::premultiplied_check` over a `width` × `height` `B8G8R8A8_UNORM` image
/// stored with stride `row_pitch`, ignoring trailing row-padding bytes and allocating nothing.
pub fn premultiplied_check_bgra(
    mapped: &[u8],
    width: u32,
    height: u32,
    row_pitch: u32,
) -> Option<(u64, u64)> {
    let row_len = row_bytes(width, height, row_pitch)?;
    let pitch = row_pitch as usize;
    let rows = height as usize;
    let needed = (rows - 1).checked_mul(pitch)?.checked_add(row_len)?;
    if mapped.len() < needed {
        return None;
    }
    let (mut translucent, mut over) = (0u64, 0u64);
    for y in 0..rows {
        let start = y * pitch;
        let (t, o) = effects_render::premultiplied_check(&mapped[start..start + row_len]);
        translucent += t;
        over += o;
    }
    Some((translucent, over))
}

/// Classification of `ID3D11DeviceContext::Map(..., D3D11_MAP_FLAG_DO_NOT_WAIT)`'s HRESULT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapStatus {
    Mapped,
    StillDrawing,
    DeviceLost(DeviceLoss),
    Failed(i32),
}

pub const fn classify_map_hresult(hr: i32) -> MapStatus {
    if hr == 0 {
        MapStatus::Mapped
    } else if hr == HRESULT_WAS_STILL_DRAWING {
        MapStatus::StillDrawing
    } else if let Some(loss) = classify_overlay_device_loss(hr) {
        MapStatus::DeviceLost(loss)
    } else {
        MapStatus::Failed(hr)
    }
}

/// Classifies a staging `Map` HRESULT together with `ID3D11Device::GetDeviceRemovedReason`.
pub const fn classify_map_with_reason(hr: i32, reason_hr: i32) -> MapStatus {
    match classify_map_hresult(hr) {
        MapStatus::DeviceLost(_) | MapStatus::Failed(_) => {
            match resolve_overlay_device_loss(hr, device_loss_from_reason(reason_hr)) {
                Some(loss) => MapStatus::DeviceLost(loss),
                None => MapStatus::Failed(hr),
            }
        }
        other => other,
    }
}

/// Outcome of polling an in-flight staging texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapOutcome {
    Ready((u64, u64)),
    StillDrawing,
    DeviceLost(DeviceLoss),
    Failed,
}

/// Pure two-phase state machine (`Idle` -> `Pending` -> `Idle`) for non-blocking surface checks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SurfaceCheckMachine {
    pending: bool,
}

impl SurfaceCheckMachine {
    pub const fn new() -> Self {
        Self { pending: false }
    }

    pub const fn is_pending(&self) -> bool {
        self.pending
    }

    /// True only when idle and a check has been requested.
    pub const fn should_capture(&self, requested: bool) -> bool {
        !self.pending && requested
    }

    pub fn mark_pending(&mut self) {
        self.pending = true;
    }

    /// Polls a pending check without blocking. Keeps `Pending` on `StillDrawing` so the caller
    /// retries on the next frame, returns to `Idle` on completion or failure, and surfaces device
    /// loss as `Err`.
    pub fn poll(
        &mut self,
        try_map: impl FnOnce() -> MapOutcome,
    ) -> Result<Option<(u64, u64)>, DeviceLoss> {
        if !self.pending {
            return Ok(None);
        }
        match try_map() {
            MapOutcome::StillDrawing => Ok(None),
            MapOutcome::Ready(result) => {
                self.pending = false;
                Ok(Some(result))
            }
            MapOutcome::DeviceLost(loss) => {
                self.pending = false;
                Err(loss)
            }
            MapOutcome::Failed => {
                self.pending = false;
                Ok(None)
            }
        }
    }

    pub fn clear(&mut self) {
        self.pending = false;
    }
}

#[cfg(windows)]
mod sys {
    use std::sync::atomic::Ordering::Relaxed;

    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CPU_ACCESS_READ, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ,
        D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11DeviceContext,
        ID3D11Texture2D,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING;

    use super::{
        MapOutcome, MapStatus, SurfaceCheckMachine, classify_map_hresult, premultiplied_check_bgra,
    };
    use crate::gpu::{DeviceLoss, Gpu, row_bytes};
    use crate::overlay::{HRESULT_WAS_STILL_DRAWING, resolve_overlay_device_loss};
    use crate::stats::{CHECK_SURFACE, SURFACE_CHECK};

    const _: () = {
        assert!(HRESULT_WAS_STILL_DRAWING == DXGI_ERROR_WAS_STILL_DRAWING.0);
    };

    struct PendingCopy {
        staging: ID3D11Texture2D,
        width: u32,
        height: u32,
    }

    struct MapGuard<'a> {
        context: &'a ID3D11DeviceContext,
        staging: &'a ID3D11Texture2D,
    }

    impl Drop for MapGuard<'_> {
        fn drop(&mut self) {
            // SAFETY: Matches a preceding `Map` on subresource 0 of `self.staging`.
            unsafe { self.context.Unmap(self.staging, 0) };
        }
    }

    /// Render-thread helper that copies one swap-chain back buffer on demand and maps it on a
    /// later frame without waiting on the GPU.
    #[derive(Default)]
    pub struct SurfaceCheck {
        machine: SurfaceCheckMachine,
        pending: Option<PendingCopy>,
    }

    impl SurfaceCheck {
        pub const fn new() -> Self {
            Self {
                machine: SurfaceCheckMachine::new(),
                pending: None,
            }
        }

        pub const fn is_pending(&self) -> bool {
            self.machine.is_pending()
        }

        /// Releases any pending staging texture (for example before dropping `Gpu` on device loss).
        pub fn clear(&mut self) {
            self.pending = None;
            self.machine.clear();
        }

        /// Polls a pending staging copy with `D3D11_MAP_FLAG_DO_NOT_WAIT` without touching global
        /// `stats::SURFACE_CHECK`.
        pub fn poll(&mut self, gpu: &Gpu) -> Result<Option<(u64, u64)>, DeviceLoss> {
            if !self.machine.is_pending() {
                return Ok(None);
            }
            let Some(pending) = self.pending.as_ref() else {
                self.machine.clear();
                return Ok(None);
            };
            let result = self
                .machine
                .poll(|| try_map_staging(gpu, &pending.staging, pending.width, pending.height));
            if !self.machine.is_pending() {
                self.pending = None;
            }
            result
        }

        /// Polls a pending staging copy and publishes the result to `stats::SURFACE_CHECK`.
        pub fn poll_into_stats(&mut self, gpu: &Gpu) -> Result<Option<(u64, u64)>, DeviceLoss> {
            let Some(result) = self.poll(gpu)? else {
                return Ok(None);
            };
            *SURFACE_CHECK.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            Ok(Some(result))
        }

        /// Copies `source` into a newly created CPU-readable staging texture if no copy is already
        /// in flight. Returns `Ok(true)` when the copy was queued.
        pub fn capture(&mut self, gpu: &Gpu, source: &ID3D11Texture2D) -> Result<bool, DeviceLoss> {
            if !self.machine.should_capture(true) {
                return Ok(false);
            }
            let mut src_desc = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: `source` is a valid `ID3D11Texture2D`.
            unsafe { source.GetDesc(&mut src_desc) };
            if src_desc.Width == 0 || src_desc.Height == 0 {
                eprintln!("platform-win: surface check skipped empty texture");
                return Ok(false);
            }
            if src_desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM || src_desc.SampleDesc.Count != 1 {
                eprintln!(
                    "platform-win: surface check expected non-MSAA B8G8R8A8_UNORM, got format {} samples {}",
                    src_desc.Format.0, src_desc.SampleDesc.Count
                );
                return Ok(false);
            }
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: src_desc.Width,
                Height: src_desc.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging = None;
            // SAFETY: `staging_desc` is a valid staging texture descriptor.
            if let Err(err) = unsafe {
                gpu.device()
                    .CreateTexture2D(&staging_desc, None, Some(&mut staging))
            } {
                if let Some(loss) = resolve_overlay_device_loss(err.code().0, gpu.device_loss()) {
                    eprintln!(
                        "platform-win: surface check CreateTexture2D(staging) reported device loss: {loss}"
                    );
                    return Err(loss);
                }
                eprintln!("platform-win: surface check CreateTexture2D(staging) failed: {err}");
                return Ok(false);
            }
            let Some(staging) = staging else {
                eprintln!("platform-win: surface check CreateTexture2D(staging) returned null");
                return Ok(false);
            };
            // SAFETY: `staging` and `source` have identical dimensions, format and sample count on
            // the same device.
            unsafe { gpu.context().CopyResource(&staging, source) };
            self.pending = Some(PendingCopy {
                staging,
                width: src_desc.Width,
                height: src_desc.Height,
            });
            self.machine.mark_pending();
            Ok(true)
        }

        /// Called on the render thread just before `Frame::present()`.
        ///
        /// Finishes any earlier staging copy without waiting, and when `stats::CHECK_SURFACE` is
        /// set, queues a fresh staging copy of `back_buffer` to be mapped on a later frame. Costs
        /// one relaxed atomic load when idle and no check is requested.
        pub fn before_present(
            &mut self,
            gpu: &Gpu,
            back_buffer: &ID3D11Texture2D,
        ) -> Result<Option<(u64, u64)>, DeviceLoss> {
            let completed = if self.machine.is_pending() {
                self.poll_into_stats(gpu)?
            } else {
                None
            };
            if !self.machine.is_pending()
                && CHECK_SURFACE.load(Relaxed)
                && CHECK_SURFACE.swap(false, Relaxed)
            {
                let _ = self.capture(gpu, back_buffer)?;
            }
            Ok(completed)
        }
    }

    fn try_map_staging(
        gpu: &Gpu,
        staging: &ID3D11Texture2D,
        width: u32,
        height: u32,
    ) -> MapOutcome {
        let context = gpu.context();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `staging` is a CPU-readable staging texture on `context`'s device.
        let res = unsafe {
            context.Map(
                staging,
                0,
                D3D11_MAP_READ,
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                Some(&mut mapped),
            )
        };
        let hr = match res {
            Ok(()) => 0,
            Err(err) => err.code().0,
        };
        let status = match classify_map_hresult(hr) {
            MapStatus::DeviceLost(_) | MapStatus::Failed(_) => {
                match resolve_overlay_device_loss(hr, gpu.device_loss()) {
                    Some(loss) => MapStatus::DeviceLost(loss),
                    None => MapStatus::Failed(hr),
                }
            }
            other => other,
        };
        match status {
            MapStatus::StillDrawing => MapOutcome::StillDrawing,
            MapStatus::DeviceLost(loss) => {
                eprintln!("platform-win: surface check staging Map reported device loss: {loss}");
                MapOutcome::DeviceLost(loss)
            }
            MapStatus::Failed(code) => {
                eprintln!(
                    "platform-win: surface check staging Map failed: 0x{:08X}",
                    code as u32
                );
                MapOutcome::Failed
            }
            MapStatus::Mapped => {
                let _unmap = MapGuard { context, staging };
                if mapped.pData.is_null() {
                    eprintln!("platform-win: surface check staging Map returned null pointer");
                    return MapOutcome::Failed;
                }
                let Some(row_len) = row_bytes(width, height, mapped.RowPitch) else {
                    eprintln!(
                        "platform-win: surface check invalid row pitch {} for {}x{}",
                        mapped.RowPitch, width, height
                    );
                    return MapOutcome::Failed;
                };
                let total = (height as usize - 1) * mapped.RowPitch as usize + row_len;
                // SAFETY: `Map` succeeded for subresource 0 (`height` rows at stride `RowPitch`),
                // `row_bytes` checked `total <= isize::MAX`, and `_unmap` keeps the map alive.
                let slice = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), total) };
                match premultiplied_check_bgra(slice, width, height, mapped.RowPitch) {
                    Some(counts) => MapOutcome::Ready(counts),
                    None => MapOutcome::Failed,
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use std::time::Duration;

        use super::*;
        use crate::overlay::SurfaceSize;
        use crate::overlay::surface::test_support::{
            open_warp_composition_swap_chain, open_warp_gpu_for_composition,
        };

        #[test]
        fn warp_surface_check_copies_back_buffer_and_reads_back_without_blocking() {
            let Some(gpu) = open_warp_gpu_for_composition() else {
                return;
            };
            let size = SurfaceSize::new(32, 16).unwrap();
            let Some(mut chain) = open_warp_composition_swap_chain(&gpu, size) else {
                return;
            };
            let mut check = SurfaceCheck::new();

            let frame = chain.begin(&gpu).expect("begin").expect("frame available");
            // Premultiplied translucent clear: [r, g, b, a] = [96, 64, 32, 128] / 255.
            let clear = [96.0 / 255.0, 64.0 / 255.0, 32.0 / 255.0, 128.0 / 255.0];
            unsafe { gpu.context().ClearRenderTargetView(frame.rtv(), &clear) };
            assert!(check.capture(&gpu, frame.back_buffer()).expect("capture"));
            assert!(check.is_pending());
            let _ = frame.present().expect("present");
            unsafe { gpu.context().Flush() };

            let mut result = None;
            for _ in 0..500 {
                if let Some(counts) = check.poll(&gpu).expect("poll") {
                    result = Some(counts);
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(result, Some((u64::from(size.width * size.height), 0)));
            assert!(!check.is_pending());
        }
    }
}

#[cfg(windows)]
pub use sys::SurfaceCheck;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::{HRESULT_DEVICE_HUNG, HRESULT_DEVICE_REMOVED, HRESULT_DEVICE_RESET};
    use crate::overlay::HRESULT_D3DDDI_DEVICE_REMOVED;

    #[test]
    fn premultiplied_check_bgra_ignores_row_pitch_padding_and_detects_over_alpha() {
        // 3x2 BGRA image (12 active bytes per row) with 20-byte row pitch (8 bytes of poison
        // padding per row that would falsely report colour > alpha if ever scanned).
        let poison = [255, 255, 255, 1];
        let mut buf = Vec::new();
        // Row 0: transparent (a=0), valid translucent (a=128), over-alpha (b=200 > a=128)
        buf.extend_from_slice(&[255, 255, 255, 0]);
        buf.extend_from_slice(&[32, 64, 96, 128]);
        buf.extend_from_slice(&[200, 10, 20, 128]);
        buf.extend_from_slice(&poison);
        buf.extend_from_slice(&poison);
        // Row 1 (no trailing padding after active bytes — tests exact `(h - 1) * pitch + row_len`):
        // opaque (a=255), valid translucent (a=200), over-alpha (r=201 > a=200)
        buf.extend_from_slice(&[255, 255, 255, 255]);
        buf.extend_from_slice(&[200, 199, 100, 200]);
        buf.extend_from_slice(&[0, 0, 201, 200]);

        assert_eq!(premultiplied_check_bgra(&buf, 3, 2, 20), Some((4, 2)));
        // Tight row pitch (12 bytes) without padding.
        let tight: Vec<u8> = buf[..12].iter().chain(&buf[20..32]).copied().collect();
        assert_eq!(premultiplied_check_bgra(&tight, 3, 2, 12), Some((4, 2)));
    }

    #[test]
    fn premultiplied_check_bgra_rejects_short_buffers_bad_pitch_and_empty_sizes() {
        assert_eq!(premultiplied_check_bgra(&[0; 32], 0, 2, 16), None);
        assert_eq!(premultiplied_check_bgra(&[0; 32], 2, 0, 16), None);
        assert_eq!(premultiplied_check_bgra(&[0; 32], 3, 2, 8), None); // pitch < width * 4
        assert_eq!(premultiplied_check_bgra(&[0; 31], 3, 2, 20), None); // 1 byte short of 32
        assert_eq!(premultiplied_check_bgra(&[0; 16], u32::MAX, 2, 16), None);
    }

    #[test]
    fn surface_check_machine_retries_on_still_drawing_and_resets_on_completion_or_error() {
        assert_eq!(classify_map_hresult(0), MapStatus::Mapped);
        assert_eq!(
            classify_map_hresult(HRESULT_WAS_STILL_DRAWING),
            MapStatus::StillDrawing
        );
        assert_eq!(
            classify_map_hresult(HRESULT_DEVICE_REMOVED),
            MapStatus::DeviceLost(DeviceLoss::Removed)
        );
        assert_eq!(
            classify_map_hresult(HRESULT_DEVICE_RESET),
            MapStatus::DeviceLost(DeviceLoss::Reset)
        );
        assert_eq!(
            classify_map_hresult(HRESULT_D3DDDI_DEVICE_REMOVED),
            MapStatus::DeviceLost(DeviceLoss::Other(HRESULT_D3DDDI_DEVICE_REMOVED))
        );
        let oom = 0x8007_000E_u32 as i32;
        assert_eq!(classify_map_hresult(oom), MapStatus::Failed(oom));

        // Failed `Map` consults `GetDeviceRemovedReason`; `S_OK` and `StillDrawing` do not.
        assert_eq!(
            classify_map_with_reason(HRESULT_DEVICE_REMOVED, HRESULT_DEVICE_HUNG),
            MapStatus::DeviceLost(DeviceLoss::Hung)
        );
        assert_eq!(
            classify_map_with_reason(oom, HRESULT_DEVICE_REMOVED),
            MapStatus::DeviceLost(DeviceLoss::Removed)
        );
        assert_eq!(classify_map_with_reason(oom, 0), MapStatus::Failed(oom));
        assert_eq!(
            classify_map_with_reason(0, HRESULT_DEVICE_REMOVED),
            MapStatus::Mapped
        );
        assert_eq!(
            classify_map_with_reason(HRESULT_WAS_STILL_DRAWING, HRESULT_DEVICE_REMOVED),
            MapStatus::StillDrawing
        );

        let mut m = SurfaceCheckMachine::new();
        assert!(!m.is_pending());
        assert!(!m.should_capture(false));
        assert!(m.should_capture(true));
        // Polling while idle never invokes the callback.
        assert_eq!(m.poll(|| panic!("polled while idle")), Ok(None));

        // Queue a copy.
        m.mark_pending();
        assert!(m.is_pending());
        assert!(!m.should_capture(true));

        // First poll: GPU still drawing -> stay pending and retry next frame.
        assert_eq!(m.poll(|| MapOutcome::StillDrawing), Ok(None));
        assert!(m.is_pending());

        // Second poll: Ready -> return counts and become idle.
        assert_eq!(m.poll(|| MapOutcome::Ready((512, 0))), Ok(Some((512, 0))));
        assert!(!m.is_pending());
        assert!(m.should_capture(true));

        // Device loss releases the pending state and surfaces `Err(DeviceLoss)`.
        m.mark_pending();
        assert_eq!(
            m.poll(|| MapOutcome::DeviceLost(DeviceLoss::Removed)),
            Err(DeviceLoss::Removed)
        );
        assert!(!m.is_pending());

        // Non-device-loss failure also releases the pending state so later requests are not stuck.
        m.mark_pending();
        assert_eq!(m.poll(|| MapOutcome::Failed), Ok(None));
        assert!(!m.is_pending());

        // Explicit clear drops pending state (e.g. device loss).
        m.mark_pending();
        m.clear();
        assert!(!m.is_pending());
    }
}
