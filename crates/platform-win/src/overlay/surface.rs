//! DirectComposition visual target and flip-discard composition swap chain.
//!
//! Presentation choices:
//! - `BUFFER_COUNT = 3` (`DXGI_SWAP_EFFECT_FLIP_DISCARD`): one buffer on screen, one DWM may still
//!   be reading across mismatched multi-monitor refresh rates or desktop capture, and one free to
//!   draw into (matching `platform-mac`'s 3-IOSurface ring) without retaining previous frame
//!   contents between flips.
//! - `MAX_FRAME_LATENCY = 2` with `DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT`: matches
//!   the 3-buffer ring so transient DWM/GPU jitter is absorbed cleanly, while `begin_with_wake`
//!   allows a bounded 2 ms wait preemptible by the control wake event instead of discarding an
//!   entire frame tick if DWM is fractions of a millisecond from signaling.
//! - `Present(0, 0)`: DirectComposition always composites tear-free on vblank and `Clock` is
//!   phase-locked to DWM vblanks, avoiding FIFO sync-interval queue stalls while `Flags = 0`
//!   avoids driver-specific `DXGI_PRESENT_DO_NOT_WAIT` quirks.
//! - Cached back-buffer `(ID3D11Texture2D, ID3D11RenderTargetView)`: acquired once on creation and
//!   after `ResizeBuffers` (dropped before `ResizeBuffers`), eliminating per-frame `GetBuffer(0)`
//!   and `CreateRenderTargetView` allocations.

use std::cell::Cell;
use std::marker::PhantomData;

