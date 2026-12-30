//! Puts our wallpaper on every screen and the previous ones back. `setDesktopImageURL` changes only
//! the current Space; no public API reaches the others.

use std::array;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};

use effects_core::wallpaper::change::{self, Display, Plan, Shown};
use effects_core::wallpaper::{self, Variant};
use effects_core::{Settings, tr, tr_with};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSColor, NSColorSpace, NSImageScaling, NSScreen, NSWorkspace,
    NSWorkspaceDesktopImageAllowClippingKey, NSWorkspaceDesktopImageFillColorKey,
    NSWorkspaceDesktopImageOptionKey, NSWorkspaceDesktopImageScalingKey,
};
use objc2_core_foundation::{CFDictionary, CFRetained, CFType, CFURL};
use objc2_core_graphics::{CGDisplayCopyDisplayMode, CGDisplayMode};
use objc2_foundation::{NSBundle, NSDictionary, NSFileManager, NSNumber, NSString, NSURL};

type Options = Retained<NSDictionary<NSWorkspaceDesktopImageOptionKey, AnyObject>>;

/// The address of a picture without its placement, and that.
fn split(address: &str) -> (&str, &str) {
    address.split_at(address.find('#').unwrap_or(address.len()))
}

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
        current: impl Fn(usize) -> Option<Shown>,
        mut persist: impl FnMut(&Settings) -> Result<(), String>,
        mut set: impl FnMut(usize, &str, Option<&str>) -> Result<String, String>,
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
                    checkpoint.wallpaper_before.push(key, url);
                }
            }
            persist(&checkpoint)
        };
        let result = plan.execute(old, current, save, |index, text, original| {
            let key = set(index, text, original)?;
            if !restoring && original.is_none() {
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

    /// Drops the originals that are back from `next`, and returns what macOS has yet to confirm.
    pub fn check(&self, mtm: MainThreadMarker, next: &mut Settings) -> Self {
        let screens = NSScreen::screens(mtm);
        let workspace = NSWorkspace::sharedWorkspace();
        self.reconcile(next, |key| {
            let screen = screens.iter().find(|s| crate::screen_key(s) == key)?;
            current_url(&workspace, &screen)
        })
    }

    fn reconcile(&self, next: &mut Settings, current: impl Fn(&str) -> Option<String>) -> Self {
        let arrived =
            |(key, target): &&(String, String)| current(key).as_deref() == Some(split(target).0);
        let (arrived, targets): (Vec<_>, Vec<_>) = self.targets.iter().partition(arrived);
        if self.restoring {
            for (key, target) in arrived {
                next.wallpaper_before.forget(key, target);
            }
        }
        Self {
            targets: targets.into_iter().cloned().collect(),
            restoring: self.restoring,
        }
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
        placement(&workspace, screen)?.is_empty().then_some(size)
    }

    /// The address of the picture in this Space, with its placement if it is the user's.
    fn address(&self, workspace: &NSWorkspace, screen: &NSScreen) -> Option<String> {
        let mut address = current_url(workspace, screen)?;
        if !self.shown(workspace, screen) {
            address.push_str(placement(workspace, screen).unwrap_or_default());
        }
        Some(address)
    }

    /// Whether this Space shows a picture of ours.
    fn shown(&self, workspace: &NSWorkspace, screen: &NSScreen) -> bool {
        let url = workspace.desktopImageURLForScreen(screen);
        url.filter(|url| url.isFileURL())
            .and_then(|url| url.to_file_path())
            .is_some_and(|path| self.ours(&path))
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
                let target = pixels(screen)
                    .and_then(|(w, h)| wallpaper::pick(w, h, &variants))
                    .and_then(|v| NSURL::from_file_path(self.folder.join(&v.file)))
                    .and_then(|url| url.absoluteString())
                    .map(|s| s.to_string());
                Display {
                    key: crate::screen_key(screen),
                    current: self.address(&workspace, screen),
                    ours: self.shown(&workspace, screen),
                    mark: Some(mark_in(behind(&workspace, screen))),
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
        let current = |index: usize| {
            Some(Shown {
                url: self.address(&workspace, &screens[index])?,
                mark: Some(mark_in(behind(&workspace, &screens[index]))),
            })
        };
        let set = |index: usize, address: &str, original: Option<&str>| {
            let (url, placement) = split(address);
            let url = NSURL::URLWithString(&NSString::from_str(url))
                .ok_or(tr("Invalid wallpaper URL."))?;
            let screen = &screens[index];
            let color =
                original.map(|address| marked(behind(&workspace, screen), change::mark(address)));
            let options = options(placement, color);
            unsafe { workspace.setDesktopImageURL_forScreen_options_error(&url, screen, &options) }
                .map_err(|e| {
                    tr_with(
                        "Couldn't change the wallpaper. {0}",
                        &[&e.localizedDescription()],
                    )
                })?;
            Ok(crate::screen_key(screen))
        };
        pending.submit(plan, old, restoring, current, persist, set)
    }
}

fn readable(text: &str) -> bool {
    readable_url(text).is_some()
}

fn readable_url(address: &str) -> Option<Retained<NSURL>> {
    let url = NSString::from_str(split(address).0);
    let url = NSURL::URLWithString(&url).filter(|url| url.isFileURL())?;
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

/// How the picture in this Space is placed: what follows the address of one of the user's. One
/// that fills the screen needs nothing.
fn placement(workspace: &NSWorkspace, screen: &NSScreen) -> Option<&'static str> {
    let options = workspace.desktopImageOptionsForScreen(screen)?;
    placed(&options)
}

fn placed(
    options: &NSDictionary<NSWorkspaceDesktopImageOptionKey, AnyObject>,
) -> Option<&'static str> {
    let option = |key| options.objectForKey(key)?.downcast::<NSNumber>().ok();
    let scaling = option(unsafe { NSWorkspaceDesktopImageScalingKey })?;
    let crops = option(unsafe { NSWorkspaceDesktopImageAllowClippingKey });
    Some(match NSImageScaling(scaling.unsignedIntegerValue()) {
        NSImageScaling::ScaleAxesIndependently => "#stretch",
        NSImageScaling::ScaleNone => "#center",
        _ if crops.is_some_and(|crops| crops.boolValue()) => "",
        _ => "#fit",
    })
}

/// Asks for a `placement`, with `color` behind the picture. Without one macOS leaves the last.
fn options(placement: &str, color: Option<[f64; 3]>) -> Options {
    let (scaling, crops) = match placement {
        "#stretch" => (NSImageScaling::ScaleAxesIndependently, false),
        "#center" => (NSImageScaling::ScaleNone, false),
        "#fit" => (NSImageScaling::ScaleProportionallyUpOrDown, false),
        _ => (NSImageScaling::ScaleProportionallyUpOrDown, true),
    };
    let scaling = NSNumber::numberWithUnsignedInteger(scaling.0);
    let crops = NSNumber::numberWithBool(crops);
    let color = color
        .map(|[red, green, blue]| NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.));
    let keys = unsafe {
        [
            NSWorkspaceDesktopImageScalingKey,
            NSWorkspaceDesktopImageAllowClippingKey,
            NSWorkspaceDesktopImageFillColorKey,
        ]
    };
    let mut values: Vec<&AnyObject> = vec![&scaling, &crops];
    if let Some(color) = &color {
        values.push(color);
    }
    NSDictionary::from_slices(&keys[..values.len()], &values)
}

/// The colour behind the picture in this Space, which one that fills the screen hides.
fn behind(workspace: &NSWorkspace, screen: &NSScreen) -> [f64; 3] {
    let color = || {
        let options = workspace.desktopImageOptionsForScreen(screen)?;
        let color = options.objectForKey(unsafe { NSWorkspaceDesktopImageFillColorKey })?;
        let color = color.downcast::<NSColor>().ok()?;
        color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())
    };
    // What macOS starts with.
    color().map_or([0.3186, 0.4949, 0.7241], |c| {
        [c.redComponent(), c.greenComponent(), c.blueComponent()]
    })
}

