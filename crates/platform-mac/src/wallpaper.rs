//! Puts our wallpaper on every screen and the previous ones back. `setDesktopImageURL` changes only
//! the current Space; no public API reaches the others.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};

use effects_core::Settings;
use effects_core::wallpaper::change::{Display, Plan};
use effects_core::wallpaper::{self, Variant};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSImageScaling, NSScreen, NSWorkspace, NSWorkspaceDesktopImageAllowClippingKey,
    NSWorkspaceDesktopImageOptionKey, NSWorkspaceDesktopImageScalingKey,
};
use objc2_core_foundation::{CFDictionary, CFRetained, CFType, CFURL};
use objc2_core_graphics::{CGDisplayCopyDisplayMode, CGDisplayMode};
use objc2_foundation::{NSBundle, NSDictionary, NSFileManager, NSNumber, NSString, NSURL};

type Options = Retained<NSDictionary<NSWorkspaceDesktopImageOptionKey, AnyObject>>;

fn current_url(workspace: &NSWorkspace, screen: &NSScreen) -> Option<String> {
    workspace
        .desktopImageURLForScreen(screen)?
        .absoluteString()
        .map(|url| url.to_string())
}

/// AppKit's setter can return before its getter reflects the new URLs.
#[derive(Default)]
pub(crate) struct Pending {
    targets: Vec<(String, String)>,
    restoring: bool,
}

impl Pending {
    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    fn submit(
        &mut self,
        plan: Plan,
        old: &Settings,
        restoring: bool,
        current: impl Fn(usize) -> Option<String>,
        mut persist: impl FnMut(&Settings) -> Result<(), String>,
        mut set: impl FnMut(usize, &str, bool) -> Result<String, String>,
    ) -> Result<(), String> {
        // A failed switch can also request a restore. Keep those originals through
        // the plan's cleanup, just as we do when the user switches the wallpaper off.
        let rollbacks = RefCell::new(Vec::<(String, String)>::new());
        let save = |settings: &Settings| {
            let mut checkpoint = settings.clone();
            if restoring {
                checkpoint
                    .wallpaper_before
                    .clone_from(&old.wallpaper_before);
            } else {
                for (key, url) in rollbacks.borrow().iter() {
                    if checkpoint.wallpaper_before.get(key) != Some(url) {
                        checkpoint.wallpaper_before.push(key, url);
                    }
                }
            }
            persist(&checkpoint)
        };
        let result = plan.execute(old, current, save, |index, text, ours| {
            let key = set(index, text, ours)?;
            if !restoring && !ours {
                rollbacks.borrow_mut().push((key, text.to_owned()));
            } else {
                self.targets.push((key, text.to_owned()));
            }
            Ok(())
        });
        if result.is_err() {
            self.targets = rollbacks.into_inner();
        }
        self.restoring = restoring || result.is_err();
        result
    }

    pub fn check(&self, mtm: MainThreadMarker, next: &mut Settings) -> bool {
        let screens = NSScreen::screens(mtm);
        let workspace = NSWorkspace::sharedWorkspace();
        self.reconcile(next, |key| {
            let screen = screens.iter().find(|s| crate::screen_key(s) == key)?;
            current_url(&workspace, &screen)
        })
    }

    fn reconcile(&self, next: &mut Settings, current: impl Fn(&str) -> Option<String>) -> bool {
        let mut complete = true;
        for (key, target) in &self.targets {
            if current(key).as_ref() != Some(target) {
                complete = false;
            } else if self.restoring && next.wallpaper_before.get(key) == Some(target) {
                next.wallpaper_before.take(key);
            }
        }
        complete
    }
}

const FOLDER: &str = "Contents/Resources/Wallpapers";

/// A signed bundle does not change while running. Keep directory scans out of state broadcasts.
pub(crate) struct Library {
    folder: PathBuf,
    variants: Vec<Variant>,
    pub scenes: Vec<String>,
}