use windows::Win32::Foundation::{
    CloseHandle, DXGI_STATUS_OCCLUDED, HANDLE, HWND, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::DirectComposition::{
    IDCompositionEffect, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_WAS_STILL_DRAWING, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory2, IDXGISwapChain2,
};
use windows::Win32::System::Threading::{WaitForMultipleObjects, WaitForSingleObject};
use windows::core::{HRESULT, Interface};

use super::window::OverlayWindow;
use super::{
    BUFFER_COUNT, BeginAction, Error, Fade, HRESULT_STATUS_OCCLUDED, HRESULT_WAS_STILL_DRAWING,
    LatencyGate, MAX_FRAME_LATENCY, PixelRect, PresentOutcome, PresentStatus, SYNC_INTERVAL,
    SurfaceSize, classify_overlay_device_loss, classify_present_hresult, needs_resize,
    resolve_overlay_device_loss,
};
use crate::gpu::{DCompDevice, Gpu};

const _: () = {
    assert!(HRESULT_STATUS_OCCLUDED == DXGI_STATUS_OCCLUDED.0);
    assert!(HRESULT_WAS_STILL_DRAWING == DXGI_ERROR_WAS_STILL_DRAWING.0);
};

struct OwnedWaitable(HANDLE);

// SAFETY: The DXGI frame-latency waitable object is a Win32 kernel semaphore handle valid from
// any thread and closed once on drop.
unsafe impl Send for OwnedWaitable {}

impl Drop for OwnedWaitable {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct RawTarget(IDCompositionTarget);
struct RawVisual(IDCompositionVisual);

// SAFETY: Microsoft documents all DirectComposition objects as thread-safe; all mutations and
// `Commit` calls are serialized through the shared `DCompDevice`.
unsafe impl Send for RawTarget {}
unsafe impl Send for RawVisual {}

/// Bounded timeout (ms) when waiting for DXGI to retire a back buffer before skipping a tick.
const WAITABLE_TIMEOUT_MS: u32 = 2;

struct CachedBackBuffer {
    // Drop the RTV before the underlying texture.
    rtv: ID3D11RenderTargetView,
    texture: ID3D11Texture2D,
}

/// Windowless `B8G8R8A8_UNORM` premultiplied flip-discard swap chain with a frame-latency
/// waitable object and cached back-buffer RTV.
pub struct CompositionSwapChain {
    // Drop cached back-buffer references before the swap chain itself.
    back_buffer: Option<CachedBackBuffer>,
    swap_chain: IDXGISwapChain2,
    waitable: OwnedWaitable,
    size: SurfaceSize,
    gate: LatencyGate,
    _not_sync: PhantomData<Cell<()>>,
}

impl CompositionSwapChain {
    /// Creates a composition swap chain sized to `size` physical pixels with
    /// `MaxFrameLatency = MAX_FRAME_LATENCY`.
    pub fn new(
        factory: &IDXGIFactory2,
        device: &ID3D11Device,
        size: SurfaceSize,
    ) -> Result<Self, Error> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.width,
            Height: size.height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFER_COUNT,
            // `CreateSwapChainForComposition` only accepts `DXGI_SCALING_STRETCH`.
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
        };
        let swap_chain1 = unsafe { factory.CreateSwapChainForComposition(device, &desc, None) }
            .map_err(|err| map_dxgi_error("CreateSwapChainForComposition", err, None))?;
        let swap_chain: IDXGISwapChain2 = swap_chain1
            .cast()
            .map_err(|err| map_dxgi_error("cast IDXGISwapChain2", err, None))?;
        unsafe { swap_chain.SetMaximumFrameLatency(MAX_FRAME_LATENCY) }
            .map_err(|err| map_dxgi_error("SetMaximumFrameLatency", err, None))?;
        let waitable = unsafe { swap_chain.GetFrameLatencyWaitableObject() };
        if waitable.is_invalid() {
            eprintln!("GetFrameLatencyWaitableObject returned an invalid handle.");
            return Err(Error::InvalidConfig(
                "swap chain returned an invalid latency waitable handle",
            ));
        }
        let waitable = OwnedWaitable(waitable);
        let back_buffer = create_back_buffer(&swap_chain, device, None)?;
        Ok(Self {
            back_buffer: Some(back_buffer),
            swap_chain,
            waitable,
            size,
            gate: LatencyGate::new(),
            _not_sync: PhantomData,
        })
    }

    pub fn size(&self) -> SurfaceSize {
        self.size
    }

    pub fn is_hidden(&self) -> bool {
        self.gate.is_hidden()
    }

    pub(super) fn raw(&self) -> &IDXGISwapChain2 {
        &self.swap_chain
    }

    /// Acquires the cached back buffer for rendering if the overlay is visible and a latency slot
    /// is available within [`WAITABLE_TIMEOUT_MS`]. Call on the render thread.
    pub fn begin<'a>(&'a mut self, gpu: &'a Gpu) -> Result<Option<Frame<'a>>, Error> {
        self.begin_inner(gpu, None)
    }

    /// Like [`Self::begin`], but makes the bounded latency wait immediately preemptible by `wake`
    /// so pause and shutdown signals never wait on DWM. Call on the render thread.
    pub fn begin_with_wake<'a>(
        &'a mut self,
        gpu: &'a Gpu,
        wake: HANDLE,
    ) -> Result<Option<Frame<'a>>, Error> {
        self.begin_inner(gpu, Some(wake))
    }

    fn begin_inner<'a>(
        &'a mut self,
        gpu: &'a Gpu,
        wake: Option<HANDLE>,
    ) -> Result<Option<Frame<'a>>, Error> {
        match self.gate.begin_action() {
            BeginAction::SkipPaused => return Ok(None),
            BeginAction::ReuseHeldToken => {}
            BeginAction::PollWaitable => {
                // Fast path: acquire immediately when DXGI already has a free slot, without
                // letting a coalesced wake signal drop a ready frame.
                let fast = unsafe { WaitForSingleObject(self.waitable.0, 0) };
                if fast == WAIT_OBJECT_0 {
                    self.gate.note_wait_acquired();
                } else if fast == WAIT_TIMEOUT {
                    if let Some(wake_handle) = wake {
                        let handles = [wake_handle, self.waitable.0];
                        let status =
                            unsafe { WaitForMultipleObjects(&handles, false, WAITABLE_TIMEOUT_MS) };
                        if status == WAIT_OBJECT_0 || status == WAIT_TIMEOUT {
                            return Ok(None);
                        }
                        if status.0 != WAIT_OBJECT_0.0 + 1 {
                            eprintln!(
                                "WaitForMultipleObjects(wake, latency waitable, {WAITABLE_TIMEOUT_MS}) failed with status {}",
                                status.0
                            );
                            return Err(Error::Waitable(status.0));
                        }
                        self.gate.note_wait_acquired();
                    } else {
                        let status =
                            unsafe { WaitForSingleObject(self.waitable.0, WAITABLE_TIMEOUT_MS) };
                        if status == WAIT_TIMEOUT {
                            return Ok(None);
                        }
                        if status != WAIT_OBJECT_0 {
                            eprintln!(
                                "WaitForSingleObject(latency waitable, {WAITABLE_TIMEOUT_MS}) failed with status {}",
                                status.0
                            );
                            return Err(Error::Waitable(status.0));
                        }
                        self.gate.note_wait_acquired();
                    }
                } else {
                    eprintln!(
                        "WaitForSingleObject(latency waitable, 0) failed with status {}",
                        fast.0
                    );
                    return Err(Error::Waitable(fast.0));
                }
            }
        }

        if self.back_buffer.is_none() {
            self.back_buffer = Some(create_back_buffer(
                &self.swap_chain,
                gpu.device(),
                Some(gpu),
            )?);
        }

        Ok(Some(Frame {
            swap_chain: self,
            gpu,
            presented: false,
        }))
    }

    /// Resizes the swap chain buffers to `width_px` × `height_px` physical pixels.
    ///
    /// Returns `Ok(false)` if the size is unchanged. Releases the cached back-buffer texture and
    /// RTV and clears/flushes the immediate context before `ResizeBuffers` so DXGI sees zero
    /// outstanding buffer references, then re-caches the resized back buffer. Call on the render
    /// thread.
    pub fn resize(&mut self, gpu: &Gpu, width_px: u32, height_px: u32) -> Result<bool, Error> {
        let next = SurfaceSize::new(width_px, height_px).ok_or(Error::InvalidConfig(
            "overlay resize dimensions must be in 1..=16384 pixels",
        ))?;
        if !needs_resize(self.size, next) {
            return Ok(false);
        }
        // Drop cached back-buffer texture and RTV before ResizeBuffers so DXGI never returns
        // DXGI_ERROR_INVALID_CALL, then clear/flush deferred immediate-context references.
        self.back_buffer = None;
        unsafe {
            gpu.context().ClearState();
            gpu.context().Flush();
            self.swap_chain.ResizeBuffers(
                BUFFER_COUNT,
                next.width,
                next.height,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
            )
        }
        .map_err(|err| map_dxgi_error("IDXGISwapChain::ResizeBuffers", err, Some(gpu)))?;
        self.size = next;
        self.back_buffer = Some(create_back_buffer(
            &self.swap_chain,
            gpu.device(),
            Some(gpu),
        )?);
        Ok(true)
    }

    fn present_raw(&mut self, gpu: &Gpu) -> Result<PresentStatus, Error> {
        let hr: HRESULT = unsafe { self.swap_chain.Present(SYNC_INTERVAL, DXGI_PRESENT(0)) };
        let outcome = match classify_present_hresult(hr.0) {
            PresentOutcome::DeviceLost(_) | PresentOutcome::Failed(_) => {
                match resolve_overlay_device_loss(hr.0, gpu.device_loss()) {
                    Some(loss) => PresentOutcome::DeviceLost(loss),
                    None => PresentOutcome::Failed(hr.0),
                }
            }
            other => other,
        };
        if outcome.consumes_latency_token() {
            self.gate.note_presented();
        }
        let result = match outcome {
            PresentOutcome::Presented => Ok(PresentStatus::Presented),
            PresentOutcome::Occluded => Ok(PresentStatus::Occluded),
            PresentOutcome::Busy => Ok(PresentStatus::Busy),
            PresentOutcome::DeviceLost(loss) => {
                self.gate.note_presented();
                eprintln!("Swap chain Present reported device loss: {loss}");
                Err(Error::DeviceLost(loss))
            }
            PresentOutcome::Failed(code) => {
                let err = windows::core::Error::from_hresult(HRESULT(code));
                eprintln!("IDXGISwapChain::Present failed: {err}");
                Err(Error::Dxgi(err))
            }
        };
        gpu.poll_debug_messages();
        result
    }
}

