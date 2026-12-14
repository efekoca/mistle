//! A click-through panel per screen whose layer shows one of a few IOSurfaces we render into.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly};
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

pub(crate) type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

/// No sRGB encoding on write: shaders output encoded, premultiplied colour, because the compositor
/// blends the bytes in encoded space.
pub(crate) const FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm;
/// One on screen, one the compositor may still be reading, one to draw into.
const SURFACES: usize = 3;

const SPACES: NSWindowCollectionBehavior = NSWindowCollectionBehavior::CanJoinAllSpaces
    .union(NSWindowCollectionBehavior::Stationary)
    .union(NSWindowCollectionBehavior::IgnoresCycle);

/// The overlay: shows `layer`, above every app window.
pub(crate) fn panel(mtm: MainThreadMarker, frame: CGRect, layer: &CALayer) -> Retained<NSPanel> {
    let panel = bare(mtm, frame, CGWindowLevelKey::OverlayWindowLevelKey, 0);
    let view = panel.contentView().expect("content view");
    // Layer-hosting view: assign the layer before enabling wantsLayer.
    view.setLayer(Some(layer));
    view.setWantsLayer(true);
    panel.orderFrontRegardless();
    panel
}

/// An empty panel just above the desktop icons. A full-screen Space occludes it; a maximised window
/// does not, because the menu bar and Dock leave parts of it visible.
pub(crate) fn sentinel(mtm: MainThreadMarker, frame: CGRect) -> Retained<NSPanel> {
    let panel = bare(mtm, frame, CGWindowLevelKey::DesktopIconWindowLevelKey, 1);
    // Only this empty probe needs to follow the full-screen window to observe its occlusion.
    panel.setCollectionBehavior(SPACES | NSWindowCollectionBehavior::FullScreenAuxiliary);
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
    // Must precede ordering front: a full-screen overlay that takes clicks locks the desktop.
    panel.setIgnoresMouseEvents(true);
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setOpaque(false);
    panel.setHasShadow(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setLevel((CGWindowLevelForKey(level) + offset) as isize);
    // Let the compositor exclude the overlay and hit targets during the Space transition,
    // before the window list and the occlusion notification have caught up.
    panel.setCollectionBehavior(SPACES | NSWindowCollectionBehavior::FullScreenNone);
    panel
}

/// A plain layer whose contents swap between IOSurfaces.
pub(crate) struct Target {
    pub layer: Retained<CALayer>,
    surfaces: Vec<(CFRetained<IOSurfaceRef>, Texture)>,
    front: Cell<usize>,
}

impl Target {
    /// `size` in pixels.
    pub fn new(device: &ProtocolObject<dyn MTLDevice>, size: CGSize, scale: f64) -> Self {
        let desc = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                FORMAT,
                size.width as usize,
                size.height as usize,
                false,
            )
        };
        desc.setUsage(MTLTextureUsage::RenderTarget);
        let surfaces = (0..SURFACES)
            .map(|_| {
                let surface = surface(size);
                let texture = device
                    .newTextureWithDescriptor_iosurface_plane(&desc, &surface, 0)
                    .expect("surface texture");
                (surface, texture)
            })
            .collect();
        let layer = CALayer::new();
        layer.setOpaque(false);
        layer.setContentsScale(scale);
        Self {
            layer,
            surfaces,
            front: Cell::new(0),
        }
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
        let Some(back) = (0..SURFACES).find(|&i| i != front && !self.surfaces[i].0.is_in_use())
        else {
            return false;
        };
        let (surface, texture) = &self.surfaces[back];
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

    fn read_front(&self, mut row: impl FnMut(&[u8])) {
        let surface = &self.surfaces[self.front.get()].0;
        unsafe { surface.lock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut()) };
        let (width, stride) = (surface.width(), surface.bytes_per_row());
        let base = surface.base_address().as_ptr() as *const u8;
        for y in 0..surface.height() {
            row(unsafe { std::slice::from_raw_parts(base.add(y * stride), width * 4) });
        }
        unsafe { surface.unlock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut()) };
    }
}

/// A BGRA IOSurface of `size` pixels, tagged Display P3. Untagged, the compositor would read it in
/// the display's own colour space.
fn surface(size: CGSize) -> CFRetained<IOSurfaceRef> {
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
    let surface = unsafe { IOSurfaceRef::new(properties.as_opaque()) }.expect("IOSurface");
    let p3 = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 })).expect("Display P3");
    let tag = p3.property_list().expect("colour space property list");
    unsafe { surface.set_value(kIOSurfaceColorSpace, &tag) };
    surface
}