impl Library {
    pub fn bundled() -> Self {
        let folder = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string()).join(FOLDER);
        let variants = wallpaper::variants(&folder);
        let scenes = wallpaper::scenes(&variants);
        Self {
            folder,
            variants,
            scenes,
        }
    }

    /// The desktop keeps the old path when Mistle was moved, or first ran from the disk image.
    fn ours(&self, path: &Path) -> bool {
        let known = |name: &str| {
            Variant::parse(name).is_some()
                && (name.rsplit_once('-'))
                    .is_some_and(|(stem, _)| wallpaper::SCENES.contains(&stem))
        };
        path.parent().is_some_and(|folder| {
            folder == self.folder
                || folder.ends_with(FOLDER)
                    && path.file_name().and_then(|n| n.to_str()).is_some_and(known)
        })
    }

    /// Whether every screen in this Space still shows our picture, but one from where Mistle
    /// used to be.
    pub fn moved(&self, mtm: MainThreadMarker) -> bool {
        let workspace = NSWorkspace::sharedWorkspace();
        let pictures: Vec<_> = NSScreen::screens(mtm)
            .iter()
            .map(|screen| workspace.desktopImageURLForScreen(&screen)?.to_file_path())
            .collect();
        self.left_behind(&pictures)
    }

    fn left_behind(&self, pictures: &[Option<PathBuf>]) -> bool {
        let mut pictures = pictures.iter().map(Option::as_deref);
        (pictures.clone()).all(|p| p.is_some_and(|p| self.ours(p)))
            && pictures.any(|p| p.and_then(Path::parent) != Some(&self.folder))
    }

    /// Match the actual picture in this Space, including its framing. The stored scene
    /// alone cannot tell whether the user has moved to another desktop.
    pub fn active_variant(&self, screen: &NSScreen, scene: &str) -> Option<(u32, u32)> {
        let workspace = NSWorkspace::sharedWorkspace();
        let picture = workspace.desktopImageURLForScreen(screen)?;
        let path = picture.to_file_path()?;
        let size = self.scene_size(&path, scene)?;
        // A manual switch to Fit or Stretch would place the light off its source.
        let options = workspace.desktopImageOptionsForScreen(screen)?;
        let option = |key| options.objectForKey(key)?.downcast::<NSNumber>().ok();
        let scale = option(unsafe { NSWorkspaceDesktopImageScalingKey })?;
        let clip = option(unsafe { NSWorkspaceDesktopImageAllowClippingKey })?;
        (scale.unsignedIntegerValue() == NSImageScaling::ScaleProportionallyUpOrDown.0
            && clip.boolValue())
        .then_some(size)
    }

    fn scene_size(&self, path: &Path, scene: &str) -> Option<(u32, u32)> {
        if path.parent()? != self.folder {
            return None;
        }
        let name = path.file_name()?.to_str()?;
        let variant = self.variants.iter().find(|v| {
            v.file == name && name.rsplit_once('-').is_some_and(|(stem, _)| stem == scene)
        })?;
        Some((variant.width, variant.height))
    }

    fn plan(
        &self,
        screens: &[Retained<NSScreen>],
        next: Settings,
        was_on: bool,
        check: fn(&str) -> bool,
    ) -> Result<Plan, String> {
        let workspace = NSWorkspace::sharedWorkspace();
        let variants = wallpaper::for_scene(&self.variants, next.scene());
        let displays = screens
            .iter()
            .map(|screen| {
                let current = workspace.desktopImageURLForScreen(screen);
                let ours = current
                    .as_ref()
                    .filter(|url| url.isFileURL())
                    .and_then(|url| url.to_file_path())
                    .is_some_and(|p| self.ours(&p));
                let target = pixels(screen)
                    .and_then(|(w, h)| wallpaper::pick(w, h, &variants))
                    .and_then(|v| NSURL::from_file_path(self.folder.join(&v.file)))
                    .and_then(|url| url.absoluteString())
                    .map(|s| s.to_string());
                Display {
                    key: crate::screen_key(screen),
                    current: current
                        .and_then(|url| url.absoluteString())
                        .map(|s| s.to_string()),
                    ours,
                    target,
                }
            })
            .collect::<Vec<_>>();
        Plan::prepare(next, was_on, &displays, check)
    }

    /// This is a hint for Home. Always repeat the checks for the actual request.
    pub fn blocker(&self, mtm: MainThreadMarker, mut settings: Settings) -> Option<String> {
        if self.scenes.is_empty() {
            return None;
        }
        let was_on = std::mem::replace(&mut settings.wallpaper, true);
        let screens = NSScreen::screens(mtm).iter().collect::<Vec<_>>();
        self.plan(&screens, settings, was_on, readable).err()
    }

    pub fn change(
        &self,
        mtm: MainThreadMarker,
        old: &Settings,
        next: Settings,
        persist: impl FnMut(&Settings) -> Result<(), String>,
        pending: &mut Pending,
    ) -> Result<(), String> {
        let screens = NSScreen::screens(mtm).iter().collect::<Vec<_>>();
        let restoring = !next.wallpaper;
        let plan = self.plan(&screens, next, old.wallpaper, valid_picture)?;
        let workspace = NSWorkspace::sharedWorkspace();
        let fill = fill();
        let defaults: Options = NSDictionary::new();
        let current = |index: usize| current_url(&workspace, &screens[index]);
        let set = |index: usize, text: &str, ours: bool| {
            let url =
                NSURL::URLWithString(&NSString::from_str(text)).ok_or("Invalid wallpaper URL.")?;
            let options = if ours { &fill } else { &defaults };
            unsafe {
                workspace.setDesktopImageURL_forScreen_options_error(&url, &screens[index], options)
            }
            .map_err(|e| {
                format!(
                    "Couldn't change the wallpaper. {}",
                    e.localizedDescription()
                )
            })?;
            Ok(crate::screen_key(&screens[index]))
        };
        pending.submit(plan, old, restoring, current, persist, set)
    }
}