/// An acquired swap-chain back buffer for a single frame on the render thread.
///
/// Dropping `Frame` without calling [`Frame::present`] cancels the frame without presenting and
/// retains the consumed latency semaphore token so the next [`CompositionSwapChain::begin`] does
/// not deadlock. Do not clone [`Frame::rtv`] or [`Frame::back_buffer`] past the lifetime of
/// `Frame`, or `ResizeBuffers` will fail.
pub struct Frame<'a> {
    swap_chain: &'a mut CompositionSwapChain,
    gpu: &'a Gpu,
    presented: bool,
}

impl Frame<'_> {
    pub fn rtv(&self) -> &ID3D11RenderTargetView {
        &self
            .swap_chain
            .back_buffer
            .as_ref()
            .expect("cached back buffer present while Frame is live")
            .rtv
    }

    pub fn back_buffer(&self) -> &ID3D11Texture2D {
        &self
            .swap_chain
            .back_buffer
            .as_ref()
            .expect("cached back buffer present while Frame is live")
            .texture
    }

    pub fn size(&self) -> SurfaceSize {
        self.swap_chain.size
    }

    /// Presents the back buffer to DirectComposition.
    pub fn present(mut self) -> Result<PresentStatus, Error> {
        self.presented = true;
        self.swap_chain.present_raw(self.gpu)
    }
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        // Ensure the immediate context never keeps the back buffer bound in OM state after `Frame`
        // ends, whether presented or cancelled.
        unsafe { self.gpu.context().OMSetRenderTargets(None, None) };
        if !self.presented {
            self.gpu.poll_debug_messages();
        }
    }
}

