//! Optional textures for the 3D cat. No web runtime, file reads on the
//! render thread, or GPU waits are required to change the coat.
use super::*;
use effects_render::cat::FrameSet;
use objc2_foundation::NSBundle;
use objc2_metal::{MTLOrigin, MTLRegion, MTLTexture, MTLTextureDescriptor};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{OnceLock, mpsc},
};

fn file(coat: CatCoat) -> &'static str {
    match coat {
        CatCoat::Ginger => "ginger.mcat",
        CatCoat::Grey => "grey.mcat",
        CatCoat::Black => "black.mcat",
        CatCoat::White => "white.mcat",
    }
}

pub(super) fn valid_folder(dir: &Path) -> bool {
    for coat in COATS {
        let Ok(mut src) = std::fs::File::open(dir.join(file(coat))) else {
            return false;
        };
        let mut signature = [0; 8];
        if src.read_exact(&mut signature).is_err()
            || &signature != FrameSet::SIGNATURE
            || src
                .metadata()
                .map_or(true, |meta| meta.len() > 64 * 1024 * 1024)
        {
            return false;
        }
    }
    true
}

fn folder() -> Option<&'static Path> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOLDER
        .get_or_init(|| {
            let dir = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string())
                .join("Contents/Resources/Cat3D");
            valid_folder(&dir).then_some(dir)
        })
        .as_deref()
}

pub(crate) fn cat_preview_available() -> bool {
    folder().is_some()
}

struct Slot {
    texture: Texture,
    frame: usize,
    reader: Option<Commands>,
}

#[derive(Default)]
pub(super) struct Preview {
    coat: Option<CatCoat>,
    loading: Option<mpsc::Receiver<(CatCoat, Option<FrameSet>)>>,
    slots: [Option<Slot>; RING_SLOTS],
    current: usize,
}

impl Preview {
    pub(super) fn update(&mut self, cat: &mut Cat, coat: CatCoat, enabled: bool) {
        self.update_in(cat, coat, enabled, folder());
    }

    pub(super) fn update_in(
        &mut self,
        cat: &mut Cat,
        coat: CatCoat,
        enabled: bool,
        dir: Option<&Path>,
    ) {
        let Some(dir) = dir.filter(|_| enabled) else {
            if self.coat.is_some() || self.loading.is_some() {
                cat.set_frames(None);
                *self = Self::default();
            }
            return;
        };
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok((id, frames)) if id == coat => self.install(cat, id, frames),
                Ok(_) => self.loading = None,
                Err(mpsc::TryRecvError::Disconnected) => self.install(cat, coat, None),
                Err(mpsc::TryRecvError::Empty) => return,
            }
        }
        if self.coat == Some(coat) {
            return;
        }
        let path = dir.join(file(coat));
        let (tx, rx) = mpsc::channel();
        let task = std::thread::Builder::new()
            .name("cat-frames".into())
            .spawn(move || {
                let frames = std::fs::read(path).ok().and_then(FrameSet::parse);
                let status = if frames.is_some() {
                    "loaded"
                } else {
                    "unavailable"
                };
                crate::stats::event(format!("3D cat · {coat:?} · {status}"));
                let _ = tx.send((coat, frames));
            });
        if task.is_ok() {
            self.loading = Some(rx);
        } else {
            self.install(cat, coat, None);
        }
    }

    pub(super) fn install(&mut self, cat: &mut Cat, coat: CatCoat, frames: Option<FrameSet>) {
        cat.set_frames(frames);
        *self = Self {
            coat: Some(coat),
            ..Self::default()
        };
    }

    pub(super) fn release_textures(&mut self) {
        // In-flight 3D command buffers retain their bound textures until GPU
        // completion, so dropping these handles requires no CPU wait.
        self.slots = Default::default();
        self.current = 0;
    }

    #[cfg(test)]
    pub(super) fn has_textures(&self) -> bool {
        self.slots.iter().any(Option::is_some)
    }

    #[cfg(test)]
    pub(super) fn loaded_coat(&self) -> Option<CatCoat> {
        self.coat
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::{DENSITIES, cat::CatTiming};
    use std::time::{Duration, Instant};

    #[test]
    fn missing_or_corrupt_3d_assets_fall_back_cleanly_to_2d() {
        let dir = PathBuf::from("/tmp").join(format!("mistle-cat-assets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!valid_folder(&dir));

        std::fs::create_dir_all(&dir).unwrap();
        for coat in COATS {
            std::fs::write(dir.join(file(coat)), FrameSet::SIGNATURE).unwrap();
        }
        assert!(valid_folder(&dir));

        // Corrupt the header of one coat: the folder is rejected as unavailable.
        std::fs::write(dir.join(file(CatCoat::Black)), b"MCAT3D10").unwrap();
        assert!(!valid_folder(&dir));

        // Valid signature but truncated body: loader falls back to 2D and does not loop.
        std::fs::write(dir.join(file(CatCoat::Black)), FrameSet::SIGNATURE).unwrap();
        assert!(valid_folder(&dir));
        let snow = Snow::new(256., 144., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(7, &snow, CatTiming::default());
        let mut preview = Preview::default();
        let deadline = Instant::now() + Duration::from_secs(2);
        while preview.coat != Some(CatCoat::Ginger) {
            assert!(Instant::now() < deadline, "corrupt load timed out");
            preview.update_in(&mut cat, CatCoat::Ginger, true, Some(&dir));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(preview.loading.is_none());
        cat.step(&snow, None, &Visit::default(), &Plow::default());
        assert!(cat.drawing.preview_frame().is_none());

        // Real 3D captures load when enabled and return to 2D when the user opts out.
        let assets = std::env::var_os("MISTLE_CAT_CAPTURES").map_or_else(
            || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/art/cat-3d"),
            PathBuf::from,
        );
        if valid_folder(&assets) {
            let mut loaded = Preview::default();
            loaded.update_in(&mut cat, CatCoat::Ginger, false, Some(&assets));
            assert!(loaded.coat.is_none() && loaded.loading.is_none());
            let deadline = Instant::now() + Duration::from_secs(5);
            while loaded.coat != Some(CatCoat::Ginger) {
                assert!(Instant::now() < deadline, "3D load timed out");
                loaded.update_in(&mut cat, CatCoat::Ginger, true, Some(&assets));
                std::thread::sleep(Duration::from_millis(5));
            }
            cat.step(&snow, None, &Visit::default(), &Plow::default());
            assert!(cat.drawing.preview_frame().is_some());

            loaded.update_in(&mut cat, CatCoat::Ginger, false, Some(&assets));
            cat.step(&snow, None, &Visit::default(), &Plow::default());
            assert!(cat.drawing.preview_frame().is_none());
        }

        std::fs::remove_dir_all(dir).unwrap();
    }
}
