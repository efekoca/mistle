//! The same Windows actions with and without Mistle.

use super::*;

const IDS: [&str; 4] = ["a", "b", "c", "d"];
const SPACES: [&str; 4] = ["first", "second", "third", "fourth"];

fn frame(i: usize) -> PixelRect {
    let widths = [1920, 3440, 1920, 3440];
    rect(
        widths[..i].iter().sum(),
        widths[i],
        if widths[i] == 1920 { 1080 } else { 1440 },
    )
}

fn connect(w: &MockBackend, i: usize, here: bool) {
    w.desktop.borrow_mut()[i].rect = here.then(|| frame(i));
}

fn connected(w: &MockBackend) -> Vec<usize> {
    w.desktop
        .borrow()
        .iter()
        .enumerate()
        .filter_map(|(i, m)| m.rect.map(|_| i))
        .collect()
}

// Windows forgets all assignments when the last connected override leaves.
// An explicit assignment counts even if its path is the default.
fn change(w: &MockBackend, remove: Option<usize>, add: Option<usize>, promote: bool) -> bool {
    let own = w.assigned.borrow().clone();
    let before = connected(w);
    if let Some(i) = remove {
        connect(w, i, false);
    }
    if let Some(i) = add {
        connect(w, i, true);
    }
    if own.is_empty() || connected(w).iter().any(|&i| own.contains(IDS[i])) {
        return false;
    }
    let mut whole = w.whole.borrow().clone();
    if promote && let Some(i) = before.into_iter().find(|&i| own.contains(IDS[i])) {
        whole = w.wp(IDS[i]);
    }
    w.display(&whole);
    true
}

fn start(mixed: bool) -> MockBackend {
    let monitors = IDS
        .iter()
        .enumerate()
        .map(|(i, id)| desk(id, (i < 2).then(|| frame(i)), Some("home")))
        .collect();
    let w = MockBackend::new(monitors, 3);
    if mixed {
        w.set_wallpaper("a", "left").unwrap();
        w.set_wallpaper("b", "right").unwrap();
        w.settle();
    }
    w
}

#[test]
fn a_copy_by_id_keeps_the_other_assignment_alive() {
    let w = start(false);
    w.set_wallpaper("a", "lime").unwrap();
    w.set_wallpaper("b", "home").unwrap();
    assert!(!change(&w, Some(0), None, false));
    assert_eq!(w.wp("a"), "lime");
}

#[test]
fn an_observed_pick_survives_when_its_monitor_leaves() {
    let (_dir, mut winter) = pair("watch-pick");
    let w = start(true);
    winter.mgr = Manager::new(winter.mgr.library.clone(), w);
    let twin = start(true);
    winter.run(On).unwrap();
    winter.w().advance(LATE);
    for w in [winter.w(), &twin] {
        w.set_wallpaper("b", "new").unwrap();
        w.settle();
    }
    let n = winter.w().writes.borrow().len();
    winter.look();
    assert_eq!(winter.w().writes.borrow().len(), n);
    assert!(winter.records().hand.contains("b"));
    assert!(change(winter.w(), Some(1), None, false));
    assert!(!change(&twin, Some(1), None, false));
    winter.look();
    winter.run(Off).unwrap();
    for w in [winter.w(), &twin] {
        connect(w, 1, true);
    }
    assert_eq!(winter.w().wp("b"), twin.wp("b"));
}