/// Render-thread presentation surface: DirectComposition target/visual bound to one monitor's
/// `HWND` and its [`CompositionSwapChain`].
pub struct Surface {
    // Drop order: visual -> target -> swap chain -> dcomp device.
    visual: RawVisual,
    target: RawTarget,
    swap_chain: CompositionSwapChain,
    dcomp: DCompDevice,
    fade: Option<Fade>,
    _not_sync: PhantomData<Cell<()>>,
}

impl Surface {
    /// Binds a UI-owned window on the thread that owns the immediate context.
    pub fn new(gpu: &Gpu, hwnd: HWND, size: SurfaceSize) -> Result<Self, Error> {
        let swap_chain = CompositionSwapChain::new(gpu.factory(), gpu.device(), size)?;
        let (target, visual) = gpu
            .dcomp()
            .with(|dcomp| -> windows::core::Result<_> {
                let target = unsafe { dcomp.CreateTargetForHwnd(hwnd, true) }?;
                let visual = unsafe { dcomp.CreateVisual() }?;
                unsafe {
                    target.SetRoot(&visual)?;
                    visual.SetContent(swap_chain.raw())?;
                    dcomp.Commit()?;
                }
                Ok((target, visual))
            })
            .map_err(|err| map_dcomp_error("DirectComposition target setup", err))?;

        Ok(Self {
            visual: RawVisual(visual),
            target: RawTarget(target),
            swap_chain,
            dcomp: gpu.dcomp().clone(),
            fade: None,
            _not_sync: PhantomData,
        })
    }

    pub fn size(&self) -> SurfaceSize {
        self.swap_chain.size()
    }

