//! Optional 3D captures. Only the directory probe runs synchronously, once per process.
use super::{COATS, CatCoat, coat_name};
use effects_render::cat::FrameSet;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[cfg(any(windows, test))]
use {effects_render::cat::Cat, std::sync::mpsc};

const MAX_BYTES: u64 = 64 << 20;

fn path(dir: &Path, coat: CatCoat) -> PathBuf {
    dir.join(coat_name(coat)).with_extension("mcat")
}

fn valid_folder(dir: &Path) -> bool {
    COATS.into_iter().all(|coat| {
        let Ok(mut src) = File::open(path(dir, coat)) else {
            return false;
        };
        let mut signature = [0; 8];
        src.metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES)
            && src.read_exact(&mut signature).is_ok()
            && &signature == FrameSet::SIGNATURE
    })
}

pub(super) fn folder() -> Option<&'static Path> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::var_os("MISTLE_CAT_CAPTURES")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(std::env::current_exe().ok()?.parent()?.join("Cat3D")))?;
        valid_folder(&dir).then_some(dir)
    })
    .as_deref()
}

#[cfg(any(windows, test))]
fn load(path: &Path) -> Option<FrameSet> {
    // Recheck the limit in case a file changed after the initial probe.
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let len = metadata.len();
    if !metadata.is_file() || len > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(len as usize + 1);
    file.take(len + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 != len {
        return None;
    }
    FrameSet::parse(bytes)
}

#[cfg(any(windows, test))]
#[derive(Default)]
pub(super) enum Preview {
    #[default]
    Off,
    Loading {
        coat: Option<CatCoat>,
        rx: mpsc::Receiver<Option<FrameSet>>,
    },
    Active(CatCoat),
    Failed(CatCoat),
}

#[cfg(any(windows, test))]
impl Preview {
    pub(super) fn active(&self) -> bool {
        matches!(self, Self::Active(_))
    }

    pub(super) fn fail(&mut self, cat: &mut Cat) {
        if let Self::Active(coat) = *self {
            cat.set_frames(None);
            *self = Self::Failed(coat);
        }
    }

    pub(super) fn update(&mut self, cat: &mut Cat, coat: CatCoat, dir: Option<&Path>) {
        let Some(dir) = dir else {
            if self.active() {
                cat.set_frames(None);
            }
            // Dropping the receiver also cancels delivery to a future resident.
            *self = Self::Off;
            return;
        };
        match self {
            Self::Active(id) | Self::Failed(id) if *id == coat => return,
            Self::Active(_) => cat.set_frames(None),
            Self::Loading { coat: id, rx } => {
                // Coalesce rapid coat switches into one pending read. Once superseded,
                // a result stays stale even if the user switches back before it arrives.
                if *id != Some(coat) {
                    *id = None;
                }
                let result = match rx.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(mpsc::TryRecvError::Disconnected) => None,
                    Ok(frames) => frames,
                };
                if id.is_some() {
                    if let Some(frames) = result {
                        cat.set_frames(Some(frames));
                        *self = Self::Active(coat);
                    } else {
                        *self = Self::Failed(coat);
                    }
                    return;
                }
            }
            Self::Off | Self::Failed(_) => {}
        }
        let file = path(dir, coat);
        let (tx, rx) = mpsc::channel();
        let task = std::thread::Builder::new()
            .name("cat-frames".into())
            .spawn(move || {
                let _ = tx.send(load(&file));
            });
        *self = if task.is_ok() {
            Self::Loading {
                coat: Some(coat),
                rx,
            }
        } else {
            Self::Failed(coat)
        };
    }
}

