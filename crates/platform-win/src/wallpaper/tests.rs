use super::mock::{MockBackend, WINDOWS_OWN, desk};
use super::*;
use std::cell::Cell;

mod twins;
const SCENE: &str = "aurora-fjord";
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mistle-win-wp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rect(x: i32, w: i32, h: i32) -> PixelRect {
    PixelRect::from_xywh(x, 0, w, h)
}

fn hm(h: u8, m: u8) -> TimeOfDay {
    TimeOfDay::from_hm(h, m).unwrap()
}

fn due(h: u8, m: u8, secs: u64) -> Option<NextChange> {
    Some(NextChange {
        at: hm(h, m),
        after: Duration::from_secs(secs),
    })
}

fn write_scheduled(dir: &Path, scene: &str, w: u32, h: u32, times: &[&str]) {
    let stem = format!("{scene}-{w}x{h}");
    let frames: Vec<String> = times
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let file = format!("{stem}-{i}.jpg");
            std::fs::write(dir.join(&file), b"jpeg").unwrap();
            format!(r#"{{"file":"{file}","from":"{t}"}}"#)
        })
        .collect();
    let json = format!(
        r#"{{"scene":"{scene}","width":{w},"height":{h},"frames":[{}]}}"#,
        frames.join(",")
    );
    std::fs::write(dir.join(format!("{stem}.json")), json).unwrap();
}