    pub fn is_hidden(&self) -> bool {
        self.swap_chain.is_hidden()
    }

    /// Per-frame acquisition on the render thread. Returns `Ok(None)` when paused or when no
    /// latency slot becomes free within the bounded wait.
    pub fn begin<'a>(&'a mut self, gpu: &'a Gpu) -> Result<Option<Frame<'a>>, Error> {
        self.swap_chain.begin(gpu)
    }

    /// Like [`Self::begin`], preempting the bounded latency wait immediately if `wake` signals.
    pub fn begin_with_wake<'a>(
        &'a mut self,
        gpu: &'a Gpu,
        wake: HANDLE,
    ) -> Result<Option<Frame<'a>>, Error> {
        self.swap_chain.begin_with_wake(gpu, wake)
    }

    /// Resizes the swap chain in physical pixels on the render thread.
    pub fn resize(&mut self, gpu: &Gpu, width_px: u32, height_px: u32) -> Result<bool, Error> {
        self.swap_chain.resize(gpu, width_px, height_px)
    }

    /// Hides the overlay without submitting GPU work or presenting a frame by clearing the visual's
    /// content and committing DirectComposition. Subsequent [`Self::begin`] calls return `Ok(None)`
    /// until [`Self::show`] is called.
    pub fn hide(&mut self) -> Result<(), Error> {
        if self.swap_chain.gate.is_hidden() {
            return Ok(());
        }
        self.dcomp
            .with(|dcomp| unsafe {
                self.visual.0.SetContent(None)?;
                dcomp.Commit()
            })
            .map_err(|err| map_dcomp_error("DirectComposition hide", err))?;
        self.swap_chain.gate.note_hide();
        Ok(())
    }

    /// Fades the overlay out. It can go on presenting frames meanwhile.
    pub fn fade_out(&mut self, now_ns: u64) -> Result<(), Error> {
        let fade = self.fade_to(0.0, now_ns);
        self.attach(fade)?;
        self.put_up(Some(fade))
    }

    /// Brings the overlay back after [`Self::hide`] or [`Self::fade_out`]. Call it before every
    /// frame, so that the effect goes once the fade is over: the compositor has to blend an
    /// overlay with an effect by itself.
    pub fn show(&mut self, now_ns: u64) -> Result<(), Error> {
        let shown = !self.is_hidden();
        match self.fade {
            None if shown => Ok(()),
            Some(fade) if shown && fade.to == 1.0 => {
                if fade.is_over(now_ns) {
                    self.put_up(None)?;
                }
                Ok(())
            }
            _ => {
                let fade = self.fade_to(1.0, now_ns);
                match self.attach(fade) {
                    Ok(()) => self.put_up(Some(fade)),
                    Err(err) if err.device_loss().is_some() => Err(err),
                    Err(err) => {
                        eprintln!("The overlay comes back without a fade: {err}");
                        self.put_up(None)
                    }
                }
            }
        }
    }

    fn fade_to(&self, to: f32, now_ns: u64) -> Fade {
        let from = if self.is_hidden() {
            0.0
        } else {
            self.fade.map_or(1.0, |fade| fade.opacity(now_ns))
        };
        Fade {
            from,
            to,
            start_ns: now_ns,
        }
    }

    /// Gives the overlay the effect that runs the fade once it is put up.
    fn attach(&self, Fade { from, to, .. }: Fade) -> Result<(), Error> {
        self.dcomp
            .with(|dcomp| unsafe {
                let animation = dcomp.CreateAnimation()?;
                animation.AddCubic(0.0, from, (to - from) / Fade::SECONDS, 0.0, 0.0)?;
                animation.End(Fade::SECONDS.into(), to)?;
                let effect = dcomp.CreateEffectGroup()?;
                effect.SetOpacity(&animation)?;
                self.visual.0.SetEffect(&effect)
            })
            .map_err(|err| map_dcomp_error("DirectComposition fade", err))
    }

    /// Shows the overlay, with the fade that is attached or without one.
    fn put_up(&mut self, fade: Option<Fade>) -> Result<(), Error> {
        self.dcomp
            .with(|dcomp| unsafe {
                if fade.is_none() {
                    self.visual.0.SetEffect(None::<&IDCompositionEffect>)?;
                }
                self.visual.0.SetContent(self.swap_chain.raw())?;
                dcomp.Commit()
            })
            .map_err(|err| map_dcomp_error("DirectComposition show", err))?;
        self.swap_chain.gate.note_show();
        self.fade = fade;
        Ok(())
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        let _ = self.dcomp.with(|dcomp| unsafe {
            let _ = self.visual.0.SetContent(None);
            let _ = self.target.0.SetRoot(None);
            dcomp.Commit()
        });
    }
}

