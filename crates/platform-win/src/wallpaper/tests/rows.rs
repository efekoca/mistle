use super::*;
use plan::Kept;

const F: &str = r"C:\mistle\F";
const G: &str = r"C:\mistle\G";
const NEXT: &str = r"C:\mistle\later";

fn all(p: &str) -> Write {
    All(p.into())
}
fn own(m: &str, p: &str) -> Write {
    Own(m.into(), p.into())
}

#[derive(Clone)]
struct Row {
    d: Desk,
    last: Option<Desk>,
    left: Option<Desk>,
    r: Records,
    on: bool,
    files: BTreeMap<String, FileState>,
    main: &'static str,
}

impl Row {
    fn new(screens: &str) -> Self {
        let mut d = Desk {
            whole: "U".into(),
            fit: 4,
            ..Desk::default()
        };
        for (i, id) in screens.chars().enumerate() {
            d.here
                .push((id.to_string(), rect(i as i32 * 1920, 1920, 1200)));
        }
        Self {
            d,
            last: None,
            left: None,
            r: Records::default(),
            on: false,
            files: Default::default(),
            main: F,
        }
    }

    fn wide() -> Self {
        let mut row = Self::new("ab");
        row.d.here[1].1 = rect(1920, 3440, 1440);
        row
    }

    fn visit(&mut self, id: &str, path: &str) {
        self.d.all = vec!["D".into(), "d".into()];
        self.d.desktop = id.into();
        self.d.whole = path.into();
        self.d.own.clear();
        self.d.plain = false;
        self.d.slides = false;
    }

    fn colour(&mut self, hidden: &str) {
        self.d.whole = hidden.into();
        self.d.plain = true;
        self.d.own.clear();
    }

    fn pick(&mut self, id: &str, path: &str) {
        self.d.plain = false;
        self.d.own.insert(id.into(), path.into());
    }

    fn kept(&self) -> &Kept {
        &self.r.kept[&self.d.desktop]
    }

    #[track_caller]
    fn step(&mut self, cause: Cause, writes: &[Write]) -> Plan {
        match cause {
            On => self.on = true,
            Off => self.on = false,
            _ => {}
        }
        let frames: Vec<String> = self
            .d
            .here
            .iter()
            .map(|(_, r)| if r.width() == 3440 { G } else { self.main }.into())
            .collect();
        let h = History {
            last: self.last.as_ref(),
            left: self.left.as_ref(),
            starting: false,
            folder: r"C:\mistle",
            windows: WINDOWS_OWN,
        };
        let mut p = plan(
            &self.d,
            &h,
            self.r.clone(),
            self.on.then_some(&frames),
            cause,
        );
        p.check(&self.d, &h, cause, &self.files);
        assert_eq!(p.writes, writes, "{cause:?} {:?} {:?}", self.d, self.r);
        self.r = p.records.clone();
        assert_eq!(Records::read(&self.r.save()), self.r);
        for w in &p.writes {
            self.d.apply(w);
        }
        self.last = Some(self.d.clone());
        p
    }

    #[track_caller]
    fn off(&mut self, writes: &[Write]) {
        self.step(Off, writes);
        assert_eq!(self.r, Records::default());
    }
}

#[test]
fn one_picture_and_two_shapes() {
    let mut a = Row::new("a");
    a.d.fit = 3;
    a.step(On, &[all(F), Fit(4)]);
    assert_eq!(a.r.winter.as_deref(), Some(""));
    assert_eq!(a.kept().whole, "U");
    assert_eq!(a.r.fit, Some(3));
    let saved = a.r.clone();
    a.step(Look, &[]);
    assert_eq!(a.r, saved);
    a.off(&[all("U"), Fit(3)]);
    let mut both = Row::new("ab");
    both.pick("a", "A");
    both.pick("b", "B");
    both.step(On, &[all(F)]);
    both.off(&[all("U"), own("a", "A"), own("b", "B")]);
    let mut wide = Row::wide();
    wide.step(On, &[all(F), own("b", G)]);
    let mut shared = Row::wide();
    shared.visit("D", "U");
    shared.step(On, &[all(F)]);
}

