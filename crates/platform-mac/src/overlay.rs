//! A click-through panel per screen whose layer shows one of a few IOSurfaces we render into.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSPanel, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFType, CGRect, CGSize};
use objc2_core_graphics::{
    CGColorSpace, CGWindowLevelForKey, CGWindowLevelKey, kCGColorSpaceDisplayP3,
};
use objc2_io_surface::{
    IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceColorSpace,
    kIOSurfaceHeight, kIOSurfacePixelFormat, kIOSurfaceWidth,
};
use objc2_metal::{MTLDevice, MTLPixelFormat, MTLTexture, MTLTextureDescriptor, MTLTextureUsage};
use objc2_quartz_core::{CALayer, CATransaction};

use crate::lazy::Lazy;

pub(crate) type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
type Surface = (CFRetained<IOSurfaceRef>, Texture);

/// No sRGB encoding on write: shaders output encoded, premultiplied colour, because the compositor
/// blends the bytes in encoded space.
pub(crate) const FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm;
/// One on screen, one the compositor may still be reading, one to draw into.
const SURFACES: usize = 3;

const SPACES: NSWindowCollectionBehavior = NSWindowCollectionBehavior::CanJoinAllSpaces
    .union(NSWindowCollectionBehavior::Stationary)
    .union(NSWindowCollectionBehavior::IgnoresCycle);

/// The overlay: shows `layer` over the app windows and the Dock. The menu bar, menus and popovers
/// lie over it, so that no snow crosses them; what floats lower down is masked.
pub(crate) fn panel(mtm: MainThreadMarker, frame: CGRect, layer: &CALayer) -> Retained<NSPanel> {
    let panel = bare(mtm, frame, CGWindowLevelKey::DockWindowLevelKey, 1);
    let view = panel.contentView().expect("content view");
    // Layer-hosting view: assign the layer before enabling wantsLayer.
    view.setLayer(Some(layer));
    view.setWantsLayer(true);
    panel
}

/// Keep a transparent marker ordered on desktop Spaces even when snow is stopped. Unlike
/// occlusion, Space membership stays false in the gap between two full-screen windows.
pub(crate) fn sentinel(mtm: MainThreadMarker, frame: CGRect) -> Retained<NSPanel> {
    let panel = bare(mtm, frame, CGWindowLevelKey::DesktopIconWindowLevelKey, 1);
    panel.orderFrontRegardless();
    panel
}

pub(crate) fn bare(
    mtm: MainThreadMarker,
    frame: CGRect,
    level: CGWindowLevelKey,
    offset: i32,
) -> Retained<NSPanel> {
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        frame,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    lay(&panel, level, offset);
    panel
}