/// Convenience wrapper for single-threaded callers that own both the window and the GPU.
pub struct Overlay {
    // Drop `surface` before `window` so DirectComposition detaches before `DestroyWindow`.
    surface: Surface,
    window: OverlayWindow,
}

impl Overlay {
    /// Creates a visible click-through overlay covering `rect_px` on the UI thread.
    pub fn new(gpu: &Gpu, rect_px: PixelRect) -> Result<Self, Error> {
        let window = OverlayWindow::new(rect_px)?;
        let surface = Surface::new(gpu, window.hwnd(), rect_px.size())?;
        Ok(Self { surface, window })
    }

    /// Creates a hidden overlay (window never shown), for tests.
    pub fn new_hidden(gpu: &Gpu, rect_px: PixelRect) -> Result<Self, Error> {
        let window = OverlayWindow::new_hidden(rect_px)?;
        let surface = Surface::new(gpu, window.hwnd(), rect_px.size())?;
        Ok(Self { surface, window })
    }

    /// Splits the overlay into its UI-thread window handle and render-thread presentation surface.
    pub fn split(self) -> (OverlayWindow, Surface) {
        (self.window, self.surface)
    }

    pub fn hwnd(&self) -> HWND {
        self.window.hwnd()
    }

    pub fn rect(&self) -> PixelRect {
        self.window.rect()
    }

    pub fn size(&self) -> SurfaceSize {
        self.surface.size()
    }

    pub fn is_hidden(&self) -> bool {
        self.surface.is_hidden()
    }

    /// Moves/resizes the Win32 window in physical pixels. Must be called on the UI thread.
    pub fn move_to(&mut self, rect_px: PixelRect) -> Result<(), Error> {
        self.window.move_to(rect_px)
    }

    /// Resizes the swap chain buffers in physical pixels. Must be called on the render thread.
    pub fn resize(&mut self, gpu: &Gpu, width_px: u32, height_px: u32) -> Result<bool, Error> {
        self.surface.resize(gpu, width_px, height_px)
    }

    /// Non-blocking per-frame back-buffer acquisition. Must be called on the render thread.
    pub fn begin<'a>(&'a mut self, gpu: &'a Gpu) -> Result<Option<Frame<'a>>, Error> {
        self.surface.begin(gpu)
    }

    /// Hides the overlay without GPU work or a present.
    pub fn hide(&mut self) -> Result<(), Error> {
        self.surface.hide()
    }

    /// Shows the overlay again after [`Self::hide`].
    pub fn show(&mut self, now_ns: u64) -> Result<(), Error> {
        self.surface.show(now_ns)
    }
}

fn create_back_buffer(
    swap_chain: &IDXGISwapChain2,
    device: &ID3D11Device,
    gpu: Option<&Gpu>,
) -> Result<CachedBackBuffer, Error> {
    let texture: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0) }
        .map_err(|err| map_dxgi_error("IDXGISwapChain::GetBuffer(0)", err, gpu))?;
    let mut rtv: Option<ID3D11RenderTargetView> = None;
    unsafe { device.CreateRenderTargetView(&texture, None, Some(&mut rtv)) }
        .map_err(|err| map_dxgi_error("CreateRenderTargetView(back buffer)", err, gpu))?;
    let rtv = rtv.ok_or(Error::InvalidConfig(
        "CreateRenderTargetView returned a null render target view",
    ))?;
    Ok(CachedBackBuffer { rtv, texture })
}