// Under the colour a desktop can be without a picture of its own. Once a picture ends the colour,
// Windows gives it the one of whichever desktop the user comes from.
fn note(bare: &mut BTreeSet<&str>, w: &MockBackend) {
    let entries = &w.spaces.borrow().entries;
    if w.status.get() == 0 {
        bare.extend(
            SPACES
                .iter()
                .filter(|id| entries.get(**id).is_some_and(String::is_empty)),
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Model {
    Windows10,
    Single,
    Multiple,
}

fn sequence(lib: &Library, seed: u64) {
    let mut state = seed;
    let mut pick = |n: usize| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        (state >> 32) as usize % n
    };
    let model = [Model::Windows10, Model::Single, Model::Multiple][pick(3)];
    let mixed = model != Model::Multiple && pick(2) == 0;
    let mut winter = Winter::new(lib, start(mixed));
    let twin = start(mixed);
    let folder = path_to_win_string(&lib.folder).unwrap();
    let ours = |p: &str| is_our_wallpaper(p, &folder);
    let mut count = 1;
    let mut trace = format!("seed {seed} {model:?} mixed {mixed}");
    let mut alternatives: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut behind = BTreeSet::new();
    let mut bare = BTreeSet::new();
    let mut at = 0;
    for step in 0..20 {
        let here = connected(&twin);
        let index = here[pick(here.len())];
        let screen = IDS[index];
        let i = pick(4);
        let photo = format!("pick-{step}");
        let looks = pick(3);
        let action = if step == 0 { 0 } else { pick(14) };
        if !matches!(action, 0..=3 | 13) {
            // A user has to get to Settings, and the watch sees what changed before. A second
            // Mistle command needs no such interval.
            let to = winter.w().now() + Duration::from_secs(2);
            winter.w().advance(Duration::from_millis(400));
            winter.run(Look).unwrap();
            let mut tick = winter.mgr.retry.map(|delta| winter.w().now() + delta);
            while let Some(due) = tick
                && due <= to
            {
                assert!(winter.mgr.retry.is_none_or(|r| !r.is_zero()), "{trace}");
                winter
                    .w()
                    .advance(due.saturating_duration_since(winter.w().now()));
                winter.run(Look).unwrap();
                tick = winter.mgr.retry.map(|delta| winter.w().now() + delta);
            }
            winter.w().advance(to - winter.w().now());
        }
        let both = [winter.w(), &twin];
        match action {
            0..=2 if !winter.settings.wallpaper => {
                if twin.status.get() == 0 {
                    // Its own picture can't be seen under a colour from another desktop.
                    bare.insert(SPACES[at]);
                }
                let failure = if step == 0 { 0 } else { pick(4) };
                trace.push_str(&format!(" on({failure})"));
                if failure == 1 {
                    winter.w().fail("");
                }
                if failure >= 2 {
                    let mut next = winter.settings.clone();
                    next.wallpaper = true;
                    assert!(
                        winter
                            .mgr
                            .update(
                                &next,
                                On,
                                false,
                                hm(winter.hour, 0),
                                WallpaperTime::Auto,
                                |_| Err("disk full".into())
                            )
                            .is_err()
                    );
                } else {
                    let result = winter.run(On);
                    if failure == 0 {
                        result.unwrap_or_else(|e| panic!("{trace} {e}"));
                    }
                    winter.w().fail_rules.borrow_mut().clear();
                }
            }
            0..=1 => {
                trace.push_str(" off");
                winter.run(Off).unwrap_or_else(|e| panic!("{trace} {e}"));
            }
            2 => {
                trace.push_str(" frame");
                winter.hour = if winter.hour == 9 { 12 } else { 9 };
                winter.run(Look).unwrap();
            }
            3 | 13 => {
                trace.push_str(" quit/restart");
                winter.run(Quit).unwrap_or_else(|e| panic!("{trace} {e}"));
                winter.restart();
                winter.w().settle();
            }
            4 | 6 => {
                let slide = action == 4 && step % 3 == 0 && model != Model::Multiple;
                bare.remove(SPACES[at]);
                trace.push_str(&format!(" all({photo},{slide},{action})"));
                for w in both {
                    if action == 6 {
                        w.show_no_picture().unwrap();
                    } else if slide {
                        w.slide(&photo);
                    } else {
                        w.set_whole_desktop(&photo).unwrap();
                    }
                }
                if action == 4 {
                    alternatives.clear();
                    behind.clear();
                }
            }
            5 if model != Model::Multiple => {
                trace.push_str(&format!(" {screen}({photo})"));
                for w in both {
                    w.set_wallpaper(screen, &photo).unwrap();
                }
                alternatives.remove(screen);
            }
            7 => {
                let fit = [0, 1, 2, 3, 5][pick(5)];
                trace.push_str(&format!(" fit({fit})"));
                for w in both {
                    w.set_position(fit).unwrap();
                }
            }
            8..=10 => {
                let remove = (action != 9 && (action == 10 || here.len() > 1)).then_some(index);
                let add = (action != 8 && !here.contains(&i)).then_some(i);
                if remove.is_none() && add.is_none()
                    || remove.is_some() && add.is_none() && here.len() == 1
                {
                    continue;
                }
                let promote = pick(2) == 0;
                trace.push_str(&format!(" -{remove:?}+{add:?}({promote})"));
                let before = IDS.map(|id| twin.wp(id));
                let different = IDS.iter().any(|id| winter.w().wp(id) != twin.wp(id))
                    || *winter.w().assigned.borrow() != *twin.assigned.borrow();
                let whole = twin.whole.borrow().clone();
                let a = change(winter.w(), remove, add, promote);
                let b = change(&twin, remove, add, promote);
                // After Quit both can lose an assignment, but only Mistle still has the old default saved.
                let kept = winter.records();
                let retained = kept
                    .kept
                    .get("")
                    .is_some_and(|k| k.whole == whole && !k.own.is_empty());
                if a != b || (a && (different || retained)) {
                    // With a different set of explicit assignments, the departing photo may become the new default on one side.
                    behind.insert(whole.clone());
                    if !ours(&winter.w().whole.borrow()) {
                        behind.insert(winter.w().whole.borrow().clone());
                    }
                    for (id, p) in IDS.iter().zip(before) {
                        // An assignment cleared by Windows on only one side may survive on the other.
                        let allowed = alternatives.entry((*id).into()).or_default();
                        allowed.insert(p);
                        allowed.insert(whole.clone());
                        // A pick lost before the watch ran can leave that monitor's saved original in place.
                        if let Some(previous) =
                            kept.kept.get("").and_then(|k| k.own.get(*id)).cloned()
                        {
                            allowed.insert(previous);
                        }
                        if a && !ours(&winter.w().whole.borrow()) {
                            allowed.insert(winter.w().whole.borrow().clone());
                        }
                    }
                }
            }
            11 if model != Model::Single && count < SPACES.len() => {
                trace.push_str(&format!(" new({count})"));
                if model == Model::Multiple {
                    both.into_iter().for_each(|w| w.create(SPACES[count]));
                    if bare.contains(SPACES[at]) {
                        bare.insert(SPACES[count]);
                    }
                    at = count;
                }
                count += 1;
            }
            12 if model != Model::Single && count > 1 => {
                let dest = pick(count);
                trace.push_str(&format!(" visit({dest})"));
                if model == Model::Multiple {
                    both.into_iter().for_each(|w| w.visit(SPACES[dest]));
                    at = dest;
                }
            }
            _ => {
                trace.push_str(" explorer");
                if model != Model::Windows10 {
                    for w in both {
                        w.explorer();
                    }
                }
            }
        }
        // A missed colour and then a monitor pick cannot be distinguished from the pick alone.
        if looks != 0 || action == 6 {
            let ms = [5, 100, 400, 1500][(step + seed as usize) % 4];
            trace.push_str(&format!(" @{ms}"));
            winter.w().advance(Duration::from_millis(ms));
            winter.run(Look).unwrap();
            if looks == 2 || !matches!(action, 0..=3 | 13) {
                winter.w().advance(CONFIRM);
                winter.run(Look).unwrap();
                if winter.mgr.seen.is_some() {
                    winter.w().advance(CONFIRM);
                    winter.run(Look).unwrap();
                }
            }
        }
        if !matches!(action, 0..=3 | 13) {
            winter.w().settle();
        }
        twin.settle();
        note(&mut bare, winter.w());
        note(&mut bare, &twin);
    }
    winter.w().advance(LATE);
    winter.look();
    winter.run(Off).unwrap_or_else(|e| panic!("{trace} {e}"));
    for w in [winter.w(), &twin] {
        for i in 0..4 {
            connect(w, i, true);
        }
    }
    // Behind a colour or a slideshow the original stays on record until a picture shows again.
    for reveal in [true, false] {
        for space in &SPACES[..count] {
            if model == Model::Multiple && count > 1 {
                winter.w().visit(space);
                twin.visit(space);
                note(&mut bare, winter.w());
                note(&mut bare, &twin);
            }
            winter.w().advance(RETRY);
            winter.look();
            winter.w().advance(LATE);
            winter.look();
            winter.quiet();
            let w = winter.w();
            assert!(
                twin.shows_pictures() || !w.shows_pictures(),
                "{trace} {space} lost the colour"
            );
            let hidden = !w.shows_pictures() && winter.records().kept.values().any(|k| k.hidden);
            let whole = w.whole.borrow().clone();
            let any = bare.contains(space);
            let behind = |p: &str| behind.contains(p) || any && p != WINDOWS_OWN;
            assert!(
                hidden || !ours(&whole) && (whole == *twin.whole.borrow() || behind(&whole)),
                "{trace} {space} whole {whole}, twin {:?} {:?}",
                twin.whole,
                winter.records()
            );
            for id in IDS {
                let p = w.wp(id);
                assert!(!ours(&p), "{trace} {space} {id} {p}");
                assert!(
                    p == twin.wp(id)
                        || (!w.assigned.borrow().contains(id)
                            && !twin.assigned.borrow().contains(id)
                            && behind(&p))
                        || alternatives.get(id).is_some_and(|paths| paths.contains(&p)),
                    "{trace} {space} {id} shows {p}, twin {} {alternatives:?}",
                    twin.wp(id)
                );
            }
            assert_eq!(w.fit.get(), twin.fit.get(), "{trace}");
        }
        if !reveal || twin.status.get() == 1 {
            break;
        }
        bare.remove(SPACES[count - 1]);
        for w in [winter.w(), &twin] {
            if model == Model::Multiple {
                w.set_whole_desktop("reveal").unwrap();
            } else {
                w.set_wallpaper("a", "reveal").unwrap();
            }
            w.settle();
        }
        winter.look();
    }
    let w = winter.w();
    assert!(
        w.spaces.borrow().all.iter().all(|id| !w
            .spaces
            .borrow()
            .entries
            .get(id)
            .is_some_and(|p| ours(p))),
        "{trace}"
    );
    assert_eq!(winter.records(), Records::default(), "{trace}");
}

#[test]
fn winter_leaves_the_same_desktop_as_its_twin_without_mistle() {
    let dir = TempDir::new("twins");
    for (w, h) in [(1920, 1080), (3440, 1440)] {
        write_scheduled(&dir.0, SCENE, w, h, &["06:30", "12:00"]);
    }
    let lib = Library::load(dir.0.clone());
    for seed in 1..=40_960 {
        sequence(&lib, seed);
    }
}

#[test]
fn a_display_that_left_does_not_cost_the_last_copy_on_another() {
    for cause in [Off, Quit] {
        let (_dir, mut p) = pair("left-early");
        p.w().set_wallpaper("b", "B").unwrap();
        p.w().settle();
        p.run(On).unwrap();
        p.w().advance(LATE);
        p.run(Quit).unwrap();
        p.w().settle();
        assert!(change(p.w(), Some(1), None, false));
        p.w().files.borrow_mut().insert("U".into(), FileState::Lost);
        p.restart();
        p.look();
        p.run(cause).unwrap();
        assert_eq!(p.w().wp("a"), "U", "{cause:?}");
    }
}

#[test]
fn the_displays_that_stay_are_painted_again_when_a_lost_picture_leaves() {
    let (_dir, mut p) = pair("left-on");
    let third = desk("c", Some(frame(2)), Some("U"));
    p.w().desktop.borrow_mut().push(third);
    p.run(On).unwrap();
    p.w().advance(LATE);
    p.w().set_wallpaper("b", "B").unwrap();
    p.w().set_wallpaper("c", "C").unwrap();
    p.w().settle();
    p.look();
    p.w().files.borrow_mut().insert("B".into(), FileState::Lost);
    assert!(!change(p.w(), Some(1), None, false));
    p.w().writes.take();
    p.look();
    let writes = p.w().writes.take();
    assert!(
        matches!(&writes[..], [Write::All(_), Write::Own(id, _)] if id == "c"),
        "{writes:?}"
    );
}
