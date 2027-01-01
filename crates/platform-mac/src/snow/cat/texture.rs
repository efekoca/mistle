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

/// The covers of snow. The GPU may still read one while the next is written.
#[derive(Default)]
pub(super) struct Textures {
    slots: [Option<Slot>; RING_SLOTS],
    current: usize,
    refusals: Refusals,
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
    /// The next slot that the GPU is done with. A saturated ring drops its oldest reference: the
    /// command buffer retains the texture until done.
    fn free_slot(&mut self, library: &ProtocolObject<dyn MTLLibrary>) -> Option<usize> {
        let next = (self.current + 1) % RING_SLOTS;
        let in_flight = |slot: &Option<Slot>| slot.as_ref().is_some_and(|s| s.reader.is_some());
        if self.slots.iter().all(in_flight) {
            self.slots[next] = None;
        }
        (0..RING_SLOTS)
            .map(|i| (next + i) % RING_SLOTS)
            .find(|&i| {
                let slot = &mut self.slots[i];
                if slot.is_none() {
                    let texture = self.refusals.ask(|| {
                        let [width, height] = FrameSet::SIZE;
                        let desc = unsafe {
                            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                                FORMAT, width, height, false,
                            )
                        };
                        linear(&library.device(), &desc).or_else(|| allocate_atlas(library, &desc))
                    });
                    *slot = texture.map(|texture| Slot {
                        texture,
                        frame: usize::MAX,
                        reader: None,
                    });
                }
                slot.as_ref().is_some_and(|s| s.reader.is_none())
            })
    }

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
            self.current = self.free_slot(library)?;
            let [width, height] = FrameSet::SIZE;
            let slot = self.slots[self.current].as_mut()?;
            slot.frame = index;
            assert_eq!(pixels.len(), width * height * 4);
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
                    height,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pose_goes_into_a_texture_that_is_there_while_more_are_refused() {
        let device = objc2_metal::MTLCreateSystemDefaultDevice().unwrap();
        let library = Scene::new(&device).library;
        let cover = vec![0; FrameSet::SIZE[0] * FrameSet::SIZE[1] * 4];
        let mut textures = Textures::default();
        assert!(textures.texture(&library, 0, &cover).is_some());
        let first = textures.current;
        assert_eq!(textures.refusals.ask(|| None::<()>), None);
        assert!(textures.texture(&library, 1, &cover).is_some());
        assert_eq!(textures.current, first);

        let refused = Textures {
            refusals: textures.refusals,
            ..Textures::default()
        };
        let mut textures = refused;
        assert!(textures.texture(&library, 0, &cover).is_none());
    }
}