fn map_dxgi_error(op: &str, err: windows::core::Error, gpu: Option<&Gpu>) -> Error {
    if let Some(gpu) = gpu {
        gpu.poll_debug_messages();
    }
    let reason = gpu.and_then(Gpu::device_loss);
    if let Some(loss) = resolve_overlay_device_loss(err.code().0, reason) {
        eprintln!("{op} reported device loss: {loss}");
        return Error::DeviceLost(loss);
    }
    eprintln!("{op} failed: {err}");
    Error::Dxgi(err)
}

fn map_dcomp_error(op: &str, err: windows::core::Error) -> Error {
    if let Some(loss) = classify_overlay_device_loss(err.code().0) {
        eprintln!("{op} reported device loss: {loss}");
        return Error::DeviceLost(loss);
    }
    eprintln!("{op} failed: {err}");
    Error::DirectComposition(err)
}

#[cfg(test)]
pub(super) mod test_support {
    use windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_CURRENTLY_AVAILABLE;

    use super::*;
    pub(crate) use crate::gpu::test_support::open_warp_gpu_for_composition;

    pub(crate) fn open_warp_composition_swap_chain(
        gpu: &Gpu,
        size: SurfaceSize,
    ) -> Option<CompositionSwapChain> {
        match CompositionSwapChain::new(gpu.factory(), gpu.device(), size) {
            Ok(chain) => Some(chain),
            Err(Error::Dxgi(err)) if err.code() == DXGI_ERROR_NOT_CURRENTLY_AVAILABLE => {
                eprintln!(
                    "skipped: DXGI composition swap chain unavailable in this session (DXGI_ERROR_NOT_CURRENTLY_AVAILABLE)"
                );
                None
            }
            Err(err) => panic!("CreateSwapChainForComposition on WARP: {err}"),
        }
    }