/// macOS keeps nothing else with a picture that could tell two Spaces apart, so a mark goes into
/// this colour, below what the eight bits of a channel show.
fn marked(color: [f64; 3], mark: u8) -> [f64; 3] {
    let digits = [mark >> 6, mark >> 3 & 7, mark & 7];
    array::from_fn(|i| {
        let shown = (color[i].clamp(0., 1.) * 255.).round();
        let below = (f64::from(digits[i]) + 0.5) / 16.;
        (shown + if shown < 255. { below } else { -below }) / 255.
    })
}

fn mark_in(color: [f64; 3]) -> u8 {
    let digit = |channel: f64| {
        let channel = channel * 255.;
        ((channel - channel.round()).abs() * 16.) as u8 & 7
    };
    color
        .map(digit)
        .into_iter()
        .fold(0, |mark, d| mark << 3 | d)
}

/// A change of one display that macOS has not confirmed.
#[cfg(test)]
pub(crate) fn late() -> Pending {
    Pending {
        targets: vec![("A".into(), "winter".into())],
        restoring: false,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    struct Screen {
        key: &'static str,
        pixels: (u32, u32),
        picture: RefCell<String>,
        behind: Cell<[f64; 3]>,
    }

    impl Screen {
        fn new(key: &'static str, pixels: (u32, u32), picture: &str) -> Self {
            Self {
                key,
                pixels,
                picture: RefCell::new(picture.into()),
                behind: Cell::new([0.; 3]),
            }
        }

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
                mark: Some(mark_in(s.behind.get())),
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
            |i| {
                Some(Shown {
                    url: screens[i].picture(),
                    mark: Some(mark_in(screens[i].behind.get())),
                })
            },
            |s| {
                disk.clone_from(s);
                Ok(())
            },
            |i, url, original| {
                assert_eq!(original.is_some(), url.starts_with("/bundle/"));
                let screen = screens[i];
                screen.picture.replace(url.into());
                if let Some(original) = original {
                    let behind = marked(screen.behind.get(), change::mark(original));
                    screen.behind.set(behind);
                }
                Ok(screen.key.into())
            },
        )?;
        Ok(pending)
    }

    fn confirmed(
        pending: &Pending,
        next: &mut Settings,
        current: impl Fn(&str) -> Option<String>,
    ) -> bool {
        pending.reconcile(next, current).is_empty()
    }

    #[test]
    fn a_reconnected_ultrawide_follows_the_scene_and_restores_only_in_its_own_space() {
        let mut disk = Settings::default();
        let laptop = Screen::new("laptop", (3024, 1964), "lake.jpg");
        let wide = Screen::new("wide", (3440, 1440), "forest.jpg");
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
        let elsewhere = wide.behind.get();
        assert!(!confirmed(&pending, &mut disk, |_| Some(wide.picture())));
        let before = disk.clone();
        assert!(change(&mut disk, &[&laptop, &wide], fjord).is_err());
        assert_eq!(disk, before);
        assert_eq!(laptop.picture(), "/bundle/pine-valley-3840x2400.heic");
        let off = change(&mut disk, &[&laptop, &wide], None).unwrap();
        assert!(!disk.wallpaper);
        assert_eq!(disk.wallpaper_before, before.wallpaper_before);
        assert_eq!(laptop.picture(), "lake.jpg");
        assert!(confirmed(&off, &mut disk, |key| (key == "laptop")
            .then(|| laptop.picture())));
        assert_eq!(disk.wallpaper_before.get("laptop"), None);
        assert!(change(&mut disk, &[&wide], None).unwrap().is_empty());
        assert_eq!(wide.picture(), "manual.jpg");
        assert_eq!(disk.wallpaper_before.get("wide"), Some("forest.jpg"));

        let again = change(&mut disk, &[&wide], fjord).unwrap();
        assert!(confirmed(&again, &mut disk, |_| Some(wide.picture())));
        assert_eq!(wide.picture(), "/bundle/aurora-fjord-5120x2160.heic");
        let off = change(&mut disk, &[&wide], None).unwrap();
        assert!(confirmed(&off, &mut disk, |_| Some(wide.picture())));
        assert_eq!(wide.picture(), "manual.jpg");

        wide.picture.replace(winter);
        wide.behind.set(elsewhere);
        let retry = change(&mut disk, &[&wide], None).unwrap();
        assert_eq!(wide.picture(), "forest.jpg");
        assert!(!confirmed(&retry, &mut disk, |_| None));
        assert_eq!(disk.wallpaper_before.get("wide"), Some("forest.jpg"));
        assert!(confirmed(&retry, &mut disk, |_| Some(wide.picture())));
        assert!(disk.wallpaper_before.0.is_empty());
    }

    #[test]
    fn two_spaces_of_a_display_keep_their_own_pictures() {
        let mut disk = Settings::default();
        // Turned on in the first Space, and off and on again in the second.
        let spaces = ["lake.jpg", "forest.jpg"].map(|own| Screen::new("laptop", (3024, 1964), own));
        for space in &spaces {
            disk.wallpaper = false;
            change(&mut disk, &[space], Some("aurora-fjord")).unwrap();
        }
        for space in &spaces {
            change(&mut disk, &[space], Some("pine-valley")).unwrap();
            assert_eq!(space.picture(), "/bundle/pine-valley-3840x2400.heic");
        }
        for (space, own) in spaces.iter().zip(["lake.jpg", "forest.jpg"]) {
            let off = change(&mut disk, &[space], None).unwrap();
            assert!(confirmed(&off, &mut disk, |_| Some(space.picture())));
            assert_eq!(space.picture(), own);
        }
        assert!(disk.wallpaper_before.0.is_empty());
    }

    #[test]
    fn the_mark_is_read_from_the_colour_behind_the_picture_and_does_not_show() {
        let shown = |color: [f64; 3]| color.map(|channel| (channel * 255.).round());
        for behind in [[0.3186, 0.4949, 0.7241], [0.; 3], [1.; 3], [0.9, 0.3, 0.55]] {
            for mark in 0..=255 {
                let color = marked(behind, mark);
                assert_eq!((mark_in(color), shown(color)), (mark, shown(behind)));
                assert_eq!(marked(color, mark), color);
                let options = options("", Some(color));
                let key = unsafe { NSWorkspaceDesktopImageFillColorKey };
                let kept = options.objectForKey(key).unwrap().downcast::<NSColor>();
                // macOS keeps it in this space.
                let generic = kept
                    .unwrap()
                    .colorUsingColorSpace(&NSColorSpace::genericRGBColorSpace());
                let read = generic
                    .unwrap()
                    .colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())
                    .unwrap();
                let read = [
                    read.redComponent(),
                    read.greenComponent(),
                    read.blueComponent(),
                ];
                assert_eq!(mark_in(read), mark, "{color:?} {read:?}");
            }
        }
    }

    #[test]
    fn a_picture_of_the_users_comes_back_as_it_was_placed() {
        for name in ["", "#fit", "#stretch", "#center"] {
            assert_eq!(placed(&options(name, None)), Some(name));
            assert_eq!(options(name, None).count(), 2);
            assert_eq!(split(&format!("a%231.jpg{name}")), ("a%231.jpg", name));
        }

        let mut next = Settings::default();
        for _ in 0..2 {
            next.wallpaper_before.push("A", "photo#fit");
        }
        let targets = [("A", "photo#fit"), ("B", "other")].map(|(k, t)| (k.into(), t.into()));
        let pending = Pending {
            targets: targets.to_vec(),
            restoring: true,
        };
        // Each confirmation gives back one record: another Space may have the same picture.
        let left = pending.reconcile(&mut next, |key| (key == "A").then(|| "photo".into()));
        assert_eq!(left.targets, targets[1..]);
        assert_eq!(next.wallpaper_before.0.len(), 1);
        assert!(confirmed(&left, &mut next, |_| Some("other".into())));
        assert_eq!(next.wallpaper_before.get("A"), Some("photo#fit"));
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
            assert!(!confirmed(&pending, &mut next, |_| Some(old.into())));
        }
        assert!(confirmed(&pending, &mut next, |_| Some("pine".into())));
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
            if !already_on {
                // A different Space on each display had the very same original.
                old.wallpaper_before.push("A", "A.jpg");
                old.wallpaper_before.push("B", "B.jpg");
            }
            let mut next = old.clone();
            next.wallpaper = true;
            let screens = ["A", "B"].map(|key| Display {
                key: key.into(),
                current: Some(format!("{key}.jpg")),
                ours: false,
                mark: None,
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
                |i| {
                    let url = screens[i].current.clone()?;
                    Some(Shown { url, mark: None })
                },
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
            assert_eq!(
                disk.wallpaper_before.get("B"),
                old.wallpaper_before.get("B")
            );
            assert_eq!(disk.wallpaper_before.get("A"), Some("A.jpg"));
            assert!(!confirmed(&pending, &mut disk, |_| None));
            assert!(!confirmed(&pending, &mut disk, |_| Some("winter".into())));
            assert_eq!(disk.wallpaper_before.get("A"), Some("A.jpg"));
            assert!(confirmed(&pending, &mut disk, |_| Some("A.jpg".into())));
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
            mark: None,
            target: None,
        });
        let plan = Plan::prepare(next.clone(), true, &screens, |_| true).unwrap();
        let mut pending = Pending::default();
        pending
            .submit(
                plan,
                &old,
                true,
                |i| {
                    let url = screens[i].current.clone()?;
                    Some(Shown { url, mark: None })
                },
                |s| {
                    assert_eq!(s, &next);
                    Ok(())
                },
                |i, _, _| Ok(screens[i].key.clone()),
            )
            .unwrap();
        let before = next.clone();
        assert!(!confirmed(&pending, &mut next, |_| Some("pine".into())));
        assert_eq!(next, before);
        assert!(!confirmed(&pending, &mut next, |key| (key == "A")
            .then(|| "a.jpg".into())));
        assert_eq!(next.wallpaper_before.get("A"), None);
        assert_eq!(next.wallpaper_before.get("B"), Some("b.jpg"));
        assert!(confirmed(&pending, &mut next, |key| Some(format!(
            "{}.jpg",
            key.to_lowercase()
        ))));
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
