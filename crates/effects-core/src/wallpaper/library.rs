//! The wallpapers as one picture per part of the day, for desktops without dynamic HEIC:
//! `<scene>-<width>x<height>.json` says which picture shows from when.

use std::path::{Path, PathBuf};

use super::schedule::{Schedule, TimeOfDay};
use super::{Variant, pick, scenes};

#[derive(Clone, Debug, Default)]
pub struct Library {
    folder: PathBuf,
    entries: Vec<(Variant, Schedule)>,
    scenes: Vec<String>,
}

fn filled(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn schedule(folder: &Path, name: &str) -> Result<Schedule, String> {
    let text = std::fs::read_to_string(folder.join(name)).map_err(|e| e.to_string())?;
    let schedule = Schedule::parse(&text)?;
    let mut frames = schedule.frames().iter();
    match frames.find(|frame| !filled(&folder.join(&frame.file))) {
        Some(frame) => Err(format!("{} is missing", frame.file)),
        None if schedule.is_empty() => Err("it names no picture".into()),
        None => Ok(schedule),
    }
}

impl Library {
    /// Leaves out a schedule that can't be read or lacks a picture.
    pub fn load(folder: PathBuf) -> Self {
        let mut entries: Vec<_> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let variant = Variant::parse_schedule(entry.ok()?.file_name().to_str()?)?;
                match schedule(&folder, &variant.file) {
                    Ok(schedule) => Some((variant, schedule)),
                    Err(e) => {
                        eprintln!("wallpaper {}: {e}", variant.file);
                        None
                    }
                }
            })
            .collect();
        entries.sort_by(|(a, _), (b, _)| a.file.cmp(&b.file));
        let variants: Vec<_> = entries.iter().map(|(v, _)| v.clone()).collect();
        Self {
            folder,
            scenes: scenes(&variants),
            entries,
        }
    }

    pub fn scenes(&self) -> &[String] {
        &self.scenes
    }

    /// What `scene` shows at `now` on a screen of this size, or of these proportions.
    pub fn picture(&self, scene: &str, size: [u32; 2], now: TimeOfDay) -> Option<PathBuf> {
        let variants: Vec<_> = self
            .entries
            .iter()
            .filter(|(v, _)| v.belongs_to(scene))
            .map(|(v, _)| v.clone())
            .collect();
        let best = pick(size[0], size[1], &variants)?;
        let (_, schedule) = self.entries.iter().find(|(v, _)| v == best)?;
        Some(self.folder.join(schedule.at(now)?.file))
    }

    /// The size of the drawing that the picture called `file` is, if it belongs to `scene`.
    pub fn size(&self, scene: &str, file: &str) -> Option<[u32; 2]> {
        let (variant, _) = self.entries.iter().find(|(variant, schedule)| {
            variant.belongs_to(scene) && schedule.frames().iter().any(|f| f.file == file)
        })?;
        Some([variant.width, variant.height])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_shows_the_picture_of_the_hour_in_the_shape_of_the_screen() {
        let dir = std::env::temp_dir().join(format!("mistle-library-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |stem: &str, pictures: &[&str]| {
            for picture in pictures {
                std::fs::write(dir.join(format!("{stem}-{picture}.jpg")), "x").unwrap();
            }
            let frames = format!(
                r#"{{"frames":[{{"file":"{stem}-0.jpg","from":"06:30"}},{{"file":"{stem}-1.jpg","from":"22:00"}}]}}"#
            );
            std::fs::write(dir.join(format!("{stem}.json")), frames).unwrap();
        };
        write("pine-valley-3840x2160", &["0", "1"]);
        write("pine-valley-5120x2160", &["0", "1"]);
        write("alpine-village-3840x2160", &["0"]);
        let library = Library::load(dir.clone());
        assert_eq!(library.scenes(), ["pine-valley"], "one lacks its night");
        let shown = |size, hour| {
            let now = TimeOfDay::from_hm(hour, 0).unwrap();
            let picture = library.picture("pine-valley", size, now)?;
            let name = picture.file_name()?.to_str()?.to_owned();
            let [width, _] = library.size("pine-valley", &name)?;
            assert_eq!(library.size("aurora-fjord", &name), None);
            Some((name, width))
        };
        let expected = |file: &str, width| Some((file.to_owned(), width));
        let normal = "pine-valley-3840x2160";
        assert_eq!(
            shown([1920, 1080], 12),
            expected(&format!("{normal}-0.jpg"), 3840)
        );
        assert_eq!(
            shown([1920, 1080], 3),
            expected(&format!("{normal}-1.jpg"), 3840)
        );
        assert_eq!(
            shown([3440, 1440], 12),
            expected("pine-valley-5120x2160-0.jpg", 5120)
        );
        let noon = TimeOfDay::from_hm(12, 0).unwrap();
        assert_eq!(library.picture("alpine-village", [1920, 1080], noon), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