#[test]
fn hand_picks_frames_quit_and_restart() {
    let mut r = Row::new("ab");
    r.step(On, &[all(F)]);
    r.pick("b", "P");
    r.step(Look, &[]);
    assert!(r.r.hand.contains("b"));
    assert_eq!(r.kept().own["b"], "P");
    let saved = r.r.clone();
    let mut later = r.clone();
    later.main = NEXT;
    later.step(Look, &[all(NEXT), own("b", "P")]);
    assert_eq!(later.r, saved);
    r.clone().off(&[all("U"), own("b", "P")]);
    r.step(Quit, &[all("U"), own("b", "P")]);
    assert_eq!(r.r, saved);
    r.last = None;
    let mut changed = r.clone();
    changed.d.whole = "X".into();
    changed.d.own.clear();
    changed.step(Look, &[]);
    assert_eq!(changed.r, Records::default());
    r.step(Look, &[all(F), own("b", "P")]);
    assert_eq!(r.r, saved);
    for new in ["P", "U"] {
        let mut picked = r.clone();
        picked.d.whole = new.into();
        picked.d.own.clear();
        picked.step(Look, &[]);
        assert_eq!(picked.r, Records::default());
        picked.off(&[]);
    }
}

#[test]
fn colour_under_winter_and_over_it() {
    let mut r = Row::wide();
    r.colour("H");
    r.step(On, &[own("a", F), own("b", G)]);
    assert!(r.r.colour);
    assert_eq!(r.kept().whole, "H");
    let saved = r.r.clone();
    r.clone().off(&[Plain]);
    let mut pick = r.clone();
    pick.pick("b", "P");
    pick.step(Look, &[all(F), own("b", "P")]);
    assert!(pick.r.hand.contains("b"));
    assert!(!pick.r.colour);
    pick.off(&[all("H"), own("b", "P")]);
    r.d.here.remove(0);
    r.d.own.clear();
    r.step(Look, &[own("b", G)]);
    assert_eq!(r.r, saved);

    let mut r = Row::new("ab");
    r.step(On, &[all(F)]);
    r.colour(F);
    r.step(Look, &[]);
    assert_eq!(r.r.winter, None);
    assert!(!r.r.colour);
    assert_eq!(r.kept().whole, "U");
    assert!(restore_keys(&r.r.save(), Some("a")).is_empty());
    let mut again = r.clone();
    again.d.here.pop();
    again.step(On, &[own("a", F)]);
    assert!(again.r.colour);
    assert_eq!(again.kept().whole, "U");
    again.step(Off, &[Plain]);
    assert_eq!(again.r.winter, None);
    assert!(!again.r.colour);
    assert_eq!(again.kept().whole, "U");
    r.pick("b", "P");
    r.step(Look, &[all("U"), own("b", "P")]);
    assert_eq!(r.r, Records::default());
}

#[test]
fn other_desktops_have_their_own_pictures_and_fit() {
    let mut r = Row::new("a");
    r.visit("D", "U");
    r.d.fit = 3;
    r.step(On, &[all(F), Fit(4)]);
    r.visit("d", "X");
    r.step(Look, &[Fit(3)]);
    assert_eq!(r.r.winter.as_deref(), Some("D"));
    assert_eq!(r.r.fit, None);
    let mut back = r.clone();
    back.visit("D", F);
    back.step(Look, &[Fit(4)]);
    assert_eq!(back.r.fit, Some(3));
    let mut user = r.clone();
    user.d.fit = 4;
    user.step(Off, &[]);
    r.step(Off, &[]);
    assert_eq!(restore_keys(&r.r.save(), Some("main")), ["main"]);
    r.visit("D", F);
    r.step(Look, &[all("U")]);
    assert_eq!(r.r, Records::default());

    let mut copy = Row::wide();
    copy.step(On, &[all(F), own("b", G)]);
    copy.visit("d", F);
    copy.pick("b", G);
    copy.step(Look, &[all("U")]);
    assert_eq!(copy.r.winter.as_deref(), Some("D"));
    assert_eq!(copy.r.kept.len(), 1);
    copy.d.whole = "X".into();
    copy.step(Look, &[]);
    copy.visit("D", "X");
    copy.step(Look, &[all(F)]);
    assert_eq!(copy.kept().whole, "U");
    copy.off(&[all("U")]);
}

