use super::*;
use std::cell::{Cell, RefCell};

pub const WINDOWS_OWN: &str = r"C:\Windows\img0.jpg";
pub const DELAY: Duration = Duration::from_millis(300);

pub fn desk(id: &str, rect: Option<PixelRect>, path: Option<&str>) -> DesktopMonitor {
    DesktopMonitor {
        id: id.into(),
        rect,
        wallpaper: path.map(str::to_owned),
    }
}

#[derive(Default)]
pub struct Virtual {
    pub current: String,
    pub all: Vec<String>,
    pub entries: BTreeMap<String, String>,
    old: Option<(Instant, String)>,
    pub unread: bool,
}

pub struct MockBackend {
    clock: Cell<Instant>,
    pub desktop: RefCell<Vec<DesktopMonitor>>,
    pub whole: RefCell<String>,
    pub assigned: RefCell<BTreeSet<String>>,
    pub refused: RefCell<BTreeSet<String>>,
    pub status: Cell<u32>,
    pub fit: Cell<u32>,
    pub spaces: RefCell<Virtual>,
    pub(super) writes: RefCell<Vec<Write>>,
    pub fail_rules: RefCell<Vec<String>>,
    pub files: RefCell<BTreeMap<String, FileState>>,
    /// Explorer has started again, and Windows 11 names no picture whose file is gone.
    pub nameless: Cell<bool>,
    pub looked_for: RefCell<Vec<String>>,
    pub during_check: RefCell<Vec<String>>,
    pub during_fit: RefCell<Option<String>>,
    pub reads: Cell<usize>,
    late: RefCell<Option<(Instant, Vec<DesktopMonitor>)>>,
    /// When a picture last covered the colour. The status says so only after `DELAY`.
    covered: Cell<Option<Instant>>,
}

impl MockBackend {
    pub fn new(desktop: Vec<DesktopMonitor>, fit: u32) -> Self {
        let whole = desktop
            .first()
            .and_then(|d| d.wallpaper.clone())
            .unwrap_or_default();
        let status = u32::from(!whole.is_empty());
        let assigned = desktop
            .iter()
            .filter(|m| m.wallpaper.as_ref().is_some_and(|p| p != &whole))
            .map(|m| m.id.clone())
            .collect();
        Self {
            clock: Cell::new(Instant::now()),
            desktop: RefCell::new(desktop),
            whole: RefCell::new(if whole.is_empty() {
                WINDOWS_OWN.into()
            } else {
                whole
            }),
            assigned: RefCell::new(assigned),
            status: Cell::new(status),
            fit: Cell::new(fit),
            refused: Default::default(),
            spaces: Default::default(),
            writes: Default::default(),
            fail_rules: Default::default(),
            files: Default::default(),
            nameless: Default::default(),
            looked_for: Default::default(),
            during_check: Default::default(),
            during_fit: Default::default(),
            reads: Default::default(),
            late: Default::default(),
            covered: Default::default(),
        }
    }

    pub fn advance(&self, time: Duration) {
        self.clock.set(self.now() + time);
    }
    pub fn settle(&self) {
        self.advance(DELAY);
    }

    pub fn wp(&self, id: &str) -> String {
        self.desktop
            .borrow()
            .iter()
            .find(|d| d.id == id)
            .unwrap()
            .wallpaper
            .clone()
            .unwrap()
    }

    pub fn explorer(&self) {
        let mut v = self.spaces.borrow_mut();
        if v.all.is_empty() {
            v.current.push('x');
        }
    }

    pub fn create(&self, name: &str) {
        let mut v = self.spaces.borrow_mut();
        if v.all.is_empty() {
            let current = String::from("first");
            let prior = v.current.clone();
            if let Some(entry) = v.entries.get(&prior).cloned() {
                v.entries.insert(current.clone(), entry);
            }
            v.current.clone_from(&current);
            v.all.push(current);
        }
        v.all.push(name.into());
        drop(v);
        self.visit(name);
    }

    pub fn visit(&self, name: &str) {
        let mut v = self.spaces.borrow_mut();
        if v.current == name {
            return;
        }
        let old = std::mem::replace(&mut v.current, name.into());
        v.old = Some((self.now(), old.clone()));
        let pictures = self.status.get() & 1 != 0;
        let creating = !v.entries.contains_key(name);
        let uniform = !self
            .desktop
            .borrow()
            .iter()
            .any(|m| m.rect.is_some() && self.assigned.borrow().contains(&m.id));
        let leaving = v.entries.entry(old).or_default();
        if pictures && uniform && leaving.is_empty() {
            leaving.clone_from(&self.whole.borrow());
        }
        let leaving = leaving.clone();
        let next = v.entries.entry(name.into()).or_default();
        if next.is_empty() {
            *next = leaving;
        }
        if pictures && !next.is_empty() && (!creating || self.status.get() != 3) {
            self.display(next);
        }
        self.late.take();
    }

    fn keep(&self, path: &str) {
        let mut v = self.spaces.borrow_mut();
        if !v.current.is_empty() {
            let id = v.current.clone();
            v.entries.insert(id, path.into());
        }
    }

    pub fn display(&self, path: &str) {
        self.status.set(1);
        self.whole.replace(path.into());
        self.assigned.borrow_mut().clear();
        for m in self.desktop.borrow_mut().iter_mut() {
            m.wallpaper = Some(path.into());
        }
    }

    pub fn slide(&self, path: &str) {
        self.display(path);
        self.status.set(3);
        self.late.take();
    }