#[test]
fn windows_path_cleaning_and_ownership_handle_case_slashes_and_verbatim_prefix() {
    assert_eq!(
        clean_win_path(r"\\?\C:\Program Files/Mistle//Wallpapers\"),
        r"C:\Program Files\Mistle\Wallpapers"
    );
    assert_eq!(clean_win_path(r"C:\"), r"C:\");
    assert_eq!(
        clean_win_path(r"\\server\share\dir\"),
        r"\\server\share\dir"
    );
    assert_eq!(
        norm_win_path(r"\\?\c:/App/Wallpapers/aurora-fjord-3840x2160-0.jpg"),
        norm_win_path(r"C:\App\Wallpapers\aurora-fjord-3840x2160-0.jpg")
    );

    let lib = r"C:\Program Files\Mistle\Wallpapers";
    assert!(is_our_wallpaper(
        r"c:\program files\mistle\wallpapers\aurora-fjord-3840x2160-1.jpg",
        lib
    ));
    assert!(is_our_wallpaper(
        r"\\?\C:/Program Files/Mistle/Wallpapers/aurora-fjord-3840x2160-1.jpg",
        r"C:\Program Files\Mistle\Wallpapers\"
    ));
    assert!(is_our_wallpaper(r"C:\frame.jpg", r"C:\"));
    for other in [
        r"C:\Program Files\Mistle\Wallpapers\nested\a.jpg",
        r"C:\Program Files\Mistle\Wallpapers2\a.jpg",
        "",
    ] {
        assert!(!is_our_wallpaper(other, lib), "{other}");
    }
}

#[test]
fn verbatim_unc_paths_match_the_share_and_preserve_ownership_boundaries() {
    let folder = r"\\Server\Share\Wallpapers";
    let verbatim = r"\\?\uNc\Server\Share/Wallpapers\\";
    assert_eq!(clean_win_path(verbatim), folder);
    assert_eq!(
        norm_win_path(r"\\?\UNC\SERVER\Share\Wallpapers\Photo.JPG"),
        norm_win_path(r"\\server\share\wallpapers\photo.jpg\")
    );
    assert!(is_our_wallpaper(
        r"\\server\share\wallpapers\a.jpg",
        verbatim
    ));
    assert!(is_our_wallpaper(
        r"\\?\UNC\server\share\Wallpapers\a.jpg",
        folder
    ));
    assert!(!is_our_wallpaper(
        r"\\server\other\Wallpapers\a.jpg",
        verbatim
    ));
    assert!(!is_our_wallpaper(
        r"\\server\share\Wallpapers\sub\a.jpg",
        verbatim
    ));
}

#[test]
fn only_another_version_of_the_same_package_counts_as_our_folder() {
    let package = |folder: &str| format!(r"C:\Program Files\WindowsApps\{folder}\Wallpapers");
    let lib = package("EfeKoca.Mistle_1.0.1.0_x64__a1b2c3");
    for (folder, ours) in [
        ("EfeKoca.Mistle_1.0.0.0_x64__a1b2c3", true),
        ("EfeKoca.Mistle_1.0.0.0_arm64__a1b2c3", true),
        ("EfeKoca.Mistle_1.0.0.0_x64__other", false),
        ("Someone.Mistle_1.0.0.0_x64__a1b2c3", false),
        ("EfeKoca.Mistle", false),
    ] {
        let picture = format!(r"{}\aurora-fjord-3840x2160-0.jpg", package(folder));
        assert_eq!(is_our_wallpaper(&picture, &lib), ours, "{folder}");
    }
    let nested = package(r"EfeKoca.Mistle_1.0.0.0_x64__a1b2c3\Assets");
    assert!(!is_our_wallpaper(&format!(r"{nested}\a.jpg"), &lib));
}

#[test]
fn match_monitors_handles_exact_overlap_ties_clones_duplicates_and_single_fallback() {
    let primary = rect(0, 2560, 1440);
    let left = rect(-3440, 3440, 1440);
    let targets = [
        MonitorTarget::new("primary", primary),
        MonitorTarget::new("left", left),
        MonitorTarget::new("missing", rect(2560, 1920, 1080)),
    ];
    let desktop = [
        ("wide".into(), left),
        ("main".into(), primary),
        ("clone".into(), primary),
    ];
    assert_eq!(match_monitors(&targets, &desktop), [(0, 1), (1, 0)]);

    let dup_targets = [
        MonitorTarget::new("same", primary),
        MonitorTarget::new("same", left),
    ];
    assert!(match_monitors(&dup_targets, &desktop).is_empty());
    let only = [MonitorTarget::new("only", rect(0, 3840, 2160))];
    assert_eq!(match_monitors(&only, &desktop[..1]), [(0, 0)]);
    let shifted = [MonitorTarget::new("shifted", rect(10, 1920, 1080))];
    let overlap = [
        ("far".into(), rect(1900, 1920, 1080)),
        ("near".into(), rect(0, 1920, 1080)),
    ];
    assert_eq!(match_monitors(&shifted, &overlap), [(0, 1)]);
    let split = [MonitorTarget::new("split", rect(500, 1000, 1000))];
    let tied = [
        ("left".into(), rect(0, 1000, 1000)),
        ("right".into(), rect(1000, 1000, 1000)),
    ];
    assert!(match_monitors(&split, &tied).is_empty());
}

#[test]
fn library_loads_scheduled_and_static_jpgs_and_picks_via_shared_rules() {
    let dir = TempDir::new("load");
    let times = ["06:30", "12:00", "17:30", "22:00"];
    write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &times);
    write_scheduled(&dir.0, "aurora-fjord", 5120, 2160, &times);
    std::fs::write(dir.0.join("pine-valley-3840x2400.jpg"), b"jpeg").unwrap();
    // Same-size static .jpg must not shadow the scheduled variant.
    std::fs::write(dir.0.join("aurora-fjord-3840x2160.jpg"), b"shadowed").unwrap();
    // Broken schedule with missing frame is skipped.
    std::fs::write(
        dir.0.join("lantern-bridge-3840x2160.json"),
        r#"{"frames":[{"file":"missing.jpg","from":"06:30"}]}"#,
    )
    .unwrap();

    let library = Library::load(dir.0.clone());
    assert_eq!(library.scenes(), &["pine-valley", "aurora-fjord"]);

    for (scene, w, h, at, want_file, want_next) in [
        (
            "aurora-fjord",
            1920,
            1080,
            hm(9, 0),
            "aurora-fjord-3840x2160-0.jpg",
            due(12, 0, 3 * 3600),
        ),
        (
            "aurora-fjord",
            3440,
            1440,
            hm(23, 0),
            "aurora-fjord-5120x2160-3.jpg",
            due(6, 30, 7 * 3600 + 30 * 60),
        ),
        (
            "pine-valley",
            2880,
            1800,
            hm(12, 0),
            "pine-valley-3840x2400.jpg",
            None,
        ),
    ] {
        let (path, next) = library.pick(scene, w, h, at).unwrap();
        assert_eq!(path.file_name().unwrap(), want_file);
        assert_eq!(next, want_next);
    }
}

#[test]
fn an_empty_name_is_the_solid_colour_only_without_any_picture() {
    let frame = Some(rect(0, 1920, 1080));
    let shown = [
        desk("a", frame, Some("")),
        desk("b", frame, Some(r"C:\b.jpg")),
    ];
    for (pictures, first) in [(false, Some("")), (true, None)] {
        let desktop = named_monitors(|_| Ok(shown.to_vec()), pictures).unwrap();
        assert_eq!(desktop[0].wallpaper.as_deref(), first);
        assert_eq!(desktop[1], shown[1]);
    }
    // A monitor that is not connected has no name either.
    let connected = [desk("away", None, Some("")), shown[1].clone()];
    let desktop = named_monitors(|_| Ok(connected.to_vec()), true);
    assert_eq!(desktop.unwrap(), connected);
}

#[test]
fn a_picture_whose_file_is_gone_is_named_over_another_connection() {
    // Another app may take the turn that would have told the name.
    for (knows, looks) in [(0, 1), (1, 2), (2, 3), (9, 1 + LOOKS_ANEW)] {
        let connections = Cell::new(0);
        let asked = Cell::new(0);
        let name = |anew| {
            connections.set(connections.get() + usize::from(anew));
            asked.set(asked.get() + 1);
            let known = connections.get() >= knows;
            Ok(if known { "gone" } else { "" }.to_owned())
        };
        let found = named(name, String::is_empty).unwrap();
        assert_eq!((found.is_empty(), asked.get()), (knows == 9, looks));
    }
}

#[test]
fn only_a_file_that_stays_can_be_put_up_again() {
    let dir = TempDir::new("can-show");
    let themes = dir.0.join("Themes");
    let backup = dir.0.join("Backup").join("Themes");
    for folder in [&themes, &backup] {
        std::fs::create_dir_all(folder.join("CachedFiles")).unwrap();
        for file in ["TranscodedWallpaper", "Transcoded_000", "mine.jpg"] {
            std::fs::write(folder.join(file), "jpeg").unwrap();
        }
        std::fs::write(folder.join("CachedFiles").join("a.jpg"), "jpeg").unwrap();
    }
    std::fs::write(themes.join("empty.jpg"), "").unwrap();
    let shows =
        |file: PathBuf| file_state(file.to_str().unwrap(), Some(&themes)) == FileState::Here;
    // Windows writes over these with every picture.
    for file in ["TranscodedWallpaper", "Transcoded_000", "CachedFiles/a.jpg"] {
        assert!(!shows(themes.join(file)), "{file}");
        assert!(shows(backup.join(file)), "{file}");
    }
    assert!(shows(themes.join("mine.jpg")));
    assert!(!shows(themes.join("empty.jpg")) && !shows(themes.join("gone.jpg")));
    assert!(
        file_state("", None) == FileState::Here
            && file_state(dir.0.join("Themes/mine.jpg").to_str().unwrap(), None) == FileState::Here
    );
}

#[test]
fn a_picture_is_lost_only_where_its_drive_is_there_without_it() {
    let dir = TempDir::new("is-lost");
    let mine = dir.0.join("mine.jpg");
    let lost = |file: &Path| file_state(file.to_str().unwrap(), None) == FileState::Lost;
    assert!(lost(&mine) && !lost(Path::new(r"Q:\mine.jpg")));
    std::fs::write(&mine, "jpeg").unwrap();
    assert!(!lost(&mine));
}

#[test]
fn library_variant_size_matches_pick_across_aspect_ratios_and_missing_scenes() {
    let dir = TempDir::new("variant-size");
    write_scheduled(&dir.0, "aurora-fjord", 3840, 2160, &["06:30", "17:30"]);
    write_scheduled(&dir.0, "aurora-fjord", 3840, 2400, &["06:30", "17:30"]);
    write_scheduled(&dir.0, "aurora-fjord", 5120, 2160, &["06:30", "17:30"]);
    std::fs::write(dir.0.join("pine-valley-2560x1440.jpg"), b"jpeg").unwrap();
    let lib = Library::load(dir.0.clone());

    // 16:9 picks 3840x2160, 16:10 picks 3840x2400, 21:9 ultrawide picks 5120x2160.
    assert_eq!(
        lib.variant_size("aurora-fjord", 1920, 1080),
        Some([3840, 2160])
    );
    assert_eq!(
        lib.variant_size("aurora-fjord", 2880, 1800),
        Some([3840, 2400])
    );
    assert_eq!(
        lib.variant_size("aurora-fjord", 3440, 1440),
        Some([5120, 2160])
    );
    // Standalone JPEG variants work identically to scheduled JSON entries.
    assert_eq!(
        lib.variant_size("pine-valley", 1920, 1080),
        Some([2560, 1440])
    );
    // Unknown scenes and zero dimensions return None cleanly.
    assert_eq!(lib.variant_size("alpine-village", 1920, 1080), None);
    assert_eq!(lib.variant_size("aurora-fjord", 0, 1080), None);
    assert_eq!(lib.variant_size("aurora-fjord", 1920, 0), None);
}

#[test]
fn wallpaper_time_conversions() {
    // Conversions and motion minutes stay consistent.
    for (mode, token, raw) in [
        (WallpaperTime::Auto, "auto", 0),
        (WallpaperTime::Day, "day", 1),
        (WallpaperTime::Night, "night", 2),
    ] {
        assert_eq!(mode.as_str(), token);
        assert_eq!(WallpaperTime::parse(token), Some(mode));
        assert_eq!(mode.as_u8(), raw);
        assert_eq!(WallpaperTime::from_u8(raw), mode);
    }
    assert_eq!(WallpaperTime::parse("dusk"), None);
    assert_eq!(WallpaperTime::from_u8(99), WallpaperTime::Auto);
    assert_eq!(WallpaperTime::Auto.effective_motion_minute(515), 515);
    assert_eq!(WallpaperTime::Day.effective_motion_minute(1380), 720);
    assert_eq!(WallpaperTime::Night.effective_motion_minute(720), 1320);
    assert!(WallpaperTime::Auto.schedules_next());
    assert!(!WallpaperTime::Day.schedules_next());
    assert!(!WallpaperTime::Night.schedules_next());
}

#[test]
fn wallpaper_time_persistence_round_trips_and_falls_back_to_auto() {
    let dir = TempDir::new("wallpaper-time-persist");
    let settings_path = dir.0.join("nested").join("settings.json");
    let path = wallpaper_time_path(&settings_path);
    assert_eq!(path, dir.0.join("nested").join("wallpaper-time.json"));

    // Missing file defaults cleanly to Auto.
    assert_eq!(load_wallpaper_time(&path), WallpaperTime::Auto);

    // Round-trip all three modes (also creating missing parent directories).
    for mode in [
        WallpaperTime::Day,
        WallpaperTime::Night,
        WallpaperTime::Auto,
    ] {
        save_wallpaper_time(&path, mode).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            format!("{{\"mode\":\"{}\"}}\n", mode.as_str())
        );
        assert_eq!(load_wallpaper_time(&path), mode);
    }

    // Arbitrary JSON whitespace is accepted.
    std::fs::write(&path, "  {\n\t\"mode\" : \r\n \"night\" \n }  ").unwrap();
    assert_eq!(load_wallpaper_time(&path), WallpaperTime::Night);
    std::fs::write(&path, "{ \"mode\" : \"day\" }").unwrap();
    assert_eq!(load_wallpaper_time(&path), WallpaperTime::Day);

    // Corrupt, extra-key, oversized, or invalid-UTF8 payloads fall back safely to Auto.
    for bad in [
        b"".as_slice(),
        b"not json",
        b"{}",
        b"{\"mode\":\"dusk\"}",
        b"{\"mode\":1}",
        b"{\"mode\":\"day\",\"extra\":\"x\"}",
        b"{\"mode\":\"day\",}",
        b"{\"mode\":\"day\"} trailing",
        b"\xff\xfe",
    ] {
        std::fs::write(&path, bad).unwrap();
        assert_eq!(load_wallpaper_time(&path), WallpaperTime::Auto);
    }
    let oversized = format!("{{\"mode\":\"day\"}} {}", " ".repeat(5000));
    std::fs::write(&path, oversized).unwrap();
    assert_eq!(load_wallpaper_time(&path), WallpaperTime::Auto);

    // Non-regular target (directory) defaults to Auto on load and fails cleanly on save.
    let dir_target = dir.0.join("as-dir");
    std::fs::create_dir_all(&dir_target).unwrap();
    assert_eq!(load_wallpaper_time(&dir_target), WallpaperTime::Auto);
    assert!(save_wallpaper_time(&dir_target, WallpaperTime::Night).is_err());
}

mod rows;
use Cause::{Look, Off, On, Quit};
use Write::{All, Fit, Own, Plain};

struct Winter {
    mgr: Manager<MockBackend>,
    settings: Settings,
    hour: u8,
    saves: usize,
}

impl Winter {
    fn new(lib: &Library, w: MockBackend) -> Self {
        Self {
            mgr: Manager::new(lib.clone(), w),
            settings: Settings {
                wallpaper_scene: Some(SCENE.into()),
                ..Default::default()
            },
            hour: 9,
            saves: 0,
        }
    }

    fn w(&self) -> &MockBackend {
        self.mgr.backend()
    }
    fn records(&self) -> Records {
        Records::read(&self.settings.wallpaper_before)
    }

    fn run(&mut self, cause: Cause) -> Result<Option<NextChange>, String> {
        let old = self.settings.clone();
        let mut next = old.clone();
        match cause {
            On => next.wallpaper = true,
            Off => next.wallpaper = false,
            _ => {}
        }
        self.mgr.update(
            &next,
            cause,
            false,
            hm(self.hour, 0),
            WallpaperTime::Auto,
            |saved| {
                let s = if let Some(records) = saved {
                    Settings {
                        wallpaper_before: records,
                        ..next.clone()
                    }
                } else {
                    old.clone()
                };
                if s != self.settings {
                    self.saves += 1;
                    self.settings = s;
                }
                Ok(())
            },
        )
    }

    fn look(&mut self) {
        self.run(Look).unwrap();
        self.w().advance(CONFIRM);
        self.run(Look).unwrap();
    }

    fn restart(&mut self) {
        let backend = std::mem::replace(&mut self.mgr.backend, MockBackend::new(Vec::new(), 4));
        self.mgr = Manager::new(self.mgr.library.clone(), backend);
    }

    fn quiet(&mut self) {
        let saves = self.saves;
        let writes = self.w().writes.borrow().len();
        self.run(Look).unwrap();
        assert_eq!(
            (saves, writes),
            (self.saves, self.w().writes.borrow().len())
        );
    }
}

fn pair(name: &str) -> (TempDir, Winter) {
    let dir = TempDir::new(name);
    for (w, h) in [(1920, 1080), (3440, 1440)] {
        write_scheduled(&dir.0, SCENE, w, h, &["06:30", "12:00", "17:30", "22:00"]);
    }
    let a = desk("a", Some(rect(0, 1920, 1080)), Some("U"));
    let b = desk("b", Some(rect(1920, 3440, 1440)), Some("U"));
    let lib = Library::load(dir.0.clone());
    (dir, Winter::new(&lib, MockBackend::new(vec![a, b], 4)))
}

#[test]
fn single_desktop_explorer_restarts_and_late_monitor_names() {
    let (_dir, mut p) = pair("explorer-restarts");
    p.w().desktop.borrow_mut()[1].rect = None;
    p.w().explorer();
    p.w().set_whole_desktop("old").unwrap();
    p.w().explorer();
    p.w().set_whole_desktop("U").unwrap();
    p.w().settle();
    p.run(On).unwrap();
    let saved = p.records();
    assert_eq!(p.mgr.retry, Some(SETTLE));
    p.w().advance(Duration::from_millis(100));
    assert_eq!(
        p.w().monitors(true).unwrap()[0].wallpaper.as_deref(),
        Some("U")
    );
    p.quiet();
    assert!(p.records().hand.is_empty());
    for _ in 0..4 {
        p.w().explorer();
        p.w().advance(SETTLE);
        p.quiet();
        assert_eq!(p.records(), saved);
    }
    assert!(p.w().spaces.borrow().entries.len() > 1);
    p.w().advance(LATE);
    p.quiet();
    assert!(p.mgr.retry.is_none());
    p.run(Off).unwrap();
    assert_eq!(p.w().wp("a"), "U");
}

#[test]
fn slides_and_spotlight_ignore_stale_desktop_entries() {
    for status in [1, 3] {
        let (_dir, mut p) = pair("slides");
        p.w().create("second");
        p.w().settle();
        p.w().slide("slide");
        p.w().status.set(status);
        assert_eq!(p.w().spaces.borrow().entries["second"], "U");
        p.run(On).unwrap();
        assert_eq!(p.w().writes.borrow().len(), 1);
        p.run(Off).unwrap();
        assert_eq!(p.w().wp("b"), "slide");
        assert_eq!(p.w().status.get(), 1);
    }
    let (_dir, mut p) = pair("slide-colour");
    p.w().slide("H");
    p.w().show_no_picture().unwrap();
    assert_eq!(p.w().status.get(), 2);
    p.run(On).unwrap();
    assert_eq!(p.records().kept[""].whole, "H");
    p.run(Off).unwrap();
    assert!(!p.settings.wallpaper);
    assert_eq!(p.w().status.get() & 1, 1);
    p.w().advance(SETTLE);
    p.look();
    assert_eq!(p.w().wp("b"), "");
    assert_eq!(p.records(), Records::default());
}

#[test]
fn mirrors_away_and_refused_names() {
    for second in [Some(rect(0, 1920, 1080)), None] {
        let (_dir, mut p) = pair("mirror");
        p.w().desktop.borrow_mut()[1].rect = second;
        if second.is_none() {
            p.w().refused.borrow_mut().insert("b".into());
        }
        p.run(On).unwrap();
        assert!(matches!(p.w().writes.borrow().as_slice(), [All(_)]));
        p.w().refused.borrow_mut().insert("a".into());
        let saved = p.settings.clone();
        assert_eq!(p.run(Off), Err(CHANGED.into()));
        assert_eq!(p.settings, saved);
        p.w().refused.borrow_mut().clear();
        p.w().desktop.borrow_mut()[0].rect = None;
        p.w().desktop.borrow_mut()[1].rect = None;
        p.quiet();
        p.w().desktop.borrow_mut()[0].rect = Some(rect(0, 1920, 1080));
        p.run(Off).unwrap();
        assert_eq!(p.w().wp("a"), "U");
    }
}

#[test]
fn a_user_picture_for_all_wins_while_the_old_names_linger() {
    let (_dir, mut p) = pair("new-all");
    p.run(On).unwrap();
    p.w().advance(LATE);
    p.w().set_whole_desktop("P").unwrap();
    p.w().advance(Duration::from_millis(100));
    let writes = p.w().writes.borrow().len();
    p.run(Off).unwrap();
    assert_eq!(p.w().writes.borrow().len(), writes);
    p.look();
    assert_eq!(p.w().wp("b"), "P");
    assert_eq!(p.records(), Records::default());
}

#[test]
fn the_new_desktop_names_can_arrive_before_its_id() {
    let (_dir, mut p) = pair("early-names");
    p.w().create("second");
    p.w().set_whole_desktop("X").unwrap();
    p.w().visit("first");
    p.w().settle();
    p.run(On).unwrap();
    p.w().advance(LATE);
    let saved = p.settings.clone();
    p.w().visit("second");
    assert_eq!(p.w().desktops().unwrap().0, "first");
    assert_eq!(p.w().wp("a"), "X");
    p.quiet();
    assert_eq!(p.mgr.retry, Some(CONFIRM));
    p.w().settle();
    p.w().spaces.borrow_mut().unread = true;
    p.quiet();
    assert_eq!(p.mgr.retry, Some(CONFIRM));
    assert_eq!(p.settings, saved);
    p.w().spaces.borrow_mut().unread = false;
    p.look();
    p.run(Off).unwrap();
    p.w().visit("first");
    p.w().settle();
    p.look();
    assert_eq!(p.w().wp("a"), "U");
    assert_eq!(p.records(), Records::default());
}

#[test]
fn a_copy_and_a_later_pick_cannot_replace_the_source() {
    let (_dir, mut p) = pair("copy");
    p.run(On).unwrap();
    p.w().advance(LATE);
    assert_ne!(p.w().wp("a"), p.w().wp("b"));
    p.w().create("second");
    p.w().settle();
    p.look();
    assert_eq!(p.w().wp("a"), "U");
    p.w().set_whole_desktop("X").unwrap();
    p.w().settle();
    p.look();
    p.w().visit("first");
    p.w().settle();
    assert_eq!(p.w().wp("a"), "X");
    p.look();
    p.run(Off).unwrap();
    assert_eq!(p.w().wp("a"), "U");
}

#[test]
fn a_colour_on_another_desktop_cannot_discard_the_first_picture() {
    let (_dir, mut p) = pair("other-colour");
    p.w().create("second");
    p.w().set_whole_desktop("work").unwrap();
    p.w().visit("first");
    p.w().settle();
    p.run(On).unwrap();
    p.w().advance(LATE);
    p.w().visit("second");
    p.w().settle();
    p.look();
    p.w().show_no_picture().unwrap();
    p.w().visit("first");
    p.w().settle();
    p.look();
    p.run(Off).unwrap();
    assert_eq!(p.w().wp("a"), "");
    p.w().visit("second");
    p.w().set_whole_desktop("new").unwrap();
    p.w().visit("first");
    p.w().settle();
    p.look();
    assert_eq!(p.w().wp("a"), "U");
}

#[test]
fn a_pick_over_a_colour_wins_after_docking_and_another_exchange() {
    let (_dir, mut p) = pair("colour-exchange");
    p.w().create("second");
    p.w().settle();
    p.w().desktop.borrow_mut()[1].rect = None;
    p.w().show_no_picture().unwrap();
    p.run(On).unwrap();
    p.w().advance(LATE);
    p.w().set_whole_desktop("family").unwrap();
    p.w().settle();
    p.w().desktop.borrow_mut()[1].rect = Some(rect(1920, 3440, 1440));
    p.look();
    p.run(Off).unwrap();
    assert_eq!(p.w().wp("b"), "family");
    p.w().show_no_picture().unwrap();
    p.run(On).unwrap();
    p.w().advance(LATE);
    assert_eq!(p.records().kept["second"].whole, "family");
    let frame = p.w().wp("a");
    p.w().display(&frame);
    p.look();
    p.run(Off).unwrap();
    p.w().advance(LATE);
    p.look();
    p.w().set_wallpaper("a", "pick").unwrap();
    p.w().advance(LATE);
    p.look();
    assert_eq!(p.w().wp("b"), "family");
}

#[test]
fn missing_shares_and_failed_writes_retry_only_the_owed_picture() {
    let (_dir, mut p) = pair("share");
    p.w().set_wallpaper("b", "B").unwrap();
    p.w().settle();
    p.run(On).unwrap();
    p.w().files.borrow_mut().insert("U".into(), FileState::Away);
    p.w().looked_for.borrow_mut().clear();
    assert_eq!(p.run(Off), Err(NOT_RESTORED.into()));
    assert_eq!(
        p.w()
            .looked_for
            .borrow()
            .iter()
            .filter(|s| *s == "U")
            .count(),
        1
    );
    assert_eq!(p.records().kept[""].whole, "U");
    p.w().files.borrow_mut().clear();
    p.w().fail("b");
    p.w().advance(RETRY);
    p.w().writes.borrow_mut().clear();
    p.look();
    assert_eq!(
        *p.w().writes.borrow(),
        [All("U".into()), Own("b".into(), "B".into())]
    );
    assert_eq!(p.w().wp("a"), "U");
    assert!(p.records().kept[""].owed);
    p.w().writes.borrow_mut().clear();
    p.w().advance(SETTLE);
    p.quiet();
    p.w().advance(RETRY);
    p.w().fail_rules.borrow_mut().clear();
    p.look();
    assert_eq!(*p.w().writes.borrow(), [Own("b".into(), "B".into())]);
    assert_eq!(p.records(), Records::default());
}

#[test]
fn recheck_after_a_slow_file_and_after_a_desktop_change() {
    let (_dir, mut p) = pair("guard");
    p.run(On).unwrap();
    p.w().advance(LATE);
    p.w().during_check.replace(vec!["late".into()]);
    p.run(Off).unwrap();
    assert_eq!(p.w().wp("a"), "late");
    assert_eq!(p.records(), Records::default());
    p.w().create("second");
    p.w().set_whole_desktop("X").unwrap();
    p.w().settle();
    p.w().during_fit.replace(Some("first".into()));
    p.run(On).unwrap();
    assert_eq!(p.records().winter.as_deref(), Some("first"));
    assert_eq!(p.records().kept["first"].whole, "late");
}

#[test]
fn position_and_ownership_use_the_last_accepted_reading() {
    let (_dir, mut p) = pair("ownership");
    let targets = [
        MonitorTarget::new("main", rect(0, 1920, 1080)),
        MonitorTarget::new("right", rect(1920, 3440, 1440)),
    ];
    p.run(On).unwrap();
    p.w().advance(LATE);
    let reads = p.w().reads.get();
    assert_eq!(p.mgr.active_ownership(&targets), [true, true]);
    assert_eq!(p.mgr.shows_scene(&targets, SCENE), (vec![true, true], true));
    assert_eq!(
        p.mgr.shows_scene(&targets, "pine-valley"),
        (vec![false, false], true)
    );
    assert_eq!(reads, p.w().reads.get());
    p.w().set_wallpaper("b", "mine").unwrap();
    p.w().settle();
    p.quiet();
    assert_eq!(p.mgr.active_ownership(&targets), [true, true]);
    p.w().advance(CONFIRM);
    p.look();
    assert_eq!(p.mgr.active_ownership(&targets), [true, false]);
    p.w().fit.set(2);
    p.look();
    assert_eq!(
        p.mgr.shows_scene(&targets, SCENE),
        (vec![false, false], true)
    );
    p.run(Off).unwrap();
    assert_eq!(p.w().fit.get(), 2);
}

#[test]
fn store_update_renewed_frames_still_restore_the_original() {
    for nameless in [false, true] {
        let (dir, mut p) = pair("package");
        let version = |v: &str| {
            let folder = dir
                .0
                .join("WindowsApps")
                .join(format!("Mistle_{v}_x64__publisher"))
                .join("Wallpapers");
            std::fs::create_dir_all(&folder).unwrap();
            write_scheduled(&folder, SCENE, 1920, 1080, &["06:30", "12:00"]);
            Library::load(folder)
        };
        p.mgr.library = version("1.0");
        p.run(On).unwrap();
        p.w().advance(LATE);
        let old = p.w().wp("a");
        p.w().files.borrow_mut().insert(old, FileState::Lost);
        p.w().nameless.set(nameless);
        p.mgr.library = version("2.0");
        p.restart();
        p.look();
        assert!(p.w().wp("a").contains("2.0"));
        p.run(Off).unwrap();
        assert_eq!(p.w().wp("b"), "U");
    }
}

#[test]
fn no_picture_is_named_after_an_update_and_the_status_is_enabled() {
    let (_dir, mut p) = pair("black");
    p.run(On).unwrap();
    p.w().advance(LATE);
    p.w().display("");
    p.look();
    assert_ne!(p.w().wp("a"), "");
    assert_eq!(p.records().kept[""].whole, "U");
    p.run(Off).unwrap();
    assert_eq!(p.w().wp("a"), "U");
}

#[test]
fn the_primary_frame_comes_first_and_only_auto_schedules_a_change() {
    let (_dir, mut p) = pair("timed-frames");
    p.w().desktop.borrow_mut().reverse();
    assert_eq!(p.run(On).unwrap(), due(12, 0, 3 * 3600));
    for (mode, index) in [(WallpaperTime::Day, 1), (WallpaperTime::Night, 3)] {
        p.w().advance(LATE);
        let next = p
            .mgr
            .update(&p.settings, Look, false, hm(9, 0), mode, |_| unreachable!())
            .unwrap();
        assert_eq!(next, None);
        assert!(
            p.w()
                .whole
                .borrow()
                .ends_with(&format!("1920x1080-{index}.jpg"))
        );
        assert!(p.w().wp("b").ends_with(&format!("3440x1440-{index}.jpg")));
    }
}

#[test]
fn a_restart_with_fill_and_the_right_picture_writes_nothing() {
    let (_dir, mut p) = pair("signin");
    p.run(On).unwrap();
    p.w().advance(LATE);
    p.restart();
    p.quiet();
    p.w().advance(CONFIRM);
    p.quiet();
    assert!(p.mgr.retry.is_none());
}

#[test]
fn on_checks_visible_originals_just_once_and_never_writes_over_a_missing_one() {
    let (_dir, mut p) = pair("missing-picture");
    for state in [FileState::Away, FileState::Lost] {
        p.w().files.borrow_mut().insert("U".into(), state);
        assert_eq!(p.run(On), Err(NO_ORIGINAL.into()));
        assert_eq!(p.w().looked_for.take(), ["U"]);
        assert!(p.w().writes.borrow().is_empty());
        assert_eq!(p.saves, 0);
    }
    p.w().files.borrow_mut().clear();
    p.run(On).unwrap();
    assert_eq!(p.w().looked_for.take(), ["U"]);
    p.quiet();
    assert!(p.w().looked_for.borrow().is_empty());
}

#[test]
fn a_last_copy_without_a_name_is_not_covered_either() {
    let (_dir, mut p) = pair("nameless");
    p.w().nameless.set(true);
    // One display has a picture of its own, whose file is there.
    p.w().set_wallpaper("a", "A").unwrap();
    p.w().settle();
    p.w().writes.take();
    for state in [FileState::Away, FileState::Lost] {
        p.w().files.borrow_mut().insert("U".into(), state);
        assert_eq!(p.w().whole_desktop().unwrap(), "");
        assert_eq!(p.run(On), Err(NO_ORIGINAL.into()));
        assert!(p.w().writes.borrow().is_empty());
        assert_eq!(p.saves, 0);
    }
}

#[test]
fn nobody_asks_windows_about_a_picture_without_its_file() {
    let (_dir, mut p) = pair("unasked");
    p.w().files.borrow_mut().insert("U".into(), FileState::Lost);
    p.look();
    p.run(Quit).unwrap();
    assert_eq!(p.run(On), Err(NO_ORIGINAL.into()));
    // The removal guide switches it off in any case, and the switch can be on without any record.
    p.run(Off).unwrap();
    p.settings.wallpaper = true;
    p.run(Off).unwrap();
    assert_eq!(p.w().reads.get(), 0);
    assert!(!p.settings.wallpaper);
    p.w().files.borrow_mut().clear();
    p.look();
    assert_ne!(p.w().reads.get(), 0);
}

#[test]
fn a_picture_whose_file_is_back_is_the_one_that_returns() {
    for other in ["U", "B"] {
        let (_dir, mut p) = pair("file-back");
        if other == "B" {
            p.w().set_wallpaper("b", other).unwrap();
            p.w().settle();
        }
        p.w().files.borrow_mut().insert("U".into(), FileState::Lost);
        p.w().nameless.set(true);
        assert_eq!(p.run(On), Err(NO_ORIGINAL.into()));
        // Windows still doesn't name it.
        p.w().files.borrow_mut().insert("U".into(), FileState::Here);
        p.run(On).unwrap();
        p.w().advance(LATE);
        p.run(Off).unwrap();
        assert_eq!([p.w().wp("a"), p.w().wp("b")], ["U", other]);
    }
}

#[test]
fn winter_that_is_left_on_one_display_goes_without_any_record() {
    let (_dir, mut p) = pair("left-over");
    p.w().show_no_picture().unwrap();
    p.w().files.borrow_mut().insert("U".into(), FileState::Lost);
    p.run(On).unwrap();
    p.w().settle();
    p.run(Off).unwrap();
    p.w().settle();
    // A picture picked for one display before the colour is back.
    p.w().set_wallpaper("a", "A").unwrap();
    p.w().advance(SETTLE);
    p.look();
    p.w().advance(LATE);
    p.look();
    let folder = path_to_win_string(&p.mgr.library.folder).unwrap();
    assert_eq!(p.records(), Records::default());
    assert!(is_our_wallpaper(&p.w().wp("b"), &folder));
    let _ = p.run(Off);
    assert!(!is_our_wallpaper(&p.w().wp("b"), &folder));
}

#[test]
fn a_picture_on_record_that_nobody_sees_keeps_no_winter_away() {
    for colour in [false, true] {
        let (_dir, mut p) = pair("unseen");
        p.w().files.borrow_mut().insert("U".into(), FileState::Lost);
        if colour {
            p.w().show_no_picture().unwrap();
        } else {
            p.w().set_wallpaper("a", "A").unwrap();
            p.w().set_wallpaper("b", "B").unwrap();
        }
        p.w().settle();
        p.run(On).unwrap();
        assert!(p.settings.wallpaper);
    }
}

#[test]
fn a_command_stops_after_three_consecutive_changes_during_file_checks() {
    let (_dir, mut p) = pair("guard-three");
    let mut next = p.settings.clone();
    next.wallpaper = true;
    let mut saves = 0;
    let mut rollbacks = 0;
    p.mgr
        .backend
        .during_check
        .replace(["4", "3", "2", "1"].map(str::to_owned).into());
    let result = p.mgr.update(
        &next,
        On,
        false,
        hm(9, 0),
        WallpaperTime::Auto,
        |checkpoint| {
            if checkpoint.is_some() {
                saves += 1;
            } else {
                rollbacks += 1;
            }
            Ok(())
        },
    );
    assert_eq!(result, Err(CHANGED.into()));
    assert_eq!((saves, rollbacks), (3, 3));
    assert!(p.w().writes.borrow().is_empty());
    assert_eq!(p.w().wp("a"), "4");
}

#[test]
fn quit_waits_for_the_last_picture_before_disabling_it() {
    let (_dir, mut p) = pair("quit-colour");
    p.w().show_no_picture().unwrap();
    p.run(On).unwrap();
    let saved = p.settings.clone();
    let start = p.w().now();
    p.run(Quit).unwrap();
    assert!(p.w().now() - start >= SETTLE);
    assert_eq!(p.w().wp("a"), "");
    assert_eq!(p.settings, saved);
    p.restart();
    p.run(Quit).unwrap();
    assert_eq!(p.settings, saved);
}

#[test]
fn a_frame_change_waits_for_an_offline_pick_and_a_new_default_cancels_the_retry() {
    let (_dir, mut p) = pair("wait-hand");
    p.run(On).unwrap();
    p.w().advance(LATE);
    p.w().set_wallpaper("b", "share").unwrap();
    p.w().settle();
    p.look();
    p.w()
        .files
        .borrow_mut()
        .insert("share".into(), FileState::Away);
    p.hour = 12;
    p.quiet();
    assert_eq!(p.mgr.retry, Some(RETRY));
    assert_eq!(p.w().wp("b"), "share");
    p.w().set_whole_desktop("user").unwrap();
    p.w().advance(RETRY);
    p.look();
    assert!(p.mgr.retry.is_none());
    assert_eq!(p.records(), Records::default());
    p.quiet();
}

#[test]
fn a_command_is_never_taken_for_a_repetition() {
    let (_dir, mut p) = pair("again");
    p.w().fail("");
    assert!(p.run(On).is_err());
    p.w().fail_rules.borrow_mut().clear();
    p.run(On).unwrap();
    p.w().advance(LATE);
    p.quiet();
    p.w().set_whole_desktop("U").unwrap();
    p.w().settle();
    p.look();
    assert_eq!(p.records(), Records::default());
    p.run(On).unwrap();
    assert_eq!(p.records().kept[""].whole, "U");
    assert_ne!(p.w().wp("a"), "U");
}

#[test]
fn looks_that_fail_come_less_and_less_often() {
    let (_dir, mut p) = pair("no-monitor");
    // With nothing on record they come to an end.
    for (cause, last) in [(On, Some(10_000)), (Off, None)] {
        p.run(cause).unwrap();
        p.w().advance(LATE);
        let here = p.w().desktop.borrow().clone();
        for m in p.w().desktop.borrow_mut().iter_mut() {
            m.rect = None;
        }
        let waits = [500, 1_000, 2_000, 4_000, 8_000].map(Some);
        for wait in waits.into_iter().chain([last; 2]) {
            p.quiet();
            assert_eq!(p.mgr.retry, wait.map(Duration::from_millis));
        }
        p.w().desktop.replace(here);
        p.quiet();
        assert_eq!(p.mgr.retry, None);
    }
}

#[test]
fn a_scene_waits_for_a_picture_that_would_be_lost() {
    let (_dir, mut p) = pair("scene-share");
    p.run(On).unwrap();
    p.w().advance(LATE);
    p.w().set_wallpaper("b", "share").unwrap();
    p.w().settle();
    p.look();
    p.w()
        .files
        .borrow_mut()
        .insert("share".into(), FileState::Away);
    let night = WallpaperTime::Night;
    let scene = |p: &mut Winter| {
        (p.mgr).update(&p.settings, Look, true, hm(9, 0), night, |saved| {
            assert!(saved.is_some());
            Ok(())
        })
    };
    assert_eq!(scene(&mut p), Err(NO_ORIGINAL.into()));
    assert_eq!(p.w().wp("b"), "share");
    p.w().files.borrow_mut().clear();
    scene(&mut p).unwrap();
    assert_eq!(p.w().wp("b"), "share");
}

#[test]
fn a_quick_double_click_over_a_colour_brings_it_back() {
    for gap in [60, 150, 299, 300, 700] {
        let (_dir, mut p) = pair("quick-colour");
        p.w().show_no_picture().unwrap();
        for cause in [On, Off, On, Off] {
            p.run(cause).unwrap();
            p.w().advance(Duration::from_millis(gap));
        }
        while let Some(wait) = p.mgr.retry {
            p.w().advance(wait);
            p.run(Look).unwrap();
        }
        assert_eq!(p.w().wp("a"), "", "{gap}");
        assert_eq!(p.records(), Records::default());
    }
}

#[test]
fn a_scene_can_follow_right_after_winter_covered_a_colour() {
    let (_dir, mut p) = pair("colour-scene");
    p.w().show_no_picture().unwrap();
    p.run(On).unwrap();
    p.w().advance(Duration::from_millis(100));
    let night = WallpaperTime::Night;
    p.mgr
        .update(&p.settings, Look, true, hm(9, 0), night, |_| Ok(()))
        .unwrap();
    assert!(p.w().wp("a").ends_with("-3.jpg"));
    assert!(p.records().colour);
}

#[test]
fn a_start_never_covers_the_last_copy_of_a_picture() {
    for nameless in [false, true] {
        let (_dir, mut p) = pair("last-copy");
        p.run(On).unwrap();
        p.w().advance(LATE);
        p.run(Quit).unwrap();
        p.w().settle();
        p.w().files.borrow_mut().insert("U".into(), FileState::Lost);
        p.w().nameless.set(nameless);
        p.restart();
        for _ in 0..3 {
            p.look();
            assert_eq!(p.w().wp("a"), "U");
            p.w().advance(RETRY);
        }
        assert_eq!(p.records(), Records::default());
        p.run(Off).unwrap();
        assert_eq!(p.w().wp("a"), "U");
    }
}

#[test]
fn right_after_a_start_off_and_quit_leave_the_last_copy_up_too() {
    for cause in [Off, Quit] {
        for nameless in [false, true] {
            for (other, lost) in [
                ("U", &["U"][..]),
                ("B", &["U"]),
                ("B", &["B"]),
                ("B", &["U", "B"]),
            ] {
                let (_dir, mut p) = pair("last-copy-early");
                if other == "B" {
                    p.w().set_wallpaper("b", other).unwrap();
                    p.w().settle();
                }
                p.run(On).unwrap();
                p.w().advance(LATE);
                p.run(Quit).unwrap();
                p.w().settle();
                for path in lost {
                    (p.w().files.borrow_mut()).insert((*path).into(), FileState::Lost);
                }
                p.w().nameless.set(nameless && lost == ["U"]);
                p.restart();
                p.look();
                p.run(cause).unwrap();
                assert_eq!([p.w().wp("a"), p.w().wp("b")], ["U", other], "{lost:?}");
            }
        }
    }
}

#[test]
fn a_start_covers_an_original_on_a_share_that_is_away() {
    for nameless in [false, true] {
        let (_dir, mut p) = pair("away-start");
        p.run(On).unwrap();
        p.w().advance(LATE);
        p.run(Quit).unwrap();
        p.w().settle();
        p.w().files.borrow_mut().insert("U".into(), FileState::Away);
        p.w().nameless.set(nameless);
        p.restart();
        p.look();
        assert_ne!(p.w().wp("a"), "U");
        assert_eq!(p.run(Off), Err(NOT_RESTORED.into()));
        p.w().files.borrow_mut().clear();
        p.w().advance(RETRY);
        p.look();
        assert_eq!(p.w().wp("a"), "U");
        assert_eq!(p.records(), Records::default());
    }
}

#[test]
fn a_rejected_command_does_not_cancel_the_pending_colour() {
    let (_dir, mut p) = pair("colour-timer");
    p.w().show_no_picture().unwrap();
    p.run(On).unwrap();
    p.run(Off).unwrap();
    assert_eq!(p.mgr.retry, Some(SETTLE));
    p.w().advance(CONFIRM);
    let mut next = p.settings.clone();
    next.wallpaper = true;
    assert!(
        p.mgr
            .update(&next, On, false, hm(9, 0), WallpaperTime::Auto, |_| Err(
                "disk full".into()
            ))
            .is_err()
    );
    assert_eq!(p.mgr.retry, Some(SETTLE - CONFIRM));
    p.w().advance(SETTLE - CONFIRM);
    p.run(Look).unwrap();
    assert!(!p.w().shows_pictures());
    assert!(p.records().kept.is_empty());
}

#[test]
fn old_screen_keys_are_ignored_and_monitor_ids_can_contain_colons() {
    let mut previous = Previous::default();
    previous.push("screen:1", "old");
    previous.push("other", "other");
    assert_eq!(Records::read(&previous), Records::default());
    previous.push("photo:", "U");
    previous.push("own::monitor:1", "P");
    let r = Records::read(&previous);
    assert_eq!(r.kept[""].own["monitor:1"], "P");
    assert_eq!(Records::read(&r.save()), r);
}
