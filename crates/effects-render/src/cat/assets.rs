use super::{Bytes, Cat, FrameSet};
use effects_core::CatCoat;
use effects_core::retry::{RetryBackoff, now_ns};
use std::{
    fs::File,
    io::{self, ErrorKind, Read},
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

/// None for what cannot be a cat's file.
fn open(path: &Path) -> io::Result<Option<(File, u64)>> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    let fits = meta.is_file()
        && (FrameSet::MIN_BYTES as u64..=FrameSet::MAX_BYTES as u64).contains(&meta.len());
    Ok(fits.then_some((file, meta.len())))
}

fn signed(path: &Path) -> io::Result<bool> {
    let Some((mut file, _)) = open(path)? else {
        return Ok(false);
    };
    let mut signature = [0; 8];
    file.read_exact(&mut signature)?;
    Ok(&signature == FrameSet::SIGNATURE)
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
            let there = match signed(&source.dir.join(name)) {
                Ok(signed) => signed,
                // The loader asks again for what cannot be read just now.
                Err(e) => !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory),
            };
            if !there {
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

    fn load(&'static self, coat: CatCoat) -> Loaded {
        let bytes = open(&self.dir.join(file(coat)))
            .ok()
            .flatten()
            .and_then(|(f, len)| (self.read)(f, len as usize).filter(|b| b.len() as u64 == len))
            .ok_or(Missing::Refused)?;
        let mut frames = FrameSet::open(bytes).ok_or(Missing::Damaged)?;
        frames.source = Some(self);
        Ok(frames)
    }
}

type Loaded = Result<FrameSet, Missing>;

enum Missing {
    /// The system could not give the file for now, as when memory is short.
    Refused,
    Damaged,
}

/// Refusals in a row, over some minutes, after which the files count as gone.
const TRIES: u32 = 8;

#[derive(Debug, PartialEq, Eq)]
pub enum Load {
    Unchanged,
    Installed,
    Unavailable,
}

#[derive(Default)]
pub struct Loader {
    active: Option<CatCoat>,
    pending: Option<(CatCoat, mpsc::Receiver<Loaded>)>,
    refused: Option<(CatCoat, RetryBackoff)>,
}

impl Loader {
    /// Retire the renderer's texture keys only once the new coat is installed. Until then the old
    /// one stays.
    pub fn update(&mut self, cat: &mut Cat, coat: CatCoat, source: &'static Captures) -> Load {
        if !source.available() {
            if self.active.take().is_some() || self.pending.is_some() {
                self.pending = None;
                cat.set_frames(None);
            }
            return Load::Unavailable;
        }
        // Another coat ends a row of refusals and is worth a try at once.
        self.refused = self.refused.filter(|&(refused, _)| refused == coat);
        if let Some((requested, rx)) = &self.pending {
            let result = match rx.try_recv() {
                Ok(loaded) => loaded,
                Err(mpsc::TryRecvError::Empty) => return Load::Unchanged,
                Err(mpsc::TryRecvError::Disconnected) => Err(Missing::Damaged),
            };
            let current = *requested == coat;
            self.pending = None;
            if current {
                match result {
                    Ok(frames) => {
                        cat.set_frames(Some(frames));
                        self.active = Some(coat);
                        self.refused = None;
                        return Load::Installed;
                    }
                    Err(Missing::Refused) => return self.refuse(cat, coat, source),
                    Err(Missing::Damaged) => return self.fail(cat, coat, source),
                }
            }
        }
        if self.active == Some(coat) {
            return Load::Unchanged;
        }
        if self
            .refused
            .is_some_and(|(_, retry)| !retry.is_due(now_ns()))
        {
            return Load::Unchanged;
        }
        let (tx, rx) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("cat-frames".into())
            .spawn(move || {
                let _ = tx.send(source.load(coat));
            });
        if started.is_err() {
            return self.refuse(cat, coat, source);
        }
        self.pending = Some((coat, rx));
        Load::Unchanged
    }

    fn refuse(&mut self, cat: &mut Cat, coat: CatCoat, source: &Captures) -> Load {
        let (_, retry) = self.refused.get_or_insert((coat, RetryBackoff::REFUSED));
        retry.record_failure(now_ns());
        if retry.failures() < TRIES {
            return Load::Unchanged;
        }
        self.fail(cat, coat, source)
    }