#[cfg(test)]
pub(super) fn captures() -> Option<PathBuf> {
    if let Some(dir) = folder() {
        return Some(dir.to_owned());
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/art/cat-3d");
    if !dir.exists() {
        return None;
    }
    assert!(valid_folder(&dir), "invalid captures in {}", dir.display());
    Some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{cat::plan_drawing, plan::ball_ranges};
    use effects_core::{
        DENSITIES, ObjectLayer,
        cat::{CatTiming, State},
        objects::Desk,
        plow::Plow,
        visit::Visit,
    };
    use effects_render::{Snow, cat::Play};
    use std::time::{Duration, Instant};

    fn poll(preview: &mut Preview, cat: &mut Cat, coat: CatCoat, dir: &Path) {
        let start = Instant::now();
        loop {
            preview.update(cat, coat, Some(dir));
            if !matches!(preview, Preview::Loading { .. }) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "loading {coat:?}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn step(cat: &mut Cat, snow: &Snow) {
        cat.step(snow, None, &Visit::default(), &Plow::default());
    }

    #[test]
    fn stale_reads_are_discarded_and_a_bad_coat_stays_in_2d() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!("mistle-win-cat-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        assert!(!valid_folder(&dir));
        for file in ["ginger.mcat", "grey.mcat", "black.mcat", "white.mcat"] {
            fs::write(dir.join(file), FrameSet::SIGNATURE).unwrap();
        }
        assert!(valid_folder(&dir));
        fs::write(dir.join("black.mcat"), b"MCAT3D10").unwrap();
        assert!(!valid_folder(&dir));
        fs::write(dir.join("black.mcat"), FrameSet::SIGNATURE).unwrap();

        let snow = Snow::new(256., 144., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        let coat = CatCoat::Ginger;
        let (tx, rx) = mpsc::channel();
        let mut preview = Preview::Loading {
            coat: Some(coat),
            rx,
        };
        preview.update(&mut cat, CatCoat::Grey, Some(&dir));
        tx.send(None).unwrap();
        preview.update(&mut cat, coat, Some(&dir));
        // The old failure must not latch for a fresh request of the same colour.
        assert!(matches!(preview, Preview::Loading { coat: Some(id), .. } if id == coat));
        poll(&mut preview, &mut cat, coat, &dir);
        assert!(matches!(preview, Preview::Failed(id) if id == coat));
        preview.update(&mut cat, coat, Some(&dir));
        assert!(matches!(preview, Preview::Failed(_)));
        step(&mut cat, &snow);
        assert!(cat.drawing.preview_frame().is_none());
        assert!(plan_drawing(cat.visible().unwrap()).unwrap().vertex_count > 12);

        let (tx, rx) = mpsc::channel();
        preview = Preview::Loading {
            coat: Some(coat),
            rx,
        };
        preview.update(&mut cat, coat, None);
        assert!(tx.send(None).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn real_coats_switch_without_reusing_pixels_and_release_on_opt_out() {
        let Some(dir) = captures() else { return };
        let snow = Snow::new(256., 144., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        let mut preview = Preview::Off;
        let mut bodies = Vec::new();
        assert_eq!(FrameSet::SIZE, [224, 432]);
        for coat in COATS {
            preview.update(&mut cat, coat, Some(&dir));
            assert!(matches!(preview, Preview::Loading { .. }));
            assert!(cat.drawing.preview_frame().is_none());
            step(&mut cat, &snow);
            assert!(cat.drawing.preview_frame().is_none());
            poll(&mut preview, &mut cat, coat, &dir);
            assert!(preview.active());
            step(&mut cat, &snow);
            let drawing = cat.visible().unwrap();
            let (_, pixels) = drawing.preview_frame().unwrap();
            assert_eq!(pixels.len(), 224 * 144 * 4 * 2);
            let (body, mask) = pixels.split_at(pixels.len() / 2);
            let (edges, over) = effects_render::premultiplied_check(body);
            assert!(edges > 0 && over == 0);
            assert!(!bodies.iter().any(|prev| prev == body));
            bodies.push(body.to_vec());
            assert!(mask.chunks_exact(4).any(|p| p[3] > 0));
            assert!(drawing.vertices()[4..8].iter().all(|v| v.feather == 1.));
            let plan = plan_drawing(drawing).unwrap();
            assert_eq!(
                (plan.vertex_count, plan.index_count, plan.grasp()),
                (8, 12, None)
            );
        }
        preview.update(&mut cat, CatCoat::White, None);
        step(&mut cat, &snow);
        assert!(cat.drawing.preview_frame().is_none());
        assert!(cat.drawing.vertices().len() > 12);
    }

    #[test]
    fn real_catch_uses_desktop_timing_and_sandwiches_one_ball_between_the_quads() {
        let Some(dir) = captures() else { return };
        let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        // Force the decision to pounce, but leave all clip durations and cues at
        // the 2D defaults. Only set_frames should switch the schedule to 3D.
        let timing = CatTiming {
            pounce_percent: 100,
            ..CatTiming::default()
        };
        let mut cat = Cat::new(17, &snow, timing);
        let mut preview = Preview::Off;
        poll(&mut preview, &mut cat, CatCoat::Ginger, &dir);
        let mut desk = Desk::new(576., 324., &[]);
        let mut held = 0;
        for tick in 0..360 {
            if tick == 1 {
                let x = f64::from(cat.drawing.uniforms.anchor[0]) + 66.;
                desk.add(x);
                assert!(desk.grab([x, 316.], 0.));
                desk.drag([x + 10.5, 308.1], 0.1);
                desk.drag([x, 306.], 0.17);
                desk.release(0.17);
            }
            snow.step_objects_with_cat(
                &mut desk,
                ObjectLayer::Moving,
                &[],
                f64::from(tick) / 30.,
                Some(0),
                Some(Play {
                    cat: &mut cat,
                    idle: None,
                    visit: &Visit::default(),
                    plow: &Plow::default(),
                }),
            );
            let drawing = cat.visible().unwrap();
            let plan = plan_drawing(drawing).unwrap();
            assert_eq!(plan.grasp(), desk.grasp_index());
            if plan.grasp().is_some() {
                held += 1;
                assert_eq!(cat.state(), State::Hug);
                assert_eq!(drawing.preview_frame().unwrap().1.len(), 224 * 432 * 4);
                assert_eq!(plan.before.unwrap().index_count, 12);
                let paws = plan.after.unwrap();
                assert_eq!((paws.start_index, paws.index_count), (12, 6));
                assert_eq!(snow.params().ball_count, 1);
                assert!(
                    ball_ranges(1, plan.grasp())
                        .into_iter()
                        .all(|range| range.is_empty())
                );
            } else if held > 0 {
                assert_eq!(plan.index_count, 12);
                break;
            }
        }
        let release_ms = CatTiming::desktop()
            .clip(State::Hug)
            .markers
            .last()
            .unwrap()
            .0[0];
        assert!(
            (held as f64 * 1000. / 30. - release_ms as f64).abs() < 34.,
            "held for {held} ticks"
        );
        preview.fail(&mut cat);
        step(&mut cat, &snow);
        assert!(cat.drawing.preview_frame().is_none());
    }
}