#[test]
fn offline_or_lost_files() {
    let mut r = Row::new("ab");
    r.pick("a", "A");
    r.pick("b", "B");
    r.step(On, &[all(F)]);
    let mut shared = r.clone();
    shared.files.insert("u".into(), FileState::Away);
    let deferred = shared.step(Off, &[]);
    assert!(!deferred.pending.is_empty() && deferred.missing);
    assert_eq!(shared.kept().whole, "U");
    shared.files.clear();
    shared.off(&[all("U"), own("a", "A"), own("b", "B")]);
    r.files.insert("b".into(), FileState::Away);
    assert_eq!(
        r.step(Off, &[all("U"), own("a", "A")]).pending,
        [own("b", "B")]
    );
    assert!(r.kept().owed);
    assert_eq!(r.kept().own, [("b".into(), "B".into())].into());
    assert_eq!(r.step(Look, &[]).pending, [own("b", "B")]);
    let mut changed = r.clone();
    changed.d.whole = "X".into();
    changed.d.own.clear();
    changed.step(Look, &[]);
    assert_eq!(changed.r, Records::default());
    let mut again = r.clone();
    again.step(On, &[all(F)]);
    again.files.clear();
    again.off(&[all("U"), own("a", "A"), own("b", "B")]);
    r.files.clear();
    r.step(Look, &[own("b", "B")]);
    assert_eq!(r.r, Records::default());
    let mut lost = Row::new("a");
    lost.step(On, &[all(F)]);
    lost.files.insert("u".into(), FileState::Lost);
    let mut quit = lost.clone();
    assert!(quit.step(Quit, &[all(WINDOWS_OWN)]).missing);
    assert_eq!(quit.kept().whole, WINDOWS_OWN);
    assert!(lost.step(Off, &[all(WINDOWS_OWN)]).missing);
    assert_eq!(lost.r, Records::default());
}

#[test]
fn a_start_covers_an_original_only_if_it_can_come_back() {
    let mut r = Row::new("a");
    r.step(On, &[all(F)]);
    r.step(Quit, &[all("U")]);
    r.last = None;
    r.files.insert("u".into(), FileState::Lost);
    assert!(r.clone().step(Look, &[]).missing);
    r.files.insert("u".into(), FileState::Away);
    r.clone().step(Look, &[all(F)]);
    // Only what is on record can come back with its share.
    r.r = Records::default();
    assert!(r.step(On, &[]).missing);
}

#[test]
fn a_black_screen_or_a_delayed_exchange() {
    let mut r = Row::new("ab");
    r.step(On, &[all(F)]);
    let saved = r.r.clone();
    r.d.whole.clear();
    r.step(Look, &[all(F)]);
    assert_eq!(r.r, saved);
    let mut primary = r.clone();
    primary.pick("a", "P");
    primary.step(Look, &[]);
    primary.d.here.remove(0);
    primary.d.own.clear();
    primary.step(Look, &[all(F), own("a", "P")]);
    r.pick("b", "P");
    r.step(Look, &[]);
    r.left = r.last.clone();
    r.d.here[1].0 = "c".into();
    r.d.own.clear();
    let saved = r.r.clone();
    r.step(Look, &[all(F), own("b", "P")]);
    r.d.whole = "P".into();
    r.d.own.clear();
    r.step(Look, &[all(F), own("b", "P")]);
    assert_eq!(r.r, saved);
}

#[test]
fn off_or_quit_before_a_look_at_another_display() {
    let mut r = Row::new("a");
    r.colour("H");
    r.step(On, &[own("a", F)]);
    // Windows forgets ours together with the display and shows the picture behind the colour.
    r.d.here[0].0 = "b".into();
    r.d.own.clear();
    r.clone().off(&[Plain]);
    let saved = r.r.clone();
    r.step(Quit, &[Plain]);
    assert_eq!(r.r, saved);
    r.last = None;
    r.step(Look, &[own("b", F)]);
}

#[test]
fn a_fit_chosen_over_winter_stays() {
    let mut r = Row::new("a");
    r.d.fit = 3;
    r.step(On, &[all(F), Fit(4)]);
    r.d.fit = 2;
    r.step(Look, &[]);
    r.clone().off(&[all("U")]);
    r.d.fit = 4;
    r.off(&[all("U")]);
}

