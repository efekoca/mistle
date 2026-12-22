use super::{Bytes, Cat, FrameSet};
use effects_core::CatCoat;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{Once, mpsc},
};

pub(super) fn file(coat: CatCoat) -> &'static str {
    match coat {
        CatCoat::Ginger => "ginger.mcat",
        CatCoat::Grey => "grey.mcat",
        CatCoat::Black => "black.mcat",
        CatCoat::White => "white.mcat",
    }
}

fn open(path: &Path) -> Option<(File, u64)> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    (meta.is_file()
        && (FrameSet::MIN_BYTES as u64..=FrameSet::MAX_BYTES as u64).contains(&meta.len()))
    .then_some((file, meta.len()))
}

pub struct Captures {
    dir: PathBuf,
    failed: Once,
    report: fn(&str),
    read: fn(File, usize) -> Option<Bytes>,
}

fn read(file: File, len: usize) -> Option<Bytes> {
    let mut bytes = Vec::with_capacity(len + 1);
    file.take(len as u64 + 1).read_to_end(&mut bytes).ok()?;
    Some(Box::new(bytes))
}

/// Where the frames are: next to the app, or in the repository for a build under `target`.
/// `MISTLE_CAT_CAPTURES` overrides both.
pub fn captures_dir(packaged: PathBuf) -> PathBuf {
    if let Some(chosen) = std::env::var_os("MISTLE_CAT_CAPTURES").filter(|dir| !dir.is_empty()) {
        return chosen.into();
    }
    find_captures(packaged, Path::is_dir)
}

fn find_captures(packaged: PathBuf, is_dir: impl Fn(&Path) -> bool) -> PathBuf {
    let repository = || {
        packaged
            .ancestors()
            .find(|p| p.ends_with("target"))?
            .parent()
    };
    match repository() {
        Some(root) if !is_dir(&packaged) => root.join("assets/art/cat-3d"),
        _ => packaged,
    }
}

impl Captures {
    pub fn new(dir: PathBuf, report: fn(&str)) -> Self {
        let source = Self {
            dir,
            failed: Once::new(),
            report,
            read,
        };
        for coat in [
            CatCoat::Ginger,
            CatCoat::Grey,
            CatCoat::Black,
            CatCoat::White,
        ] {
            let name = file(coat);
            let mut signature = [0; 8];
            if !open(&source.dir.join(name)).is_some_and(|(mut f, _)| {
                f.read_exact(&mut signature).is_ok() && &signature == FrameSet::SIGNATURE
            }) {
                source.fail(name);
                break;
            }
        }
        source
    }

    /// Lets the platform map the files instead of copying them into memory.
    pub fn mapped(self, read: fn(File, usize) -> Option<Bytes>) -> Self {
        Self { read, ..self }
    }

    pub fn available(&self) -> bool {
        !self.failed.is_completed()
    }

    pub fn fail(&self, reason: &str) {
        self.failed.call_once(|| (self.report)(reason));
    }