/// Makes `panel` a clear sheet, `offset` above `level` on every desktop Space, that lets clicks
/// through.
pub(crate) fn lay(panel: &NSPanel, level: CGWindowLevelKey, offset: i32) {
    // Must precede ordering front: a full-screen overlay that takes clicks locks the desktop.
    panel.setIgnoresMouseEvents(true);
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setOpaque(false);
    panel.setHasShadow(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setLevel((CGWindowLevelForKey(level) + offset) as isize);
    // The marker must have the same Space eligibility as the content it represents.
    // A FullScreenAuxiliary marker would remain on the active Space during both apps.
    panel.setCollectionBehavior(SPACES | NSWindowCollectionBehavior::FullScreenNone);
}

/// A plain layer whose contents swap between IOSurfaces.
pub(crate) struct Target {
    pub layer: Retained<CALayer>,
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    size: CGSize,
    surfaces: Lazy<Vec<Surface>>,
    /// Whether it has them, for the main thread.
    pub ready: Arc<AtomicBool>,
    front: Cell<usize>,
    #[cfg(test)]
    pub acquisitions: Cell<usize>,
}

impl Target {
    /// `size` in pixels.
    pub fn new(device: &ProtocolObject<dyn MTLDevice>, size: CGSize, scale: f64) -> Self {
        let layer = CALayer::new();
        layer.setOpaque(false);
        layer.setContentsScale(scale);
        let target = Self {
            layer,
            device: device.retain(),
            size,
            surfaces: Lazy::default(),
            ready: Arc::default(),
            front: Cell::new(0),
            #[cfg(test)]
            acquisitions: Cell::default(),
        };
        if target.surfaces().is_empty() {
            eprintln!("Could not allocate overlay surfaces. Trying again in a moment.");
        }
        target
    }

    fn surfaces(&self) -> &[Surface] {
        let surfaces = self
            .surfaces
            .get_or(|| Self::allocate(&self.device, self.size));
        self.ready.store(surfaces.is_some(), Relaxed);
        surfaces.map_or(&[], Vec::as_slice)
    }

    fn allocate(device: &ProtocolObject<dyn MTLDevice>, size: CGSize) -> Option<Vec<Surface>> {
        let dimension = 1.0..=f64::from(i32::MAX);
        if !dimension.contains(&size.width) || !dimension.contains(&size.height) {
            return None;
        }
        let desc = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                FORMAT,
                size.width as usize,
                size.height as usize,
                false,
            )
        };
        desc.setUsage(MTLTextureUsage::RenderTarget);
        (0..SURFACES)
            .map(|_| {
                let surface = surface(size)?;
                let texture =
                    device.newTextureWithDescriptor_iosurface_plane(&desc, &surface, 0)?;
                Some((surface, texture))
            })
            .collect()
    }

    pub fn available(&self) -> bool {
        self.ready.load(Relaxed)
    }

    #[cfg(test)]
    pub fn present(&self, draw: impl FnOnce(&Texture)) -> bool {
        self.present_if(|texture| {
            draw(texture);
            true
        })
    }

    /// A cancelled frame must leave the compositor on the previous surface.
    pub fn present_if(&self, draw: impl FnOnce(&Texture) -> bool) -> bool {
        let front = self.front.get();
        let surfaces = self.surfaces();
        let Some(back) = (0..surfaces.len()).find(|&i| i != front && !surfaces[i].0.is_in_use())
        else {
            return false;
        };
        let (surface, texture) = &surfaces[back];
        #[cfg(test)]
        self.acquisitions.set(self.acquisitions.get() + 1);
        if !draw(texture) {
            return false;
        }
        let contents: &CFType = surface;
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        unsafe { self.layer.setContents(Some(contents.as_ref())) };
        CATransaction::commit();
        self.front.set(back);
        true
    }

    /// Translucent pixels of the surface on screen, and how many of them have a colour byte above
    /// alpha: the compositor reads the bytes as premultiplied, so those come out too bright.
    pub fn premultiplied_check(&self) -> (u64, u64) {
        let (mut translucent, mut over) = (0, 0);
        self.read_front(|row| {
            let (t, o) = effects_render::premultiplied_check(row);
            translucent += t;
            over += o;
        });
        (translucent, over)
    }

    /// The surface on screen as BGRA rows, top first.
    #[cfg(test)]
    pub fn front_pixels(&self) -> (usize, Vec<u8>) {
        let mut pixels = Vec::new();
        let mut width = 0;
        self.read_front(|row| {
            width = row.len() / 4;
            pixels.extend_from_slice(row);
        });
        (width, pixels)
    }

    fn read_front(&self, row: impl FnMut(&[u8])) {
        let Some((surface, _)) = self.surfaces().get(self.front.get()) else {
            return;
        };
        unsafe {
            let status = surface.lock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut());
            read_locked(surface, status, row);
        }
    }
}

struct ReadLock<'a>(&'a IOSurfaceRef);

impl Drop for ReadLock<'_> {
    fn drop(&mut self) {
        unsafe {
            self.0
                .unlock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut())
        };
    }
}

