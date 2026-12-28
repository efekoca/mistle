//! All decisions about one reading of the desktop. No calls into Windows.

use super::*;

type Pictures = BTreeMap<String, String>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Desk {
    pub desktop: String,
    pub all: Vec<String>,
    pub plain: bool,
    pub slides: bool,
    pub whole: String,
    pub own: Pictures,
    pub here: Vec<(String, PixelRect)>,
    pub fit: u32,
}

impl Desk {
    pub fn has(&self, id: &str) -> bool {
        self.here.iter().any(|(key, _)| key == id)
    }

    pub fn shows(&self, id: &str) -> &str {
        if self.plain {
            ""
        } else {
            self.own.get(id).unwrap_or(&self.whole)
        }
    }

    /// The displays that are here show the same.
    fn looks_like(&self, old: &Desk) -> bool {
        (self.plain, self.slides) == (old.plain, old.slides)
            && same(&self.whole, &old.whole)
            && self
                .here
                .iter()
                .all(|(id, _)| same(self.shows(id), old.shows(id)))
    }

    pub fn moved(&self, old: &Desk) -> bool {
        self.desktop != old.desktop || self.docked(old)
    }

    fn docked(&self, old: &Desk) -> bool {
        self.here.len() != old.here.len() || self.here.iter().any(|(id, _)| !old.has(id))
    }