    fn fail(&mut self, cat: &mut Cat, coat: CatCoat, source: &Captures) -> Load {
        source.fail(file(coat));
        cat.set_frames(None);
        self.active = None;
        Load::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Snow,
        cat::{
            frames::tests::corrupt_rest,
            testing::{fixture, fixture_frames},
        },
    };
    use effects_core::{DENSITIES, cat::CatTiming, plow::Plow, visit::Visit};
    use std::sync::{
        LazyLock,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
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

    #[cfg(unix)]
    #[test]
    fn a_coat_that_cannot_be_read_at_first_counts_as_there() {
        use std::os::unix::fs::PermissionsExt;
        let coats = refusing("unread-coat", read);
        let white = coats.dir.join("white.mcat");
        let allow = |mode| {
            std::fs::set_permissions(&white, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(0o000);
        assert!(Captures::new(coats.dir.clone(), |_| {}).available());
        allow(0o644);
        std::fs::write(&white, vec![0; FrameSet::MIN_BYTES]).unwrap();
        assert!(!Captures::new(coats.dir.clone(), |_| {}).available());
        std::fs::remove_file(&white).unwrap();
        assert!(!Captures::new(coats.dir.clone(), |_| {}).available());
        std::fs::remove_dir_all(&coats.dir).unwrap();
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
            ..Loader::default()
        };
        for coat in [CatCoat::Ginger, CatCoat::Grey] {
            let (tx, rx) = mpsc::channel();
            loader.pending = Some((CatCoat::Grey, rx));
            tx.send(Err(Missing::Damaged)).unwrap();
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

    /// A folder with every coat, whose files the system refuses while `refuse` says so.
    fn refusing(name: &str, read: fn(File, usize) -> Option<Bytes>) -> Captures {
        let dir = std::env::temp_dir().join(format!("mistle-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for coat in ["ginger.mcat", "grey.mcat", "black.mcat", "white.mcat"] {
            std::fs::write(dir.join(coat), fixture()).unwrap();
        }
        Captures::new(dir, |_| {}).mapped(read)
    }

    fn settle(
        loader: &mut Loader,
        cat: &mut Cat,
        coat: CatCoat,
        source: &'static Captures,
    ) -> Load {
        let mut state = loader.update(cat, coat, source);
        while loader.pending.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            state = loader.update(cat, coat, source);
        }
        state
    }

    #[test]
    fn a_refused_coat_keeps_the_old_one_and_is_tried_again() {
        static REFUSE: AtomicBool = AtomicBool::new(false);
        static SOURCE: LazyLock<Captures> = LazyLock::new(|| {
            refusing("refused-coat", |file, len| {
                (!REFUSE.load(Relaxed)).then(|| read(file, len))?
            })
        });
        let snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        let mut loader = Loader::default();
        let mut load = |coat| settle(&mut loader, &mut cat, coat, &SOURCE);
        assert_eq!(load(CatCoat::Ginger), Load::Installed);
        REFUSE.store(true, Relaxed);
        assert_eq!(load(CatCoat::Grey), Load::Unchanged);
        REFUSE.store(false, Relaxed);
        assert_eq!(load(CatCoat::Grey), Load::Unchanged, "asked again at once");
        assert_eq!(load(CatCoat::Black), Load::Installed);
        assert!(SOURCE.available());
        assert_eq!(loader.active, Some(CatCoat::Black));
        assert!(cat.drawing.frames.is_some());
        std::fs::remove_dir_all(&SOURCE.dir).unwrap();
    }

    #[test]
    fn going_back_to_the_coat_she_wears_ends_a_row_of_refusals() {
        static REFUSE: AtomicBool = AtomicBool::new(false);
        static SOURCE: LazyLock<Captures> = LazyLock::new(|| {
            refusing("given-up-coat", |file, len| {
                (!REFUSE.load(Relaxed)).then(|| read(file, len))?
            })
        });
        let snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        let mut loader = Loader::default();
        settle(&mut loader, &mut cat, CatCoat::Ginger, &SOURCE);
        REFUSE.store(true, Relaxed);
        for _ in 0..TRIES {
            settle(&mut loader, &mut cat, CatCoat::Grey, &SOURCE);
            assert_eq!(loader.refused.unwrap().1.failures(), 1);
            loader.update(&mut cat, CatCoat::Ginger, &SOURCE);
            assert!(loader.refused.is_none());
        }
        // The next answer for grey is still on its way when she is ginger for a moment.
        let mut retry = RetryBackoff::REFUSED;
        for _ in 1..TRIES {
            retry.record_failure(0);
        }
        let (tx, rx) = mpsc::channel();
        loader.refused = Some((CatCoat::Grey, retry));
        loader.pending = Some((CatCoat::Grey, rx));
        loader.update(&mut cat, CatCoat::Ginger, &SOURCE);
        tx.send(Err(Missing::Refused)).unwrap();
        loader.update(&mut cat, CatCoat::Grey, &SOURCE);
        assert!(SOURCE.available());
        std::fs::remove_dir_all(&SOURCE.dir).unwrap();
    }

    #[test]
    fn files_that_stay_away_end_the_tries() {
        static SOURCE: LazyLock<Captures> = LazyLock::new(|| refusing("gone-coat", |_, _| None));
        let snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        let mut loader = Loader {
            refused: Some((CatCoat::Ginger, RetryBackoff::new(0, 0))),
            ..Loader::default()
        };
        let mut load = || settle(&mut loader, &mut cat, CatCoat::Ginger, &SOURCE);
        for _ in 1..TRIES {
            assert_eq!(load(), Load::Unchanged);
            assert!(SOURCE.available());
        }
        assert_eq!(load(), Load::Unavailable);
        assert!(!SOURCE.available());
        std::fs::remove_dir_all(&SOURCE.dir).unwrap();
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
            ..Loader::default()
        };
        let mut frames = corrupt_rest();
        frames.source = Some(&SOURCE);
        tx.send(Ok(frames)).unwrap();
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