    fn load(&'static self, coat: CatCoat) -> Option<FrameSet> {
        let (f, len) = open(&self.dir.join(file(coat)))?;
        let bytes = (self.read)(f, len as usize).filter(|b| b.len() as u64 == len)?;
        let mut frames = FrameSet::open(bytes)?;
        frames.source = Some(self);
        Some(frames)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Load {
    Unchanged,
    Installed,
    Unavailable,
}

#[derive(Default)]
pub struct Loader {
    active: Option<CatCoat>,
    pending: Option<(CatCoat, mpsc::Receiver<Option<FrameSet>>)>,
}

impl Loader {
    /// Retire the renderer's texture keys only once the new coat is installed.
    pub fn update(&mut self, cat: &mut Cat, coat: CatCoat, source: &'static Captures) -> Load {
        if !source.available() {
            if self.active.take().is_some() || self.pending.is_some() {
                self.pending = None;
                cat.set_frames(None);
            }
            return Load::Unavailable;
        }
        if let Some((requested, rx)) = &self.pending {
            let result = match rx.try_recv() {
                Ok(frames) => frames,
                Err(mpsc::TryRecvError::Empty) => return Load::Unchanged,
                Err(mpsc::TryRecvError::Disconnected) => None,
            };
            let current = *requested == coat;
            self.pending = None;
            if current {
                if let Some(frames) = result {
                    cat.set_frames(Some(frames));
                    self.active = Some(coat);
                    return Load::Installed;
                }
                source.fail(file(coat));
                cat.set_frames(None);
                self.active = None;
                return Load::Unavailable;
            }
        }
        if self.active == Some(coat) {
            return Load::Unchanged;
        }
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("cat-frames".into())
            .spawn(move || {
                let _ = tx.send(source.load(coat));
            })
            .is_err()
        {
            source.fail("cannot start frame loader");
            cat.set_frames(None);
            self.active = None;
            return Load::Unavailable;
        }
        self.pending = Some((coat, rx));
        Load::Unchanged
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Snow,
        cat::{frames::tests::corrupt_rest, testing::fixture_frames},
    };
    use effects_core::{DENSITIES, cat::CatTiming, plow::Plow, visit::Visit};
    use std::sync::{
        LazyLock,
        atomic::{AtomicUsize, Ordering::Relaxed},
    };

    #[test]
    fn a_source_build_finds_the_repository_frames_and_an_app_keeps_its_own() {
        for run in ["repo/target/debug", "repo/target/bundle/Mistle.app"] {
            let packaged = Path::new(run).join("Cat3D");
            let source = Path::new("repo/assets/art/cat-3d");
            assert_eq!(find_captures(packaged.clone(), |_| false), source);
            assert_eq!(find_captures(packaged.clone(), |_| true), packaged);
        }
        let installed = PathBuf::from("Applications/Mistle.app/Cat3D");
        assert_eq!(find_captures(installed.clone(), |_| false), installed);
    }

    #[test]
    fn missing_captures_report_once() {
        static REPORTS: AtomicUsize = AtomicUsize::new(0);
        let source = Captures::new(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
            |_| {
                REPORTS.fetch_add(1, Relaxed);
            },
        );
        assert!(!source.available());
        source.fail("second request");
        assert_eq!(REPORTS.load(Relaxed), 1);
    }

    #[test]
    fn stale_load_errors_do_not_disable_the_current_coat() {
        static SOURCE: LazyLock<Captures> = LazyLock::new(|| Captures {
            dir: PathBuf::new(),
            failed: Once::new(),
            report: |_| {},
            read,
        });
        let snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        cat.set_frames(Some(fixture_frames()));
        let mut loader = Loader {
            active: Some(CatCoat::Ginger),
            pending: None,
        };
        for coat in [CatCoat::Ginger, CatCoat::Grey] {
            let (tx, rx) = mpsc::channel();
            loader.pending = Some((CatCoat::Grey, rx));
            tx.send(None).unwrap();
            let state = loader.update(&mut cat, coat, &SOURCE);
            if coat == CatCoat::Ginger {
                assert_eq!(state, Load::Unchanged);
                assert!(SOURCE.available());
                assert!(cat.drawing.frames.is_some());
            } else {
                assert_eq!(state, Load::Unavailable);
                assert!(!SOURCE.available());
                assert!(cat.drawing.frames.is_none());
            }
        }
    }

    #[test]
    fn corrupt_replacement_clears_pixels_and_hits_and_stops_loading() {
        static REPORTS: AtomicUsize = AtomicUsize::new(0);
        static SOURCE: LazyLock<Captures> = LazyLock::new(|| Captures {
            dir: PathBuf::new(),
            failed: Once::new(),
            report: |_| {
                REPORTS.fetch_add(1, Relaxed);
            },
            read,
        });
        let snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        cat.set_frames(Some(fixture_frames()));
        cat.step(&snow, None, &Visit::default(), &Plow::default());
        assert!(cat.drawing.preview_frame().is_some());
        assert!(cat.drawing.parts.iter().any(Option::is_some));

        let (tx, rx) = mpsc::channel();
        let mut loader = Loader {
            active: Some(CatCoat::Ginger),
            pending: Some((CatCoat::Grey, rx)),
        };
        let mut frames = corrupt_rest();
        frames.source = Some(&SOURCE);
        tx.send(Some(frames)).unwrap();
        assert_eq!(
            loader.update(&mut cat, CatCoat::Grey, &SOURCE),
            Load::Installed
        );
        cat.step(&snow, None, &Visit::default(), &Plow::default());
        assert!(!SOURCE.available());
        assert!(cat.drawing.preview_frame().is_none());
        assert!(cat.drawing.vertices().is_empty());
        assert!(cat.drawing.parts.iter().all(Option::is_none));
        assert_eq!(
            loader.update(&mut cat, CatCoat::Ginger, &SOURCE),
            Load::Unavailable
        );
        assert!(loader.pending.is_none());
        assert_eq!(REPORTS.load(Relaxed), 1);
    }
}