fn readable(text: &str) -> bool {
    readable_url(text).is_some()
}

fn readable_url(text: &str) -> Option<Retained<NSURL>> {
    let url = NSURL::URLWithString(&NSString::from_str(text)).filter(|url| url.isFileURL())?;
    let path = url.to_file_path()?;
    (path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
        && url
            .path()
            .is_some_and(|p| NSFileManager::defaultManager().isReadableFileAtPath(&p)))
    .then_some(url)
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithURL(url: &CFURL, options: *const CFDictionary) -> *mut CFType;
    fn CGImageSourceCopyPropertiesAtIndex(
        source: &CFType,
        index: usize,
        options: *const CFDictionary,
    ) -> *mut CFDictionary;
}

/// Ask ImageIO for the first frame's metadata only when changing a wallpaper. A regular file
/// alone may be a placeholder or have invalid contents. Never decode full-size pixels in Home.
fn valid_picture(text: &str) -> bool {
    let Some(url) = readable_url(text) else {
        return false;
    };
    // Both ImageIO calls transfer a +1 object or return null. NSURL bridges to CFURL.
    unsafe {
        let source = CGImageSourceCreateWithURL((*url).as_ref(), ptr::null());
        let Some(source) = NonNull::new(source) else {
            return false;
        };
        let source = CFRetained::from_raw(source);
        NonNull::new(CGImageSourceCopyPropertiesAtIndex(&source, 0, ptr::null()))
            .map(|p| CFRetained::from_raw(p))
            .is_some()
    }
}

/// The panel's pixels, from its display mode: a scaled mode's backing size differs.
fn pixels(screen: &NSScreen) -> Option<(u32, u32)> {
    let mode = CGDisplayCopyDisplayMode(crate::display(screen))?;
    let width = u32::try_from(CGDisplayMode::pixel_width(Some(&mode))).ok()?;
    let height = u32::try_from(CGDisplayMode::pixel_height(Some(&mode))).ok()?;
    Some((width, height))
}