    pub(crate) fn open_hidden_overlay(gpu: &Gpu, rect: PixelRect) -> Option<Overlay> {
        match Overlay::new_hidden(gpu, rect) {
            Ok(overlay) => Some(overlay),
            Err(Error::Dxgi(err) | Error::DirectComposition(err))
                if err.code() == DXGI_ERROR_NOT_CURRENTLY_AVAILABLE =>
            {
                eprintln!(
                    "skipped: DirectComposition overlay unavailable in this session (DXGI_ERROR_NOT_CURRENTLY_AVAILABLE)"
                );
                None
            }
            Err(err) => panic!("hidden Overlay on WARP: {err}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{
        open_hidden_overlay, open_warp_composition_swap_chain, open_warp_gpu_for_composition,
    };
    use super::*;
    use crate::gpu::{premultiplied_bgra_bytes, readback_bgra};

    #[test]
    fn warp_composition_swap_chain_renders_presents_and_resizes_without_a_window() {
        let Some(gpu) = open_warp_gpu_for_composition() else {
            return;
        };
        let size = SurfaceSize::new(64, 32).unwrap();
        let Some(mut chain) = open_warp_composition_swap_chain(&gpu, size) else {
            return;
        };
        assert_eq!(chain.size(), size);

        // First frame: acquire back buffer, clear to a known premultiplied colour, verify readback,
        // and present.
        let frame = chain
            .begin(&gpu)
            .expect("begin")
            .expect("initial waitable signalled");
        let clear = [96.0 / 255.0, 64.0 / 255.0, 32.0 / 255.0, 128.0 / 255.0];
        unsafe { gpu.context().ClearRenderTargetView(frame.rtv(), &clear) };
        let (w, h, pixels) = readback_bgra(gpu.device(), gpu.context(), frame.back_buffer())
            .expect("back-buffer readback");
        assert_eq!((w, h), (64, 32));
        let expected = premultiplied_bgra_bytes(clear);
        for px in pixels.chunks_exact(4) {
            assert_eq!(px, expected);
        }
        assert_eq!(
            effects_render::premultiplied_check(&pixels),
            (u64::from(w * h), 0)
        );
        let status = frame.present().expect("present");
        assert!(matches!(
            status,
            PresentStatus::Presented | PresentStatus::Occluded
        ));

        // Frame has been dropped, so ResizeBuffers drops the cached RTV/texture first and succeeds.
        assert!(chain.resize(&gpu, 96, 48).expect("resize"));
        assert_eq!(chain.size(), SurfaceSize::new(96, 48).unwrap());
        assert!(!chain.resize(&gpu, 96, 48).expect("no-op resize"));

        // Verify the re-cached back buffer works cleanly after ResizeBuffers.
        let resized = chain
            .begin(&gpu)
            .expect("begin after resize")
            .expect("frame available after resize");
        unsafe { gpu.context().ClearRenderTargetView(resized.rtv(), &clear) };
        let (rw, rh, rpixels) = readback_bgra(gpu.device(), gpu.context(), resized.back_buffer())
            .expect("resized back-buffer readback");
        assert_eq!((rw, rh), (96, 48));
        assert_eq!(rpixels[..4], expected);
        let rstatus = resized.present().expect("present after resize");
        assert!(matches!(
            rstatus,
            PresentStatus::Presented | PresentStatus::Occluded
        ));
    }

    #[test]
    fn hidden_overlay_binds_direct_composition_and_skips_frames_while_paused() {
        fn assert_send<T: Send>() {}
        assert_send::<Gpu>();
        assert_send::<CompositionSwapChain>();
        assert_send::<Surface>();

        let Some(gpu) = open_warp_gpu_for_composition() else {
            return;
        };
        let rect = PixelRect::new(0, 0, 64, 32).unwrap();
        let Some(mut overlay) = open_hidden_overlay(&gpu, rect) else {
            return;
        };
        assert!(!overlay.is_hidden());

        // Pausing detaches the visual without presenting and makes `begin` return `None`.
        overlay.hide().expect("hide");
        assert!(overlay.is_hidden());
        assert!(overlay.begin(&gpu).expect("begin while hidden").is_none());

        // Cancelling a frame after resuming must not deadlock the latency waitable.
        overlay.show(0).expect("show");
        assert!(!overlay.is_hidden());
        {
            let _cancelled = overlay
                .begin(&gpu)
                .expect("begin after show")
                .expect("frame available");
        }
        let reused = overlay
            .begin(&gpu)
            .expect("begin after cancel")
            .expect("held token reused without deadlock");
        let _ = reused.present().expect("present after cancel");

        // The effect stays for a fade only, whichever way it went.
        let surface = &mut overlay.surface;
        surface.show(Fade::NS - 1).expect("still fading in");
        assert!(surface.fade.is_some());
        surface.show(Fade::NS).expect("faded in");
        assert_eq!(surface.fade, None);
        surface.fade_out(Fade::NS).expect("fade out");
        assert!(!surface.is_hidden());
        surface.show(Fade::NS * 3 / 2).expect("turn round");
        let back = surface.fade.expect("fading back in");
        assert!((back.from - 0.5).abs() < 1e-6 && back.to == 1.0);
        surface.fade_out(Fade::NS * 2).expect("fade out again");
        surface.hide().expect("hide");
        surface.show(Fade::NS * 4).expect("show");
        assert_eq!(surface.fade.map(|fade| fade.from), Some(0.0));

        let moved = PixelRect::new(10, 20, 80, 40).unwrap();
        overlay.move_to(moved).expect("move_to");
        assert_eq!(overlay.rect(), moved);
        assert!(overlay.resize(&gpu, 80, 40).expect("resize"));

        let (_window, _surface) = overlay.split();
    }
}
