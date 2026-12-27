use super::*;
use effects_render::cat::FrameSet;
use objc2_metal::{
    MTLGPUFamily, MTLOrigin, MTLRegion, MTLStorageMode, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage,
};

struct Slot {
    texture: Texture,
    frame: usize,
    reader: Option<Commands>,
}

#[derive(Default)]
pub(super) struct Textures {
    slots: [Option<Slot>; RING_SLOTS],
    current: usize,
}

/// A texture over plain memory. A new pose is then one copy, where the driver would rearrange and
/// compress every frame first.
fn linear(device: &ProtocolObject<dyn MTLDevice>, desc: &MTLTextureDescriptor) -> Option<Texture> {
    let stride = desc.width() * 4;
    let aligned = stride % device.minimumLinearTextureAlignmentForPixelFormat(FORMAT) == 0;
    if !aligned || !device.supportsFamily(MTLGPUFamily::Apple1) {
        return None;
    }
    let buffer = shared_buffer(device, stride * desc.height())?;
    desc.setUsage(MTLTextureUsage::ShaderRead);
    desc.setStorageMode(MTLStorageMode::Shared);
    buffer.newTextureWithDescriptor_offset_bytesPerRow(desc, 0, stride)
}

impl Textures {
    pub(super) fn texture(
        &mut self,
        library: &ProtocolObject<dyn MTLLibrary>,
        index: usize,
        pixels: &[u8],
    ) -> Option<&Texture> {
        for slot in self.slots.iter_mut().flatten() {
            if slot.reader.as_ref().is_some_and(completed) {
                slot.reader = None;
            }
        }
        if let Some(i) = self
            .slots
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|s| s.frame == index))
        {
            self.current = i;
        } else {
            // Never overwrite an in-flight texture. A saturated ring can drop
            // its oldest reference: the command buffer retains it until done.
            let next = (self.current + 1) % RING_SLOTS;
            self.current = (0..RING_SLOTS)
                .map(|i| (next + i) % RING_SLOTS)
                .find(|&i| self.slots[i].as_ref().is_none_or(|s| s.reader.is_none()))
                .unwrap_or_else(|| {
                    self.slots[next] = None;
                    next
                });
            let [width, height] = FrameSet::SIZE;
            if self.slots[self.current].is_none() {
                let desc = unsafe {
                    MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                        FORMAT, width, height, false,
                    )
                };
                self.slots[self.current] = Some(Slot {
                    texture: linear(&library.device(), &desc)
                        .or_else(|| allocate_atlas(library, &desc))?,
                    frame: index,
                    reader: None,
                });
            }
            let slot = self.slots[self.current].as_mut()?;
            slot.frame = index;
            let rows = pixels.len() / (width * 4);
            assert!(rows <= height);
            assert_eq!(pixels.len(), width * rows * 4);
            if let Some(buffer) = slot.texture.buffer() {
                unsafe {
                    buffer
                        .contents()
                        .cast::<u8>()
                        .copy_from_nonoverlapping(NonNull::from(pixels).cast(), pixels.len());
                }
                return self.slots[self.current].as_ref().map(|s| &s.texture);
            }
            let region = MTLRegion {
                origin: MTLOrigin { x: 0, y: 0, z: 0 },
                size: MTLSize {
                    width,
                    height: rows,
                    depth: 1,
                },
            };
            unsafe {
                slot.texture
                    .replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                        region,
                        0,
                        NonNull::from(pixels).cast(),
                        width * 4,
                    );
            }
        }
        self.slots[self.current].as_ref().map(|s| &s.texture)
    }

    pub(super) fn submitted(&mut self, commands: &Commands) {
        if let Some(slot) = &mut self.slots[self.current] {
            slot.reader = Some(commands.clone());
        }
    }
}