#[test]
fn a_colour_on_both_desktops() {
    let mut r = Row::new("a");
    r.colour("H");
    r.step(On, &[own("a", F)]);
    // A new desktop copies winter. The colour cannot come back while winter is on the first.
    r.visit("d", "H");
    r.pick("a", F);
    r.step(Look, &[all("H")]);
    assert!(r.r.colour);
    r.visit("D", "H");
    r.step(Look, &[all(F)]);
    assert_eq!(r.r.winter.as_deref(), Some("D"));
    assert_eq!(r.kept().whole, "H");
    r.visit("d", "X");
    r.step(Look, &[]);

    let mut picked = r.clone();
    picked.d.whole = "P".into();
    picked.step(Look, &[]);
    assert!(!picked.r.colour);
    picked.step(Off, &[]);
    picked.visit("D", F);
    picked.off(&[all("H")]);

    r.step(Off, &[Plain]);
    assert!(!r.r.colour);
    assert!(restore_keys(&r.r.save(), Some("a")).is_empty());
    r.visit("D", F);
    r.colour(F);
    r.step(Look, &[]);
    r.d.plain = false;
    r.off(&[all("H")]);
}

#[test]
fn only_a_pick_ends_the_colour() {
    let mut r = Row::new("ab");
    r.visit("D", "H");
    r.colour("H");
    r.step(On, &[all(F)]);
    r.visit("d", "X");
    r.pick("b", "Y");
    r.step(Look, &[]);
    r.d.own.clear();
    r.d.here.pop();
    r.step(Look, &[]);
    assert!(r.r.colour);
    r.d.whole = "P".into();
    let mut over = r.clone();
    r.step(Look, &[]);
    assert!(!r.r.colour);
    over.colour("X");
    over.step(Look, &[]);
    assert!(restore_keys(&over.r.save(), Some("a")).is_empty());
}

#[test]
fn a_crash_after_the_colour_came_back_leaves_a_later_pick_alone() {
    let mut r = Row::new("a");
    r.colour("H");
    r.step(On, &[own("a", F)]);
    r.r = r.step(Off, &[Plain]).before.unwrap();
    r.last = None;
    r.step(Look, &[]);
    r.d.plain = false;
    r.d.whole = "P".into();
    r.last = None;
    r.off(&[]);
}

#[test]
fn a_desktop_that_windows_filled_gets_its_own_back() {
    let mut r = Row::wide();
    r.step(On, &[all(F), own("b", G)]);
    // The pictures by monitor go along to a new desktop, and the first forgets them.
    r.visit("d", F);
    r.pick("b", G);
    r.step(Look, &[all("U")]);
    assert!(r.r.kept["D"].blank);
    r.d.whole = "X".into();
    r.step(Look, &[]);
    let mut home = r.clone();
    r.step(Off, &[]);
    r.visit("D", "X");
    r.off(&[all("U")]);
    home.visit("D", "X");
    home.step(Look, &[all(F)]);
    assert_eq!(home.kept().whole, "U");
    assert!(!home.kept().blank);
}

#[test]
fn a_picture_picked_for_all_desktops_stays() {
    let mut r = Row::new("a");
    r.visit("D", "U");
    r.step(On, &[all(F)]);
    r.visit("d", "X");
    r.step(Look, &[]);
    for cause in [Look, Off] {
        let mut r = r.clone();
        r.d.whole = "P".into();
        r.step(cause, &[]);
        r.visit("D", "P");
        r.step(Look, &[]);
        assert_eq!(r.r, Records::default());
    }
}

#[test]
fn a_slideshow_over_winter_gives_way_to_the_original() {
    let mut r = Row::new("a");
    r.visit("D", "U");
    r.step(On, &[all(F)]);
    r.d.slides = true;
    // Even one that starts with the original while a monitor comes isn't Windows' doing.
    let mut docked = r.clone();
    docked.d.whole = "U".into();
    docked.d.here.push(("b".into(), rect(1920, 1920, 1200)));
    docked.step(Look, &[]);
    assert_eq!(docked.r.winter, None);
    r.d.whole = "slide".into();
    r.step(Look, &[]);
    assert_eq!(r.r.winter, None);
    assert!(r.kept().hidden);
    for cause in [Look, Off] {
        let mut r = r.clone();
        r.step(cause, &[]);
        // It ends with the visit to another desktop, where Windows still remembers our frame.
        r.visit("d", "X");
        r.step(Look, &[]);
        r.visit("D", F);
        r.step(Look, &[all("U")]);
        assert_eq!(r.r, Records::default());
    }
    r.d.whole = "P".into();
    r.d.slides = false;
    r.step(Look, &[]);
    assert_eq!(r.r, Records::default());
}

