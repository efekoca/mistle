use super::*;
use effects_render::cat::FrameSet;
use objc2_metal::{MTLOrigin, MTLRegion, MTLTexture, MTLTextureDescriptor};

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

impl Textures {
    pub(super) fn texture(
        &mut self,
        library: &ProtocolObject<dyn MTLLibrary>,
        index: usize,
        pixels: &[u8],
    ) -> &Texture {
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
            let slot = self.slots[self.current].get_or_insert_with(|| {
                let desc = unsafe {
                    MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                        FORMAT, width, height, false,
                    )
                };
                Slot {
                    texture: allocate_atlas(library, &desc),
                    frame: index,
                    reader: None,
                }
            });
            slot.frame = index;
            let rows = pixels.len() / (width * 4);
            assert!(rows <= height);
            assert_eq!(pixels.len(), width * rows * 4);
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
        &self.slots[self.current].as_ref().unwrap().texture
    }

    pub(super) fn submitted(&mut self, commands: &Commands) {
        self.slots[self.current].as_mut().unwrap().reader = Some(commands.clone());
    }
}