    pub fn fail(&self, id: &str) {
        self.fail_rules.borrow_mut().push(id.into());
    }

    fn write(&self, w: Write, key: &str) -> Result<(), String> {
        self.writes.borrow_mut().push(w);
        if self.fail_rules.borrow().iter().any(|k| k == key) {
            return Err(format!("failed on {key}"));
        }
        Ok(())
    }

    pub fn shows_pictures(&self) -> bool {
        self.status().unwrap() & 1 != 0
    }

    fn told(&self, path: &str) -> String {
        let nameless = self.nameless.get() && self.files.borrow().contains_key(path);
        if nameless { "" } else { path }.into()
    }

    fn lagging(&self) -> bool {
        self.covered
            .get()
            .is_some_and(|when| self.now() - when < DELAY)
    }

    fn delay(&self) {
        if self.status.get() & 1 == 0 {
            self.covered.set(Some(self.now()));
        }
        if self
            .late
            .borrow()
            .as_ref()
            .is_none_or(|(when, _)| self.now() - *when >= DELAY)
        {
            self.late
                .replace(Some((self.now(), self.desktop.borrow().clone())));
        }
    }
}

impl Backend for MockBackend {
    fn now(&self) -> Instant {
        self.clock.get()
    }
    fn wait(&self, time: Duration) {
        self.advance(time);
    }

    fn desktops(&self) -> Result<(String, Vec<String>), String> {
        self.reads.set(self.reads.get() + 1);
        let v = self.spaces.borrow();
        if v.unread {
            return Err(CHANGED.into());
        }
        let id = if v.all.len() < 2 {
            String::new()
        } else if let Some((when, id)) = &v.old
            && self.now() - *when < Duration::from_millis(20)
        {
            id.clone()
        } else if v.all.contains(&v.current) {
            v.current.clone()
        } else {
            return Err(CHANGED.into());
        };
        Ok((id, v.all.clone()))
    }

    fn monitors(&self, pictures: bool) -> Result<Vec<DesktopMonitor>, String> {
        let mut desktop = self.desktop.borrow().clone();
        for m in &mut desktop {
            if self.refused.borrow().contains(&m.id) {
                m.wallpaper = None;
            } else if let Some((when, old)) = &*self.late.borrow()
                && self.now() - *when < DELAY
                && let Some(prev) = old.iter().find(|p| p.id == m.id)
            {
                m.wallpaper.clone_from(&prev.wallpaper);
            }
            m.wallpaper = m.wallpaper.as_deref().map(|path| self.told(path));
        }
        named_monitors(|_| Ok(desktop.clone()), pictures)
    }

    fn status(&self) -> Result<u32, String> {
        let status = self.status.get();
        Ok(if self.lagging() { status & !1 } else { status })
    }
    fn whole_desktop(&self) -> Result<String, String> {
        Ok(if self.shows_pictures() {
            self.told(&self.whole.borrow())
        } else {
            String::new()
        })
    }
    fn recorded(&self) -> String {
        self.whole.borrow().clone()
    }
    fn own_recorded(&self) -> Vec<String> {
        let own = self.assigned.borrow();
        own.iter().map(|id| self.wp(id)).collect()
    }
    fn shows_recorded(&self) -> bool {
        self.status.get() & 1 != 0 && self.assigned.borrow().is_empty()
    }
    fn windows_picture(&self) -> String {
        WINDOWS_OWN.into()
    }
    fn position(&self) -> Result<u32, String> {
        if let Some(id) = self.during_fit.take() {
            self.visit(&id);
            self.settle();
        }
        Ok(self.fit.get())
    }

    fn file(&self, path: &str) -> FileState {
        self.looked_for.borrow_mut().push(path.into());
        if let Some(p) = self.during_check.borrow_mut().pop() {
            self.display(&p);
            self.late.take();
        }
        self.files
            .borrow()
            .get(path)
            .copied()
            .unwrap_or(FileState::Here)
    }

    fn set_wallpaper(&self, id: &str, path: &str) -> Result<(), String> {
        self.write(Write::Own(id.into(), path.into()), id)?;
        self.delay();
        self.keep("");
        if self.status.get() & 1 == 0 {
            for m in self.desktop.borrow_mut().iter_mut() {
                m.wallpaper = Some(self.whole.borrow().clone());
            }
        }
        self.status.set(1);
        self.assigned.borrow_mut().insert(id.into());
        if let Some(m) = self.desktop.borrow_mut().iter_mut().find(|m| m.id == id) {
            m.wallpaper = Some(path.into());
        }
        Ok(())
    }

    fn set_whole_desktop(&self, path: &str) -> Result<(), String> {
        self.write(Write::All(path.into()), "")?;
        self.delay();
        self.keep(path);
        self.display(path);
        Ok(())
    }

    fn show_no_picture(&self) -> Result<(), String> {
        self.write(Write::Plain, "plain")?;
        if self.lagging() {
            return Err("Windows kept its pictures.".into());
        }
        self.keep("");
        self.late.take();
        self.status.set(self.status.get() & !1);
        self.assigned.borrow_mut().clear();
        for m in self.desktop.borrow_mut().iter_mut() {
            m.wallpaper = Some(String::new());
        }
        Ok(())
    }

    fn set_position(&self, fit: u32) -> Result<(), String> {
        self.write(Write::Fit(fit), "fit")?;
        self.fit.set(fit);
        Ok(())
    }
}