#[test]
fn desktop_ids_come_go_and_are_reassigned_only_from_the_list() {
    let mut r = Row::new("a");
    r.step(On, &[all(F)]);
    let original = r.r.clone();
    r.visit("D", F);
    r.step(Look, &[]);
    r.d.all = vec!["D".into()];
    r.d.desktop.clear();
    r.step(Look, &[]);
    assert_eq!(r.r, original);
    r.visit("D", F);
    r.last = None;
    r.step(Look, &[]);
    r.d.all.clear();
    r.d.desktop.clear();
    r.step(Look, &[]);
    assert_eq!(r.r, original);
    r.visit("D", F);
    r.step(Look, &[]);
    r.d.all = vec!["d".into()];
    r.d.desktop.clear();
    r.d.whole = "X".into();
    r.step(Look, &[]);
    assert_eq!(r.r, Records::default());
}

#[test]
fn a_new_desktop_can_copy_a_pick_or_leave_before_the_first_look() {
    let mut source = Row::new("a");
    source.step(On, &[all(F)]);
    let mut picked = source.clone();
    picked.visit("d", "X");
    picked.step(Look, &[]);
    picked.visit("D", "X");
    picked.step(Look, &[]);
    assert_eq!(picked.r, Records::default());

    source.visit("D", F);
    source.step(Off, &[all("U")]);
    assert_eq!(source.r.kept["d"].whole, "U");
    source.visit("d", F);
    source.step(Look, &[all("U")]);
    assert_eq!(source.r, Records::default());
}

#[test]
fn reselecting_the_previous_default_does_not_replay_old_assignments() {
    let mut r = Row::new("ab");
    r.pick("b", "B");
    r.step(On, &[all(F)]);
    r.d.whole = "U".into();
    r.off(&[]);
}

#[test]
fn a_failed_cleanup_save_leaves_only_missing_assignments_to_replay() {
    let mut r = Row::new("ab");
    r.pick("a", "A");
    r.pick("b", "B");
    r.step(On, &[all(F)]);
    let restore = r.step(Off, &[all("U"), own("a", "A"), own("b", "B")]);
    r.r = restore.before.unwrap();
    r.d.own.remove("b");
    r.step(Look, &[own("b", "B")]);
    assert_eq!(r.r, Records::default());
}

#[test]
fn a_quit_with_a_missing_share_preserves_all_originals() {
    let mut r = Row::new("ab");
    r.d.fit = 3;
    r.pick("a", "A");
    r.pick("b", "B");
    r.step(On, &[all(F), Fit(4)]);
    let k = r.kept().clone();
    r.files.insert("b".into(), FileState::Away);
    r.step(Quit, &[all("U"), own("a", "A"), Fit(3)]);
    assert_eq!(*r.kept(), k);
    assert_eq!(r.r.fit, None);
}

#[test]
fn winter_turned_on_over_its_own_copy_keeps_the_original() {
    let mut r = Row::new("a");
    r.step(On, &[all(F)]);
    r.visit("d", F);
    r.step(On, &[]);
    assert_eq!(r.r.winter.as_deref(), Some("d"));
    assert_eq!(r.kept().whole, "U");
}

#[test]
fn an_owed_picture_does_not_outlive_the_picture_it_belongs_to() {
    let mut r = Row::new("ab");
    r.pick("b", "B");
    r.step(On, &[all(F)]);
    r.files.insert("b".into(), FileState::Away);
    r.step(Off, &[all("U")]);
    r.d.whole = "X".into();
    r.step(On, &[all(F)]);
    r.files.clear();
    r.off(&[all("X")]);
}

#[test]
fn a_new_pick_replaces_an_owed_one() {
    let mut r = Row::new("ab");
    r.pick("b", "B");
    r.step(On, &[all(F)]);
    r.files.insert("b".into(), FileState::Away);
    r.step(Off, &[all("U")]);
    r.pick("b", "P");
    r.files.clear();
    r.step(Look, &[]);
    assert_eq!(r.r, Records::default());
}

#[test]
fn an_unseen_visit_can_copy_a_pending_restore_after_off() {
    let mut r = Row::new("a");
    r.visit("D", "U");
    r.step(On, &[all(F)]);
    r.visit("d", "X");
    r.step(Off, &[]);
    r.d.all.push("third".into());
    r.d.desktop = "third".into();
    r.d.whole = F.into();
    r.step(Look, &[all("U")]);
    assert_eq!(r.r.kept.len(), 1);
    r.visit("D", F);
    r.step(Look, &[all("U")]);
    assert_eq!(r.r, Records::default());
}