fn row_bytes(width: usize, height: usize, stride: usize, allocation: usize) -> Option<usize> {
    let bytes = width.checked_mul(4)?;
    let end = height
        .checked_sub(1)?
        .checked_mul(stride)?
        .checked_add(bytes)?;
    (bytes != 0 && bytes <= stride && end <= allocation.min(isize::MAX as usize)).then_some(bytes)
}

/// `KERN_SUCCESS` requires a held read lock on this surface.
unsafe fn read_locked(
    surface: &IOSurfaceRef,
    status: libc::kern_return_t,
    mut row: impl FnMut(&[u8]),
) {
    if status != libc::KERN_SUCCESS {
        return;
    }
    let _lock = ReadLock(surface);
    let (height, stride) = (surface.height(), surface.bytes_per_row());
    let Some(bytes) = row_bytes(surface.width(), height, stride, surface.alloc_size()) else {
        return;
    };
    let base = surface.base_address().cast::<u8>().as_ptr();
    for y in 0..height {
        // The last row fits in the locked allocation. Skip any uninitialised row padding.
        row(unsafe { std::slice::from_raw_parts(base.add(y * stride), bytes) });
    }
}

/// A BGRA IOSurface of `size` pixels, tagged Display P3. Untagged, the compositor would read it in
/// the display's own colour space.
fn surface(size: CGSize) -> Option<CFRetained<IOSurfaceRef>> {
    let keys = unsafe {
        [
            kIOSurfaceWidth,
            kIOSurfaceHeight,
            kIOSurfaceBytesPerElement,
            kIOSurfacePixelFormat,
        ]
    };
    let values = [
        size.width as i32,
        size.height as i32,
        4,
        i32::from_be_bytes(*b"BGRA"),
    ]
    .map(CFNumber::new_i32);
    let values: Vec<&CFNumber> = values.iter().map(|v| &**v).collect();
    let properties = CFDictionary::from_slices(&keys, &values);
    let surface = unsafe { IOSurfaceRef::new(properties.as_opaque()) }?;
    let p3 = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 }))?;
    let tag = p3.property_list()?;
    unsafe { surface.set_value(kIOSurfaceColorSpace, &tag) };
    Some(surface)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_surfaces_never_invoke_the_renderer_or_reader() {
        let device = objc2_metal::MTLCreateSystemDefaultDevice().unwrap();
        let target = Target::new(&device, CGSize::new(0., 32.), 1.);
        assert!(!target.present(|_| panic!("drew an invalid surface")));
        target.read_front(|_| panic!("read an invalid surface"));
    }

    #[test]
    fn a_layer_asks_for_its_refused_surfaces_when_it_next_draws() {
        let device = objc2_metal::MTLCreateSystemDefaultDevice().unwrap();
        let mut target = Target::new(&device, CGSize::new(0., 32.), 1.);
        assert!(!target.available());
        target.size.width = 16.;
        assert!(!target.present(|_| {}), "asked again at once");
        target.surfaces = Lazy::default();
        assert!(target.present(|_| {}));
        assert!(target.available());
    }

    #[test]
    fn a_failed_lock_never_exposes_a_row() {
        let surface = surface(CGSize::new(16., 8.)).unwrap();
        unsafe {
            read_locked(&surface, libc::KERN_FAILURE, |_| {
                panic!("read without a lock")
            })
        };
    }

    #[test]
    fn bgra_rows_must_fit_the_stride_and_the_locked_allocation() {
        assert_eq!(row_bytes(3, 2, 16, 28), Some(12));
        assert_eq!(row_bytes(3, 2, 16, 27), None);
        assert_eq!(row_bytes(3, 2, 11, 32), None);
        assert_eq!(row_bytes(0, 1, 16, 16), None);
        assert_eq!(row_bytes(1, 0, 16, 16), None);
        assert_eq!(row_bytes(usize::MAX, 1, 16, 16), None);
        assert_eq!(row_bytes(1, usize::MAX, 16, usize::MAX), None);
        assert_eq!(row_bytes(1, 2, isize::MAX as usize, usize::MAX), None);
    }
}
