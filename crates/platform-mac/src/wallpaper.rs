//! Puts our wallpaper on every screen and the previous ones back. `setDesktopImageURL` changes only
//! the current Space; no public API reaches the others.

use std::path::PathBuf;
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

/// AppKit's setter can return before its getter reflects the new URLs.
#[derive(Default)]
pub(crate) struct Pending(Vec<(String, String)>);

impl Pending {
    pub fn check(&self, mtm: MainThreadMarker, next: &mut Settings) -> bool {
        let screens = NSScreen::screens(mtm);
        let workspace = NSWorkspace::sharedWorkspace();
        self.reconcile(next, |key| {
            let screen = screens.iter().find(|s| crate::screen_key(s) == key)?;
            workspace
                .desktopImageURLForScreen(&screen)?
                .absoluteString()
                .map(|url| url.to_string())
        })
    }

    fn reconcile(&self, next: &mut Settings, current: impl Fn(&str) -> Option<String>) -> bool {
        let mut complete = true;
        for (key, target) in &self.0 {
            if current(key).as_ref() != Some(target) {
                complete = false;
            } else if !next.wallpaper && next.wallpaper_before.get(key) == Some(target) {
                next.wallpaper_before.take(key);
            }
        }
        complete
    }
}

/// A signed bundle does not change while running. Keep directory scans out of state broadcasts.
pub(crate) struct Library {
    folder: PathBuf,
    variants: Vec<Variant>,
    pub scenes: Vec<String>,
}

impl Library {
    pub fn bundled() -> Self {
        let folder = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string())
            .join("Contents/Resources/Wallpapers");
        let variants = wallpaper::variants(&folder);
        let scenes = wallpaper::scenes(&variants);
        Self {
            folder,
            variants,
            scenes,
        }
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

    fn scene_size(&self, path: &std::path::Path, scene: &str) -> Option<(u32, u32)> {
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
                    .is_some_and(|p| p.parent() == Some(self.folder.as_path()));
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
        Plan::prepare(next, &displays, check)
    }

    /// This is a hint for Home. Always repeat the checks for the actual request.
    pub fn blocker(&self, mtm: MainThreadMarker, mut settings: Settings) -> Option<String> {
        if self.scenes.is_empty() {
            return None;
        }
        settings.wallpaper = true;
        let screens = NSScreen::screens(mtm).iter().collect::<Vec<_>>();
        self.plan(&screens, settings, readable).err()
    }

    pub fn change(
        &self,
        mtm: MainThreadMarker,
        old: &Settings,
        next: Settings,
        mut persist: impl FnMut(&Settings) -> Result<(), String>,
    ) -> Result<Option<Pending>, String> {
        let screens = NSScreen::screens(mtm).iter().collect::<Vec<_>>();
        let restoring = !next.wallpaper;
        let plan = self.plan(&screens, next, valid_picture)?;
        let workspace = NSWorkspace::sharedWorkspace();
        let fill = fill();
        let defaults: Options = NSDictionary::new();
        let mut pending = Pending::default();
        let save = |settings: &Settings| {
            if restoring {
                // Keep recovery URLs on disk until macOS confirms the restoration.
                let mut checkpoint = settings.clone();
                checkpoint
                    .wallpaper_before
                    .clone_from(&old.wallpaper_before);
                persist(&checkpoint)
            } else {
                persist(settings)
            }
        };
        plan.execute(old, save, |index, text, ours| {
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
            pending
                .0
                .push((crate::screen_key(&screens[index]), text.to_owned()));
            Ok(())
        })?;
        Ok((!pending.0.is_empty()).then_some(pending))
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
    fn wait_for_the_exact_scene_without_forgetting_the_original() {
        let mut next = Settings {
            wallpaper: true,
            ..Default::default()
        };
        next.wallpaper_before.remember("A", "photo", false);
        let pending = Pending(vec![("A".into(), "pine".into())]);
        for old in ["photo", "fjord"] {
            assert!(!pending.reconcile(&mut next, |_| Some(old.into())));
        }
        assert!(pending.reconcile(&mut next, |_| Some("pine".into())));
        assert_eq!(next.wallpaper_before.get("A"), Some("photo"));
    }

    #[test]
    fn release_only_confirmed_originals_even_if_a_display_disconnects() {
        let mut next = Settings::default();
        next.wallpaper_before.remember("A", "a.jpg", false);
        next.wallpaper_before.remember("B", "b.jpg", false);
        let pending = Pending(vec![
            ("B".into(), "b.jpg".into()),
            ("A".into(), "a.jpg".into()),
        ]);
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