    pub fn apply(&mut self, write: &Write) {
        match write {
            Write::Fit(fit) => self.fit = *fit,
            Write::Plain => {
                self.plain = true;
                self.own.clear();
            }
            Write::All(path) => {
                self.plain = false;
                self.slides = false;
                self.whole.clone_from(path);
                self.own.clear();
            }
            Write::Own(id, path) => {
                self.plain = false;
                if same(path, &self.whole) {
                    self.own.remove(id);
                } else {
                    self.own.insert(id.clone(), path.clone());
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Kept {
    pub owed: bool,
    // Behind a colour or a slideshow ours can come up again, but that needn't hold up uninstall.
    pub hidden: bool,
    // Left with pictures by monitor, which Windows forgets. On return it shows the last desktop's.
    pub blank: bool,
    pub whole: String,
    pub own: Pictures,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Records {
    pub winter: Option<String>,
    pub hand: BTreeSet<String>,
    pub kept: BTreeMap<String, Kept>,
    // The solid colour is on every virtual desktop. A picture picked on any of them ends it.
    pub colour: bool,
    pub fit: Option<u32>,
}

impl Kept {
    fn keep(&mut self, d: &Desk, h: &History, users: Pictures, fresh: bool) {
        if fresh && (!self.owed || !same(&self.whole, &d.whole)) {
            self.own.clear();
        }
        if (fresh || d.plain || self.whole.is_empty()) && !d.whole.is_empty() && !h.ours(&d.whole) {
            self.whole.clone_from(&d.whole);
        }
        if self.whole.is_empty() || h.ours(&self.whole) {
            h.windows.clone_into(&mut self.whole);
        }
        self.blank = false;
        self.hidden = false;
        self.owed = false;
        self.own.extend(users);
    }

    fn hide(&mut self) {
        self.hidden = true;
        self.owed = false;
        self.own.clear();
    }
}

impl Records {
    pub fn read(previous: &Previous) -> Self {
        let mut r = Self {
            fit: previous.1.filter(|&n| n <= 5 && n != DWPOS_FILL_VAL),
            ..Self::default()
        };
        for (key, path) in &previous.0 {
            let Some((kind, id)) = key.split_once(':') else {
                continue;
            };
            match kind {
                "home" => r.winter = Some(id.into()),
                "hand" => {
                    r.hand.insert(id.into());
                }
                "colour" => r.colour = true,
                "photo" | "owed" | "behind" => {
                    let k = r.kept.entry(id.into()).or_default();
                    k.whole.clone_from(path);
                    k.owed = kind == "owed";
                    k.hidden = kind == "behind";
                }
                "blank" => {
                    if let Some(k) = r.kept.get_mut(id) {
                        k.blank = true;
                    }
                }
                "own" => {
                    if let Some((desktop, monitor)) = id.split_once(':')
                        && let Some(k) = r.kept.get_mut(desktop)
                    {
                        k.own.insert(monitor.into(), path.clone());
                    }
                }
                _ => {}
            }
        }
        r
    }

    pub fn save(&self) -> Previous {
        let mut p = Previous(Vec::new(), self.fit);
        if let Some(id) = &self.winter {
            p.push(&format!("home:{id}"), "");
            for id in &self.hand {
                p.push(&format!("hand:{id}"), "");
            }
        }
        if self.colour {
            p.push("colour:", "");
        }
        for (id, k) in &self.kept {
            let kind = match (k.hidden, k.owed) {
                (true, _) => "behind",
                (_, true) => "owed",
                _ => "photo",
            };
            p.push(&format!("{kind}:{id}"), &k.whole);
            if k.blank {
                p.push(&format!("blank:{id}"), "");
            }
            for (monitor, path) in &k.own {
                p.push(&format!("own:{id}:{monitor}"), path);
            }
        }
        p
    }

    fn rename(&mut self, from: &str, to: &str) {
        if self.winter.as_deref() == Some(from) {
            self.winter = Some(to.into());
        }
        if let Some(k) = self.kept.remove(from) {
            self.kept.insert(to.into(), k);
        }
    }

    fn original(&self, h: &History) -> Option<Kept> {
        let sources = [
            self.winter.as_ref(),
            h.last.map(|v| &v.desktop),
            h.left.map(|v| &v.desktop),
        ];
        if let Some(k) = sources
            .into_iter()
            .flatten()
            .find_map(|id| self.kept.get(id))
        {
            return Some(k.clone());
        }
        // Windows can copy ours to a desktop unseen, as on a quick visit or under the colour.
        let any = self.kept.values().next();
        if any.is_some_and(|k| self.kept.values().all(|other| other.whole == k.whole)) {
            return any.cloned();
        }
        // Its source can be restored already.
        h.last
            .filter(|last| !last.whole.is_empty() && !h.ours(&last.whole))
            .map(|last| Kept {
                whole: last.whole.clone(),
                ..Kept::default()
            })
    }

    fn prepare(&mut self, d: &Desk, h: &History) {
        self.align(&d.all);
        let Some(last) = h.last else { return };
        let left = if last.desktop.is_empty() {
            d.all.first().unwrap_or(&last.desktop)
        } else {
            &last.desktop
        };
        if *left != d.desktop
            && last.own.keys().any(|id| last.has(id))
            && let Some(k) = self.kept.get_mut(left)
        {
            k.blank = true;
        }
        if *left == d.desktop
            && self.winter.as_ref() != Some(left)
            && !d.docked(last)
            && !h.ours(&d.whole)
            && (d.plain != last.plain || d.whole != last.whole || d.own != last.own)
        {
            self.colour = false;
        }
        // A copy can be created and left before the first look. Its source may be restored first.
        if d.all.len() > last.all.len().max(1)
            && h.ours(&last.whole)
            && let Some(owner) = &self.winter
            && let Some(original) = self.kept.get(owner).cloned()
        {
            for new in d.all.iter().skip(last.all.len().max(1)) {
                if *new != d.desktop {
                    self.kept
                        .entry(new.clone())
                        .or_insert_with(|| original.clone());
                }
            }
        }
    }

    fn align(&mut self, ids: &[String]) {
        if let Some(first) = ids.first() {
            self.rename("", first);
            self.kept.retain(|id, _| ids.contains(id));
            self.winter = self.winter.take().filter(|id| ids.contains(id));
            if ids.len() == 1 {
                self.rename(first, "");
            }
        } else if !self.kept.contains_key("") {
            // Without a list Explorer can give the same desktop a new id at every start.
            let only = self.kept.keys().next().filter(|_| self.kept.len() == 1);
            if let Some(id) = self.winter.as_ref().or(only).cloned() {
                self.rename(&id, "");
            }
        }
        if self.winter.is_none() {
            self.hand.clear();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Write {
    All(String),
    Own(String, String),
    Plain,
    Fit(u32),
}

pub(super) struct History<'a> {
    pub last: Option<&'a Desk>,
    pub left: Option<&'a Desk>,
    pub starting: bool,
    pub folder: &'a str,
    pub windows: &'a str,
}

impl History<'_> {
    pub fn ours(&self, p: &str) -> bool {
        is_our_wallpaper(p, self.folder)
    }

    /// Whether Windows took winter away by itself, as when a monitor leaves.
    fn inherited(&self, d: &Desk, k: &Kept, colour: bool) -> bool {
        let moved =
            self.starting || self.left.is_some() || self.last.is_none_or(|last| d.moved(last));
        moved
            && !d.slides
            && if d.plain {
                colour
            } else {
                same(&d.whole, &k.whole) || k.own.values().any(|p| same(p, &d.whole))
            }
    }
}

#[derive(Default, Debug)]
pub(super) struct Plan {
    pub records: Records,
    pub writes: Vec<Write>,
    pub before: Option<Records>,
    pub pending: Vec<Write>,
    pub missing: bool,
}

pub(super) fn plan(
    d: &Desk,
    h: &History,
    mut r: Records,
    frames: Option<&[String]>,
    cause: Cause,
) -> Plan {
    let id = &d.desktop;
    r.prepare(d, h);
    // Any other fit than ours is the user's choice.
    r.fit = r.fit.filter(|_| d.fit == DWPOS_FILL_VAL);
    let original = r.original(h);
    let on = cause == Cause::On;
    let quit = cause == Cause::Quit && frames.is_some();
    let lived = r.winter.as_ref() == Some(id);
    if frames.is_none() || cause == Cause::Off {
        r.winter = None;
        r.hand.clear();
    }
    let mut home = r.winter.as_ref() == Some(id);
    let saved = r.kept.get(id).cloned();
    let own_frame = d.own.iter().any(|(m, p)| d.has(m) && h.ours(p));
    let mut up = !d.plain
        && (h.ours(&d.whole)
            || saved
                .as_ref()
                .is_some_and(|k| k.blank || d.whole.is_empty())
            || own_frame && (saved.is_none() || r.colour));
    if let Some(k) = r.kept.get_mut(id) {
        k.blank = false;
    }
    let mut users = d.own.clone();
    users.retain(|_, p| !h.ours(p));
    let adopt = up && saved.is_none() && r.winter.is_none() && frames.is_some() && !quit;
    if on || adopt {
        home = true;
        r.winter = Some(id.clone());
        r.hand.clear();
        r.colour |= d.plain;
    }
    let mut k = saved
        .or(original.filter(|_| h.ours(&d.whole)))
        .unwrap_or_default();
    let inherited = lived && !up && !on && h.inherited(d, &k, r.colour);
    if home && !up && !on && !quit {
        if inherited {
            users.retain(|m, p| k.own.get(m) != Some(p));
        } else {
            home = false;
            r.winter = None;
            r.hand.clear();
            if !d.plain && !d.slides {
                r.kept.remove(id);
            }
        }
    }
    // Then all of the user's is still to come back.
    up |= inherited && !d.plain && (quit || !home);
    // A picture took winter's place, perhaps right before Off.
    if lived && !home && !up {
        r.colour = false;
    }
    if home && !quit || up {
        if home && !on {
            r.hand.extend(users.keys().cloned());
        }
        r.colour &= users.is_empty();
        k.keep(d, h, users, on && !up);
        r.kept.insert(id.clone(), k);
    }
    let mut p = Plan {
        records: r,
        ..Plan::default()
    };
    if home
        && !quit
        && let Some(frames) = frames
    {
        p.cover(d, h.last, frames);
        if d.fit != DWPOS_FILL_VAL && (on || !up || h.last.is_some_and(|old| old.desktop != *id)) {
            p.records.fit = Some(d.fit);
            p.writes.push(Write::Fit(DWPOS_FILL_VAL));
        }
        return p;
    }
    p.restore(d, up, h.ours(&d.whole), quit, home);
    p
}

impl Plan {
    fn cover(&mut self, d: &Desk, last: Option<&Desk>, frames: &[String]) {
        let k = &self.records.kept[&d.desktop];
        let main = &frames[0];
        let mut wanted = Pictures::new();
        // Pictures by monitor don't outlive a visit to another virtual desktop.
        if d.all.len() < 2 {
            for ((id, _), frame) in d.here.iter().zip(frames) {
                if self.records.colour {
                    if !same(d.shows(id), frame) {
                        self.writes.push(Write::Own(id.clone(), frame.clone()));
                    }
                } else if frame != main {
                    wanted.insert(id.clone(), frame.clone());
                }
            }
            if self.records.colour {
                return;
            }
        }
        for id in &self.records.hand {
            if let Some(p) = k.own.get(id) {
                wanted.insert(id.clone(), p.clone());
            }
        }
        // Removing a monitor with its own picture can leave the others black despite correct names.
        let lost = last.is_some_and(|old| {
            old.here
                .iter()
                .any(|(id, _)| old.own.contains_key(id) && !d.has(id))
        });
        let all = d.plain
            || !same(main, &d.whole)
            || lost
            || d.own.keys().any(|id| !wanted.contains_key(id));
        if all {
            self.writes.push(Write::All(main.clone()));
        }
        for (id, path) in wanted {
            if all || !same(d.shows(&id), &path) {
                self.writes.push(Write::Own(id, path));
            }
        }
    }

    fn restore(&mut self, d: &Desk, up: bool, behind: bool, quit: bool, home: bool) {
        let id = &d.desktop;
        let r = &mut self.records;
        if d.plain && !quit {
            r.colour &= r.winter.is_some();
            r.kept.values_mut().for_each(Kept::hide);
        } else if r.colour && !d.plain && (up || !home) && (quit || r.winter.is_none()) {
            self.writes.push(Write::Plain);
            if !quit {
                self.before = Some(r.clone());
                r.colour = false;
                if !behind {
                    r.kept.remove(id);
                }
                r.kept.values_mut().for_each(Kept::hide);
            }
        } else if let Some(k) = r.kept.get_mut(id) {
            if up || !quit && k.owed && same(&d.whole, &k.whole) {
                if up {
                    self.writes.push(Write::All(k.whole.clone()));
                }
                for (m, path) in &k.own {
                    if up || !d.own.contains_key(m) {
                        self.writes.push(Write::Own(m.clone(), path.clone()));
                    }
                }
                if !quit {
                    self.before = Some(r.clone());
                    r.kept.remove(id);
                }
            } else if d.slides && !quit {
                k.hide();
            } else if !quit {
                r.kept.remove(id);
            }
        }
        if let Some(fit) = r.fit {
            self.before.get_or_insert_with(|| r.clone());
            self.writes.push(Write::Fit(fit));
            r.fit = None;
        }
    }

    pub fn owe(&mut self, d: &Desk, id: &str, path: &str) {
        let Some(before) = &self.before else { return };
        if let Some(k) = before.kept.get(&d.desktop) {
            let pending = self
                .records
                .kept
                .entry(d.desktop.clone())
                .or_insert_with(|| Kept {
                    whole: k.whole.clone(),
                    owed: true,
                    ..Kept::default()
                });
            if pending.owed {
                pending.own.insert(id.into(), path.into());
            }
        }
    }

    // The files needed for an operation are known only once the writes are known.
    pub fn check(
        &mut self,
        d: &Desk,
        h: &History,
        cause: Cause,
        files: &BTreeMap<String, FileState>,
    ) {
        let state = |path: &str| {
            files
                .get(&norm_win_path(path))
                .copied()
                .unwrap_or(FileState::Here)
        };
        // Windows shows a picture without its file only until another one covers it.
        let last_copy = |id: &str| {
            let path = d.shows(id);
            !h.ours(path)
                && match state(path) {
                    FileState::Here => false,
                    FileState::Lost => true,
                    // An original on a share comes back together with it.
                    FileState::Away => {
                        let kept = self.records.kept.get(&d.desktop);
                        cause == Cause::On || kept.is_none_or(|k| !same(&k.whole, path))
                    }
                }
        };
        if self.writes.iter().any(|w| match w {
            Write::All(p) if h.ours(p) => d.here.iter().any(|(id, _)| last_copy(id)),
            Write::All(p) => state(p) == FileState::Away,
            Write::Own(id, p) => h.ours(p) && last_copy(id),
            _ => false,
        }) {
            self.missing = true;
            self.pending = std::mem::take(&mut self.writes);
            if let Some(before) = self.before.take() {
                self.records = before;
            }
            return;
        }
        // What is left of a lost picture stays up if nothing would change.
        let mut after = d.clone();
        self.writes.iter().for_each(|w| after.apply(w));
        let lost = |w: &Write| match w {
            Write::All(path) => state(path) == FileState::Lost,
            Write::Own(id, path) => d.has(id) && state(path) == FileState::Lost,
            _ => false,
        };
        if after.looks_like(d) && self.writes.iter().any(lost) {
            self.writes.retain(|w| match w {
                Write::Own(id, _) => !d.has(id),
                _ => matches!(w, Write::Fit(_)),
            });
        }
        // If cleanup cannot be saved, the next look can finish a partial restore.
        if let Some(k) = self
            .before
            .as_mut()
            .and_then(|r| r.kept.get_mut(&d.desktop))
            && !self.records.kept.contains_key(&d.desktop)
            && !k.own.is_empty()
            && matches!(self.writes.first(), Some(Write::All(_)))
        {
            k.owed = true;
        }
        for mut write in std::mem::take(&mut self.writes) {
            match &mut write {
                Write::All(path) if state(path) != FileState::Here => {
                    self.missing = true;
                    h.windows.clone_into(path);
                    for r in self.before.iter_mut().chain([&mut self.records]) {
                        if let Some(k) = r.kept.get_mut(&d.desktop) {
                            k.whole.clone_from(path);
                        }
                    }
                }
                Write::Own(id, path) if state(path) != FileState::Here => {
                    if state(path) == FileState::Away {
                        self.owe(d, id, path);
                        self.pending.push(write);
                    }
                    self.missing = true;
                    continue;
                }
                _ => {}
            }
            self.writes.push(write);
        }
    }
}