/// Fills the screen, cropping what is over rather than leaving bars.
fn fill() -> Options {
    let scaling =
        NSNumber::numberWithUnsignedInteger(NSImageScaling::ScaleProportionallyUpOrDown.0);
    let clipping = NSNumber::numberWithBool(true);
    let keys = unsafe {
        [
            NSWorkspaceDesktopImageScalingKey,
            NSWorkspaceDesktopImageAllowClippingKey,
        ]
    };
    NSDictionary::from_slices(&keys, &[&*scaling, &*clipping])
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Screen {
        key: &'static str,
        pixels: (u32, u32),
        picture: RefCell<String>,
    }

    impl Screen {
        fn picture(&self) -> String {
            self.picture.borrow().clone()
        }
    }

    fn change(
        disk: &mut Settings,
        screens: &[&Screen],
        scene: Option<&str>,
    ) -> Result<Pending, String> {
        let mut next = disk.clone();
        next.wallpaper = scene.is_some();
        if let Some(scene) = scene {
            next.wallpaper_scene = Some(scene.into());
        }
        let files = [
            "aurora-fjord-3840x2160.heic",
            "aurora-fjord-3840x2400.heic",
            "aurora-fjord-5120x2160.heic",
            "pine-valley-3840x2160.heic",
            "pine-valley-3840x2400.heic",
            "pine-valley-5120x2160.heic",
        ]
        .map(|file| Variant::parse(file).unwrap());
        let variants = wallpaper::for_scene(&files, next.scene());
        let displays = screens
            .iter()
            .map(|s| Display {
                key: s.key.into(),
                current: Some(s.picture()),
                ours: s.picture.borrow().starts_with("/bundle/"),
                target: wallpaper::pick(s.pixels.0, s.pixels.1, &variants)
                    .map(|v| format!("/bundle/{}", v.file)),
            })
            .collect::<Vec<_>>();
        let plan = Plan::prepare(next, disk.wallpaper, &displays, |_| true)?;
        let mut pending = Pending::default();
        pending.submit(
            plan,
            &disk.clone(),
            scene.is_none(),
            |i| Some(screens[i].picture()),
            |s| {
                disk.clone_from(s);
                Ok(())
            },
            |i, url, ours| {
                assert_eq!(ours, url.starts_with("/bundle/"));
                screens[i].picture.replace(url.into());
                Ok(screens[i].key.into())
            },
        )?;
        Ok(pending)
    }

    #[test]
    fn a_reconnected_ultrawide_follows_the_scene_and_restores_only_in_its_own_space() {
        let mut disk = Settings::default();
        let laptop = Screen {
            key: "laptop",
            pixels: (3024, 1964),
            picture: RefCell::new("lake.jpg".into()),
        };
        let wide = Screen {
            key: "wide",
            pixels: (3440, 1440),
            picture: RefCell::new("forest.jpg".into()),
        };
        let fjord = Some("aurora-fjord");
        let pine = Some("pine-valley");
        change(&mut disk, &[&laptop, &wide], fjord).unwrap();
        assert_eq!(laptop.picture(), "/bundle/aurora-fjord-3840x2400.heic");
        assert_eq!(wide.picture(), "/bundle/aurora-fjord-5120x2160.heic");

        change(&mut disk, &[&laptop], pine).unwrap();
        assert_eq!(laptop.picture(), "/bundle/pine-valley-3840x2400.heic");
        assert_eq!(disk.wallpaper_before.get("wide"), Some("forest.jpg"));
        let pending = change(&mut disk, &[&wide, &laptop], pine).unwrap();
        assert_eq!(wide.picture(), "/bundle/pine-valley-5120x2160.heic");
        assert_eq!(pending.targets, [("wide".into(), wide.picture())]);

        let winter = wide.picture.replace("manual.jpg".into());
        assert!(!pending.reconcile(&mut disk, |_| Some(wide.picture())));
        let before = disk.clone();
        assert!(change(&mut disk, &[&laptop, &wide], fjord).is_err());
        assert_eq!(disk, before);
        assert_eq!(laptop.picture(), "/bundle/pine-valley-3840x2400.heic");
        let off = change(&mut disk, &[&laptop, &wide], None).unwrap();
        assert!(!disk.wallpaper);
        assert_eq!(disk.wallpaper_before, before.wallpaper_before);
        assert_eq!(laptop.picture(), "lake.jpg");
        assert!(off.reconcile(&mut disk, |key| (key == "laptop").then(|| laptop.picture())));
        assert_eq!(disk.wallpaper_before.get("laptop"), None);
        assert!(change(&mut disk, &[&wide], None).unwrap().is_empty());
        assert_eq!(wide.picture(), "manual.jpg");
        assert_eq!(disk.wallpaper_before.get("wide"), Some("forest.jpg"));

        let again = change(&mut disk, &[&wide], fjord).unwrap();
        assert!(again.reconcile(&mut disk, |_| Some(wide.picture())));
        assert_eq!(wide.picture(), "/bundle/aurora-fjord-5120x2160.heic");
        let off = change(&mut disk, &[&wide], None).unwrap();
        assert!(off.reconcile(&mut disk, |_| Some(wide.picture())));
        assert_eq!(wide.picture(), "manual.jpg");

        wide.picture.replace(winter);
        let retry = change(&mut disk, &[&wide], None).unwrap();
        assert_eq!(wide.picture(), "forest.jpg");
        assert!(!retry.reconcile(&mut disk, |_| None));
        assert_eq!(disk.wallpaper_before.get("wide"), Some("forest.jpg"));
        assert!(retry.reconcile(&mut disk, |_| Some(wide.picture())));
        assert!(disk.wallpaper_before.0.is_empty());
    }

    #[test]
    fn motion_requires_the_exact_picture_in_this_bundle() {
        let folder = PathBuf::from("/bundle");
        let file = "aurora-fjord-3840x2400.heic";
        let library = Library {
            folder: folder.clone(),
            variants: vec![Variant::parse(file).unwrap()],
            scenes: vec!["aurora-fjord".into()],
        };
        let size = |path: PathBuf| library.scene_size(&path, "aurora-fjord");
        assert_eq!(size(folder.join(file)), Some((3840, 2400)));
        assert_eq!(size(PathBuf::from("/photos").join(file)), None);
        assert_eq!(size(folder.join("aurora-fjord-123x456.heic")), None);
        assert_eq!(library.scene_size(&folder.join(file), "pine-valley"), None);
    }

    #[test]
    fn our_picture_is_known_after_mistle_was_moved() {
        let picture = |app: &str, file: &str| PathBuf::from(app).join(FOLDER).join(file);
        let app = "/Applications/Mistle.app";
        let library = Library {
            folder: PathBuf::from(app).join(FOLDER),
            variants: Vec::new(),
            scenes: Vec::new(),
        };
        let file = "aurora-fjord-3840x2400.heic";
        let here = picture(app, file);
        let image = picture("/Volumes/Mistle/Mistle.app", file);
        assert!(library.ours(&here) && library.ours(&image));
        assert!(!library.ours(&PathBuf::from("/Users/a/Pictures").join(file)));
        assert!(!library.ours(&picture("/Applications/Other.app", "lake-3840x2400.heic")));

        let photo = PathBuf::from("/Users/a/lake.jpg");
        let left_behind = |pictures: &[&PathBuf]| {
            let pictures: Vec<_> = pictures.iter().map(|&p| Some(p.clone())).collect();
            library.left_behind(&pictures)
        };
        assert!(left_behind(&[&image]) && left_behind(&[&here, &image]));
        assert!(!left_behind(&[&here]) && !left_behind(&[&image, &photo]) && !left_behind(&[]));
    }

    #[test]
    fn wait_for_the_exact_scene_without_forgetting_the_original() {
        let mut next = Settings {
            wallpaper: true,
            ..Default::default()
        };
        next.wallpaper_before.remember("A", "photo", false);
        let pending = Pending {
            targets: vec![("A".into(), "pine".into())],
            restoring: false,
        };
        for old in ["photo", "fjord"] {
            assert!(!pending.reconcile(&mut next, |_| Some(old.into())));
        }
        assert!(pending.reconcile(&mut next, |_| Some("pine".into())));
        assert_eq!(next.wallpaper_before.get("A"), Some("photo"));
    }

    #[test]
    fn rollback_keeps_the_original_until_the_display_confirms_it() {
        for already_on in [false, true] {
            let mut old = Settings {
                wallpaper: already_on,
                ..Settings::default()
            };
            old.wallpaper_before.remember("offline", "other.jpg", false);
            let mut next = old.clone();
            next.wallpaper = true;
            let screens = ["A", "B"].map(|key| Display {
                key: key.into(),
                current: Some(format!("{key}.jpg")),
                ours: false,
                target: Some("winter".into()),
            });
            let plan = Plan::prepare(next, old.wallpaper, &screens, |_| true).unwrap();
            let mut disk = old.clone();
            let mut pending = Pending::default();
            let mut requests = Vec::new();
            let result = pending.submit(
                plan,
                &old,
                false,
                |i| screens[i].current.clone(),
                |s| {
                    disk = s.clone();
                    Ok(())
                },
                |i, url, _| {
                    requests.push((i, url.to_owned()));
                    if i == 1 {
                        return Err("second screen refused".into());
                    }
                    Ok(screens[i].key.clone())
                },
            );
            assert_eq!(result, Err("second screen refused".into()));
            assert_eq!(
                requests,
                [
                    (0, "winter".into()),
                    (1, "winter".into()),
                    (0, "A.jpg".into())
                ]
            );
            assert_eq!(disk.wallpaper, already_on);
            assert_eq!(disk.wallpaper_before.get("B"), None);
            assert_eq!(disk.wallpaper_before.get("A"), Some("A.jpg"));
            assert!(!pending.reconcile(&mut disk, |_| None));
            assert!(!pending.reconcile(&mut disk, |_| Some("winter".into())));
            assert_eq!(disk.wallpaper_before.get("A"), Some("A.jpg"));
            assert!(pending.reconcile(&mut disk, |_| Some("A.jpg".into())));
            assert_eq!(disk, old);
        }
    }

    #[test]
    fn release_only_confirmed_originals_even_if_a_display_disconnects() {
        let mut old = Settings {
            wallpaper: true,
            ..Settings::default()
        };
        old.wallpaper_before.remember("A", "a.jpg", false);
        old.wallpaper_before.remember("B", "b.jpg", false);
        let mut next = old.clone();
        next.wallpaper = false;
        let screens = ["B", "A"].map(|key| Display {
            key: key.into(),
            current: Some("pine".into()),
            ours: true,
            target: None,
        });
        let plan = Plan::prepare(next.clone(), true, &screens, |_| true).unwrap();
        let mut pending = Pending::default();
        pending
            .submit(
                plan,
                &old,
                true,
                |i| screens[i].current.clone(),
                |s| {
                    assert_eq!(s, &next);
                    Ok(())
                },
                |i, _, _| Ok(screens[i].key.clone()),
            )
            .unwrap();
        let before = next.clone();
        assert!(!pending.reconcile(&mut next, |_| Some("pine".into())));
        assert_eq!(next, before);
        assert!(!pending.reconcile(&mut next, |key| (key == "A").then(|| "a.jpg".into())));
        assert_eq!(next.wallpaper_before.get("A"), None);
        assert_eq!(next.wallpaper_before.get("B"), Some("b.jpg"));
        assert!(pending.reconcile(&mut next, |key| Some(format!("{}.jpg", key.to_lowercase()))));
        assert!(next.wallpaper_before.0.is_empty());
    }

    #[test]
    fn a_missing_or_unrecognised_file_is_not_a_recovery_picture() {
        let dir = std::env::temp_dir().join(format!("mistle wallpaper {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("old picture.jpg");
        let url = |path: &std::path::Path| {
            NSURL::from_file_path(path)
                .unwrap()
                .absoluteString()
                .unwrap()
                .to_string()
        };
        let old = url(&file);
        assert!(!valid_picture("https://example.invalid/image.jpg"));
        assert!(!valid_picture(&url(&dir)));
        std::fs::write(&file, b"").unwrap();
        assert!(!valid_picture(&old));
        std::fs::write(&file, b"not a picture").unwrap();
        assert!(!valid_picture(&old));
        std::fs::remove_file(&file).unwrap();
        assert!(!valid_picture(&old));
        let art = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/art/wallpapers/winter/aurora-fjord");
        for name in ["16x9.heic", "preview-night.jpg"] {
            assert!(valid_picture(&url(&art.join(name))));
        }
        std::fs::remove_dir(dir).unwrap();
    }
}
