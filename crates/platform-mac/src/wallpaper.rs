//! Puts our wallpaper on every screen and the previous ones back. `setDesktopImageURL` changes only
//! the current Space; no public API reaches the others.

use std::path::{Path, PathBuf};

use effects_core::wallpaper::{self, Previous, Variant};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSImageScaling, NSScreen, NSWorkspace, NSWorkspaceDesktopImageAllowClippingKey,
    NSWorkspaceDesktopImageOptionKey, NSWorkspaceDesktopImageScalingKey,
};
use objc2_core_graphics::{CGDisplayCopyDisplayMode, CGDisplayMode};
use objc2_foundation::{NSBundle, NSDictionary, NSNumber, NSString, NSURL};

type Options = Retained<NSDictionary<NSWorkspaceDesktopImageOptionKey, AnyObject>>;

/// The wallpapers in the app bundle; none when the agent runs on its own, as from `cargo run`.
pub(crate) fn folder() -> Option<PathBuf> {
    let path = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string())
        .join("Contents/Resources/Wallpapers");
    path.is_dir().then_some(path)
}

/// The wallpaper files in `folder`, by name.
pub(crate) fn variants(folder: &Path) -> Vec<Variant> {
    let mut list: Vec<Variant> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| Variant::parse(entry.ok()?.file_name().to_str()?))
        .collect();
    list.sort_by(|a, b| a.file.cmp(&b.file));
    list
}

/// Puts the wallpaper from `folder` that suits each screen on it, remembering what it showed.
/// Goes on past a screen that fails; returns every failure.
pub(crate) fn apply(
    mtm: MainThreadMarker,
    folder: &Path,
    previous: &mut Previous,
) -> Result<(), String> {
    let list = variants(folder);
    let workspace = NSWorkspace::sharedWorkspace();
    let options = fill();
    let mut errors = Vec::new();
    for screen in NSScreen::screens(mtm) {
        let key = crate::screen_key(&screen);
        let Some((width, height)) = pixels(&screen) else {
            errors.push(format!("{key}: no display mode"));
            continue;
        };
        let Some(variant) = wallpaper::pick(width, height, &list) else {
            errors.push(format!("{key}: no wallpaper for {width}x{height}"));
            continue;
        };
        let current = workspace.desktopImageURLForScreen(&screen);
        let file = folder.join(&variant.file);
        let url = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
        match unsafe {
            workspace.setDesktopImageURL_forScreen_options_error(&url, &screen, &options)
        } {
            Ok(()) => {
                if let Some(current) = current {
                    let ours = current
                        .path()
                        .is_some_and(|p| Path::new(&p.to_string()).starts_with(folder));
                    if let Some(text) = current.absoluteString() {
                        previous.remember(&key, &text.to_string(), ours);
                    }
                }
            }
            Err(e) => errors.push(format!("{key}: {}", e.localizedDescription())),
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Puts back what each connected screen showed before ours. Screens not connected now keep theirs
/// remembered.
pub(crate) fn restore(mtm: MainThreadMarker, previous: &mut Previous) -> Result<(), String> {
    let workspace = NSWorkspace::sharedWorkspace();
    // macOS's own defaults: our fill-and-clip options are no longer wanted.
    let options: Options = NSDictionary::new();
    let mut errors = Vec::new();
    let mut restored = Vec::new();
    for screen in NSScreen::screens(mtm) {
        let key = crate::screen_key(&screen);
        let Some((_, url)) = previous.0.iter().find(|(k, _)| *k == key) else {
            continue;
        };
        let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
            errors.push(format!("{key}: bad URL {url}"));
            continue;
        };
        match unsafe {
            workspace.setDesktopImageURL_forScreen_options_error(&url, &screen, &options)
        } {
            Ok(()) => restored.push(key),
            Err(e) => errors.push(format!("{key}: {}", e.localizedDescription())),
        }
    }
    // Two alike displays share a key: both restore before it is forgotten.
    for key in restored {
        previous.take(&key);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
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
    fn lists_only_wallpaper_files() {
        let dir = std::env::temp_dir().join(format!("dw-wallpapers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "winter-5120x2880.heic",
            "winter-3024x1964.heic",
            "winter-3024x1964.png",
            "readme.txt",
        ] {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        let names: Vec<String> = variants(&dir).into_iter().map(|v| v.file).collect();
        assert_eq!(names, ["winter-3024x1964.heic", "winter-5120x2880.heic"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
